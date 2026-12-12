//! TheNetMonitor desktop app: taskbar widget, tray icon and the main window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod client;
mod commands;
mod service;
mod settings;
mod widget;

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use netmon_core::adapters::{physical_total, AdapterMeter};
use netmon_core::model::{LiveSnapshot, PlanStatus, SeriesPoint, Source};
use netmon_core::timeutil::{billing_period, now_local_secs, now_unix, period_label};
use parking_lot::Mutex;
use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, Wry};
use tauri_plugin_notification::NotificationExt;

use crate::client::Client;
use crate::settings::UiSettings;
use crate::widget::{Widget, WidgetCmd};

const SERIES_LEN: usize = 900;

pub struct AppState {
    pub client: Client,
    pub live: Mutex<LiveSnapshot>,
    pub series: Mutex<VecDeque<SeriesPoint>>,
    pub ui: Mutex<UiSettings>,
    pub widget: OnceLock<Widget>,
    tray_items: OnceLock<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)>,
}

pub fn show_main(app: &AppHandle, page: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if let Some(p) = page {
            let _ = w.emit("navigate", p);
        }
        return;
    }
    let url = match page {
        Some(p) => format!("index.html#{p}"),
        None => "index.html".to_string(),
    };
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(url.into()))
        .title("TheNetMonitor")
        .inner_size(1100.0, 740.0)
        .min_inner_size(860.0, 580.0)
        .center()
        .build();
    if let Err(e) = built {
        eprintln!("could not open the main window: {e}");
    }
}

/// Saves UI settings and applies them everywhere.
pub fn apply_ui(app: &AppHandle, new: UiSettings) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>();
    let old_autostart = {
        let mut ui = state.ui.lock();
        let old = ui.autostart;
        *ui = new.clone();
        old
    };
    settings::save(&new);
    if let Some(w) = state.widget.get() {
        w.apply_settings(&new);
    }
    if let Some((widget_item, click_item)) = state.tray_items.get() {
        let _ = widget_item.set_checked(new.widget_enabled);
        let _ = click_item.set_checked(new.click_through);
    }
    if old_autostart != new.autostart {
        settings::sync_autostart(new.autostart)?;
    }
    Ok(())
}

fn update_ui(app: &AppHandle, f: impl FnOnce(&mut UiSettings)) {
    let mut s = app.state::<Arc<AppState>>().ui.lock().clone();
    f(&mut s);
    let _ = apply_ui(app, s);
    let _ = app.emit("ui-settings", ());
}

fn on_widget_cmd(app: &AppHandle, cmd: WidgetCmd) {
    match cmd {
        WidgetCmd::OpenMain(page) => show_main(app, page),
        WidgetCmd::ToggleClickThrough => update_ui(app, |s| s.click_through = !s.click_through),
        WidgetCmd::ResetPosition => update_ui(app, |s| s.custom_position = None),
        WidgetCmd::Hide => update_ui(app, |s| s.widget_enabled = false),
        WidgetCmd::Moved(x, y) => update_ui(app, |s| s.custom_position = Some((x, y))),
        WidgetCmd::Quit => app.exit(0),
    }
}

fn fallback_snapshot(meter: &mut AdapterMeter, error: String) -> LiveSnapshot {
    let adapters = meter.sample();
    let (start, end) = billing_period(now_local_secs(), 1);
    LiveSnapshot {
        ts: now_unix(),
        source: Source::Adapters,
        internet: physical_total(&adapters),
        adapters,
        plan: PlanStatus { period_label: period_label(start, end), ..Default::default() },
        capture_error: Some(error),
        ..Default::default()
    }
}

fn notify_alerts(app: &AppHandle, live: &LiveSnapshot) {
    let plan = &live.plan;
    if plan.alerts.is_empty() {
        return;
    }
    let state = app.state::<Arc<AppState>>();
    let mut new_keys = Vec::new();
    {
        let ui = state.ui.lock();
        for kind in &plan.alerts {
            // Include the limit so a new limit can notify again.
            let key = format!("{}:{}:{}", plan.period_start, plan.limit, kind);
            if !ui.notified.contains(&key) {
                new_keys.push((key, kind.clone()));
            }
        }
    }
    if new_keys.is_empty() {
        return;
    }
    use netmon_core::format::bytes;
    for (_, kind) in &new_keys {
        let (title, body) = match kind.as_str() {
            "on_track" => (
                "On track to go over your data limit",
                format!("At this pace you will use about {} of your {} plan.", bytes(plan.projected), bytes(plan.limit)),
            ),
            "warning" => ("Data usage warning", format!("You have used {} of {}.", bytes(plan.used), bytes(plan.limit))),
            _ => (
                "Data limit reached",
                if plan.network_blocked {
                    format!("You have used {}. Internet access is blocked; open TheNetMonitor to restore it.", bytes(plan.used))
                } else {
                    format!("You have used {} of {}.", bytes(plan.used), bytes(plan.limit))
                },
            ),
        };
        let _ = app.notification().builder().title(title).body(body).show();
    }
    let mut ui = state.ui.lock().clone();
    ui.notified.extend(new_keys.into_iter().map(|(k, _)| k));
    ui.notified.dedup();
    let excess = ui.notified.len().saturating_sub(30);
    ui.notified.drain(..excess);
    let _ = apply_ui(app, ui);
}

