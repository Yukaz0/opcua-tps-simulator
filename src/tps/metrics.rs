use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use serde::Serialize;

const HISTORY_LEN: usize = 60;

#[derive(Default)]
pub struct TpsCounters {
    pub connections_open: AtomicI64,
    pub sessions_active: AtomicI64,
    pub subscriptions_open: AtomicI64,
    pub monitored_items_open: AtomicI64,
    pub generated_values: AtomicU64,
    pub delivered_values: AtomicU64,
    pub publish_requests: AtomicU64,
    pub notifications_sent: AtomicU64,
    pub reads: AtomicU64,
    pub writes: AtomicU64,
    pub browses: AtomicU64,
    pub chaos_drops: AtomicU64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TpsSample {
    pub ts_ms: u64,
    pub generated_per_s: f64,
    pub delivered_per_s: f64,
    pub publish_per_s: f64,
    pub notifications_per_s: f64,
    pub reads_per_s: f64,
    pub writes_per_s: f64,
    pub connections_open: i64,
    pub sessions_active: i64,
    pub subscriptions_open: i64,
    pub monitored_items_open: i64,
    pub chaos_drops: u64,
    pub cpu_pct: f64,
    pub rss_mb: f64,
}

pub struct Sampler {
    prev_gen: u64,
    prev_deliv: u64,
    prev_pub: u64,
    prev_notif: u64,
    prev_reads: u64,
    prev_writes: u64,
    prev_at: Instant,
    prev_proc_ticks: Option<u64>,
    pub history: VecDeque<TpsSample>,
    pub latest: TpsSample,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    #[must_use]
    pub fn new() -> Self {
        Self {
            prev_gen: 0,
            prev_deliv: 0,
            prev_pub: 0,
            prev_notif: 0,
            prev_reads: 0,
            prev_writes: 0,
            prev_at: Instant::now(),
            prev_proc_ticks: read_proc_ticks(),
            history: VecDeque::with_capacity(HISTORY_LEN),
            latest: TpsSample::default(),
        }
    }

    pub fn sample(&mut self, counters: &TpsCounters, ts_ms: u64) -> TpsSample {
        let now = Instant::now();
        let dt = now.duration_since(self.prev_at).as_secs_f64().max(0.05);
        self.prev_at = now;

        let gen = counters.generated_values.load(Ordering::Relaxed);
        let deliv = counters.delivered_values.load(Ordering::Relaxed);
        let pubs = counters.publish_requests.load(Ordering::Relaxed);
        let notifs = counters.notifications_sent.load(Ordering::Relaxed);
        let reads = counters.reads.load(Ordering::Relaxed);
        let writes = counters.writes.load(Ordering::Relaxed);

        let proc_ticks = read_proc_ticks();
        let cpu_pct = match (self.prev_proc_ticks, proc_ticks) {
            (Some(prev_t), Some(curr_t)) if curr_t >= prev_t => {
                ((curr_t - prev_t) as f64 / 100.0 / dt) * 100.0
            }
            _ => 0.0,
        };
        self.prev_proc_ticks = proc_ticks;

        let sample = TpsSample {
            ts_ms,
            generated_per_s: gen.saturating_sub(self.prev_gen) as f64 / dt,
            delivered_per_s: deliv.saturating_sub(self.prev_deliv) as f64 / dt,
            publish_per_s: pubs.saturating_sub(self.prev_pub) as f64 / dt,
            notifications_per_s: notifs.saturating_sub(self.prev_notif) as f64 / dt,
            reads_per_s: reads.saturating_sub(self.prev_reads) as f64 / dt,
            writes_per_s: writes.saturating_sub(self.prev_writes) as f64 / dt,
            connections_open: counters.connections_open.load(Ordering::Relaxed),
            sessions_active: counters.sessions_active.load(Ordering::Relaxed),
            subscriptions_open: counters.subscriptions_open.load(Ordering::Relaxed),
            monitored_items_open: counters.monitored_items_open.load(Ordering::Relaxed),
            chaos_drops: counters.chaos_drops.load(Ordering::Relaxed),
            cpu_pct: (cpu_pct * 10.0).round() / 10.0,
            rss_mb: read_rss_mb(),
        };

        self.prev_gen = gen;
        self.prev_deliv = deliv;
        self.prev_pub = pubs;
        self.prev_notif = notifs;
        self.prev_reads = reads;
        self.prev_writes = writes;

        self.latest = sample.clone();
        self.history.push_back(sample.clone());
        if self.history.len() > HISTORY_LEN {
            self.history.pop_front();
        }
        sample
    }
}

fn read_proc_ticks() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rparen = text.rfind(')')?;
    let fields: Vec<&str> = text.get(rparen + 2..)?.split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

fn read_rss_mb() -> f64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/statm") else {
        return 0.0;
    };
    let pages: f64 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    ((pages * 4096.0 / (1024.0 * 1024.0)) * 10.0).round() / 10.0
}
