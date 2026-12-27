//! The way of a store from older tables to those of now.
//!
//! It is gone when a store of an older version is opened. First the store is copied into a file beside it, which stays.
//! Then, in one transaction, the rows are taken out, brought to the new form one version after the other, and put into
//! new tables made by `schema.sql`; everything that no step says it changes is compared with the copy. So the store is
//! the old one until the transaction is on the disk, and from then on the new one. What is made from the rows, such as
//! the search table, is not taken along; it is made anew when the store is there without it.

use super::snapshot::TABLES;
use super::{Database, json_list, rows, run};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The tables a program works with, and the way to them.
pub(super) struct Tables<'a> {
    pub schema: &'a str,
    /// The first version that was in use. There is no way from an older one.
    pub first: i64,
    /// One for each version after the first.
    pub steps: &'a [Step],
}

/// How the rows of one version become those of the next.
pub(super) struct Step {
    /// Works on `moved`, where each table has its columns and rows and nothing else: no key, no index, no condition.
    /// `temp.organising` has the kinds that organise others, by the settings.
    pub sql: &'static str,
    /// What is not the same afterwards, or gone: "table.column", or "table" for all of it. What is not named here is
    /// compared, and the way ends when it differs.
    pub changes: &'static [&'static str],
}

/// A change of `schema.sql` is a new step here; the version follows from it.
pub(super) const NOW: Tables = Tables {
    schema: include_str!("schema.sql"),
    first: 8,
    steps: &[
        // An index more: comments_author. The rows stay as they are.
        Step {
            sql: "",
            changes: &[],
        },
        // What organises others has no priority of its own any more.
        Step {
            sql: "UPDATE moved.items SET priority = NULL WHERE kind IN (SELECT kind FROM temp.organising)",
            changes: &["items.priority"],
        },
    ],
};

impl Tables<'_> {
    pub const fn version(&self) -> i64 {
        self.first + self.steps.len() as i64
    }
}

/// Brings a store of another version to the tables of now, or says why that cannot be; it is then as it was.
pub(super) fn bring_up(db: &Database, tables: &Tables, from: i64) -> Result<()> {
    let (conn, to) = (&db.conn, tables.version());
    ensure!(
        from <= to,
        "this store has tables of version {from}, made by a newer program; this one works with version {to}"
    );
    ensure!(
        from >= tables.first,
        "this store has tables of version {from}; this program works with version {to} and knows the way from version {} on",
        tables.first
    );
    let steps = &tables.steps[(from - tables.first) as usize..];
    let store = PathBuf::from(conn.path().context("the store is not a file")?);
    let copy = copy(conn, &store, from).context("the copy of the store before its move")?;
    conn.execute("ATTACH ?1 AS copy", [text(&copy)?])?;
    // The rows come in table by table, and an item before its place; all links are checked at the end.
    conn.execute_batch("ATTACH '' AS moved; PRAGMA foreign_keys=OFF;")?;
    db.all_or_nothing(|| {
        go(conn, tables, steps, &db.config.organising_kinds())?;
        db.check_content()
    })
    .with_context(|| {
        format!("the store stays with its tables of version {from}, because the move to version {to} failed")
    })?;
    conn.execute_batch("DETACH moved; DETACH copy; PRAGMA foreign_keys=ON;")?;
    tracing::info!(
        "The store went from tables of version {from} to version {to}; as it was before, it is in {}",
        copy.display()
    );
    Ok(())
}

/// Copies the store into a file beside it that stands alone, and checks the copy.
fn copy(conn: &Connection, store: &Path, version: i64) -> Result<PathBuf> {
    let copy = store.with_extension(format!("tables-{version}.db"));
    let part = store.with_extension(format!("tables-{version}.part"));
    // Of a move that was cut off.
    if part.exists() {
        std::fs::remove_file(&part)?;
    }
    conn.execute("VACUUM INTO ?1", [text(&part)?])?;
    std::fs::File::options()
        .write(true)
        .open(&part)?
        .sync_all()?;
    let written = Connection::open(&part)?;
    let damage: String = written.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(damage == "ok", "it is damaged: {damage}");
    check_links(&written)?;
    written.close().map_err(|(_, e)| e)?;
    std::fs::rename(&part, &copy)?;
    Ok(copy)
}

fn text(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("{} is not Unicode", path.display()))
}

