//! Finding, checking and installing the background service from the app.

use std::path::PathBuf;

use serde::Serialize;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows_service::service::{ServiceAccess, ServiceState};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

#[derive(Serialize, Clone, Debug)]
pub struct ServiceInfo {
    pub installed: bool,
    pub running: bool,
    pub exe_found: bool,
}

/// netmon-service.exe ships next to the app.
pub fn service_exe() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let p = dir.join("netmon-service.exe");
    p.exists().then_some(p)
}

pub fn status() -> ServiceInfo {
    let exe_found = service_exe().is_some();
    let Ok(m) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else {
        return ServiceInfo { installed: false, running: false, exe_found };
    };
    match m.open_service(netmon_core::SERVICE_NAME, ServiceAccess::QUERY_STATUS) {
        Ok(svc) => {
            let running = svc.query_status().map(|s| s.current_state == ServiceState::Running).unwrap_or(false);
            ServiceInfo { installed: true, running, exe_found }
        }
        Err(_) => ServiceInfo { installed: false, running: false, exe_found },
    }
}

/// Runs `netmon-service.exe install` as administrator (Windows asks the user
/// once) and waits for it to finish.
pub fn install() -> Result<(), String> {
    let exe = service_exe().ok_or("netmon-service.exe was not found next to the app. Please reinstall TheNetMonitor.")?;
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from("install");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "Installation was cancelled.".to_string())?;
        if info.hProcess.is_invalid() {
            return Ok(());
        }
        let mut code = 1u32;
        if WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
        }
        let _ = CloseHandle(info.hProcess);
        if code != 0 {
            return Err("The service could not be installed. See C:\\ProgramData\\TheNetMonitor\\service.log.".into());
        }
    }
    Ok(())
}
