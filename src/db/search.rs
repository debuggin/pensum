//! Finding items by a question: by its words, in titles, fields and comments, and by what it means.
//!
//! The search table has a column for each field in the settings. An item has
//! one row for its title and fields and one for each comment, so that a comment costs the same however many there are.
//! The table holds nothing of its own and is made anew when the fields in the settings have changed.

use super::{Conditions, Database, Direction, ListQuery, json_list, pair, rows, run};
use crate::config::Config;
use crate::types::Item;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use std::collections::{HashMap, HashSet};

/// How much a word in the title counts, against one elsewhere.
const TITLE_COUNTS: f64 = 3.0;

/// How many items are taken from those with the words, and from those near in meaning, to be put into one order.
const DEEP: usize = 50;

/// An item counts for its place in either of the two: the first `1 / EVEN`, the next `1 / (EVEN + 1)` and so on. The
/// smaller this is, the more a first place counts against being found both ways.
const EVEN: f64 = 11.0;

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

/// Brings a comment into the table as it is now; one that was taken away goes from it.
pub(super) fn index_comment(conn: &Connection, comment: i64) -> Result<()> {
    let old = "DELETE FROM items_fts WHERE rowid = ?1 * 2 + 1";
    run(conn, old, [comment])?;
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
    let words: Vec<String> = words
        .map(|word| match is_hash(word) {
            true => format!("\"{word}\"*"),
            false => format!("\"{word}\""),
        })
        .collect();
    words.join(" OR ")
}

/// Whether a word is a hash or the beginning of one.
fn is_hash(word: &str) -> bool {
    word.len() >= 7
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.contains(|c: char| c.is_ascii_digit())
}

/// What a question names outright, as the search table takes it: the hashes in it, or all of it when it is one word.
fn named(question: &str) -> String {
    let parts: Vec<&str> = question.split_whitespace().collect();
    let hashes = question.split(|c: char| !c.is_alphanumeric());
    let hashes: Vec<String> = hashes
        .filter(|word| is_hash(word))
        .map(|word| format!("\"{word}\"*"))
        .collect();
    match (hashes.is_empty(), parts.as_slice()) {
        (true, [word]) if word.contains(char::is_alphanumeric) => {
            format!("\"{}\"", word.replace('"', " "))
        }
        _ => hashes.join(" OR "),
    }
}

/// By so much more than the next one the nearest item is like a new one when it is probably the same. Of 105 items made a
/// second time this told 26, and of 300 that rightly stand beside a near one it named 8.
const STANDS_OUT: f32 = 0.12;

/// What lies nearest to a new item.
pub struct Nearest {
    /// The nearest one that is not finished.
    pub unfinished: Option<i64>,
    /// Whether that is much nearer than the next.
    pub stands_out: bool,
    /// The nearest ones in any state.
    pub all: Vec<i64>,
}

/// Rows of the search table, each with how far it is from what was asked.
type Hits = Vec<(f64, i64)>;

fn of_near(near: &[(f32, i64)]) -> Hits {
    let hits = near
        .iter()
        .map(|(near, item)| (-f64::from(*near), item * 2));
    hits.collect()
}

impl Database {
    /// Finds items by a question, the best match first: what it names outright, then what has its words or is near to
    /// it in meaning. `near` says how near the items lie to it. Of the items only those that fit what is asked for
    /// beside it.
    pub fn search(
        &self,
        question: &str,
        near: &[(f32, i64)],
        query: &ListQuery,
        limit: usize,
    ) -> Result<Vec<Found>> {
        let wanted = self.wanted(query)?;
        let words = any_word(question);
        let deep = limit.max(DEEP);
        let of_words = self.best(self.hits(&words)?, &wanted, deep)?;
        let of_meaning = self.best(of_near(near), &wanted, deep)?;

        let mut scores: HashMap<i64, f64> = HashMap::new();
        for found in [&of_words, &of_meaning] {
            for (at, (item, _)) in found.iter().enumerate() {
                *scores.entry(*item).or_default() += 1.0 / (EVEN + at as f64);
            }
        }
        let mut order = self.best(self.ids_in(question)?, &wanted, limit)?;
        order.extend(self.best(self.hits(&named(question))?, &wanted, limit)?);
        // Of two that count the same, the one that has the words comes first.
        let mut both: Vec<(i64, i64)> = of_words.iter().chain(&of_meaning).copied().collect();
        both.sort_by(|a, b| scores[&b.0].total_cmp(&scores[&a.0]));
        order.extend(both);
        let mut seen = HashSet::new();
        order.retain(|(item, _)| seen.insert(*item));
        order.truncate(limit);

        // Where its words are in an item. What was found by its meaning may have them too, further down.
        let lines: HashMap<i64, i64> = of_words.into_iter().collect();
        let mut items = self.whole(order.iter().map(|(item, _)| *item))?;
        let mut part = self.conn.prepare_cached(
            "SELECT snippet(items_fts, -1, '', '', '...', 24) FROM items_fts
             WHERE items_fts MATCH ?1 AND rowid = ?2",
        )?;
        order
            .into_iter()
            .filter_map(|(number, line)| Some((items.remove(&number)?, line)))
            .map(|(item, line)| {
                let line = lines.get(&item.number).copied().unwrap_or(line);
                let text = match words.is_empty() {
                    true => None,
                    false => part
                        .query_row(params![words, line], |row| row.get(0))
                        .optional()?,
                };
                Ok(Found {
                    item,
                    text: text.unwrap_or_default(),
                })
            })
            .collect()
    }

