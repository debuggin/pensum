//! The whole store as one JSON document, and back.

use super::{Database, SCHEMA_VERSION, graph, rows, run, search, vectors};
use crate::types::ms_to_text;
use anyhow::{Context, Result, bail};
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Every table with its order. What is made from them, the search table and the vectors, is not among them.
pub(super) const TABLES: [(&str, &str); 8] = [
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
                exported_at: ms_to_text(super::now_ms()),
                tables,
            })
        })
    }

    /// Fills an empty store: all of the snapshot comes in, or nothing. It is held to the same rules as a change:
    /// what the settings do not know, a link to nowhere, a circle and an item that lacks what the gates ask for
    /// are refused.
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
            for (table, _) in TABLES {
                let rows = snapshot.tables.get(table).into_iter().flatten();
                let named = |number: usize| format!("row {} of table '{table}'", number + 1);
                let mut places = Vec::new();
                for (number, row) in rows.enumerate() {
                    let mut row = row.clone();
                    // An item can stand in one that comes after it, so it gets its place when all are there.
                    let place = (table == "items").then(|| row.shift_remove("place"));
                    import_row(conn, table, &row).with_context(|| named(number))?;
                    places.extend(place.flatten().map(|place| (number, conn.last_insert_rowid(), place)));
                }
                for (number, item, place) in places {
                    sql_value("place", &place)
                        .and_then(|place| {
                            let sql = "UPDATE items SET place = ?2 WHERE number = ?1";
                            run(conn, sql, params![item, place])
                        })
                        .with_context(|| format!("the place in {}", named(number)))?;
                }
            }
            self.check_content()?;
            self.check_texts()?;
            if let Some(item) = graph::circle(conn)? {
                bail!("the links close a circle, at {item} or before it");
            }
            self.check_all_gates()?;
            search::index_all(conn, &self.config)?;
            vectors::prepare(conn)
        })
    }
}

impl Database {
    /// Checks that the texts are such as their fields can hold.
    fn check_texts(&self) -> Result<()> {
        let texts: Vec<(String, String, String, String)> = rows(
            &self.conn,
            "SELECT i.id, i.kind, f.field, f.text FROM fields f JOIN items i ON i.number = f.item",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        for (id, kind, name, text) in texts {
            if let Some(field) = self.config.kind(&kind)?.fields.get(&name) {
                field.check(&name, &text).context(id)?;
            }
        }
        Ok(())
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
        values.push(sql_value(column, value)?);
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

fn sql_value(column: &str, value: &Value) -> Result<SqlValue> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Number(n) => match n.as_i64() {
            Some(n) => SqlValue::Integer(n),
            None => bail!("'{column}' is {n}, not a whole number"),
        },
        other => bail!("'{column}' is {other}, neither text nor number"),
    })
}
