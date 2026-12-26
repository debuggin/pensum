//! The whole store as one JSON document, and back.

use super::{Database, SCHEMA_VERSION, graph, rows, search};
use crate::types::ms_to_iso;
use anyhow::{Context, Result, bail};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Every table with its order. The search table follows by itself.
const TABLES: [(&str, &str); 8] = [
    ("authors", "number"),
    ("projects", "number"),
    ("items", "number"),
    ("fields", "item, field"),
    ("needs", "item, needs"),
    ("memories", "number"),
    ("comments", "number"),
    ("history", "number"),
];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema_version: i64,
    pub exported_at: String,
    /// The rows of each table, each with the names of its columns.
    pub tables: BTreeMap<String, Vec<Map<String, Value>>>,
}

impl Snapshot {
    /// How many rows each table has.
    pub fn counts(&self) -> BTreeMap<&str, usize> {
        self.tables
            .iter()
            .map(|(name, rows)| (name.as_str(), rows.len()))
            .collect()
    }
}

impl Database {
    /// Everything in the store, as it is at one moment.
    pub fn export(&self) -> Result<Snapshot> {
        self.all_or_nothing(|| {
            let mut tables = BTreeMap::new();
            for (table, order) in TABLES {
                tables.insert(table.to_string(), export_table(&self.conn, table, order)?);
            }
            Ok(Snapshot {
                schema_version: SCHEMA_VERSION,
                exported_at: ms_to_iso(super::now_ms()),
                tables,
            })
        })
    }

    /// Fills an empty store: all of the snapshot comes in, or nothing. It is held to the same rules as a change:
    /// what the settings do not know, a link to nowhere and a circle are refused.
    pub fn import(&self, snapshot: &Snapshot) -> Result<()> {
        if snapshot.schema_version != SCHEMA_VERSION {
            bail!(
                "the export has tables of version {}; this program works with version {SCHEMA_VERSION}",
                snapshot.schema_version
            );
        }
        for table in snapshot.tables.keys() {
            if !TABLES.iter().any(|(known, _)| known == table) {
                bail!("the export has a table '{table}' that this store does not have");
            }
        }
        let conn = &self.conn;
        self.all_or_nothing(|| {
            for (table, _) in TABLES {
                let used: bool = conn.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table})"),
                    [],
                    |row| row.get(0),
                )?;
                if used {
                    bail!("the store is not empty: there is something in '{table}'. Import into a new one.");
                }
            }
            // An item can stand in one that comes after it, so the links are checked when all rows are there.
            conn.execute_batch("PRAGMA defer_foreign_keys = ON")?;
            for (table, _) in TABLES {
                for (number, row) in snapshot.tables.get(table).into_iter().flatten().enumerate() {
                    import_row(conn, table, row)
                        .with_context(|| format!("row {} of table '{table}'", number + 1))?;
                }
            }
            let nowhere: Vec<String> =
                rows(conn, "SELECT \"table\" FROM pragma_foreign_key_check", [], |row| row.get(0))?;
            if let Some(table) = nowhere.first() {
                bail!("a row of table '{table}' names one that is not there");
            }
            self.check_content()?;
            if let Some(item) = graph::circle(conn)? {
                bail!("the links close a circle, at {item} or before it");
            }
            search::index_all(conn, &self.config)
        })
    }
}

fn export_table(conn: &Connection, table: &str, order: &str) -> Result<Vec<Map<String, Value>>> {
    let sql = format!("SELECT * FROM {table} ORDER BY {order}");
    let columns: Vec<String> = conn
        .prepare(&sql)?
        .column_names()
        .into_iter()
        .map(String::from)
        .collect();
    rows(conn, &sql, [], |row| {
        let mut fields = Map::new();
        for (i, column) in columns.iter().enumerate() {
            let value = match row.get_ref(i)? {
                ValueRef::Null => continue,
                ValueRef::Integer(n) => n.into(),
                ValueRef::Real(n) => n.into(),
                text => text.as_str()?.into(),
            };
            fields.insert(column.clone(), value);
        }
        Ok(fields)
    })
}

fn import_row(conn: &Connection, table: &str, row: &Map<String, Value>) -> Result<()> {
    let known: Vec<String> = rows(
        conn,
        "SELECT name FROM pragma_table_info(?1)",
        [table],
        |r| r.get(0),
    )?;
    let mut values = Vec::with_capacity(row.len());
    for (column, value) in row {
        if !known.contains(column) {
            bail!("there is no column '{column}'");
        }
        values.push(match value {
            Value::Null => SqlValue::Null,
            Value::String(s) => SqlValue::Text(s.clone()),
            Value::Number(n) => match n.as_i64() {
                Some(n) => SqlValue::Integer(n),
                None => bail!("'{column}' is {n}, not a whole number"),
            },
            other => bail!("'{column}' is {other}, neither text nor number"),
        });
    }
    let columns: Vec<&str> = row.keys().map(String::as_str).collect();
    let marks = vec!["?"; columns.len()].join(", ");
    conn.prepare_cached(&format!(
        "INSERT INTO {table} ({}) VALUES ({marks})",
        columns.join(", ")
    ))?
    .execute(params_from_iter(values))?;
    Ok(())
}