async fn poll_loop(app: AppHandle) {
    let state = app.state::<Arc<AppState>>().inner().clone();
    let mut meter = AdapterMeter::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    // Fill the live chart with what the service already has.
    if let Ok(points) = state.client.call::<Vec<SeriesPoint>>("series", serde_json::json!({ "seconds": SERIES_LEN })).await {
        state.series.lock().extend(points);
    }

    loop {
        tick.tick().await;
        let live = match state.client.call::<LiveSnapshot>("live", Value::Null).await {
            Ok(live) => live,
            Err(e) => fallback_snapshot(&mut meter, format!("{e:#}")),
        };
        {
            let mut series = state.series.lock();
            if series.len() >= SERIES_LEN {
                series.pop_front();
            }
            series.push_back(SeriesPoint { ts: live.ts, internet: live.internet, lan: live.lan });
        }
        if let Some(w) = state.widget.get() {
            w.update(&live);
        }
        if let Some(tray) = app.tray_by_id("tray") {
            let bits = state.ui.lock().bits;
            let tip = format!(
                "TheNetMonitor\n↓ {}   ↑ {}",
                netmon_core::format::speed(live.internet.down, bits),
                netmon_core::format::speed(live.internet.up, bits)
            );
            let _ = tray.set_tooltip(Some(tip));
        }
        if live.source == Source::Service {
            notify_alerts(&app, &live);
        }
        if app.get_webview_window("main").is_some() {
            let _ = app.emit_to("main", "live", &live);
        }
        *state.live.lock() = live;
    }
}

fn build_tray(app: &AppHandle, ui: &UiSettings) -> tauri::Result<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)> {
    let open = MenuItem::with_id(app, "open", "Open TheNetMonitor", true, None::<&str>)?;
    let widget = CheckMenuItem::with_id(app, "widget", "Show taskbar widget", true, ui.widget_enabled, None::<&str>)?;
    let click = CheckMenuItem::with_id(app, "click", "Let clicks pass through the widget", true, ui.click_through, None::<&str>)?;
    let reset = MenuItem::with_id(app, "reset", "Move widget next to the clock", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &sep1, &widget, &click, &reset, &sep2, &quit])?;
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().cloned().expect("app icon"))
        .tooltip("TheNetMonitor")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app, None),
            "widget" => update_ui(app, |s| s.widget_enabled = !s.widget_enabled),
            "click" => update_ui(app, |s| s.click_through = !s.click_through),
            "reset" => update_ui(app, |s| {
                s.custom_position = None;
                s.widget_enabled = true;
            }),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle(), None);
            }
        })
        .build(app)?;
    Ok((widget, click))
}

fn main() {
    let started_by_windows = std::env::args().any(|a| a == "--autostart");
    let ui = settings::load();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::new(AppState {
            client: Client::new(),
            live: Mutex::new(LiveSnapshot::default()),
            series: Mutex::new(VecDeque::with_capacity(SERIES_LEN)),
            ui: Mutex::new(ui.clone()),
            widget: OnceLock::new(),
            tray_items: OnceLock::new(),
        }))
        .invoke_handler(tauri::generate_handler![
            commands::get_live,
            commands::get_series,
            commands::get_usage,
            commands::get_timeline,
            commands::get_service_settings,
            commands::set_service_settings,
            commands::restore_network,
            commands::test_email,
            commands::run_report_now,
            commands::export_report,
            commands::get_ui_settings,
            commands::set_ui_settings,
            commands::service_status,
            commands::install_service,
            commands::reveal_file,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = app.state::<Arc<AppState>>().inner().clone();

            // Keep auto-start pointing at this copy of the program
            // (not for development builds, which live in target\debug).
            if !cfg!(debug_assertions) {
                if let Err(e) = settings::sync_autostart(ui.autostart) {
                    eprintln!("{e}");
                }
            }

            let items = build_tray(&handle, &ui)?;
            let _ = state.tray_items.set(items);

            let h = handle.clone();
            let widget = Widget::start(ui.clone(), Arc::new(move |cmd| on_widget_cmd(&h, cmd)));
            let _ = state.widget.set(widget);

            tauri::async_runtime::spawn(poll_loop(handle.clone()));

            if !started_by_windows {
                show_main(&handle, None);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building TheNetMonitor");

    app.run(|_app, event| {
        // Closing the window keeps the app running in the tray.
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}
