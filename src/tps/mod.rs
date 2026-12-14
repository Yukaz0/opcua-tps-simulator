pub mod metrics;

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use tokio::net::TcpListener;
use tokio::sync::watch;
use ua_wire::DateTime;

use crate::model::{
    Access, Config, DataType, Point, PointInput, PointRole, PointValue, QualityCode,
};
use crate::server::connection;
use crate::state::{now_ms, Shared, TpsConfig, TpsRuntime};

pub async fn start_sampler(shared: Shared) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    loop {
        tick.tick().await;
        let mut app = shared.lock();
        let counters = app.counters.clone();
        app.sampler.sample(&counters, now_ms());
        if app.tps_running
            || counters.connections_open.load(Ordering::Relaxed) > 0
            || counters.publish_requests.load(Ordering::Relaxed) > 0
        {
            app.touch_ui();
        }
    }
}

pub async fn start(shared: &Shared, cfg: TpsConfig) -> Result<(), String> {
    validate_tps(&cfg)?;
    stop(shared).await;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut tasks = Vec::new();
    let mut active_ports = Vec::new();

    // Configure primary bulk slab.
    let (bulk, notify, counters, bind_ip) = {
        let app = shared.lock();
        let mut slab = app.bulk.write().unwrap_or_else(PoisonError::into_inner);
        slab.ioa_base = cfg.ioa_base;
        slab.values = (0..cfg.bulk_nodes).map(|i| (i as f64) * 0.5).collect();
        slab.versions = vec![1; cfg.bulk_nodes];
        slab.updated_at = DateTime::now();
        (
            app.bulk.clone(),
            app.node_notify.clone(),
            app.counters.clone(),
            app.config.settings.bind_ip.clone(),
        )
    };

    if cfg.bulk_nodes > 0 && cfg.change_rate_hz > 0.0 {
        let rx = shutdown_rx.clone();
        let rate = cfg.change_rate_hz;
        let c = counters.clone();
        tasks.push(tokio::spawn(async move {
            let period = Duration::from_secs_f64((1.0 / rate).max(0.002));
            let mut tick = tokio::time::interval(period);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            tick.tick().await;
            let mut rng = StdRng::from_entropy();
            let mut rx = rx;
            loop {
                tokio::select! {
                    _ = tick.tick() => {
                        let count = {
                            let mut slab = bulk.write().unwrap_or_else(PoisonError::into_inner);
                            let now = DateTime::now();
                            slab.updated_at = now;
                            for i in 0..slab.values.len() {
                                slab.values[i] = (rng.gen_range(0.0_f64..100.0_f64) * 100.0).round() / 100.0;
                                slab.versions[i] = slab.versions[i].wrapping_add(1).max(1);
                            }
                            slab.values.len() as u64
                        };
                        c.generated_values.fetch_add(count, Ordering::Relaxed);
                        notify.notify_waiters();
                    }
                    _ = rx.changed() => break,
                }
            }
        }));
    }

    // Optional extra virtual RTU endpoints (each with its own Config & Shared state).
    for i in 0..cfg.extra_rtus {
        let port = cfg.port_base.saturating_add(i as u16);
        let addr: SocketAddr = format!("{bind_ip}:{port}")
            .parse()
            .map_err(|e| format!("port virtual RTU {port} tidak valid: {e}"))?;
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("gagal bind virtual RTU {addr}: {e}"))?;
        let actual_port = listener.local_addr().map_or(port, |a| a.port());
        active_ports.push(actual_port);

        let rtu_shared = build_virtual_rtu_shared(cfg.nodes_per_rtu, counters.clone());
        let rtu_srv_shared = rtu_shared.clone();
        let (chaos_tx, _) = watch::channel(0u64);
        let chaos_rx_srv = chaos_tx.clone();
        let mut rx_srv = shutdown_rx.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        if let Ok((stream, _)) = accepted {
                            let s = rtu_srv_shared.clone();
                            let rx = rx_srv.clone();
                            let mut c_rx = chaos_rx_srv.subscribe();
                            tokio::spawn(async move {
                                tokio::select! {
                                    () = connection::serve_client(stream, s, rx) => {}
                                    _ = c_rx.changed() => {}
                                }
                            });
                        }
                    }
                    _ = rx_srv.changed() => break,
                }
            }
        }));

        if cfg.nodes_per_rtu > 0 && cfg.change_rate_hz > 0.0 {
            let mut rx_tick = shutdown_rx.clone();
            let rate = cfg.change_rate_hz;
            let chaos_prob = (cfg.chaos_drop_pct / 100.0).clamp(0.0, 1.0);
            let c = counters.clone();
            let rtu_tick_shared = rtu_shared;
            tasks.push(tokio::spawn(async move {
                let period = Duration::from_secs_f64((1.0 / rate).max(0.005));
                let mut tick = tokio::time::interval(period);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                tick.tick().await;
                let mut rng = StdRng::from_entropy();
                loop {
                    tokio::select! {
                        _ = tick.tick() => {
                            if chaos_prob > 0.0 && rng.gen_bool(chaos_prob) {
                                chaos_tx.send_modify(|v| *v = v.wrapping_add(1));
                                c.chaos_drops.fetch_add(1, Ordering::Relaxed);
                            }
                            let n = {
                                let mut a = rtu_tick_shared.lock();
                                let ids: Vec<u64> = a.config.points.iter().map(|p| p.id).collect();
                                for p in &mut a.config.points {
                                    p.data.value = PointValue::Num((rng.gen_range(0.0_f64..100.0_f64) * 100.0).round() / 100.0);
                                }
                                for id in &ids {
                                    a.bump_point(*id);
                                }
                                a.notify_nodes();
                                ids.len() as u64
                            };
                            c.generated_values.fetch_add(n, Ordering::Relaxed);
                        }
                        _ = rx_tick.changed() => break,
                    }
                }
            }));
        }
    }

    let mut app = shared.lock();
    app.tps_config = cfg.clone();
    app.tps_running = true;
    app.tps_runtime = Some(TpsRuntime {
        shutdown: shutdown_tx,
        tasks,
        active_ports,
    });
    app.notify_nodes();
    app.log(
        true,
        "tps",
        format!(
            "Generator TPS aktif: {} bulk node + {} virtual RTU @ {:.1} Hz",
            cfg.bulk_nodes, cfg.extra_rtus, cfg.change_rate_hz
        ),
    );
    Ok(())
}

