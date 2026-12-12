//! Data plan: usage in the billing period, warnings, and what to do when the
//! limit is reached (email, block the internet, shut down).

use std::os::windows::process::CommandExt;
use std::process::Command;

use anyhow::{bail, Result};
use netmon_core::format::bytes;
use netmon_core::model::{PlanState, PlanStatus, ServiceSettings};
use netmon_core::timeutil::{billing_period, period_label};

use crate::db::Db;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RULE_NAME: &str = "TheNetMonitor-DataLimitBlock";
/// Every public IPv4 range and global IPv6: blocks the internet but keeps
/// the home network (printers, file sharing, the router page) working.
const INTERNET_RANGES: &str = "1.0.0.0-9.255.255.255,11.0.0.0-126.255.255.255,128.0.0.0-169.253.255.255,\
169.255.0.0-172.15.255.255,172.32.0.0-192.167.255.255,192.169.0.0-223.255.255.255,2000::/3";

pub struct Plan {
    pub period: (i64, i64),
    pub down: u64,
    pub up: u64,
    fired: Vec<String>,
    pub blocked: bool,
    reset_day: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    OnTrack,
    Warning,
    Reached,
}

impl Alert {
    fn key(self) -> &'static str {
        match self {
            Alert::OnTrack => "on_track",
            Alert::Warning => "warning",
            Alert::Reached => "reached",
        }
    }
}

impl Plan {
    pub fn new() -> Self {
        Self { period: (0, 0), down: 0, up: 0, fired: Vec::new(), blocked: firewall_rule_exists(), reset_day: 0 }
    }

    /// Re-reads the period total from the database. Flush pending usage first.
    pub fn reload(&mut self, db: &Db, reset_day: u32, now_lsec: i64) {
        self.reset_day = reset_day;
        self.period = billing_period(now_lsec, reset_day);
        let (d, u) = db.internet_total(self.period.0, self.period.1).unwrap_or((0, 0));
        self.down = d;
        self.up = u;
        self.fired = ["on_track", "warning", "reached"]
            .iter()
            .filter(|k| matches!(db.meta_get(&alert_key(self.period.0, k)), Ok(Some(_))))
            .map(|k| k.to_string())
            .collect();
    }

    /// True when the period ended or the reset day changed (caller reloads).
    pub fn needs_reload(&self, reset_day: u32, now_lsec: i64) -> bool {
        self.reset_day != reset_day || now_lsec >= self.period.1 || now_lsec < self.period.0
    }

    pub fn add(&mut self, down: u64, up: u64) {
        self.down += down;
        self.up += up;
    }

    pub fn used(&self, s: &ServiceSettings) -> u64 {
        if s.plan.count_upload {
            self.down + self.up
        } else {
            self.down
        }
    }

    pub fn status(&self, s: &ServiceSettings, now_lsec: i64) -> PlanStatus {
        let used = self.used(s);
        let limit = s.plan.limit_bytes;
        let (start, end) = self.period;
        let elapsed = (now_lsec - start).max(1) as f64;
        let length = (end - start).max(1) as f64;
        // Only project once a day of data exists, to avoid wild guesses.
        let projected = if elapsed >= 86400.0 { (used as f64 * length / elapsed) as u64 } else { used };
        let state = if !s.plan.enabled || limit == 0 {
            PlanState::Ok
        } else if used >= limit {
            PlanState::Reached
        } else if used as f64 >= limit as f64 * s.plan.warn_percent as f64 / 100.0 {
            PlanState::Warning
        } else if s.plan.warn_on_track && elapsed >= 86400.0 && projected > limit {
            PlanState::OnTrack
        } else {
            PlanState::Ok
        };
        PlanStatus {
            enabled: s.plan.enabled,
            down: self.down,
            up: self.up,
            used,
            limit,
            projected,
            period_label: period_label(start, end),
            period_start: start,
            period_end: end,
            state,
            alerts: self.fired.clone(),
            network_blocked: self.blocked,
        }
    }

    /// Lets every alert fire again in this period (after the limit changed).
    pub fn reset_alerts(&mut self, db: &Db) {
        self.fired.clear();
        let _ = db.meta_delete_prefix(&format!("alert:{}:", self.period.0));
    }

