//! Human readable sizes and speeds.

const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

/// 1536 -> "1.5 KB" (binary units, 1 KB = 1024 B).
pub fn bytes(n: u64) -> String {
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[i])
    } else if v >= 10.0 {
        format!("{:.1} {}", v, UNITS[i])
    } else {
        format!("{:.2} {}", v, UNITS[i])
    }
}

/// Speed in bytes per second -> "1.2 MB/s", or bits -> "9.6 Mb/s".
pub fn speed(bytes_per_sec: f64, bits: bool) -> String {
    let (mut v, units): (f64, [&str; 5]) = if bits {
        (bytes_per_sec * 8.0, ["b/s", "Kb/s", "Mb/s", "Gb/s", "Tb/s"])
    } else {
        (bytes_per_sec, ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"])
    };
    let step = if bits { 1000.0 } else { 1024.0 };
    let mut i = 0;
    while v >= step * 0.995 && i < units.len() - 1 {
        v /= step;
        i += 1;
    }
    if i == 0 {
        format!("{:.0} {}", v, units[0])
    } else if v >= 100.0 {
        format!("{:.0} {}", v, units[i])
    } else {
        format!("{:.1} {}", v, units[i])
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats() {
        assert_eq!(super::bytes(512), "512 B");
        assert_eq!(super::bytes(1536), "1.50 KB");
        assert_eq!(super::speed(0.0, false), "0 B/s");
        assert_eq!(super::speed(1024.0 * 1024.0 * 1.3, false), "1.3 MB/s");
        assert_eq!(super::speed(125_000.0, true), "1.0 Mb/s");
    }
}
