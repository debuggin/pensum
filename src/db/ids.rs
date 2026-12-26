//! The ids of items. The store makes them; both are drawn at random and say nothing about the item.

use super::{Database, rows};
use crate::error::{ErrorCode, ToolError};
use crate::types::Item;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

/// The signs of a short id: no vowels, so that no words arise, and none that look alike.
const SIGNS: &[u8] = b"23456789bcdfghjkmnpqrstvwxyz";

/// How many of them a short id has after the prefix of its project.
const LENGTH: usize = 5;

/// How many items are named when a part of an id fits several.
const NAMED: usize = 20;

/// A new short id and a new long one.
pub(super) fn new_ids(conn: &Connection, prefix: &str) -> Result<(String, String)> {
    let draw = |length: usize| -> Result<Vec<u8>> {
        Ok(conn
            .prepare_cached("SELECT randomblob(?1)")?
            .query_row([length], |row| row.get(0))?)
    };
    let short = unused(conn, "id", || Ok(short_id(prefix, &draw(LENGTH)?)))?;
    let long = unused(conn, "long_id", || {
        Ok(draw(16)?.iter().map(|b| format!("{b:02x}")).collect())
    })?;
    Ok((short, long))
}

fn short_id(prefix: &str, drawn: &[u8]) -> String {
    let signs = drawn
        .iter()
        .map(|b| SIGNS[*b as usize % SIGNS.len()] as char);
    format!("{prefix}-{}", signs.collect::<String>())
}

/// Draws until an id comes that no item has. Items are never deleted, so it was never used either; and only one change
/// is made at a time, so nobody else takes it before this one is made.
fn unused(
    conn: &Connection,
    column: &str,
    mut draw: impl FnMut() -> Result<String>,
) -> Result<String> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM items WHERE {column} = ?1)");
    loop {
        let id = draw()?;
        let used: bool = conn
            .prepare_cached(&sql)?
            .query_row([&id], |row| row.get(0))?;
        if !used {
            return Ok(id);
        }
    }
}

/// The item with this short or long id, or the only one whose short id has this in it.
pub(super) fn find(conn: &Connection, id: &str) -> Result<Item> {
    let exact = conn
        .prepare_cached("SELECT * FROM items_shown WHERE id = ?1 OR long_id = ?1")?
        .query_row([id], super::items::parse_item)
        .optional()?;
    if let Some(item) = exact {
        return Ok(item);
    }
    let mut fitting = if id.is_empty() {
        Vec::new()
    } else {
        rows(
            conn,
            "SELECT * FROM items_shown WHERE instr(id, ?1) > 0 ORDER BY number",
            [id],
            super::items::parse_item,
        )?
    };
    match fitting.len() {
        0 => {
            let is_memory: bool = conn
                .prepare_cached("SELECT EXISTS(SELECT 1 FROM memories WHERE memory = ?1)")?
                .query_row([id], |row| row.get(0))?;
            let told = if is_memory {
                format!(
                    "'{id}' is a memory: its text stands in the memory store, not here. \
                     find(memory=[\"{id}\"]) shows what rests on it"
                )
            } else {
                format!("There is no item '{id}'. find finds one by its words")
            };
            Err(ToolError::new(ErrorCode::NotFound, told).into())
        }
        1 => Ok(fitting.remove(0)),
        several => {
            let named: Vec<String> = fitting
                .iter()
                .take(NAMED)
                .map(|item| format!("{} ({})", item.id, item.title))
                .collect();
            let more = match several - named.len() {
                0 => String::new(),
                more => format!(", and {more} more"),
            };
            Err(ToolError::new(
                ErrorCode::SeveralFit,
                format!("'{id}' fits {several} items: {}{more}", named.join(", ")),
            )
            .into())
        }
    }
}

impl Database {
    /// The item with this short or long id, or the only one whose short id has this in it.
    pub fn find(&self, id: &str) -> Result<Item> {
        find(&self.conn, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db::{Database, NewItem};
    use crate::types::Author;
    use std::sync::Arc;

    fn agent() -> Author {
        Author::Agent {
            runner: "r".into(),
            model: "m".into(),
            conversation: "c".into(),
        }
    }

    fn epic(title: &str) -> NewItem {
        NewItem {
            kind: "epic".into(),
            title: title.into(),
            priority: Some(2),
            place: Some("Alpha".into()),
            memories: vec!["m".into()],
            fields: vec![("purpose".into(), "p".into())],
            ..Default::default()
        }
    }

    fn store_with_one() -> (Database, Item) {
        let db = Database::open_in_memory(Arc::new(Config::default())).unwrap();
        db.create_project(&agent(), "Alpha", "al", &[]).unwrap();
        let first = db.create(&agent(), epic("first")).unwrap().item;
        (db, first)
    }

    /// Draws `taken` twice and then another one.
    fn clash(conn: &Connection, taken: &str) -> (String, usize) {
        let mut drawn = 0;
        let id = unused(conn, "id", || {
            drawn += 1;
            Ok(if drawn < 3 {
                taken.into()
            } else {
                "al-other".into()
            })
        })
        .unwrap();
        (id, drawn)
    }

    #[test]
    fn a_clash_gives_another_id_and_loses_nothing() {
        let (db, first) = store_with_one();
        assert_eq!(clash(&db.conn, &first.id), ("al-other".to_string(), 3));
        assert_eq!(db.find(&first.id).unwrap().title, "first");
    }

    #[test]
    fn an_imported_id_is_not_given_again() {
        let (db, first) = store_with_one();
        let other = Database::open_in_memory(Arc::new(Config::default())).unwrap();
        other.import(&db.export().unwrap()).unwrap();
        assert_eq!(clash(&other.conn, &first.id), ("al-other".to_string(), 3));
    }

    #[test]
    fn a_short_id_has_the_prefix_and_five_signs() {
        assert_eq!(short_id("al", &[0, 27, 28, 255, 8]), "al-2z25b");
    }
}
