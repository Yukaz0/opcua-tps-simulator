pub mod address_space;
pub mod connection;
pub mod subscription;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::pki;
use crate::state::{PrimaryRuntime, Shared};

pub async fn start(shared: &Shared) -> Result<(), String> {
    stop(shared).await;
    let (bind_ip, port, app_uri, use_sec, data_path) = {
        let app = shared.lock();
        let s = &app.config.settings;
        (
            s.bind_ip.clone(),
            s.port,
            s.application_uri.clone(),
            s.security_basic256sha256,
            app.path.clone(),
        )
    };

    if use_sec {
        let dir = pki::pki_dir(&data_path);
        let id = tokio::task::spawn_blocking(move || pki::ensure_and_load(&dir, &app_uri))
            .await
            .map_err(|e| format!("gagal memproses PKI: {e}"))??;
        shared.lock().identity = Some(Arc::new(id));
    } else {
        shared.lock().identity = None;
    }

    let addr: SocketAddr = format!("{bind_ip}:{port}")
        .parse()
        .map_err(|e| format!("alamat {bind_ip}:{port} tidak valid: {e}"))?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| format!("gagal bind OPC UA di {addr}: {e}"))?;
    let bound_port = listener.local_addr().map_or(port, |a| a.port());

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let shared_clone = shared.clone();
    let task = tokio::spawn(async move {
        let mut rx = shutdown_rx;
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    if let Ok((stream, _)) = accepted {
                        tokio::spawn(connection::serve_client(
                            stream,
                            shared_clone.clone(),
                            rx.clone(),
                        ));
                    }
                }
                _ = rx.changed() => break,
            }
        }
    });

    let mut app = shared.lock();
    app.primary = Some(PrimaryRuntime {
        shutdown: shutdown_tx,
        task,
        bound_port,
    });
    app.error = None;
    app.log(
        true,
        "system",
        format!(
            "Server OPC UA aktif di opc.tcp://{bind_ip}:{bound_port} (Basic256Sha256: {})",
            if use_sec { "aktif" } else { "nonaktif" }
        ),
    );
    Ok(())
}

pub async fn stop(shared: &Shared) {
    let old = shared.lock().primary.take();
    if let Some(rt) = old {
        let _ = rt.shutdown.send(true);
        tokio::time::sleep(Duration::from_millis(40)).await;
        rt.task.abort();
        let _ = rt.task.await;
    }
}

pub async fn restart(shared: &Shared) -> Result<(), String> {
    stop(shared).await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    start(shared).await
}
