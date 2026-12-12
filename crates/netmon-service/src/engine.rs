//! Ties capture, history, the data plan and scheduled reports together.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{Datelike, Duration as ChronoDuration, NaiveDate};
use netmon_core::model::{Bucket, Frequency, ReportFormat, ServiceSettings};
use netmon_core::timeutil::{add_months, local_secs, naive_to_secs, now_unix, secs_to_naive};
use parking_lot::Mutex;

use crate::collector::Collector;
use crate::db::Db;
use crate::etw::{self, Shared};
use crate::plan::{self, Plan};
use crate::settings;

pub struct Engine {
    pub shared: Arc<Shared>,
    pub collector: Mutex<Collector>,
    pub db: Mutex<Db>,
    pub settings: Mutex<ServiceSettings>,
    pub plan: Mutex<Plan>,
    stop: AtomicBool,
}

pub struct Running {
    engine: Arc<Engine>,
    ticker: Option<JoinHandle<()>>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Engine {
    /// Writes pending usage to the database (kept in memory if that fails).
    pub fn flush(&self) {
        let (hours, minutes) = self.collector.lock().drain();
        if hours.is_empty() && minutes.is_empty() {
            return;
        }
        let res = self.db.lock().write(&hours, &minutes);
        if let Err(e) = res {
            crate::warn!("database write failed: {e}");
            self.collector.lock().restore(hours, minutes);
        }
    }

    fn tick(self: &Arc<Self>, n: u64) {
        let now = now_unix();
        let lsec = local_secs(now);
        let (down, up) = self.collector.lock().tick(&self.shared, now);
        let s = self.settings.lock().clone();

        {
            let mut plan = self.plan.lock();
            if plan.needs_reload(s.plan.reset_day, lsec) {
                let period_ended = plan.period.1 != 0 && lsec >= plan.period.1;
                self.flush(); // this tick's bytes go to the database and are read back below
                plan.reload(&self.db.lock(), s.plan.reset_day, lsec);
                if period_ended && plan.blocked {
                    match plan::unblock_internet() {
                        Ok(()) => {
                            plan.blocked = false;
                            crate::info!("new billing period: internet restored");
                        }
                        Err(e) => crate::warn!("could not restore internet: {e}"),
                    }
                }
            } else {
                plan.add(down, up);
            }
            let status = plan.status(&s, lsec);
            let alerts = plan.new_alerts(&status, &self.db.lock());
            self.collector.lock().live.plan = status.clone();
            for alert in alerts {
                crate::info!("data plan alert: {:?} ({} used)", alert, status.used);
                let engine = self.clone();
                let status = status.clone();
                let s = s.clone();
                std::thread::spawn(move || {
                    if plan::run_actions(alert, &status, &s) {
                        engine.plan.lock().blocked = true;
                    }
                });
            }
        }

        if n % 10 == 0 {
            *self.shared.nets.write() = Arc::new(netmon_core::adapters::local_nets());
        }
        if n % 60 == 59 {
            self.flush();
        }
        if n % 3600 == 120 {
            let _ = self.db.lock().prune_minutes(lsec - 35 * 86400);
        }
        if n % 60 == 30 && s.reports.enabled {
            let engine = self.clone();
            std::thread::spawn(move || {
                if let Err(e) = engine.run_scheduled_report(false) {
                    crate::warn!("scheduled report failed: {e}");
                }
            });
        }
    }

    /// Writes the report for the last complete period if it was not written
    /// yet (or always when `force`). Returns the files written.
    pub fn run_scheduled_report(&self, force: bool) -> Result<Vec<PathBuf>> {
        let s = self.settings.lock().clone();
        let r = &s.reports;
        let (from, to) = last_complete_period(r.frequency, local_secs(now_unix()));
        let key = format!("report:{:?}:{}", r.frequency, from);
        if !force && self.db.lock().meta_get(&key)?.is_some() {
            return Ok(Vec::new());
        }
        self.flush();
        let bucket = if r.frequency == Frequency::Daily { Bucket::Hour } else { Bucket::Day };
        let (rows, timeline) = {
            let db = self.db.lock();
            (db.usage(from, to)?, db.timeline(from, to, bucket)?)
        };
        let title = match r.frequency {
            Frequency::Daily => "Daily internet usage",
            Frequency::Weekly => "Weekly internet usage",
            Frequency::Monthly => "Monthly internet usage",
        };
        let report = netmon_core::report::build(title, from, to, rows, timeline, bucket);
        let folder = if r.folder.trim().is_empty() { default_report_folder() } else { PathBuf::from(r.folder.trim()) };
        let first = secs_to_naive(from).date();
        let last = secs_to_naive(to - 1).date();
        let base = if first == last {
            format!("TheNetMonitor {}", first)
        } else {
            format!("TheNetMonitor {} to {}", first, last)
        };
        let mut files = Vec::new();
        if matches!(r.format, ReportFormat::Xlsx | ReportFormat::Both) {
            let p = folder.join(format!("{base}.xlsx"));
            netmon_core::report::write_xlsx(&report, &p)?;
            files.push(p);
        }
        if matches!(r.format, ReportFormat::Pdf | ReportFormat::Both) {
            let p = folder.join(format!("{base}.pdf"));
            netmon_core::report::write_pdf(&report, &p)?;
            files.push(p);
        }
        self.db.lock().meta_set(&key, "1")?;
        crate::info!("report written: {:?}", files);
        if r.email && crate::mailer::is_configured(&s.email) {
            let body = format!("Your {} TheNetMonitor report ({}) is attached.", title.to_lowercase(), report.period_label);
            if let Err(e) = crate::mailer::send(&s.email, &format!("TheNetMonitor: {title}"), &body, &files) {
                crate::warn!("report email failed: {e}");
            }
        }
        Ok(files)
    }
}

fn default_report_folder() -> PathBuf {
    let public = std::env::var_os("PUBLIC").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
    public.join("Documents").join("TheNetMonitor Reports")
}

fn midnight(d: NaiveDate) -> i64 {
    naive_to_secs(d.and_hms_opt(0, 0, 0).unwrap())
}

/// The most recent full day, week (Mon–Sun) or month before `now`.
pub fn last_complete_period(freq: Frequency, now_lsec: i64) -> (i64, i64) {
    let today = secs_to_naive(now_lsec).date();
    match freq {
        Frequency::Daily => (midnight(today - ChronoDuration::days(1)), midnight(today)),
        Frequency::Weekly => {
            let monday = today - ChronoDuration::days(today.weekday().num_days_from_monday() as i64);
            (midnight(monday - ChronoDuration::days(7)), midnight(monday))
        }
        Frequency::Monthly => {
            let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
            (midnight(add_months(first, -1)), midnight(first))
        }
    }
}

pub fn start() -> Result<Running> {
    let dir = netmon_core::fsutil::service_data_dir();
    let db = Db::open(&dir.join("usage.db"))?;
    let settings = settings::load();
    let shared = Shared::new();

    let mut plan = Plan::new();
    plan.reload(&db, settings.plan.reset_day, local_secs(now_unix()));

    let engine = Arc::new(Engine {
        shared: shared.clone(),
        collector: Mutex::new(Collector::new()),
        db: Mutex::new(db),
        settings: Mutex::new(settings),
        plan: Mutex::new(plan),
        stop: AtomicBool::new(false),
    });

    etw::start(shared);

    let e = engine.clone();
    let ticker = std::thread::Builder::new().name("tick".into()).spawn(move || {
        let mut next = Instant::now();
        let mut n: u64 = 0;
        while !e.stop.load(Ordering::Relaxed) {
            next += Duration::from_secs(1);
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else if now - next > Duration::from_secs(5) {
                next = now; // the computer was asleep: do not try to catch up
            }
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.tick(n)));
            if res.is_err() {
                crate::warn!("tick panicked; continuing");
            }
            n += 1;
        }
    })?;

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let e = engine.clone();
    runtime.spawn(async move {
        loop {
            if let Err(err) = crate::pipe::serve(e.clone()).await {
                crate::warn!("pipe server error: {err}; restarting");
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });

    crate::info!("service started (version {})", netmon_core::VERSION);
    Ok(Running { engine, ticker: Some(ticker), runtime: Some(runtime) })
}

impl Running {
    pub fn stop(mut self) {
        self.engine.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.ticker.take() {
            let _ = t.join();
        }
        etw::stop(&self.engine.shared);
        self.engine.flush();
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(2));
        }
        crate::info!("service stopped");
    }
}
