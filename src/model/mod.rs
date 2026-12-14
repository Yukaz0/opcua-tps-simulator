pub mod device;
pub mod sample;

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use device::{
    Access, CommandMode, DataType, PointRole, PointValue, QualityCode, RelayParam, SimMode,
    Simulation,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerSettings {
    pub bind_ip: String,
    pub port: u16,
    #[serde(default = "default_app_name")]
    pub application_name: String,
    #[serde(default = "default_app_uri")]
    pub application_uri: String,
    #[serde(default = "default_ns_uri")]
    pub namespace_uri: String,
    #[serde(default = "default_true")]
    pub security_basic256sha256: bool,
    #[serde(default = "default_true")]
    pub allow_anonymous: bool,
    #[serde(default = "default_username")]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_true")]
    pub coerce_numeric_writes: bool,
}

fn default_app_name() -> String {
    "OPC UA RTU & TPS Simulator".to_owned()
}
fn default_app_uri() -> String {
    "urn:opcua:simulator".to_owned()
}
fn default_ns_uri() -> String {
    "urn:opcua:rtu".to_owned()
}
const fn default_true() -> bool {
    true
}
fn default_username() -> String {
    "operator".to_owned()
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            bind_ip: "0.0.0.0".to_owned(),
            port: 4840,
            application_name: default_app_name(),
            application_uri: default_app_uri(),
            namespace_uri: default_ns_uri(),
            security_basic256sha256: true,
            allow_anonymous: true,
            username: default_username(),
            password: String::new(),
            coerce_numeric_writes: true,
        }
    }
}

