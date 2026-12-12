//! TheNetMonitor background service.
//!
//!   netmon-service install     install (or update) and start the service
//!   netmon-service uninstall   stop and remove the service
//!   netmon-service stop        stop the service (used by the installer)
//!   netmon-service console     run in this console (for testing, as admin)
//!
//! Without arguments it runs under the Service Control Manager.

#![windows_subsystem = "console"]

mod collector;
mod db;
mod engine;
mod etw;
mod logger;
mod mailer;
mod pipe;
mod plan;
mod resolver;
mod settings;

use std::ffi::{OsStr, OsString};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use netmon_core::{SERVICE_DISPLAY_NAME, SERVICE_NAME};
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept, ServiceErrorControl,
    ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState,
    ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

define_windows_service!(ffi_service_main, service_main);

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let result = match arg.as_str() {
        "install" => install(),
        "uninstall" => uninstall(),
        "stop" => stop_service().map(|_| ()),
        "console" => run_console(),
        "" => service_dispatcher::start(SERVICE_NAME, ffi_service_main).context(
            "This program is a Windows service. Use `netmon-service install` (as administrator) to install it.",
        ),
        other => Err(anyhow::anyhow!("unknown command `{other}` (use install, uninstall, stop or console)")),
    };
    if let Err(e) = result {
        warn!("{e:#}");
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service() {
        warn!("service failed: {e:#}");
    }
}

fn status(state: ServiceState, accept: ServiceControlAccept, code: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accept,
        exit_code: ServiceExitCode::Win32(code),
        checkpoint: 0,
        wait_hint: Duration::from_secs(10),
        process_id: None,
    }
}

fn run_service() -> Result<()> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown | ServiceControl::Preshutdown => {
            let _ = tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let handle = service_control_handler::register(SERVICE_NAME, handler)?;
    handle.set_service_status(status(ServiceState::StartPending, ServiceControlAccept::empty(), 0))?;
    let running = match engine::start() {
        Ok(r) => r,
        Err(e) => {
            handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty(), 1))?;
            return Err(e);
        }
    };
    handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        0,
    ))?;
    let _ = rx.recv();
    handle.set_service_status(status(ServiceState::StopPending, ServiceControlAccept::empty(), 0))?;
    running.stop();
    handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty(), 0))?;
    Ok(())
}

fn run_console() -> Result<()> {
    std::env::set_var("NETMON_CONSOLE", "1");
    let running = engine::start()?;
    println!("TheNetMonitor service is running in this console. Press Enter to stop.");
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    running.stop();
    Ok(())
}

fn manager() -> Result<ServiceManager> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)
        .context("Could not open the service manager. Run this as administrator.")
}

/// Stops the service and waits up to 20 s. Returns false if it is not installed.
fn stop_service() -> Result<bool> {
    let m = manager()?;
    let Ok(svc) = m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP) else {
        return Ok(false);
    };
    if svc.query_status()?.current_state != ServiceState::Stopped {
        let _ = svc.stop();
        let start = Instant::now();
        while svc.query_status()?.current_state != ServiceState::Stopped && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(true)
}

fn install() -> Result<()> {
    let exe = std::env::current_exe()?;
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe,
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let m = manager()?;
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::CHANGE_CONFIG;
    let svc = match m.open_service(SERVICE_NAME, access) {
        Ok(svc) => {
            stop_service()?;
            svc.change_config(&info)?;
            svc
        }
        Err(_) => m.create_service(&info, access)?,
    };
    svc.set_description("Measures internet and LAN traffic per app for TheNetMonitor, keeps usage history and enforces the data plan.")?;
    // Restart automatically if it ever crashes.
    let restart = |secs| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(secs) };
    svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart(5), restart(15), restart(60)]),
    })?;
    svc.set_failure_actions_on_non_crash_failures(true)?;
    svc.start(&[] as &[&OsStr])?;
    info!("service installed and started");
    println!("{SERVICE_DISPLAY_NAME} installed and started.");
    Ok(())
}

fn uninstall() -> Result<()> {
    stop_service()?;
    let m = manager()?;
    if let Ok(svc) = m.open_service(SERVICE_NAME, ServiceAccess::DELETE) {
        svc.delete()?;
    }
    let _ = plan::unblock_internet();
    etw::stop_session();
    info!("service uninstalled");
    println!("{SERVICE_DISPLAY_NAME} removed.");
    Ok(())
}
