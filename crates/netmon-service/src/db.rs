//! Usage history in SQLite (C:\ProgramData\TheNetMonitor\usage.db).
//!
//! `app_hour` keeps bytes per app per local hour, kept forever (small).
//! `minute_total` keeps totals per local minute for detailed charts (35 days).
//! Scope 0 = internet, 1 = LAN.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::Result;
use netmon_core::model::{Bucket, TimelinePoint, UsageRow};
use netmon_core::timeutil::{bucket_next, bucket_start};
use rusqlite::{params, Connection, OptionalExtension};

pub const SCOPE_INTERNET: u8 = 0;
pub const SCOPE_LAN: u8 = 1;

pub struct Db {
    conn: Connection,
    app_ids: HashMap<String, i64>,
}

/// One pending write for an app and hour.
pub struct HourRow {
    pub hour: i64,
    pub path: String,
    pub name: String,
    pub scope: u8,
    pub rx: u64,
    pub tx: u64,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS apps(
                 id INTEGER PRIMARY KEY,
                 path TEXT NOT NULL UNIQUE,
                 name TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS app_hour(
                 hour INTEGER NOT NULL,
                 app_id INTEGER NOT NULL,
                 scope INTEGER NOT NULL,
                 rx INTEGER NOT NULL DEFAULT 0,
                 tx INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY(hour, app_id, scope)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS minute_total(
                 minute INTEGER NOT NULL,
                 scope INTEGER NOT NULL,
                 rx INTEGER NOT NULL DEFAULT 0,
                 tx INTEGER NOT NULL DEFAULT 0,
                 PRIMARY KEY(minute, scope)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS meta(
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL);",
        )?;
        Ok(Self { conn, app_ids: HashMap::new() })
    }

    fn app_id(&mut self, path: &str, name: &str) -> Result<i64> {
        if let Some(id) = self.app_ids.get(path) {
            return Ok(*id);
        }
        self.conn.execute(
            "INSERT INTO apps(path, name) VALUES (?1, ?2)
             ON CONFLICT(path) DO UPDATE SET name = excluded.name",
            params![path, name],
        )?;
        let id: i64 = self.conn.query_row("SELECT id FROM apps WHERE path = ?1", params![path], |r| r.get(0))?;
        self.app_ids.insert(path.to_string(), id);
        Ok(id)
    }

    /// Adds the given byte counts (one transaction).
    pub fn write(&mut self, hours: &[HourRow], minutes: &[(i64, u8, u64, u64)]) -> Result<()> {
        if hours.is_empty() && minutes.is_empty() {
            return Ok(());
        }
        let mut ids = Vec::with_capacity(hours.len());
        for h in hours {
            ids.push(self.app_id(&h.path, &h.name)?);
        }
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO app_hour(hour, app_id, scope, rx, tx) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(hour, app_id, scope) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx",
            )?;
            for (h, id) in hours.iter().zip(ids) {
                st.execute(params![h.hour, id, h.scope, h.rx as i64, h.tx as i64])?;
            }
            let mut st = tx.prepare_cached(
                "INSERT INTO minute_total(minute, scope, rx, tx) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(minute, scope) DO UPDATE SET rx = rx + excluded.rx, tx = tx + excluded.tx",
            )?;
            for (m, scope, rx, txb) in minutes {
                st.execute(params![m, scope, *rx as i64, *txb as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn prune_minutes(&self, older_than: i64) -> Result<()> {
        self.conn.execute("DELETE FROM minute_total WHERE minute < ?1", params![older_than])?;
        Ok(())
    }

    /// Internet (down, up) between two local times.
    pub fn internet_total(&self, from: i64, to: i64) -> Result<(u64, u64)> {
        let (rx, tx): (Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT SUM(rx), SUM(tx) FROM app_hour WHERE scope = 0 AND hour >= ?1 AND hour < ?2",
            params![from, to],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((rx.unwrap_or(0).max(0) as u64, tx.unwrap_or(0).max(0) as u64))
    }

    /// Usage per app, busiest (internet) first.
    pub fn usage(&self, from: i64, to: i64) -> Result<Vec<UsageRow>> {
        let from = from.div_euclid(3600) * 3600;
        let mut st = self.conn.prepare_cached(
            "SELECT a.path, a.name, h.scope, SUM(h.rx), SUM(h.tx)
             FROM app_hour h JOIN apps a ON a.id = h.app_id
             WHERE h.hour >= ?1 AND h.hour < ?2
             GROUP BY h.app_id, h.scope",
        )?;
        let mut rows: HashMap<String, UsageRow> = HashMap::new();
        let mut q = st.query(params![from, to])?;
        while let Some(r) = q.next()? {
            let path: String = r.get(0)?;
            let name: String = r.get(1)?;
            let scope: u8 = r.get(2)?;
            let rx = r.get::<_, i64>(3)?.max(0) as u64;
            let tx = r.get::<_, i64>(4)?.max(0) as u64;
            let e = rows.entry(path.clone()).or_insert_with(|| UsageRow { name, path, ..Default::default() });
            if scope == SCOPE_INTERNET {
                e.internet_down += rx;
                e.internet_up += tx;
            } else {
                e.lan_down += rx;
                e.lan_up += tx;
            }
        }
        let mut out: Vec<UsageRow> = rows.into_values().collect();
        out.sort_by(|a, b| b.internet_total().cmp(&a.internet_total()).then(b.total().cmp(&a.total())));
        Ok(out)
    }

    /// Usage over time, one point per bucket from `from` to `to` (empty buckets included).
    pub fn timeline(&self, from: i64, to: i64, bucket: Bucket) -> Result<Vec<TimelinePoint>> {
        let mut points: BTreeMap<i64, TimelinePoint> = BTreeMap::new();
        let mut start = bucket_start(from, bucket);
        let mut guard = 0;
        while start < to && guard < 5000 {
            points.insert(start, TimelinePoint { start, ..Default::default() });
            start = bucket_next(start, bucket);
            guard += 1;
        }
        let sql = if bucket == Bucket::Minute {
            "SELECT minute, scope, rx, tx FROM minute_total WHERE minute >= ?1 AND minute < ?2"
        } else {
            "SELECT hour, scope, SUM(rx), SUM(tx) FROM app_hour WHERE hour >= ?1 AND hour < ?2 GROUP BY hour, scope"
        };
        let mut st = self.conn.prepare_cached(sql)?;
        let mut q = st.query(params![bucket_start(from, Bucket::Minute), to])?;
        while let Some(r) = q.next()? {
            let t: i64 = r.get(0)?;
            let scope: u8 = r.get(1)?;
            let rx = r.get::<_, i64>(2)?.max(0) as u64;
            let tx = r.get::<_, i64>(3)?.max(0) as u64;
            let key = bucket_start(t, bucket);
            if let Some(p) = points.get_mut(&key) {
                if scope == SCOPE_INTERNET {
                    p.internet_down += rx;
                    p.internet_up += tx;
                } else {
                    p.lan_down += rx;
                    p.lan_up += tx;
                }
            }
        }
        Ok(points.into_values().collect())
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn meta_delete_prefix(&self, prefix: &str) -> Result<()> {
        self.conn.execute("DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1", params![prefix])?;
        Ok(())
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
