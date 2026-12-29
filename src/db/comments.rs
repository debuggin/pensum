//! Comments: what is said about an item. They can be changed and taken away; what they were stays in the history.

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
        // The number of one that was taken away is not given again in its item, or its name would mean another.
        let gone = rows(
            self.conn,
            "SELECT what FROM history WHERE item = ?1",
            [item],
            |row| row.get::<_, String>(0),
        )?;
        let gone = gone.iter().filter_map(|what| Comment::number_in(what));
        run(
            self.conn,
            "INSERT INTO comments (number, item, author, at, text)
             SELECT MAX(COALESCE(MAX(number), 0), ?1) + 1, ?2, ?3, ?4, ?5 FROM comments",
            params![gone.max().unwrap_or(0), item, self.author, self.at, text],
        )?;
        search::index_comment(self.conn, self.conn.last_insert_rowid())
    }

    /// Gives a comment another text. Who wrote it and when stays.
    pub(super) fn set_comment(&self, item: i64, comment: &Comment, text: &str) -> Result<()> {
        if comment.text == text {
            return Ok(());
        }
        let name = comment.name();
        if text.trim().is_empty() {
            let why = format!("nothing would be left of {name}. remove=[\"{name}\"] takes it away");
            return Err(ToolError::invalid_value("new", why).into());
        }
        run(
            self.conn,
            "UPDATE comments SET text = ?2 WHERE number = ?1",
            params![comment.number, text],
        )?;
        self.record(item, &name, Some(&comment.text), Some(text))?;
        search::index_comment(self.conn, comment.number)
    }

    /// Takes a comment away.
    pub(super) fn remove_comment(&self, item: i64, comment: &Comment) -> Result<()> {
        let name = comment.name();
        // That it was written, by whom and when, goes to the history too. So the one who wrote it still hears what is
        // answered to it, and not once more what it had answered.
        let written = Change {
            author: authors::number_of(self.conn, &comment.author)?,
            at: comment.at,
            reason: None,
            ..*self
        };
        written.record(item, &name, None, None)?;
        self.record(item, &name, Some(&comment.text), None)?;
        run(
            self.conn,
            "DELETE FROM comments WHERE number = ?1",
            [comment.number],
        )?;
        search::index_comment(self.conn, comment.number)
    }
}

impl Database {
    /// The comments of an item, the oldest first.
    pub fn comments(&self, item: i64) -> Result<Vec<Comment>> {
        rows(
            &self.conn,
            &format!(
                "SELECT c.number, c.at, c.text, {} FROM comments c JOIN authors a ON a.number = c.author
                 WHERE c.item = ?1 ORDER BY c.number",
                authors::COLUMNS
            ),
            [item],
            |row| {
                Ok(Comment {
                    number: row.get(0)?,
                    at: row.get(1)?,
                    text: row.get(2)?,
                    author: authors::parse(row, 3)?,
                })
            },
        )
    }
}
