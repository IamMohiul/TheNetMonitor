//! Data types exchanged between the service and the app.

use serde::{Deserialize, Serialize};

/// A transfer rate in bytes per second.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Rate {
    pub down: f64,
    pub up: f64,
}

impl Rate {
    pub fn total(&self) -> f64 {
        self.down + self.up
    }
}

/// Where the live numbers come from.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Per-app, internet-only numbers from the background service.
    Service,
    /// The service is not reachable: totals read from the network adapters
    /// (these include LAN traffic and have no per-app breakdown).
    #[default]
    Adapters,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppRate {
    pub name: String,
    pub path: String,
    pub internet: Rate,
    pub lan: Rate,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AdapterKind {
    Wifi,
    Ethernet,
    Mobile,
    Vpn,
    #[default]
    Other,
}

impl AdapterKind {
    /// Physical adapters carry the real traffic; VPN and virtual adapters
    /// carry traffic that is also counted on a physical adapter.
    pub fn is_physical(self) -> bool {
        matches!(self, AdapterKind::Wifi | AdapterKind::Ethernet | AdapterKind::Mobile)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdapterRate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub rate: Rate,
    /// Link speed in bits per second (0 when unknown).
    pub link_speed: u64,
    /// Bytes since the adapter came up.
    pub total_down: u64,
    pub total_up: u64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    #[default]
    Ok,
    /// Usage so far projects past the limit by the end of the period.
    OnTrack,
    /// The warning percentage was reached.
    Warning,
    /// The limit was reached.
    Reached,
}

/// Internet usage in the current billing period (calendar month by default).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlanStatus {
    pub enabled: bool,
    pub down: u64,
    pub up: u64,
    /// Bytes counted against the limit (down + up, or down only).
    pub used: u64,
    pub limit: u64,
    pub projected: u64,
    /// Human readable, e.g. "1 Dec – 31 Dec".
    pub period_label: String,
    /// Period bounds as local wall-clock seconds (see `timeutil`).
    pub period_start: i64,
    pub period_end: i64,
    pub state: PlanState,
    /// Alert keys already fired in this period ("on_track", "warning", "reached").
    pub alerts: Vec<String>,
    pub network_blocked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LiveSnapshot {
    /// Unix seconds.
    pub ts: i64,
    pub source: Source,
    pub internet: Rate,
    pub lan: Rate,
    /// Apps with traffic in the last seconds, busiest first.
    pub apps: Vec<AppRate>,
    pub adapters: Vec<AdapterRate>,
    pub plan: PlanStatus,
    /// Set when per-app capture is not working (shown in the app).
    pub capture_error: Option<String>,
    pub service_version: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct SeriesPoint {
    pub ts: i64,
    pub internet: Rate,
    pub lan: Rate,
}

/// Bytes used by one app over a period.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageRow {
    pub name: String,
    pub path: String,
    pub internet_down: u64,
    pub internet_up: u64,
    pub lan_down: u64,
    pub lan_up: u64,
}

impl UsageRow {
    pub fn internet_total(&self) -> u64 {
        self.internet_down + self.internet_up
    }
    pub fn total(&self) -> u64 {
        self.internet_down + self.internet_up + self.lan_down + self.lan_up
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Bucket {
    Minute,
    #[default]
    Hour,
    Day,
    Month,
}

/// One bar of a usage chart. `start` is local wall-clock seconds.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct TimelinePoint {
    pub start: i64,
    pub internet_down: u64,
    pub internet_up: u64,
    pub lan_down: u64,
    pub lan_up: u64,
}

// ---------------------------------------------------------------------------
// Service settings (stored by the service, edited from the app)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServiceSettings {
    pub plan: PlanSettings,
    pub email: EmailSettings,
    pub reports: ReportSchedule,
}

impl Default for ServiceSettings {
    fn default() -> Self {
        Self {
            plan: PlanSettings::default(),
            email: EmailSettings::default(),
            reports: ReportSchedule::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlanSettings {
    pub enabled: bool,
    pub limit_bytes: u64,
    /// Day of the month the plan resets (1–28).
    pub reset_day: u32,
    /// Count uploads against the limit too (most plans do).
    pub count_upload: bool,
    pub warn_percent: u32,
    /// Warn when usage so far projects past the limit.
    pub warn_on_track: bool,
    pub email_alerts: bool,
    /// When the limit is reached: block internet access.
    pub cut_off: bool,
    /// When the limit is reached: shut down the computer (with a 60 s warning).
    pub shutdown: bool,
}

impl Default for PlanSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            limit_bytes: 50 * 1024 * 1024 * 1024,
            reset_day: 1,
            count_upload: true,
            warn_percent: 80,
            warn_on_track: true,
            email_alerts: false,
            cut_off: false,
            shutdown: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SmtpSecurity {
    #[default]
    Starttls,
    Tls,
    None,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmailSettings {
    pub smtp_host: String,
    pub smtp_port: u16,
    pub security: SmtpSecurity,
    pub username: String,
    /// Output only: whether a password is stored. The password itself is
    /// sent once with `set_settings` and kept encrypted by the service.
    pub password_set: bool,
    pub from: String,
    pub to: String,
}

impl Default for EmailSettings {
    fn default() -> Self {
        Self {
            smtp_host: String::new(),
            smtp_port: 587,
            security: SmtpSecurity::Starttls,
            username: String::new(),
            password_set: false,
            from: String::new(),
            to: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    Daily,
    #[default]
    Weekly,
    Monthly,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    #[default]
    Xlsx,
    Pdf,
    Both,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReportSchedule {
    pub enabled: bool,
    pub frequency: Frequency,
    pub format: ReportFormat,
    pub folder: String,
    /// Also email the report (uses the email settings).
    pub email: bool,
}
