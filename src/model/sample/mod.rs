mod control_points;
mod telemetry_points;

use super::{Config, ServerSettings};

#[must_use]
pub fn default_config() -> Config {
    let mut points = control_points::points();
    points.extend(telemetry_points::points());

    Config {
        settings: ServerSettings::default(),
        folders: vec![
            "Bay_Incoming".into(),
            "Feeder_1".into(),
            "Trafo_1".into(),
            "Proteksi".into(),
            "Pengukuran".into(),
        ],
        next_id: points.len() as u64 + 1,
        points,
    }
}
