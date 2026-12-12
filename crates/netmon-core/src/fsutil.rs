//! Crash-safe file writes and well-known folders.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Writes `data` to a temporary file next to `path`, flushes it to disk and
/// then renames it over `path`. A crash or power cut leaves either the old
/// or the new file, never a truncated one.
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    // std::fs::rename replaces the target on Windows (MoveFileEx REPLACE_EXISTING).
    fs::rename(&tmp, path)
}

/// Reads JSON from `path`, falling back to the default when the file is
/// missing or damaged (a damaged file is kept as `.bad` for inspection).
pub fn read_json_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                let mut bad = path.as_os_str().to_owned();
                bad.push(".bad");
                let _ = fs::copy(path, PathBuf::from(bad));
                T::default()
            }
        },
        Err(_) => T::default(),
    }
}

pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let data = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    atomic_write(path, &data)
}

/// C:\ProgramData\TheNetMonitor — the service's data (database, settings, log).
pub fn service_data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join(crate::APP_NAME)
}

/// %APPDATA%\TheNetMonitor — the app's per-user settings.
pub fn user_config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(crate::APP_NAME)
}
