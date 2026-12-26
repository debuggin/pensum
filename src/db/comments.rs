//! Comments, questions and answers, and what one author has done.

use super::authors::{self, AuthorFilter};
use super::{Conditions, Database, ids, rows, run, search};
use crate::error::ToolError;
use crate::types::{Author, Comment, Item};
use anyhow::Result;
use rusqlite::{Row, params};

#[derive(Debug, Default)]
pub struct NewComment {
    pub item: String,
    pub text: String,
    /// Whether it asks something and waits for an answer.
    pub question: bool,
    /// The number of the question it answers.
    pub answers: Option<i64>,
}

/// What some authors hold, have said, and still wait to be told.
#[derive(Debug)]
pub struct Activity {
    pub claims: Vec<Item>,
    /// The newest first.
    pub comments: Vec<Comment>,
    pub unanswered: Vec<Comment>,
}

fn parse(row: &Row) -> rusqlite::Result<Comment> {
    Ok(Comment {
        number: row.get(0)?,
        item: row.get(1)?,
        at: row.get(2)?,
        text: row.get(3)?,
        question: row.get(4)?,
        answers: row.get(5)?,
        author: authors::parse(row, 6)?,
    })
}

impl Database {
    pub fn comment(&self, author: &Author, new: NewComment) -> Result<Comment> {
        self.change(author, None, |change| {
            let item = ids::find(change.conn, &new.item)?;
            if new.text.trim().is_empty() {
                return Err(ToolError::invalid_value("text", "the comment is empty").into());
            }
            if let Some(number) = new.answers {
                let asked: Vec<bool> = rows(
                    change.conn,
                    "SELECT question FROM comments WHERE number = ?1 AND item = ?2",
                    [number, item.number],
                    |row| row.get(0),
                )?;
                if asked != [true] {
                    return Err(ToolError::invalid_value(
                        "answers",
                        format!("{} has no question {number}", item.id),
                    )
                    .into());
                }
            }
            run(
                change.conn,
                "INSERT INTO comments (item, author, at, text, question, answers) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item.number, change.author, change.at, new.text, new.question, new.answers],
            )?;
            let number = change.conn.last_insert_rowid();
            search::index_comment(change.conn, number)?;
            Ok(Comment {
                number,
                item: item.id,
                at: change.at,
                author: author.clone(),
                text: new.text,
                question: new.question,
                answers: new.answers,
            })
        })
    }

    /// The comments of an item, the oldest first.
    pub fn comments(&self, item: i64) -> Result<Vec<Comment>> {
        let mut wanted = Conditions::default();
        wanted.add("c.item = ?", Some(item));
        self.comments_where(&wanted, "c.number")
    }

    fn comments_where(&self, wanted: &Conditions, order: &str) -> Result<Vec<Comment>> {
        rows(
            &self.conn,
            &format!(
                "SELECT c.number, i.id, c.at, c.text, c.question, c.answers, {}
                 FROM comments c JOIN items i ON i.number = c.item JOIN authors a ON a.number = c.author
                 WHERE TRUE{} ORDER BY {order}",
                authors::COLUMNS,
                wanted.sql
            ),
            wanted.values(),
            parse,
        )
    }

    /// What these authors hold, their newest comments, and their questions that nobody has answered yet.
    pub fn activity(&self, filter: &AuthorFilter, limit: i64) -> Result<Activity> {
        let mut holding = Conditions::default();
        holding.always("i.holder IS NOT NULL");
        authors::only(&self.conn, filter, "i.holder", &mut holding)?;
        let mut said = Conditions::default();
        // The numbers alone first: they stand in the index, the texts do not.
        authors::only(&self.conn, filter, "author", &mut said)?;
        said.sql = format!(
            " AND c.number IN (SELECT number FROM comments WHERE TRUE{} ORDER BY number DESC LIMIT {limit})",
            said.sql
        );
        let mut asked = Conditions::default();
        asked.always(
            "c.question = 1 AND NOT EXISTS(SELECT 1 FROM comments r WHERE r.answers = c.number)",
        );
        authors::only(&self.conn, filter, "c.author", &mut asked)?;
        Ok(Activity {
            claims: rows(
                &self.conn,
                &format!(
                    "SELECT i.* FROM items_shown i WHERE TRUE{} ORDER BY i.number",
                    holding.sql
                ),
                holding.values(),
                super::items::parse_item,
            )?,
            comments: self.comments_where(&said, "c.number DESC")?,
            unanswered: self.comments_where(&asked, "c.number")?,
        })
    }
}
