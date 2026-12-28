//! The store: one SQLite database.

mod authors;
mod comments;
mod gates;
mod graph;
mod history;
mod ids;
mod items;
mod links;
mod list;
mod memories;
mod mine;
mod moves;
mod projects;
mod search;
mod snapshot;
#[cfg(test)]
mod tests;
mod vectors;

pub use graph::Direction;
pub use items::{ItemChange, NewItem, Updated};
pub use list::{ALL, ListQuery, Listed, Page, Start};
pub use mine::Lying;
pub use projects::ProjectView;
pub use search::Found;
pub use snapshot::Snapshot;

use crate::config::{Config, a};
use crate::types::Author;
use anyhow::{Context, Result, bail};
use moves::Tables;
use rusqlite::{Connection, OpenFlags, Params, Row, ToSql};
use std::path::Path;
use std::sync::Arc;

/// The version of the tables in `schema.sql`. A store of an older one is brought to it when it is opened; a newer one is
/// refused.
pub const SCHEMA_VERSION: i64 = moves::NOW.version();

/// How many prepared statements a connection keeps: all that the tools ask, each prepared once.
const KEPT: usize = 128;

/// After how many steps of a statement it is looked whether somebody still waits for the answer. These take about a
/// tenth of a millisecond.
const STEPS: i32 = 10_000;

/// One connection to the store, with the settings that say what is in it.
pub struct Database {
    conn: Connection,
    config: Arc<Config>,
}

/// A change under way: who makes it, when and why. All of it is made, or nothing.
#[derive(Clone, Copy)]
struct Change<'a> {
    conn: &'a Connection,
    config: &'a Config,
    author: i64,
    at: i64,
    reason: Option<&'a str>,
}

impl Database {
    /// Opens the store at a path and makes it if it is not there.
    pub fn open(path: &Path, config: Arc<Config>) -> Result<Self> {
        Self::open_with(Connection::open(path)?, config, &moves::NOW)
    }

    fn open_with(conn: Connection, config: Arc<Config>, tables: &Tables) -> Result<Self> {
        // Readers and the writer then do not wait for each other. A change is on the disk when it is committed.
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        Self::prepare(conn, config, tables)
    }

    /// Opens a store that is there already, only to read from it.
    pub fn open_to_read(path: &Path, config: Arc<Config>) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self::with(conn, config))
    }

    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, e)| e.into())
    }

    /// Opens an empty store that lives in memory only.
    pub fn open_in_memory(config: Arc<Config>) -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?, config, &moves::NOW)
    }

    fn with(conn: Connection, config: Arc<Config>) -> Self {
        conn.set_prepared_statement_cache_capacity(KEPT);
        Self { conn, config }
    }

    /// Makes the tables if there are none, brings them up if they are older, and checks that what is in them goes with
    /// the settings.
    fn prepare(conn: Connection, config: Arc<Config>, tables: &Tables) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let empty: bool = conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)",
            [],
            |row| row.get(0),
        )?;
        if empty {
            conn.execute_batch(&format!(
                "BEGIN; {} PRAGMA user_version = {}; COMMIT;",
                tables.schema,
                tables.version()
            ))?;
        }
        let db = Self::with(conn, config);
        if !empty && version != tables.version() {
            moves::bring_up(&db, tables, version)?;
        }
        db.all_or_nothing(|| {
            db.check_content()?;
            search::prepare(&db.conn, &db.config)?;
            vectors::prepare(&db.conn)
        })?;
        Ok(db)
    }

    /// Checks that the settings know every kind, state, priority, field and place there is in the store.
    fn check_content(&self) -> Result<()> {
        let config = &self.config;
        let pairs = |sql: &str| -> Result<Vec<(String, String)>> {
            rows(&self.conn, sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
        };
        let context = "the store does not go with the settings";
        for (kind, state) in pairs("SELECT DISTINCT kind, state FROM items")? {
            config.kind(&kind).context(context)?;
            if !config.states.ways.contains_key(&state) {
                bail!("{context}: it has items in the state '{state}', which is not defined");
            }
        }
        for (kind, field) in pairs(
            "SELECT DISTINCT i.kind, f.field FROM fields f JOIN items i ON i.number = f.item",
        )? {
            if !config.kind(&kind)?.fields.contains_key(&field) {
                bail!(
                    "{context}: it has texts in '{field}' of {}, which is not defined",
                    a(&kind)
                );
            }
        }
        for (kind, place) in pairs(
            "SELECT DISTINCT i.kind, COALESCE(p.kind, '') FROM items i LEFT JOIN items p ON p.number = i.place",
        )? {
            let fits = match place.as_str() {
                "" => config.kind(&kind)?.organises(),
                place => config.kind(place)?.holds.contains(&kind),
            };
            if !fits {
                let place = if place.is_empty() { "project" } else { &place };
                bail!(
                    "{context}: {} stands in {}, which cannot hold it",
                    a(&kind),
                    a(place)
                );
            }
        }
        let levels: Vec<(String, Option<i64>)> = rows(
            &self.conn,
            "SELECT DISTINCT kind, priority FROM items",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        for (kind, level) in levels {
            match (config.kind(&kind)?.organises(), level) {
                (true, None) => {}
                (true, Some(level)) => bail!(
                    "{context}: it has {} of priority {level}, which has none of its own",
                    a(&kind)
                ),
                (false, None) => bail!("{context}: it has {} without a priority", a(&kind)),
                (false, Some(level)) if !config.priorities.contains_key(&level) => {
                    bail!("{context}: it has items of priority {level}, which is not defined")
                }
                (false, Some(_)) => {}
            }
        }
        Ok(())
    }

    /// The states of what is not finished, as a list for `json_each`.
    fn unfinished_states(&self) -> String {
        let states = &self.config.states;
        let names = states.names().into_iter();
        json_list(names.filter(|state| !states.is_finished(state)))
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Runs `f` as one part of what is under way: all of what it does stays, or nothing when it fails. By itself it
    /// is a change of its own, on the disk when this returns.
    pub(crate) fn all_or_nothing<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        // Dropped without a commit, also when `f` panics, it takes back what was done.
        let part = Part::begin(&self.conn)?;
        let result = f()?;
        part.keep()?;
        Ok(result)
    }

    /// Whether a transaction is under way. SQLite ends it by itself when the disk is full or fails.
    pub(crate) fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    pub(crate) fn begin(&self) -> Result<()> {
        run(&self.conn, "BEGIN IMMEDIATE", [])?;
        Ok(())
    }

    pub(crate) fn commit(&self) -> Result<()> {
        run(&self.conn, "COMMIT", [])?;
        Ok(())
    }

    pub(crate) fn roll_back(&self) -> Result<()> {
        run(&self.conn, "ROLLBACK", [])?;
        Ok(())
    }

    fn change<T>(
        &self,
        author: &Author,
        reason: Option<&str>,
        f: impl FnOnce(&Change) -> Result<T>,
    ) -> Result<T> {
        self.all_or_nothing(|| {
            f(&Change {
                conn: &self.conn,
                config: &self.config,
                author: authors::number_of(&self.conn, author)?,
                at: now_ms(),
                reason,
            })
        })
    }

    /// Lets `f` read the store as it is at one moment, whatever others change meanwhile. It ends early when nobody
    /// waits for the answer any more.
    pub fn at_one_moment<T>(
        &self,
        nobody_waits: impl FnMut() -> bool + Send + 'static,
        f: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        self.conn.progress_handler(STEPS, Some(nobody_waits));
        let _moment = self.conn.unchecked_transaction()?;
        f(self)
    }
}

/// A part of a transaction that can be taken back by itself.
struct Part<'a> {
    conn: &'a Connection,
    kept: bool,
}