pub async fn stop(shared: &Shared) {
    let rt = {
        let mut app = shared.lock();
        app.tps_running = false;
        app.tps_runtime.take()
    };
    if let Some(rt) = rt {
        let _ = rt.shutdown.send(true);
        tokio::time::sleep(Duration::from_millis(40)).await;
        for t in &rt.tasks {
            t.abort();
        }
        for t in rt.tasks {
            let _ = t.await;
        }
    }
    let app = shared.lock();
    {
        let mut slab = app.bulk.write().unwrap_or_else(PoisonError::into_inner);
        slab.values.clear();
        slab.versions.clear();
    }
    app.notify_nodes();
    app.touch_ui();
}

pub fn burst(shared: &Shared, count: usize) -> Result<usize, String> {
    let count = count.clamp(1, 200_000);
    let app = shared.lock();
    let mut slab = app.bulk.write().unwrap_or_else(PoisonError::into_inner);
    if slab.values.is_empty() {
        return Err("Aktifkan Generator TPS dengan bulk node > 0 sebelum mengirim burst".into());
    }
    let len = slab.values.len();
    let mut rng = StdRng::from_entropy();
    slab.updated_at = DateTime::now();
    for k in 0..count {
        let idx = k % len;
        slab.values[idx] = (rng.gen_range(0.0_f64..1000.0_f64) * 100.0).round() / 100.0;
        slab.versions[idx] = slab.versions[idx].wrapping_add(1).max(1);
    }
    drop(slab);
    app.counters
        .generated_values
        .fetch_add(count as u64, Ordering::Relaxed);
    app.notify_nodes();
    drop(app);
    shared
        .lock()
        .log(true, "tps", format!("Burst terkirim: {count} mutasi nilai"));
    Ok(count)
}

fn validate_tps(cfg: &TpsConfig) -> Result<(), String> {
    if cfg.bulk_nodes > 20_000 {
        return Err("Maksimal 20.000 bulk node pada server utama".into());
    }
    if cfg.extra_rtus > 500 {
        return Err("Maksimal 500 virtual RTU tambahan".into());
    }
    if cfg.extra_rtus > 0 && cfg.port_base == 0 {
        return Err("Port awal virtual RTU harus > 0".into());
    }
    if !cfg.change_rate_hz.is_finite() || cfg.change_rate_hz < 0.0 || cfg.change_rate_hz > 200.0 {
        return Err("Frekuensi perubahan harus antara 0..=200 Hz".into());
    }
    Ok(())
}

fn build_virtual_rtu_shared(nodes: usize, counters: Arc<metrics::TpsCounters>) -> Shared {
    let points: Vec<Point> = (1..=nodes)
        .map(|i| Point {
            id: i as u64,
            data: PointInput {
                folder: "SIM".into(),
                name: format!("SIM{i}"),
                namespace: 2,
                ioa: Some(i as u32),
                tag: format!("SIM{i}"),
                data_type: DataType::Double,
                access: Access::ReadWrite,
                role: PointRole::Telemetry,
                value: PointValue::Num(i as f64),
                unit: String::new(),
                quality: QualityCode::Good,
                sim: None,
            },
        })
        .collect();
    let cfg = Config {
        settings: crate::model::ServerSettings::default(),
        folders: vec!["SIM".into()],
        next_id: points.len() as u64 + 1,
        points,
    };
    let s = Shared::new(cfg, std::path::PathBuf::from("virtual-rtu.json"), None);
    s.lock().counters = counters;
    s
}
