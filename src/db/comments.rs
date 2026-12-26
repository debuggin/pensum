//! Comments: what is said about an item.

use super::authors;
use super::{Change, Database, rows, run, search};
use crate::error::ToolError;
use crate::types::Comment;
use anyhow::Result;
use rusqlite::params;

impl Change<'_> {
    pub(super) fn comment(&self, item: i64, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            return Err(ToolError::invalid_value("text", "the comment is empty").into());
        }
        run(
            self.conn,
            "INSERT INTO comments (item, author, at, text) VALUES (?1, ?2, ?3, ?4)",
            params![item, self.author, self.at, text],
        )?;
        search::index_comment(self.conn, self.conn.last_insert_rowid())
    }
}

impl Database {
    /// The comments of an item, the oldest first.
    pub fn comments(&self, item: i64) -> Result<Vec<Comment>> {
        rows(
            &self.conn,
            &format!(
                "SELECT c.at, c.text, {} FROM comments c JOIN authors a ON a.number = c.author
                 WHERE c.item = ?1 ORDER BY c.number",
                authors::COLUMNS
            ),
            [item],
            |row| {
                Ok(Comment {
                    at: row.get(0)?,
                    text: row.get(1)?,
                    author: authors::parse(row, 2)?,
                })
            },
        )
    }
}
