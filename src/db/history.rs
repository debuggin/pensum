//! The history: every change of an item or a project, with who made it, when and why.

use super::authors;
use super::{Change, Database, rows, run};
use crate::types::Event;
use anyhow::Result;
use rusqlite::params;

impl Change<'_> {
    /// Keeps what was changed in an item.
    pub(super) fn record(
        &self,
        item: i64,
        what: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<()> {
        self.write(Some(item), None, what, old, new)
    }

    /// Keeps what was changed in a project.
    pub(super) fn record_project(
        &self,
        project: i64,
        what: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<()> {
        self.write(None, Some(project), what, old, new)
    }

    fn write(
        &self,
        item: Option<i64>,
        project: Option<i64>,
        what: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<()> {
        run(
            self.conn,
            "INSERT INTO history (item, project, author, at, what, old, new, reason)
             VALUES (?1, COALESCE(?2, (SELECT project FROM items WHERE number = ?1)), ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                item,
                project,
                self.author,
                self.at,
                what,
                old,
                new,
                self.reason
            ],
        )?;
        Ok(())
    }
}

impl Database {
    /// The changes of an item, the oldest first.
    pub fn history(&self, item: i64) -> Result<Vec<Event>> {
        rows(
            &self.conn,
            &format!(
                "SELECT h.at, h.what, h.old, h.new, h.reason, {}
                 FROM history h JOIN authors a ON a.number = h.author WHERE h.item = ?1 ORDER BY h.number",
                authors::COLUMNS
            ),
            [item],
            |row| {
                Ok(Event {
                    at: row.get(0)?,
                    what: row.get(1)?,
                    old: row.get(2)?,
                    new: row.get(3)?,
                    reason: row.get(4)?,
                    author: authors::parse(row, 5)?,
                })
            },
        )
    }

    /// The reason given when an item came into the state it is in.
    pub fn reason_of_state(&self, item: i64) -> Result<Option<String>> {
        let found: Vec<Option<String>> = rows(
            &self.conn,
            "SELECT reason FROM history WHERE item = ?1 AND what = 'state' ORDER BY number DESC LIMIT 1",
            [item],
            |row| row.get(0),
        )?;
        Ok(found.into_iter().next().flatten())
    }

    /// When an item came into the state it is in, unless its history does not say.
    pub fn in_state_since(&self, item: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT MAX(at) FROM history WHERE item = ?1 AND what IN ('state', 'created')",
            )?
            .query_row([item], |row| row.get(0))?)
    }

    /// What was changed in an item, each once, since its history had this many entries.
    pub(super) fn changed_since(&self, item: i64, entries: i64) -> Result<Vec<String>> {
        let all: Vec<String> = rows(
            &self.conn,
            "SELECT what FROM history WHERE item = ?1 ORDER BY number LIMIT -1 OFFSET ?2",
            [item, entries],
            |row| row.get(0),
        )?;
        let mut changed: Vec<String> = Vec::new();
        for what in all {
            if !changed.contains(&what) {
                changed.push(what);
            }
        }
        Ok(changed)
    }

    pub(super) fn entries(&self, item: i64) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM history WHERE item = ?1")?
            .query_row([item], |row| row.get(0))?)
    }
}
