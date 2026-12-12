//! A tiny file logger: C:\ProgramData\TheNetMonitor\service.log (rotated at 2 MB).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use parking_lot::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
const MAX_SIZE: u64 = 2 * 1024 * 1024;

fn path() -> PathBuf {
    netmon_core::fsutil::service_data_dir().join("service.log")
}

pub fn write(level: &str, msg: &str) {
    let _g = LOCK.lock();
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&p).map(|m| m.len() > MAX_SIZE).unwrap_or(false) {
        let _ = std::fs::rename(&p, p.with_file_name("service.old.log"));
    }
    let line = format!("{} [{}] {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), level, msg);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
    if cfg!(debug_assertions) || std::env::var_os("NETMON_CONSOLE").is_some() {
        eprint!("{}", line);
    }
}

#[macro_export]
macro_rules! info {
    ($($t:tt)*) => { $crate::logger::write("info", &format!($($t)*)) };
}

#[macro_export]
macro_rules! warn {
    ($($t:tt)*) => { $crate::logger::write("warn", &format!($($t)*)) };
}
