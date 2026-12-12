//! Commands the main window calls.

use std::path::PathBuf;
use std::sync::Arc;

use netmon_core::ipc::{RangeArgs, SetSettingsArgs, TimelineArgs};
use netmon_core::model::{Bucket, LiveSnapshot, SeriesPoint, ServiceSettings, TimelinePoint, UsageRow};
use netmon_core::timeutil::parse_local;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

use crate::service::ServiceInfo;
use crate::settings::UiSettings;
use crate::AppState;

type Res<T> = Result<T, String>;

fn range(from: &str, to: &str) -> Res<RangeArgs> {
    let from = parse_local(from).ok_or_else(|| format!("invalid start date: {from}"))?;
    let to = parse_local(to).ok_or_else(|| format!("invalid end date: {to}"))?;
    if to <= from {
        return Err("The end must be after the start.".into());
    }
    Ok(RangeArgs { from, to })
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn get_live(state: State<'_, Arc<AppState>>) -> LiveSnapshot {
    state.live.lock().clone()
}

#[tauri::command]
pub fn get_series(state: State<'_, Arc<AppState>>, seconds: usize) -> Vec<SeriesPoint> {
    let s = state.series.lock();
    let n = seconds.min(s.len());
    s.iter().skip(s.len() - n).copied().collect()
}

#[tauri::command]
pub async fn get_usage(state: State<'_, Arc<AppState>>, from: String, to: String) -> Res<Vec<UsageRow>> {
    let r = range(&from, &to)?;
    state.client.call("usage", serde_json::to_value(r).unwrap()).await.map_err(err)
}

#[tauri::command]
pub async fn get_timeline(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
    bucket: Bucket,
) -> Res<Vec<TimelinePoint>> {
    let r = range(&from, &to)?;
    let args = TimelineArgs { from: r.from, to: r.to, bucket };
    state.client.call("timeline", serde_json::to_value(args).unwrap()).await.map_err(err)
}

#[tauri::command]
pub async fn get_service_settings(state: State<'_, Arc<AppState>>) -> Res<ServiceSettings> {
    state.client.call("get_settings", Value::Null).await.map_err(err)
}

#[tauri::command]
pub async fn set_service_settings(
    state: State<'_, Arc<AppState>>,
    settings: ServiceSettings,
    new_password: Option<String>,
) -> Res<ServiceSettings> {
    let args = SetSettingsArgs { settings, new_password };
    state.client.call("set_settings", serde_json::to_value(args).unwrap()).await.map_err(err)
}

#[tauri::command]
pub async fn restore_network(state: State<'_, Arc<AppState>>) -> Res<bool> {
    state.client.call("restore_network", Value::Null).await.map_err(err)
}

#[tauri::command]
pub async fn test_email(state: State<'_, Arc<AppState>>) -> Res<bool> {
    state.client.call("test_email", Value::Null).await.map_err(err)
}

#[tauri::command]
pub async fn run_report_now(state: State<'_, Arc<AppState>>) -> Res<Vec<String>> {
    state.client.call("run_report", Value::Null).await.map_err(err)
}

/// Writes a report for `[from, to)` to `path` (.xlsx or .pdf by extension).
#[tauri::command]
pub async fn export_report(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
    title: String,
    path: String,
) -> Res<String> {
    let r = range(&from, &to)?;
    let bucket = netmon_core::report::auto_bucket(r.from, r.to);
    let rows: Vec<UsageRow> = state.client.call("usage", serde_json::to_value(r).unwrap()).await.map_err(err)?;
    let timeline: Vec<TimelinePoint> = state
        .client
        .call("timeline", json!({ "from": r.from, "to": r.to, "bucket": bucket }))
        .await
        .map_err(err)?;
    let report = netmon_core::report::build(&title, r.from, r.to, rows, timeline, bucket);
    let path = PathBuf::from(path);
    let is_pdf = path.extension().map(|e| e.eq_ignore_ascii_case("pdf")).unwrap_or(false);
    let p = path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if is_pdf {
            netmon_core::report::write_pdf(&report, &p)
        } else {
            netmon_core::report::write_xlsx(&report, &p)
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn get_ui_settings(state: State<'_, Arc<AppState>>) -> UiSettings {
    state.ui.lock().clone()
}

#[tauri::command]
pub fn set_ui_settings(app: AppHandle, settings: UiSettings) -> Res<UiSettings> {
    crate::apply_ui(&app, settings.clone())?;
    Ok(settings)
}

#[tauri::command]
pub fn service_status() -> ServiceInfo {
    crate::service::status()
}

#[tauri::command]
pub async fn install_service() -> Res<ServiceInfo> {
    tauri::async_runtime::spawn_blocking(crate::service::install)
        .await
        .map_err(|e| e.to_string())??;
    Ok(crate::service::status())
}

/// Shows a file in Explorer.
#[tauri::command]
pub fn reveal_file(path: String) -> Res<()> {
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
