//! Code shared by the background service and the desktop app.

pub mod adapters;
pub mod format;
pub mod fsutil;
pub mod ipc;
pub mod model;
pub mod netclass;
pub mod report;
pub mod timeutil;

pub const APP_NAME: &str = "TheNetMonitor";
pub const SERVICE_NAME: &str = "TheNetMonitor";
pub const SERVICE_DISPLAY_NAME: &str = "TheNetMonitor Service";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
