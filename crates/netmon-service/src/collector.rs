//! Turns raw per-process byte counts into live rates and history buckets.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use netmon_core::adapters::AdapterMeter;
use netmon_core::model::{AppRate, LiveSnapshot, Rate, SeriesPoint, Source};
use netmon_core::timeutil::local_secs;

use crate::db::{HourRow, SCOPE_INTERNET, SCOPE_LAN};
use crate::etw::{Counters, Shared};
use crate::resolver::{AppId, Resolver};

const SERIES_LEN: usize = 900; // 15 minutes of one-second points
const APP_LINGER_SECS: f64 = 3.0;

pub struct Collector {
    resolver: Resolver,
    meter: AdapterMeter,
    last_tick: Instant,
    pub live: LiveSnapshot,
    pub series: VecDeque<SeriesPoint>,
    /// Apps seen recently: rates + when last active.
    recent: HashMap<Arc<AppId>, (Counters, f64, Instant)>,
    hour_acc: HashMap<(i64, Arc<AppId>, u8), (u64, u64)>,
    minute_acc: HashMap<(i64, u8), (u64, u64)>,
}

impl Collector {
    pub fn new() -> Self {
        Self {
            resolver: Resolver::new(),
            meter: AdapterMeter::default(),
            last_tick: Instant::now(),
            live: LiveSnapshot { source: Source::Service, ..Default::default() },
            series: VecDeque::with_capacity(SERIES_LEN),
            recent: HashMap::new(),
            hour_acc: HashMap::new(),
            minute_acc: HashMap::new(),
        }
    }

    /// Called once a second. Returns this tick's internet (down, up) bytes.
    pub fn tick(&mut self, shared: &Shared, now_unix: i64) -> (u64, u64) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().max(0.2);
        self.last_tick = now;

        let pending = std::mem::take(&mut *shared.pending.lock());
        let mut per_app: HashMap<Arc<AppId>, Counters> = HashMap::new();
        for (pid, c) in pending {
            let app = self.resolver.resolve(pid);
            per_app.entry(app).or_default().add(&c);
        }

        let lsec = local_secs(now_unix);
        let hour = lsec.div_euclid(3600) * 3600;
        let minute = lsec.div_euclid(60) * 60;
        let mut total = Counters::default();
        for (app, c) in &per_app {
            total.add(c);
            if c.inet_rx + c.inet_tx > 0 {
                let e = self.hour_acc.entry((hour, app.clone(), SCOPE_INTERNET)).or_default();
                e.0 += c.inet_rx;
                e.1 += c.inet_tx;
            }
            if c.lan_rx + c.lan_tx > 0 {
                let e = self.hour_acc.entry((hour, app.clone(), SCOPE_LAN)).or_default();
                e.0 += c.lan_rx;
                e.1 += c.lan_tx;
            }
            self.recent.insert(app.clone(), (*c, dt, now));
        }
        for (scope, rx, tx) in [(SCOPE_INTERNET, total.inet_rx, total.inet_tx), (SCOPE_LAN, total.lan_rx, total.lan_tx)] {
            if rx + tx > 0 {
                let e = self.minute_acc.entry((minute, scope)).or_default();
                e.0 += rx;
                e.1 += tx;
            }
        }

        // Live view
        let internet = Rate { down: total.inet_rx as f64 / dt, up: total.inet_tx as f64 / dt };
        let lan = Rate { down: total.lan_rx as f64 / dt, up: total.lan_tx as f64 / dt };
        self.recent
            .retain(|_, (_, _, seen)| now.duration_since(*seen).as_secs_f64() <= APP_LINGER_SECS);
        let mut apps: Vec<AppRate> = self
            .recent
            .iter()
            .map(|(app, (c, d, seen))| {
                let fresh = now.duration_since(*seen).as_secs_f64() < 1.5;
                let f = if fresh { 1.0 / d } else { 0.0 };
                AppRate {
                    name: app.name.clone(),
                    path: app.path.clone(),
                    internet: Rate { down: c.inet_rx as f64 * f, up: c.inet_tx as f64 * f },
                    lan: Rate { down: c.lan_rx as f64 * f, up: c.lan_tx as f64 * f },
                }
            })
            .collect();
        apps.sort_by(|a, b| {
            (b.internet.total() + b.lan.total() * 0.001)
                .total_cmp(&(a.internet.total() + a.lan.total() * 0.001))
                .then_with(|| a.name.cmp(&b.name))
        });

        self.live.ts = now_unix;
        self.live.source = Source::Service;
        self.live.internet = internet;
        self.live.lan = lan;
        self.live.apps = apps;
        self.live.adapters = self.meter.sample();
        self.live.capture_error = shared.error.lock().clone();
        self.live.service_version = Some(netmon_core::VERSION.to_string());

        if self.series.len() >= SERIES_LEN {
            self.series.pop_front();
        }
        self.series.push_back(SeriesPoint { ts: now_unix, internet, lan });

        (total.inet_rx, total.inet_tx)
    }

    /// Takes everything not yet written to the database.
    pub fn drain(&mut self) -> (Vec<HourRow>, Vec<(i64, u8, u64, u64)>) {
        let hours = self
            .hour_acc
            .drain()
            .map(|((hour, app, scope), (rx, tx))| HourRow {
                hour,
                path: app.path.clone(),
                name: app.name.clone(),
                scope,
                rx,
                tx,
            })
            .collect();
        let minutes = self.minute_acc.drain().map(|((m, s), (rx, tx))| (m, s, rx, tx)).collect();
        (hours, minutes)
    }

    /// Puts rows back after a failed database write so nothing is lost.
    pub fn restore(&mut self, hours: Vec<HourRow>, minutes: Vec<(i64, u8, u64, u64)>) {
        for h in hours {
            let app = Arc::new(AppId { path: h.path, name: h.name });
            let e = self.hour_acc.entry((h.hour, app, h.scope)).or_default();
            e.0 += h.rx;
            e.1 += h.tx;
        }
        for (m, s, rx, tx) in minutes {
            let e = self.minute_acc.entry((m, s)).or_default();
            e.0 += rx;
            e.1 += tx;
        }
    }

    pub fn series_since(&self, seconds: usize) -> Vec<SeriesPoint> {
        let n = seconds.min(self.series.len());
        self.series.iter().skip(self.series.len() - n).copied().collect()
    }
}
