use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Notify};
use tokio::task::JoinHandle;
use ua_wire::crypto::Identity;
use ua_wire::{DateTime, Identifier, NodeId};

use crate::model::{Config, Point, PointValue, QualityCode};
use crate::tps::metrics::{Sampler, TpsCounters, TpsSample};

const LOG_LIMIT: usize = 400;

#[derive(Clone, Serialize)]
pub struct LogEntry {
    pub time_ms: u64,
    pub ok: bool,
    pub category: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TpsConfig {
    pub bulk_nodes: usize,
    pub ioa_base: u32,
    pub extra_rtus: usize,
    pub port_base: u16,
    pub nodes_per_rtu: usize,
    pub change_rate_hz: f64,
    pub chaos_drop_pct: f64,
}

impl Default for TpsConfig {
    fn default() -> Self {
        Self {
            bulk_nodes: 200,
            ioa_base: 10_000,
            extra_rtus: 0,
            port_base: 50_000,
            nodes_per_rtu: 20,
            change_rate_hz: 10.0,
            chaos_drop_pct: 0.0,
        }
    }
}

pub struct BulkSlab {
    pub ioa_base: u32,
    pub values: Vec<f64>,
    pub versions: Vec<u64>,
    pub updated_at: DateTime,
}

impl Default for BulkSlab {
    fn default() -> Self {
        Self {
            ioa_base: 10_000,
            values: Vec::new(),
            versions: Vec::new(),
            updated_at: DateTime::now(),
        }
    }
}

pub struct TpsRuntime {
    pub shutdown: watch::Sender<bool>,
    pub tasks: Vec<JoinHandle<()>>,
    pub active_ports: Vec<u16>,
}

pub struct PrimaryRuntime {
    pub shutdown: watch::Sender<bool>,
    pub task: JoinHandle<()>,
    pub bound_port: u16,
}

pub struct App {
    pub config: Config,
    pub path: PathBuf,
    pub identity: Option<Arc<Identity>>,
    pub primary: Option<PrimaryRuntime>,
    pub error: Option<String>,
    pub locked_port: Option<u16>,
    pub versions: HashMap<u64, u64>,
    pub updated_at: HashMap<u64, DateTime>,
    pub log: VecDeque<LogEntry>,
    pub changes: watch::Sender<u64>,
    pub node_notify: Arc<Notify>,
    pub counters: Arc<TpsCounters>,
    pub bulk: Arc<RwLock<BulkSlab>>,
    pub tps_config: TpsConfig,
    pub tps_running: bool,
    pub tps_runtime: Option<TpsRuntime>,
    pub sampler: Sampler,
}

#[derive(Clone)]
pub struct Shared(Arc<Mutex<App>>);

impl Shared {
    #[must_use]
    pub fn new(config: Config, path: PathBuf, locked_port: Option<u16>) -> Self {
        let mut versions = HashMap::with_capacity(config.points.len());
        let mut updated_at = HashMap::with_capacity(config.points.len());
        let now = DateTime::now();
        for p in &config.points {
            versions.insert(p.id, 1);
            updated_at.insert(p.id, now);
        }
        Self(Arc::new(Mutex::new(App {
            config,
            path,
            identity: None,
            primary: None,
            error: None,
            locked_port,
            versions,
            updated_at,
            log: VecDeque::new(),
            changes: watch::channel(0).0,
            node_notify: Arc::new(Notify::new()),
            counters: Arc::new(TpsCounters::default()),
            bulk: Arc::new(RwLock::new(BulkSlab::default())),
            tps_config: TpsConfig::default(),
            tps_running: false,
            tps_runtime: None,
            sampler: Sampler::new(),
        })))
    }

    pub fn lock(&self) -> MutexGuard<'_, App> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl App {
    pub fn touch_ui(&self) {
        self.changes.send_modify(|v| *v = v.wrapping_add(1));
    }

    pub fn notify_nodes(&self) {
        self.node_notify.notify_waiters();
    }

    pub fn log(&mut self, ok: bool, category: &str, text: impl Into<String>) {
        let text = text.into();
        tracing::info!(category, "{text}");
        self.log.push_front(LogEntry {
            time_ms: now_ms(),
            ok,
            category: category.to_owned(),
            text,
        });
        self.log.truncate(LOG_LIMIT);
        self.touch_ui();
    }

    pub fn persist(&mut self) {
        if let Err(err) = self.config.save(&self.path) {
            self.error = Some(format!("gagal menyimpan konfigurasi: {err}"));
        }
        self.touch_ui();
    }

    pub fn bump_point(&mut self, id: u64) {
        let v = self.versions.entry(id).or_insert(1);
        *v = v.wrapping_add(1);
        self.updated_at.insert(id, DateTime::now());
    }

    pub fn set_point_value(&mut self, id: u64, value: PointValue) -> Option<Point> {
        let p = self.config.find_by_id_mut(id)?;
        p.data.value = value;
        let cloned = p.clone();
        self.bump_point(id);
        self.notify_nodes();
        self.touch_ui();
        Some(cloned)
    }

    pub fn set_point_quality(&mut self, id: u64, quality: QualityCode) -> Option<Point> {
        let p = self.config.find_by_id_mut(id)?;
        p.data.quality = quality;
        let cloned = p.clone();
        self.bump_point(id);
        self.notify_nodes();
        self.touch_ui();
        Some(cloned)
    }

    #[must_use]
    pub fn resolve_node(&self, node: &NodeId) -> Option<&Point> {
        self.config.points.iter().find(|p| {
            if p.data.namespace != node.namespace {
                return false;
            }
            match &node.identifier {
                Identifier::Numeric(ioa) => p.data.ioa == Some(*ioa),
                Identifier::String(tag) => p.data.tag == *tag,
                _ => false,
            }
        })
    }

    #[must_use]
    pub fn resolve_bulk_index(&self, node: &NodeId) -> Option<usize> {
        let slab = self.bulk.read().unwrap_or_else(PoisonError::into_inner);
        let len = slab.values.len();
        if len == 0 || node.namespace != 2 {
            return None;
        }
        match &node.identifier {
            Identifier::Numeric(id) => {
                let idx = id.checked_sub(slab.ioa_base)? as usize;
                (idx < len).then_some(idx)
            }
            Identifier::String(s) => {
                let num: usize = s.strip_prefix("TPS_")?.parse().ok()?;
                let idx = num.checked_sub(1)?;
                (idx < len).then_some(idx)
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn tps_history(&self) -> Vec<TpsSample> {
        self.sampler.history.iter().cloned().collect()
    }
}
