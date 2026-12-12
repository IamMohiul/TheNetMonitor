//! Process id -> app (executable path and a friendly name).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct AppId {
    pub path: String,
    pub name: String,
}

pub struct Resolver {
    by_pid: HashMap<u32, (Arc<AppId>, Instant)>,
    names: HashMap<String, String>,
}

const TTL: Duration = Duration::from_secs(60);

impl Resolver {
    pub fn new() -> Self {
        Self { by_pid: HashMap::new(), names: HashMap::new() }
    }

    pub fn resolve(&mut self, pid: u32) -> Arc<AppId> {
        if let Some((app, at)) = self.by_pid.get(&pid) {
            if at.elapsed() < TTL {
                return app.clone();
            }
        }
        let app = Arc::new(self.lookup(pid));
        self.by_pid.insert(pid, (app.clone(), Instant::now()));
        if self.by_pid.len() > 4096 {
            self.by_pid.retain(|_, (_, at)| at.elapsed() < TTL);
        }
        app
    }

    fn lookup(&mut self, pid: u32) -> AppId {
        match pid {
            0 | 4 => {
                return AppId { path: "System".into(), name: "Windows system (file sharing, updates)".into() }
            }
            _ => {}
        }
        let Some(path) = image_path(pid) else {
            return AppId { path: "Unknown".into(), name: "Unknown (process ended)".into() };
        };
        let name = self
            .names
            .entry(path.to_ascii_lowercase())
            .or_insert_with(|| friendly_name(&path))
            .clone();
        AppId { path, name }
    }
}

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The FileDescription from the version resource ("Google Chrome"), or the
/// file name without ".exe".
fn friendly_name(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    version_description(path)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or(stem)
}

fn version_description(path: &str) -> Option<String> {
    unsafe {
        let hpath = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&hpath, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(&hpath, None, size, block.as_mut_ptr() as *mut _).ok()?;

        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let q = HSTRING::from(r"\VarFileInfo\Translation");
        if VerQueryValueW(block.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() && !ptr.is_null() {
            let pairs = std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize);
            for p in pairs.chunks_exact(2) {
                langs.push((p[0], p[1]));
            }
        }
        langs.push((0x0409, 0x04b0));
        langs.push((0x0409, 0x04e4));
        for (lang, cp) in langs {
            let q = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", lang, cp));
            if VerQueryValueW(block.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool()
                && !ptr.is_null()
                && len > 1
            {
                let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                return Some(String::from_utf16_lossy(&s[..end]).trim().to_string());
            }
        }
        None
    }
}
