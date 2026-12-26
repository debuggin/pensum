//! Search in the text of items: titles, fields and comments.
//!
//! The search table has a column for each field in the settings. An item has
//! one row for its title and fields and one for each comment, so that a comment costs the same however many there are.
//! The table holds nothing of its own and is made anew when the fields in the settings have changed.

use super::{Conditions, Database, ListQuery, json_list, pair, rows, run};
use crate::config::Config;
use crate::types::Item;
use anyhow::Result;
use rusqlite::{Connection, ToSql, params};
use std::collections::{HashMap, HashSet};

/// How much a word in the title counts, against one elsewhere.
const TITLE_COUNTS: f64 = 3.0;

/// How words are told apart: "boats" finds "boat".
const WORDS: &str = "tokenize = 'porter unicode61'";

/// An item that was found, with the best place in it.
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
        "DROP TABLE IF EXISTS items_fts; CREATE VIRTUAL TABLE items_fts USING fts5({}, {WORDS});",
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

/// A question as the search table takes it: any of its words. The more of them an item has, and the rarer they are, the
/// better it fits.
fn any_word(question: &str) -> String {
    let words = question.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    let words: Vec<String> = words.map(|word| format!("\"{word}\"")).collect();
    words.join(" OR ")
}

impl Database {
    /// Finds items by the words of a question in their titles, texts and comments, the best match first. Of the items
    /// only those that fit what is asked for beside it.
    pub fn search(&self, question: &str, query: &ListQuery, limit: usize) -> Result<Vec<Found>> {
        let words = any_word(question);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let wanted = self.wanted(query)?;
        let mut hits: Vec<(f64, i64)> = rows(
            &self.conn,
            &format!(
                "SELECT bm25(items_fts, {TITLE_COUNTS}), rowid FROM items_fts WHERE items_fts MATCH ?1"
            ),
            [&words],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        // A common word is in a great many rows, of which few are shown. So it is asked only of the best whose they
        // are, and of the others when too few of those fit.
        let by_score = |a: &(f64, i64), b: &(f64, i64)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let first = limit.saturating_mul(10).min(hits.len());
        if first < hits.len() {
            hits.select_nth_unstable_by(first, by_score);
        }
        let (first, others) = hits.split_at_mut(first);
        let mut best: Vec<(i64, i64)> = Vec::new();
        let mut seen = HashSet::new();
        let mut take = |hits: &mut [(f64, i64)], owners: HashMap<i64, i64>| {
            hits.sort_unstable_by(by_score);
            for (_, line) in hits {
                if let Some(item) = owners.get(line).filter(|item| seen.insert(**item)) {
                    best.push((*item, *line));
                }
            }
            best.len()
        };
        let owners = self.owners_of(first, &wanted)?;
        if take(first, owners) < limit && !others.is_empty() {
            let owners = self.all_owners(&wanted)?;
            let mut fitting: Vec<(f64, i64)> = others.to_vec();
            fitting.retain(|(_, line)| owners.contains_key(line));
            take(&mut fitting, owners);
        }
        let shown = best.iter().take(limit);
        let mut items = self.whole(shown.clone().map(|(item, _)| *item))?;
        let mut part = self.conn.prepare_cached(
            "SELECT snippet(items_fts, -1, '', '', '...', 24) FROM items_fts
             WHERE items_fts MATCH ?1 AND rowid = ?2",
        )?;
        shown
            .filter_map(|(item, line)| Some((items.remove(item)?, line)))
            .map(|(item, line)| {
                let text = part.query_row(params![words, line], |row| row.get(0))?;
                Ok(Found { item, text })
            })
            .collect()
    }

    /// Of these rows of the search table those whose items fit, each with its item.
    fn owners_of(&self, hits: &[(f64, i64)], wanted: &Conditions) -> Result<HashMap<i64, i64>> {
        let sql = format!(
            "SELECT line.value, i.number FROM json_each(?) line
             LEFT JOIN comments c ON line.value % 2 = 1 AND c.number = line.value / 2
             CROSS JOIN items i ON i.number = COALESCE(c.item, line.value / 2)
             WHERE TRUE{}",
            wanted.sql
        );
        let lines = json_list(hits.iter().map(|(_, line)| *line));
        let mut values: Vec<&dyn ToSql> = vec![&lines];
        values.extend(wanted.values.iter().map(|value| &**value));
        let owners = rows(&self.conn, &sql, values.as_slice(), pair)?;
        Ok(owners.into_iter().collect())
    }

    /// The same for all rows of the search table.
    fn all_owners(&self, wanted: &Conditions) -> Result<HashMap<i64, i64>> {
        let mut owners = HashMap::new();
        for sql in [
            format!(
                "SELECT i.number * 2, i.number FROM items i WHERE TRUE{}",
                wanted.sql
            ),
            format!(
                "SELECT c.number * 2 + 1, c.item FROM items i JOIN comments c ON c.item = i.number WHERE TRUE{}",
                wanted.sql
            ),
        ] {
            owners.extend(rows(&self.conn, &sql, wanted.values(), pair)?);
        }
        Ok(owners)
    }
}
