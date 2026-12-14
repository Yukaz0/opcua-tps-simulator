use std::time::Duration;

use ua_wire::{NodeId, StatusCode, Variant};

use crate::model::{Access, DataType, PointRole, PointValue};
use crate::state::Shared;

#[must_use]
pub fn handle_write(
    shared: &Shared,
    node: &NodeId,
    incoming: &Variant,
    source: &str,
) -> StatusCode {
    let side_effect = {
        let mut app = shared.lock();
        let Some(point) = app.resolve_node(node).cloned() else {
            return StatusCode::BAD_NODE_ID_UNKNOWN;
        };
        if point.data.access == Access::ReadOnly {
            app.log(
                false,
                "control",
                format!(
                    "Write ditolak (ReadOnly) oleh {source} ke {}",
                    point.data.tag
                ),
            );
            return StatusCode::BAD_NOT_WRITABLE;
        }
        if point.data.quality.is_bad() {
            app.log(
                false,
                "control",
                format!(
                    "Write ditolak (Quality {:?}) oleh {source} ke {}",
                    point.data.quality, point.data.tag
                ),
            );
            return StatusCode::BAD_OUT_OF_SERVICE;
        }
        if app.config.is_local(&point) {
            app.log(
                false,
                "control",
                format!(
                    "Write ditolak (Mode LOCAL) oleh {source} ke {}",
                    point.data.tag
                ),
            );
            return StatusCode::BAD_USER_ACCESS_DENIED;
        }
        let Some(new_val) = coerce_variant(
            incoming,
            point.data.data_type,
            app.config.settings.coerce_numeric_writes,
        ) else {
            app.log(
                false,
                "control",
                format!(
                    "Write ditolak (TypeMismatch) oleh {source} ke {}",
                    point.data.tag
                ),
            );
            return StatusCode::BAD_TYPE_MISMATCH;
        };

        if let PointRole::TapPosition {
            min_tap, max_tap, ..
        } = &point.data.role
        {
            let tap = new_val.as_f64().round() as i32;
            if tap < *min_tap || tap > *max_tap {
                app.log(
                    false,
                    "control",
                    format!(
                        "TapPosition {tap} di luar rentang {min_tap}..={max_tap} pada {}",
                        point.data.tag
                    ),
                );
                return StatusCode::BAD_OUT_OF_RANGE;
            }
        }

        let previous = point.data.value.clone();
        app.set_point_value(point.id, new_val.clone());
        app.persist();
        app.log(
            true,
            "control",
            format!(
                "Write {source} {} = {}",
                point.data.tag,
                display_value(&new_val)
            ),
        );
        prepare_side_effect(&point.data.role, point.id, &previous, &new_val)
    };

    if let Some(effect) = side_effect {
        spawn_side_effect(shared.clone(), effect);
    }
    StatusCode::GOOD
}

enum SideEffect {
    Breaker {
        cmd_id: u64,
        prev_cmd: PointValue,
        pulse_ms: Option<u64>,
        feedback_id: u64,
        travel_ms: u64,
        target_close: bool,
    },
    Tap {
        ratio_id: u64,
        travel_ms: u64,
        target_kv: f64,
    },
    Setpoint {
        feedback_id: u64,
        travel_ms: u64,
        target: PointValue,
    },
}

fn prepare_side_effect(
    role: &PointRole,
    point_id: u64,
    previous: &PointValue,
    written: &PointValue,
) -> Option<SideEffect> {
    match role {
        PointRole::BreakerCommand {
            feedback_id: Some(fb_id),
            travel_ms,
            command_mode,
            pulse_ms,
            ..
        } => {
            let n = written.as_f64().round() as i32;
            let target_close = match command_mode {
                crate::model::CommandMode::SeparateOpen => false,
                crate::model::CommandMode::SeparateClose => true,
                crate::model::CommandMode::SingleOperate => n == 1,
            };
            Some(SideEffect::Breaker {
                cmd_id: point_id,
                prev_cmd: previous.clone(),
                pulse_ms: *pulse_ms,
                feedback_id: *fb_id,
                travel_ms: *travel_ms,
                target_close,
            })
        }
        PointRole::TapPosition {
            ratio_id: Some(ratio_id),
            nominal_tap,
            nominal_kv,
            step_pct,
            travel_ms,
            ..
        } => {
            let tap = written.as_f64().round() as i32;
            let kv = nominal_kv * (1.0 + f64::from(tap - nominal_tap) * step_pct / 100.0);
            let target_kv = (kv * 1000.0).round() / 1000.0;
            Some(SideEffect::Tap {
                ratio_id: *ratio_id,
                travel_ms: *travel_ms,
                target_kv,
            })
        }
        PointRole::Setpoint {
            feedback_id: Some(fb_id),
            travel_ms,
            ..
        } => Some(SideEffect::Setpoint {
            feedback_id: *fb_id,
            travel_ms: *travel_ms,
            target: written.clone(),
        }),
        _ => None,
    }
}