    /// What lies nearest to an item that was just made, in its project and among what is of its sort: work, or what holds
    /// others. What it stands in is near to it by nature and left out.
    pub fn nearest(&self, item: i64, near: &[(f32, i64)], limit: usize) -> Result<Nearest> {
        let whole = self.whole(std::iter::once(item))?.remove(&item);
        let whole = whole.context("the item is gone")?;
        let config = self.config();
        let kinds = match config.kind(&whole.kind)?.organises() {
            true => config.organising_kinds(),
            false => config.work_kinds(),
        };
        let above = self.walk(item, Direction::Above)?;
        let above = above.iter().map(|above| Ok(self.find(&above.id)?.number));
        let mut left_out: Vec<i64> = above.collect::<Result<_>>()?;
        left_out.push(item);
        let of_states = |states: &[String], limit: usize| -> Result<Vec<i64>> {
            let mut wanted = Conditions::default();
            wanted.add("i.project = ?", Some(whole.project));
            wanted.add_any("i.kind", &kinds);
            wanted.add_any("i.state", states);
            let found = self.best(of_near(near), &wanted, limit + left_out.len())?;
            let found = found.into_iter().map(|(item, _)| item);
            let found = found.filter(|item| !left_out.contains(item));
            Ok(found.take(limit).collect())
        };
        let unfinished = of_states(&config.states.unfinished(), 2)?;
        let how_near = |item: i64| near.iter().find(|(_, other)| *other == item).map(|n| n.0);
        let stands_out = match unfinished[..] {
            [first, second] => how_near(first)
                .zip(how_near(second))
                .is_some_and(|(first, second)| first - second >= STANDS_OUT),
            _ => false,
        };
        Ok(Nearest {
            unfinished: unfinished.first().copied(),
            stands_out,
            all: of_states(&[], limit)?,
        })
    }

    /// The rows of the search table that match.
    fn hits(&self, words: &str) -> Result<Hits> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        rows(
            &self.conn,
            &format!(
                "SELECT bm25(items_fts, {TITLE_COUNTS}), rowid FROM items_fts WHERE items_fts MATCH ?1"
            ),
            [words],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    /// The items whose id stands in a question.
    fn ids_in(&self, question: &str) -> Result<Hits> {
        let parts = question.split(|c: char| !c.is_alphanumeric() && c != '-');
        rows(
            &self.conn,
            "SELECT 0.0, i.number * 2 FROM json_each(?1) JOIN items i ON i.id = value OR i.long_id = value",
            [json_list(parts)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    /// The items of these hits that fit, each once with its best row, the best first; at least as many as asked for, if
    /// there are so many.
    fn best(&self, mut hits: Hits, wanted: &Conditions, enough: usize) -> Result<Vec<(i64, i64)>> {
        // A common word is in a great many rows, of which few are shown. So it is asked only of the best whose they
        // are, and of the others when too few of those fit.
        let by_score = |a: &(f64, i64), b: &(f64, i64)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        let first = enough.saturating_mul(10).min(hits.len());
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
        let owners = self.owners_of(first, wanted)?;
        if take(first, owners) < enough && !others.is_empty() {
            let owners = self.all_owners(wanted)?;
            let mut fitting: Hits = others.to_vec();
            fitting.retain(|(_, line)| owners.contains_key(line));
            take(&mut fitting, owners);
        }
        best.truncate(enough);
        Ok(best)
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
