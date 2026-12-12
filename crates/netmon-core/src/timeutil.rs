//! Time handling.
//!
//! Usage is stored in buckets keyed by *local wall-clock* seconds: the local
//! date and time written as if it were UTC. This keeps hour, day and month
//! boundaries aligned with the user's clock in every time zone (including
//! half-hour zones), which plain UTC hours would not.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

/// Local wall-clock seconds for a Unix timestamp.
pub fn local_secs(unix: i64) -> i64 {
    match Local.timestamp_opt(unix, 0).earliest() {
        Some(dt) => dt.naive_local().and_utc().timestamp(),
        None => unix,
    }
}

pub fn now_unix() -> i64 {
    Utc::now().timestamp()
}

pub fn now_local_secs() -> i64 {
    local_secs(now_unix())
}

pub fn naive_to_secs(n: NaiveDateTime) -> i64 {
    n.and_utc().timestamp()
}

pub fn secs_to_naive(secs: i64) -> NaiveDateTime {
    DateTime::from_timestamp(secs, 0).unwrap_or_default().naive_utc()
}

/// Parses "2025-01-31", "2025-01-31T13:00" or "2025-01-31 13:00:00".
pub fn parse_local(s: &str) -> Option<i64> {
    let s = s.trim();
    for fmt in ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(naive_to_secs(n));
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(naive_to_secs)
}

pub fn add_months(d: NaiveDate, months: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + months;
    let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let mut day = d.day();
    loop {
        if let Some(nd) = NaiveDate::from_ymd_opt(y, m, day) {
            return nd;
        }
        day -= 1;
    }
}

/// The billing period containing `now` (local seconds) for a plan that
/// resets on `reset_day` (1–28). Returns `[start, end)` in local seconds.
pub fn billing_period(now: i64, reset_day: u32) -> (i64, i64) {
    let reset_day = reset_day.clamp(1, 28);
    let today = secs_to_naive(now).date();
    let this_month = NaiveDate::from_ymd_opt(today.year(), today.month(), reset_day).unwrap_or(today);
    let start = if today >= this_month { this_month } else { add_months(this_month, -1) };
    let end = add_months(start, 1);
    (
        naive_to_secs(start.and_hms_opt(0, 0, 0).unwrap()),
        naive_to_secs(end.and_hms_opt(0, 0, 0).unwrap()),
    )
}

/// "1 Dec – 31 Dec" for a `[start, end)` period.
pub fn period_label(start: i64, end: i64) -> String {
    let s = secs_to_naive(start);
    let e = secs_to_naive(end) - Duration::seconds(1);
    format!("{} – {}", s.format("%-d %b"), e.format("%-d %b %Y"))
}

/// Start of the bucket containing `secs`.
pub fn bucket_start(secs: i64, bucket: crate::model::Bucket) -> i64 {
    use crate::model::Bucket::*;
    match bucket {
        Minute => secs.div_euclid(60) * 60,
        Hour => secs.div_euclid(3600) * 3600,
        Day => secs.div_euclid(86400) * 86400,
        Month => {
            let d = secs_to_naive(secs).date();
            let first = NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap();
            naive_to_secs(first.and_hms_opt(0, 0, 0).unwrap())
        }
    }
}

/// Start of the bucket after the one starting at `start`.
pub fn bucket_next(start: i64, bucket: crate::model::Bucket) -> i64 {
    use crate::model::Bucket::*;
    match bucket {
        Minute => start + 60,
        Hour => start + 3600,
        Day => start + 86400,
        Month => {
            let d = secs_to_naive(start).date();
            naive_to_secs(add_months(d, 1).and_hms_opt(0, 0, 0).unwrap())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn billing() {
        let now = parse_local("2025-03-10 12:00").unwrap();
        let (s, e) = billing_period(now, 15);
        assert_eq!(s, parse_local("2025-02-15").unwrap());
        assert_eq!(e, parse_local("2025-03-15").unwrap());
        let (s, e) = billing_period(now, 1);
        assert_eq!(s, parse_local("2025-03-01").unwrap());
        assert_eq!(e, parse_local("2025-04-01").unwrap());
        assert_eq!(add_months(NaiveDate::from_ymd_opt(2025, 1, 31).unwrap(), 1).day(), 28);
    }
}
