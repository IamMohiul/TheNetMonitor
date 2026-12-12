//! Protocol between the app and the service: one JSON object per line over a
//! local named pipe. Every request gets exactly one response with the same id.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PIPE_NAME: &str = r"\\.\pipe\TheNetMonitor.v1";

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub cmd: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub error: Option<String>,
}

/// Commands understood by the service.
pub mod cmd {
    /// -> `LiveSnapshot`
    pub const LIVE: &str = "live";
    /// args `{seconds}` -> `Vec<SeriesPoint>`
    pub const SERIES: &str = "series";
    /// args `RangeArgs` -> `Vec<UsageRow>`
    pub const USAGE: &str = "usage";
    /// args `TimelineArgs` -> `Vec<TimelinePoint>`
    pub const TIMELINE: &str = "timeline";
    /// -> `ServiceSettings`
    pub const GET_SETTINGS: &str = "get_settings";
    /// args `SetSettingsArgs` -> `ServiceSettings`
    pub const SET_SETTINGS: &str = "set_settings";
    /// Remove the internet block added when the data limit was reached.
    pub const RESTORE_NETWORK: &str = "restore_network";
    /// Send a test email with the saved settings.
    pub const TEST_EMAIL: &str = "test_email";
    /// Write the scheduled report for the last full period now -> `Vec<String>` (files)
    pub const RUN_REPORT: &str = "run_report";
    /// -> version string
    pub const PING: &str = "ping";
}

/// A time range in local wall-clock seconds (see `timeutil::local_secs`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RangeArgs {
    pub from: i64,
    pub to: i64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct TimelineArgs {
    pub from: i64,
    pub to: i64,
    pub bucket: crate::model::Bucket,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetSettingsArgs {
    pub settings: crate::model::ServiceSettings,
    /// `None` keeps the stored password, `Some("")` clears it.
    #[serde(default)]
    pub new_password: Option<String>,
}
