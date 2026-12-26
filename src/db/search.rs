//! Search in the text of items: titles, fields and comments.
//!
//! The search table has a column for each field in the settings, so that `design:word` is a question too. An item has
//! one row for its title and fields and one for each comment, so that a comment costs the same however many there are.
//! The table holds nothing of its own and is made anew when the fields in the settings have changed.

use super::items::parse_item;
use super::{Conditions, Database, json_list, rows, run};
use crate::config::Config;
use crate::types::Item;
use anyhow::Result;
use rusqlite::{Connection, params};

/// An item that was found, with the best place in it; the words are marked.
#[derive(Debug, Clone)]
pub struct Found {
    pub item: Item,
    pub text: String,
}

fn columns(config: &Config) -> Vec<&str> {
    let mut columns = vec!["title"];
    columns.extend(config.field_names());
    columns.push("comments");
    columns
}

/// Makes the search table if it is not there, or anew if the settings have other fields than it was made for.
pub(super) fn prepare(conn: &Connection, config: &Config) -> Result<()> {
    let there: Vec<String> = rows(
        conn,
        "SELECT name FROM pragma_table_info('items_fts') ORDER BY cid",
        [],
        |row| row.get(0),
    )?;
    if there == columns(config) {
        return Ok(());
    }
    conn.execute_batch(&format!(
        "DROP TABLE IF EXISTS items_fts; CREATE VIRTUAL TABLE items_fts USING fts5({});",
        quoted(config)
    ))?;
    index_all(conn, config)
}

fn quoted(config: &Config) -> String {
    let names: Vec<String> = columns(config).iter().map(|c| format!("\"{c}\"")).collect();
    names.join(", ")
}

/// The row of an item: its number doubled. A comment has the odd ones.
const OF_ITEM: &str = "i.number * 2";
const OF_COMMENT: &str = "c.number * 2 + 1";

/// The statement that brings the titles and fields of items into the table.
fn filling(config: &Config) -> String {
    let texts: String = config
        .field_names()
        .iter()
        .map(|field| {
            format!(
                "COALESCE((SELECT text FROM fields WHERE item = i.number AND field = '{field}'), ''), "
            )
        })
        .collect();
    format!(
        "INSERT INTO items_fts (rowid, {}) SELECT {OF_ITEM}, i.title, {texts} '' FROM items i",
        quoted(config)
    )
}

/// The statement that brings comments into the table.
fn filling_comments() -> String {
    format!("INSERT INTO items_fts (rowid, comments) SELECT {OF_COMMENT}, c.text FROM comments c")
}

/// Brings the title and the fields of an item into the table as they are now.
pub(super) fn index(conn: &Connection, config: &Config, item: i64) -> Result<()> {
    run(conn, "DELETE FROM items_fts WHERE rowid = ?1 * 2", [item])?;
    let sql = format!("{} WHERE i.number = ?1", filling(config));
    run(conn, &sql, [item])?;
    Ok(())
}

/// Brings a new comment into the table.
pub(super) fn index_comment(conn: &Connection, comment: i64) -> Result<()> {
    let sql = format!("{} WHERE c.number = ?1", filling_comments());
    run(conn, &sql, [comment])?;
    Ok(())
}

/// Brings everything into the empty table.
pub(super) fn index_all(conn: &Connection, config: &Config) -> Result<()> {
    run(conn, &filling(config), [])?;
    run(conn, &filling_comments(), [])?;
    Ok(())
}

impl Database {
    /// Finds items of a project by the words in them, the best match first. The query is one of SQLite's FTS5:
    /// words, "phrases", prefix*, AND, OR, NOT, and the name of a column before a word.
    pub fn search(
        &self,
        query: &str,
        project: &str,
        states: &[String],
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Found>> {
        let mut wanted = Conditions::default();
        wanted.add("i.project = ?", Some(self.project(project)?.number));
        let states = (!states.is_empty()).then(|| json_list(states.iter().cloned()));
        wanted.add("i.state IN (SELECT value FROM json_each(?))", states);
        wanted.values.insert(0, Box::new(query.to_string()));
        // Of each item the row that fits best; SQLite takes `line` from the row with the smallest score.
        let best: Vec<(Item, i64)> = rows(
            &self.conn,
            &format!(
                "WITH hits AS MATERIALIZED (
                     SELECT rowid AS line, bm25(items_fts) AS score FROM items_fts WHERE items_fts MATCH ?),
                 best AS (
                     SELECT COALESCE(c.item, line / 2) AS item, line, MIN(score) AS score
                     FROM hits LEFT JOIN comments c ON line % 2 = 1 AND c.number = line / 2 GROUP BY 1)
                 SELECT i.*, best.line AS line FROM best JOIN items_shown i ON i.number = best.item
                 WHERE TRUE{} ORDER BY best.score, i.number LIMIT {limit} OFFSET {offset}",
                wanted.sql
            ),
            wanted.values(),
            |row| Ok((parse_item(row)?, row.get("line")?)),
        )?;
        let mut marked = self.conn.prepare_cached(
            "SELECT snippet(items_fts, -1, '<mark>', '</mark>', '...', 32) FROM items_fts
             WHERE items_fts MATCH ?1 AND rowid = ?2",
        )?;
        best.into_iter()
            .map(|(item, line)| {
                let text = marked.query_row(params![query, line], |row| row.get(0))?;
                Ok(Found { item, text })
            })
            .collect()
    }
}
