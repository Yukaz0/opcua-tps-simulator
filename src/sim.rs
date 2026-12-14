use std::f64::consts::PI;
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::model::{normalize_value, PointRole, PointValue, RelayParam, SimMode, Simulation};
use crate::state::Shared;

pub async fn run(shared: Shared) {
    let started = Instant::now();
    let mut rng = StdRng::from_entropy();
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    loop {
        ticker.tick().await;
        let elapsed = started.elapsed().as_secs_f64();
        let mut app = shared.lock();
        let mut changed_ids = Vec::new();
        let mut relay_checks = Vec::new();

        for point in &mut app.config.points {
            let Some(sim) = &point.data.sim else {
                continue;
            };
            let next_val = step_sim(
                &point.data.role,
                point.data.value.as_f64(),
                sim,
                elapsed,
                &mut rng,
            );
            if let Ok(norm) = normalize_value(point.data.data_type, &PointValue::Num(next_val)) {
                if norm != point.data.value {
                    point.data.value = norm;
                    changed_ids.push(point.id);
                }
            }
        }

        // Collect relay overcurrent threshold checks outside mutable iteration.
        for point in &app.config.points {
            if let PointRole::RelaySetting {
                relay_group,
                param: RelayParam::OverCurrent,
                monitored_current_id: Some(cur_id),
            } = &point.data.role
            {
                let threshold = point.data.value.as_f64();
                let enabled = app
                    .config
                    .points
                    .iter()
                    .find(|p| {
                        matches!(
                            &p.data.role,
                            PointRole::RelaySetting { relay_group: g, param: RelayParam::Enabled, .. }
                            if g == relay_group
                        )
                    })
                    .map_or(true, |p| p.data.value.as_f64() != 0.0);
                if enabled {
                    let current = app
                        .config
                        .find_by_id(*cur_id)
                        .map_or(0.0, |p| p.data.value.as_f64());
                    if current > threshold {
                        if let Some(trip_pt) = app.config.points.iter().find(|p| {
                            matches!(
                                &p.data.role,
                                PointRole::RelaySetting { relay_group: g, param: RelayParam::TripStatus, .. }
                                if g == relay_group
                            )
                        }) {
                            if trip_pt.data.value.as_f64() == 0.0 {
                                relay_checks.push((trip_pt.id, relay_group.clone(), current, threshold));
                            }
                        }
                    }
                }
            }
        }

        for id in &changed_ids {
            app.bump_point(*id);
        }
        for (trip_id, group, cur, thresh) in relay_checks {
            app.set_point_value(trip_id, PointValue::Num(1.0));
            app.log(
                false,
                "control",
                format!("Relay {group} TRIP otomatis: arus {cur:.1} A > {thresh:.1} A"),
            );
        }
        if !changed_ids.is_empty() {
            app.notify_nodes();
            app.touch_ui();
        }
    }
}

fn step_sim(role: &PointRole, current: f64, sim: &Simulation, t: f64, rng: &mut StdRng) -> f64 {
    let span = sim.max - sim.min;
    let phase = t / sim.period_s;
    let second_half = (phase as u64) % 2 == 1;
    let raw = match (role, sim.mode) {
        (PointRole::Counter, _) => current + rng.gen_range(sim.min..=sim.max).round(),
        (_, SimMode::Toggle) => {
            if second_half {
                sim.max
            } else {
                sim.min
            }
        }
        (_, SimMode::Random) => {
            (current + rng.gen_range(-1.0..=1.0) * span * 0.08).clamp(sim.min, sim.max)
        }
        (_, SimMode::Sine) => sim.min + span * (0.5 + 0.5 * (2.0 * PI * phase).sin()),
        (_, SimMode::Ramp) => sim.min + span * phase.fract(),
    };
    (raw * 1000.0).round() / 1000.0
}
