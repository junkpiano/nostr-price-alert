use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{Connection, params};

pub struct PostedStore {
    conn: Mutex<Connection>,
}

impl PostedStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create storage directory: {}", parent.display()))?;
        }

        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db: {}", path.display()))?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS posted_runs (
                market TEXT NOT NULL,
                period TEXT NOT NULL,
                date_key TEXT NOT NULL,
                posted_at TEXT NOT NULL,
                event_id TEXT,
                PRIMARY KEY (market, period, date_key)
            );
            ",
        )
        .context("failed to create posted_runs table")?;

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn is_posted(&self, market: &str, period: &str, date_key: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let exists = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM posted_runs WHERE market=?1 AND period=?2 AND date_key=?3)",
            params![market, period, date_key],
            |row| row.get::<_, i64>(0),
        )?;

        Ok(exists == 1)
    }

    pub fn mark_posted(&self, market: &str, period: &str, date_key: &str, event_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "
            INSERT INTO posted_runs (market, period, date_key, posted_at, event_id)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(market, period, date_key)
            DO UPDATE SET posted_at=excluded.posted_at, event_id=excluded.event_id
            ",
            params![market, period, date_key, Utc::now().to_rfc3339(), event_id],
        )?;
        Ok(())
    }
}
