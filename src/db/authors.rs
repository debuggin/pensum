//! Who made a change.

use super::Database;
use crate::types::Author;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

/// The columns of an author, for `parse`.
pub(super) const COLUMNS: &str = "a.person, a.runner, a.model, a.conversation";

/// Whose changes are asked for. What is not given may be anything.
#[derive(Debug, Default, Clone)]
pub struct AuthorFilter {
    pub person: Option<String>,
    pub runner: Option<String>,
    pub model: Option<String>,
    pub conversation: Option<String>,
}

impl AuthorFilter {
    pub fn is_empty(&self) -> bool {
        [&self.person, &self.runner, &self.model, &self.conversation]
            .iter()
            .all(|part| part.is_none())
    }
}

/// The author that begins at this column of a row.
pub(super) fn parse(row: &Row, first: usize) -> rusqlite::Result<Author> {
    let person: String = row.get(first)?;
    Ok(if person.is_empty() {
        Author::Agent {
            runner: row.get(first + 1)?,
            model: row.get(first + 2)?,
            conversation: row.get(first + 3)?,
        }
    } else {
        Author::Person { person }
    })
}

/// The number an author has in the store; it gets one with its first change.
pub(super) fn number_of(conn: &Connection, author: &Author) -> Result<i64> {
    let [person, runner, model, conversation] = match author {
        Author::Agent {
            runner,
            model,
            conversation,
        } => ["", runner, model, conversation],
        Author::Person { person } => [person, "", "", ""],
    };
    let known = conn
        .prepare_cached(
            "SELECT number FROM authors WHERE conversation = ?1 AND model = ?2 AND runner = ?3 AND person = ?4",
        )?
        .query_row(params![conversation, model, runner, person], |row| row.get(0))
        .optional()?;
    if let Some(number) = known {
        return Ok(number);
    }
    super::run(
        conn,
        "INSERT INTO authors (conversation, model, runner, person) VALUES (?1, ?2, ?3, ?4)",
        params![conversation, model, runner, person],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Adds that `column` is one of the authors asked for, unless anybody will do.
pub(super) fn only(
    conn: &Connection,
    filter: &AuthorFilter,
    column: &str,
    asked: &mut super::Conditions,
) -> Result<()> {
    if filter.is_empty() {
        return Ok(());
    }
    let mut wanted = super::Conditions::default();
    wanted.add("conversation = ?", filter.conversation.clone());
    wanted.add("model = ?", filter.model.clone());
    wanted.add("runner = ?", filter.runner.clone());
    wanted.add("person = ?", filter.person.clone());
    let sql = format!("SELECT number FROM authors WHERE TRUE{}", wanted.sql);
    let numbers: Vec<i64> = super::rows(conn, &sql, wanted.values(), |row| row.get(0))?;
    match numbers.as_slice() {
        [] => asked.always("FALSE"),
        some => asked.add_any(column, some),
    }
    Ok(())
}

impl Database {
    pub fn author(&self, number: i64) -> Result<Author> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM authors a WHERE a.number = ?1"
            ))?
            .query_row([number], |row| parse(row, 0))?)
    }
}
