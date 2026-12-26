//! The store: one SQLite database.

pub mod agents;
pub mod attachments;
pub mod deps;
pub mod history;
pub mod search;
pub mod tasks;

use anyhow::Result;
use rusqlite::{Connection, Params, Row};
use std::path::Path;
use std::sync::{Arc, Mutex};

mod embedded {
    refinery::embed_migrations!("migrations");
}

/// A handle to the store; clones share one connection.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Opens the store at a path and makes it if it is not there.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")?;
        Self::with_connection(conn)
    }

    /// Opens an empty store that lives in memory only.
    pub fn open_in_memory() -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?)
    }

    fn with_connection(mut conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        embedded::migrations::runner().run(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs `f` with the connection to itself. A panic in another call does not take the store away: its transaction
    /// was rolled back, and the connection is as good as before.
    pub fn with_conn<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&Connection) -> Result<T>,
    {
        f(&self.conn.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The same with a connection that can open a transaction.
    pub fn with_conn_mut<F, T>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&mut Connection) -> Result<T>,
    {
        f(&mut self.conn.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// All rows of a statement. A row that cannot be read is an error, not a shorter list.
fn rows<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    parse: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(conn
        .prepare_cached(sql)?
        .query_map(params, parse)?
        .collect::<rusqlite::Result<_>>()?)
}

/// A list as one value for `json_each`.
fn json_list<S: AsRef<str>>(values: &[S]) -> String {
    serde_json::Value::from_iter(values.iter().map(|v| v.as_ref())).to_string()
}

/// The time now in milliseconds since 1970.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