impl ServerSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.bind_ip.trim().is_empty() {
            return Err("IP bind wajib diisi".into());
        }
        if self.port == 0 {
            return Err("Port OPC UA harus > 0".into());
        }
        if self.application_uri.trim().is_empty() {
            return Err("Application URI wajib diisi".into());
        }
        if self.namespace_uri.trim().is_empty() {
            return Err("Namespace URI wajib diisi".into());
        }
        if !self.allow_anonymous && self.username.trim().is_empty() {
            return Err("Username wajib diisi jika Anonymous dimatikan".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PointInput {
    pub folder: String,
    pub name: String,
    #[serde(default = "default_ns")]
    pub namespace: u16,
    #[serde(default)]
    pub ioa: Option<u32>,
    pub tag: String,
    #[serde(default)]
    pub data_type: DataType,
    #[serde(default)]
    pub access: Access,
    #[serde(default)]
    pub role: PointRole,
    #[serde(default)]
    pub value: PointValue,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub quality: QualityCode,
    #[serde(default)]
    pub sim: Option<Simulation>,
}

const fn default_ns() -> u16 {
    2
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    pub id: u64,
    #[serde(flatten)]
    pub data: PointInput,
}

impl PointInput {
    pub fn validate(&mut self) -> Result<(), String> {
        self.folder = self.folder.trim().to_owned();
        if self.folder.is_empty() {
            "Umum".clone_into(&mut self.folder);
        }
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            return Err("Nama point wajib diisi".into());
        }
        self.tag = self.tag.trim().to_owned();
        if self.tag.is_empty() {
            return Err("Tag string OPC UA wajib diisi".into());
        }
        self.unit = self.unit.trim().to_owned();
        if self.namespace == 0 {
            return Err("Namespace harus >= 1 (ns=0 dicadangkan OPC UA)".into());
        }
        if let Some(sim) = &self.sim {
            if !sim.min.is_finite() || !sim.max.is_finite() || !sim.period_s.is_finite() {
                return Err("Parameter simulasi harus angka valid".into());
            }
            if sim.max < sim.min {
                return Err("Simulasi: nilai max harus >= min".into());
            }
            if sim.period_s <= 0.0 {
                return Err("Simulasi: periode harus > 0 detik".into());
            }
        }
        if let PointRole::TapPosition {
            min_tap, max_tap, ..
        } = &self.role
        {
            if max_tap < min_tap {
                return Err("Tap changer: max_tap harus >= min_tap".into());
            }
        }
        self.value = normalize_value(self.data_type, &self.value)?;
        Ok(())
    }
}

pub fn normalize_value(dt: DataType, val: &PointValue) -> Result<PointValue, String> {
    if dt == DataType::String {
        return Ok(match val {
            PointValue::Text(s) => PointValue::Text(s.clone()),
            PointValue::Num(n) => PointValue::Text(n.to_string()),
        });
    }
    let n = val.as_f64();
    if !n.is_finite() {
        return Err("Nilai numerik tidak valid".into());
    }
    let clean = match dt {
        DataType::Boolean => {
            if n == 0.0 {
                0.0
            } else {
                1.0
            }
        }
        DataType::Int32 => n.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)),
        DataType::UInt32 => n.max(0.0).round().min(f64::from(u32::MAX)),
        DataType::Float | DataType::Double | DataType::String => n,
    };
    Ok(PointValue::Num(clean))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub settings: ServerSettings,
    #[serde(default)]
    pub folders: Vec<String>,
    pub points: Vec<Point>,
    pub next_id: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Export {
    pub settings: ServerSettings,
    #[serde(default)]
    pub folders: Vec<String>,
    pub points: Vec<Point>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(sample::default_config());
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut cfg: Self =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        cfg.sync_folders();
        Ok(cfg)
    }

    pub fn seed(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let export: Export =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::import(export).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn sync_folders(&mut self) {
        let mut seen: HashSet<String> = self.folders.iter().cloned().collect();
        for p in &self.points {
            if seen.insert(p.data.folder.clone()) {
                self.folders.push(p.data.folder.clone());
            }
        }
    }

    #[must_use]
    pub fn export(&self) -> Export {
        let mut points = self.points.clone();
        points.sort_by(|a, b| {
            a.data
                .folder
                .cmp(&b.data.folder)
                .then(a.data.ioa.cmp(&b.data.ioa))
                .then(a.data.tag.cmp(&b.data.tag))
        });
        Export {
            settings: self.settings.clone(),
            folders: self.folders.clone(),
            points,
        }
    }

    pub fn import(export: Export) -> Result<Self, String> {
        export.settings.validate()?;
        let mut points = Vec::with_capacity(export.points.len());
        let mut max_id = 0u64;
        for (idx, mut p) in export.points.into_iter().enumerate() {
            let label = format!("point #{} ({})", idx + 1, p.data.tag);
            p.data.validate().map_err(|e| format!("{label}: {e}"))?;
            if let Some(err) = check_conflict(&points, &p.data, None) {
                return Err(format!("{label}: {err}"));
            }
            if p.id == 0 {
                p.id = max_id + 1;
            }
            max_id = max_id.max(p.id);
            points.push(p);
        }
        let mut cfg = Self {
            settings: export.settings,
            folders: export.folders,
            points,
            next_id: max_id + 1,
        };
        cfg.sync_folders();
        Ok(cfg)
    }

    #[must_use]
    pub fn find_by_id(&self, id: u64) -> Option<&Point> {
        self.points.iter().find(|p| p.id == id)
    }

    pub fn find_by_id_mut(&mut self, id: u64) -> Option<&mut Point> {
        self.points.iter_mut().find(|p| p.id == id)
    }

    #[must_use]
    pub fn is_local(&self, point: &Point) -> bool {
        let (lr_id, internal_local) = match &point.data.role {
            PointRole::BreakerCommand { lr_id, local, .. }
            | PointRole::Setpoint { lr_id, local, .. } => (*lr_id, *local),
            _ => return false,
        };
        if let Some(id) = lr_id {
            if let Some(lr_pt) = self.find_by_id(id) {
                let is_remote = lr_pt.data.value.as_f64() != 0.0;
                let invert = matches!(lr_pt.data.role, PointRole::LocalRemote { invert: true });
                return if invert { is_remote } else { !is_remote };
            }
        }
        internal_local
    }
}

#[must_use]
pub fn check_conflict(points: &[Point], input: &PointInput, except: Option<u64>) -> Option<String> {
    for p in points {
        if Some(p.id) == except || p.data.namespace != input.namespace {
            continue;
        }
        if p.data.tag == input.tag {
            return Some(format!(
                "Tag ns={};s={} sudah dipakai oleh \"{}\"",
                input.namespace, input.tag, p.data.name
            ));
        }
        if let (Some(a), Some(b)) = (p.data.ioa, input.ioa) {
            if a == b {
                return Some(format!(
                    "IOA ns={};i={a} sudah dipakai oleh \"{}\"",
                    input.namespace, p.data.name
                ));
            }
        }
    }
    None
}
