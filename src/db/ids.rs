//! Items by their ids. How the ids are made stands in `crate::ids`.

use super::{Database, rows};
use crate::error::{ErrorCode, ToolError};
use crate::ids::of_another_tool;
use crate::types::Item;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

/// What the ids of this store begin with.
pub(super) const LETTER: u8 = b'p';

/// How many items are named when a part of an id fits several.
const NAMED: usize = 20;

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
            let told =
                of_another_tool(id, LETTER).unwrap_or_else(|| format!("There is no item '{id}'"));
            let told = if is_memory {
                format!("{told}. find(memory=[\"{id}\"]) shows what rests on it")
            } else {
                format!("{told}. find finds an item by its words")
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