    /// Alerts that just became due (each fires once per period).
    pub fn new_alerts(&mut self, status: &PlanStatus, db: &Db) -> Vec<Alert> {
        let mut due = Vec::new();
        if !status.enabled {
            return due;
        }
        let wanted: &[Alert] = match status.state {
            PlanState::Ok => &[],
            PlanState::OnTrack => &[Alert::OnTrack],
            PlanState::Warning => &[Alert::Warning],
            PlanState::Reached => &[Alert::Reached],
        };
        for a in wanted {
            if !self.fired.iter().any(|f| f == a.key()) {
                self.fired.push(a.key().to_string());
                let _ = db.meta_set(&alert_key(self.period.0, a.key()), "1");
                due.push(*a);
            }
        }
        due
    }
}

fn alert_key(period_start: i64, kind: &str) -> String {
    format!("alert:{}:{}", period_start, kind)
}

/// Runs the configured actions for an alert. Blocking: call from a thread.
pub fn run_actions(alert: Alert, status: &PlanStatus, s: &ServiceSettings) -> bool {
    let mut blocked = false;
    if s.plan.email_alerts && crate::mailer::is_configured(&s.email) {
        let (subject, headline) = match alert {
            Alert::OnTrack => ("Data usage is on track to go over the limit", "At the current pace you will go over your data limit this period."),
            Alert::Warning => ("Data usage warning", "You have used most of your data allowance."),
            Alert::Reached => ("Data limit reached", "You have reached your data limit."),
        };
        let mut body = format!(
            "{headline}\n\nComputer: {}\nPeriod: {}\nUsed: {} of {}\nProjected for the period: {}\n",
            std::env::var("COMPUTERNAME").unwrap_or_default(),
            status.period_label,
            bytes(status.used),
            bytes(status.limit),
            bytes(status.projected),
        );
        if alert == Alert::Reached {
            if s.plan.cut_off {
                body.push_str("\nInternet access is being blocked. Open TheNetMonitor > Data plan > Restore internet to undo.\n");
            }
            if s.plan.shutdown {
                body.push_str("\nThe computer will shut down in 60 seconds.\n");
            }
        }
        match crate::mailer::send(&s.email, &format!("TheNetMonitor: {subject}"), &body, &[]) {
            Ok(()) => crate::info!("alert email sent ({:?})", alert),
            Err(e) => crate::warn!("alert email failed: {e}"),
        }
    }
    if alert == Alert::Reached {
        if s.plan.cut_off {
            match block_internet() {
                Ok(()) => {
                    blocked = true;
                    crate::info!("data limit reached: internet blocked");
                }
                Err(e) => crate::warn!("could not block internet: {e}"),
            }
        }
        if s.plan.shutdown {
            crate::info!("data limit reached: shutting down in 60 s");
            let _ = Command::new("shutdown.exe")
                .args(["/s", "/t", "60", "/c", "TheNetMonitor: data limit reached. Shutting down in 60 seconds."])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }
    blocked
}

fn netsh(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("netsh.exe").args(args).creation_flags(CREATE_NO_WINDOW).output()
}

pub fn firewall_rule_exists() -> bool {
    let name = format!("name={RULE_NAME}");
    netsh(&["advfirewall", "firewall", "show", "rule", &name])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn block_internet() -> Result<()> {
    if firewall_rule_exists() {
        return Ok(());
    }
    let name = format!("name={RULE_NAME}");
    let ips = format!("remoteip={INTERNET_RANGES}");
    let out = netsh(&[
        "advfirewall", "firewall", "add", "rule", &name, "dir=out", "action=block", "enable=yes", "profile=any", &ips,
    ])?;
    if !out.status.success() {
        bail!("netsh failed: {}", String::from_utf8_lossy(&out.stdout).trim());
    }
    Ok(())
}

pub fn unblock_internet() -> Result<()> {
    if !firewall_rule_exists() {
        return Ok(());
    }
    let name = format!("name={RULE_NAME}");
    let out = netsh(&["advfirewall", "firewall", "delete", "rule", &name])?;
    if !out.status.success() {
        bail!("netsh failed: {}", String::from_utf8_lossy(&out.stdout).trim());
    }
    Ok(())
}