fn spawn_side_effect(shared: Shared, effect: SideEffect) {
    match effect {
        SideEffect::Breaker {
            cmd_id,
            prev_cmd,
            pulse_ms,
            feedback_id,
            travel_ms,
            target_close,
        } => {
            if let Some(ms) = pulse_ms {
                let s = shared.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(ms.max(100))).await;
                    let mut app = s.lock();
                    app.set_point_value(cmd_id, prev_cmd);
                });
            }
            let is_bool = {
                let mut app = shared.lock();
                let is_bool = app
                    .config
                    .find_by_id(feedback_id)
                    .is_some_and(|p| p.data.data_type == DataType::Boolean);
                if !is_bool && travel_ms > 0 {
                    app.set_point_value(feedback_id, PointValue::Num(0.0));
                }
                is_bool
            };
            tokio::spawn(async move {
                if travel_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(travel_ms)).await;
                }
                let final_num = if is_bool {
                    if target_close {
                        1.0
                    } else {
                        0.0
                    }
                } else if target_close {
                    2.0
                } else {
                    1.0
                };
                let mut app = shared.lock();
                if let Some(p) = app.set_point_value(feedback_id, PointValue::Num(final_num)) {
                    app.persist();
                    app.log(
                        true,
                        "control",
                        format!("Feedback {} = {final_num}", p.data.tag),
                    );
                }
            });
        }
        SideEffect::Tap {
            ratio_id,
            travel_ms,
            target_kv,
        } => {
            tokio::spawn(async move {
                if travel_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(travel_ms)).await;
                }
                let mut app = shared.lock();
                if let Some(p) = app.set_point_value(ratio_id, PointValue::Num(target_kv)) {
                    app.persist();
                    app.log(
                        true,
                        "control",
                        format!("VoltageRatio {} = {target_kv} kV", p.data.tag),
                    );
                }
            });
        }
        SideEffect::Setpoint {
            feedback_id,
            travel_ms,
            target,
        } => {
            tokio::spawn(async move {
                if travel_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(travel_ms)).await;
                }
                let mut app = shared.lock();
                if let Some(p) = app.set_point_value(feedback_id, target.clone()) {
                    app.persist();
                    app.log(
                        true,
                        "control",
                        format!("Feedback {} = {}", p.data.tag, display_value(&target)),
                    );
                }
            });
        }
    }
}

fn coerce_variant(v: &Variant, target: DataType, coerce: bool) -> Option<PointValue> {
    match (target, v) {
        (DataType::String, Variant::String(s)) => Some(PointValue::Text(s.clone())),
        (DataType::String, _) if coerce => Some(PointValue::Text(format!("{v:?}"))),
        (DataType::Boolean, Variant::Boolean(b)) => {
            Some(PointValue::Num(if *b { 1.0 } else { 0.0 }))
        }
        (DataType::Int32, Variant::Int32(n)) => Some(PointValue::Num(f64::from(*n))),
        (DataType::UInt32, Variant::UInt32(n)) => Some(PointValue::Num(f64::from(*n))),
        (DataType::Float, Variant::Float(n)) if n.is_finite() => {
            Some(PointValue::Num(f64::from(*n)))
        }
        (DataType::Double, Variant::Double(n)) if n.is_finite() => Some(PointValue::Num(*n)),
        (_, _) if coerce => {
            let num = match v {
                Variant::Boolean(b) => Some(if *b { 1.0 } else { 0.0 }),
                Variant::SByte(n) => Some(f64::from(*n)),
                Variant::Byte(n) => Some(f64::from(*n)),
                Variant::Int16(n) => Some(f64::from(*n)),
                Variant::UInt16(n) => Some(f64::from(*n)),
                Variant::Int32(n) => Some(f64::from(*n)),
                Variant::UInt32(n) => Some(f64::from(*n)),
                Variant::Int64(n) => Some(*n as f64),
                Variant::UInt64(n) => Some(*n as f64),
                Variant::Float(n) if n.is_finite() => Some(f64::from(*n)),
                Variant::Double(n) if n.is_finite() => Some(*n),
                _ => None,
            }?;
            crate::model::normalize_value(target, &PointValue::Num(num)).ok()
        }
        _ => None,
    }
}

fn display_value(v: &PointValue) -> String {
    match v {
        PointValue::Num(n) => n.to_string(),
        PointValue::Text(s) => s.clone(),
    }
}
