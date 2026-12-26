//! The store: one SQLite database.

pub mod agents;
pub mod attachments;
pub mod deps;
pub mod history;
pub mod search;
pub mod snapshot;
pub mod tasks;

use anyhow::Result;
use anyhow::bail;
use rusqlite::{Connection, OpenFlags, Params, Row};
use std::path::Path;

/// The version of the tables in `schema.sql`. A store of another version is refused.
pub const SCHEMA_VERSION: i64 = 2;

/// One connection to the store.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens the store at a path and makes it if it is not there.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        // Readers and the writer then do not wait for each other. A change is on the disk when it is committed.
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        Self::with_connection(conn)
    }

    /// Opens a store that is there already, only to read from it.
    pub fn open_to_read<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { conn })
    }

    /// Opens an empty store that lives in memory only.
    pub fn open_in_memory() -> Result<Self> {
        Self::with_connection(Connection::open_in_memory()?)
    }

    fn with_connection(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let empty: bool = conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)",
            [],
            |row| row.get(0),
        )?;
        if empty {
            conn.execute_batch(&format!(
                "BEGIN; {} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;",
                include_str!("schema.sql")
            ))?;
        } else if version != SCHEMA_VERSION {
            bail!(
                "this store has tables of version {version}; this program works with version {SCHEMA_VERSION}"
            );
        }
        Ok(Self { conn })
    }

    fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&self.conn)
    }

    /// Makes a change: all of what `f` does, or nothing when it fails. A change inside another is part of that one.
    pub(crate) fn change<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f(&self.conn);
        }
        let tx = self.conn.unchecked_transaction()?;
        let result = f(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    /// Lets `f` read the store as it is at one moment, whatever others change meanwhile.
    pub fn at_one_moment<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let _moment = self.conn.unchecked_transaction()?;
        f(self)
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