fn go(conn: &Connection, tables: &Tables, steps: &[Step], organising: &[String]) -> Result<()> {
    let old = tables_of(conn, "main")?;
    for table in &old {
        same(conn, table, &columns_of(conn, "copy", table)?)?;
        run(
            conn,
            &format!("CREATE TABLE moved.{table} AS SELECT * FROM main.{table}"),
            [],
        )?;
    }
    run(
        conn,
        "CREATE TEMP TABLE organising AS SELECT value AS kind FROM json_each(?1)",
        [json_list(organising.iter().cloned())],
    )?;
    for step in steps {
        conn.execute_batch(step.sql)?;
    }
    conn.execute_batch("DROP TABLE temp.organising")?;

    let all: Vec<(String, String)> = rows(
        conn,
        "SELECT iif(type = 'view', 'VIEW', 'TABLE'), name FROM pragma_table_list
         WHERE schema = 'main' AND type <> 'shadow' AND name NOT LIKE 'sqlite_%'
         ORDER BY type = 'view' DESC",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    for (what, name) in all {
        conn.execute_batch(&format!("DROP {what} main.{name}"))?;
    }
    conn.execute_batch(tables.schema)?;
    conn.pragma_update(Some("main"), "user_version", tables.version())?;

    let new = tables_of(conn, "main")?;
    // A table that is not in an export holds only what is made from the others.
    let kept = |table: &str| TABLES.iter().any(|(kept, _)| *kept == table);
    for table in tables_of(conn, "moved")? {
        ensure!(
            new.contains(&table),
            "the new tables have no place for '{table}'"
        );
        if kept(&table) {
            let columns = columns_of(conn, "moved", &table)?.join(", ");
            let sql =
                format!("INSERT INTO main.{table} ({columns}) SELECT {columns} FROM moved.{table}");
            run(conn, &sql, []).with_context(|| format!("table '{table}'"))?;
        }
    }

    let changed = |what: &str| steps.iter().any(|step| step.changes.contains(&what));
    for table in &old {
        if changed(table) || (new.contains(table) && !kept(table)) {
            continue;
        }
        ensure!(new.contains(table), "the table '{table}' would be lost");
        let mut columns = columns_of(conn, "copy", table)?;
        columns.retain(|column| !changed(&format!("{table}.{column}")));
        let there = columns_of(conn, "main", table)?;
        if let Some(lost) = columns.iter().find(|column| !there.contains(column)) {
            bail!("the column '{lost}' of '{table}' would be lost");
        }
        same(conn, table, &columns)?;
    }
    check_links(conn)
}

/// The tables with rows of their own, without the search table and what belongs to it.
fn tables_of(conn: &Connection, schema: &str) -> Result<Vec<String>> {
    let sql = "SELECT name FROM pragma_table_list
        WHERE schema = ?1 AND type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name";
    rows(conn, sql, [schema], |row| row.get(0))
}

fn columns_of(conn: &Connection, schema: &str, table: &str) -> Result<Vec<String>> {
    let sql = "SELECT name FROM pragma_table_info(?1, ?2) ORDER BY cid";
    rows(conn, sql, [table, schema], |row| row.get(0))
}

/// Checks that a table has as many rows as in the copy, and the same in these columns.
fn same(conn: &Connection, table: &str, columns: &[String]) -> Result<()> {
    let columns = columns.join(", ");
    let count = |sql: String| -> Result<i64> { Ok(conn.query_row(&sql, [], |row| row.get(0))?) };
    let there = count(format!("SELECT COUNT(*) FROM main.{table}"))?;
    let before = count(format!("SELECT COUNT(*) FROM copy.{table}"))?;
    ensure!(
        there == before,
        "'{table}' has {there} rows and had {before}"
    );
    if columns.is_empty() {
        return Ok(());
    }
    for (one, other) in [("copy", "main"), ("main", "copy")] {
        let differ = count(format!(
            "SELECT COUNT(*) FROM (SELECT {columns} FROM {one}.{table} EXCEPT SELECT {columns} FROM {other}.{table})"
        ))?;
        ensure!(
            differ == 0,
            "{differ} rows of '{table}' are not as they were"
        );
    }
    Ok(())
}

/// Checks that every link leads to a row.
fn check_links(conn: &Connection) -> Result<()> {
    let sql = "SELECT DISTINCT \"table\" FROM pragma_foreign_key_check";
    let broken: Vec<String> = rows(conn, sql, [], |row| row.get(0))?;
    ensure!(
        broken.is_empty(),
        "there are links to nowhere in: {}",
        broken.join(", ")
    );
    Ok(())
}