impl<'a> Part<'a> {
    fn begin(conn: &'a Connection) -> Result<Self> {
        run(conn, "SAVEPOINT part", [])?;
        Ok(Self { conn, kept: false })
    }

    fn keep(mut self) -> Result<()> {
        run(self.conn, "RELEASE part", [])?;
        self.kept = true;
        Ok(())
    }
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        // Without a transaction SQLite has taken back everything already.
        if !self.kept && !self.conn.is_autocommit() {
            let undone = self.conn.execute_batch("ROLLBACK TO part; RELEASE part");
            if let Err(e) = undone {
                tracing::error!(error = %e, "A change that failed could not be taken back");
            }
        }
    }
}

/// The conditions of a question that were given, with their values.
#[derive(Default)]
struct Conditions {
    sql: String,
    values: Vec<Box<dyn ToSql>>,
}

impl Conditions {
    /// Adds a condition with one `?` if there is a value for it.
    fn add(&mut self, condition: &str, value: Option<impl ToSql + 'static>) {
        if let Some(value) = value {
            self.always(condition);
            self.values.push(Box::new(value));
        }
    }

    /// Adds that a column has one of these values, unless there are none. One value alone is asked for as such: an index
    /// then gives the rows in the order of its next column.
    fn add_any<T>(&mut self, column: &str, values: &[T])
    where
        T: ToSql + Clone + Into<serde_json::Value> + 'static,
    {
        match values {
            [] => {}
            [value] => self.add(&format!("{column} = ?"), Some(value.clone())),
            several => self.add(
                &format!("{column} IN (SELECT value FROM json_each(?))"),
                Some(json_list(several.iter().cloned())),
            ),
        }
    }

    fn always(&mut self, condition: &str) {
        self.sql.push_str(" AND ");
        self.sql.push_str(condition);
    }

    fn values(&self) -> impl Params {
        rusqlite::params_from_iter(self.values.iter())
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

/// A row of two numbers.
fn pair(row: &Row) -> rusqlite::Result<(i64, i64)> {
    Ok((row.get(0)?, row.get(1)?))
}

/// Runs a statement and returns how many rows it changed.
fn run(conn: &Connection, sql: &str, params: impl Params) -> Result<usize> {
    Ok(conn.prepare_cached(sql)?.execute(params)?)
}

/// A list as one value for `json_each`.
fn json_list<T: Into<serde_json::Value>>(values: impl IntoIterator<Item = T>) -> String {
    serde_json::Value::from_iter(values).to_string()
}

/// The time now in milliseconds since 1970.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
