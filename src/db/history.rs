//! The history: every change of an item or a project, with who made it, when and why.

use super::authors::{self, AuthorFilter};
use super::{Change, Conditions, Database, rows, run};
use crate::types::Event;
use anyhow::Result;
use rusqlite::params;

#[derive(Debug, Default)]
pub struct HistoryQuery {
    /// The id of an item.
    pub item: Option<String>,
    /// The name of a project: its own changes and those of its items.
    pub project: Option<String>,
    pub author: AuthorFilter,
    pub what: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub limit: i64,
}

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
    /// The changes asked for, the newest first.
    pub fn history(&self, query: &HistoryQuery) -> Result<Vec<Event>> {
        let mut wanted = Conditions::default();
        if let Some(id) = &query.item {
            wanted.add("h.item = ?", Some(self.find(id)?.number));
        }
        if let Some(name) = &query.project {
            let project = self.project(name)?.number;
            wanted.add("h.project = ?", Some(project));
        }
        authors::only(&self.conn, &query.author, "h.author", &mut wanted)?;
        wanted.add("h.what = ?", query.what.clone());
        wanted.add("h.at >= ?", query.from);
        wanted.add("h.at <= ?", query.to);
        // The numbers alone first: they stand in the indexes, the texts do not.
        rows(
            &self.conn,
            &format!(
                "SELECT h.number, COALESCE(i.id, p.name), h.at, h.what, h.old, h.new, h.reason, {}
                 FROM history h LEFT JOIN authors a ON a.number = h.author
                 LEFT JOIN projects p ON p.number = h.project LEFT JOIN items i ON i.number = h.item
                 WHERE h.number IN (SELECT h.number FROM history h WHERE TRUE{} ORDER BY h.number DESC LIMIT {})
                 ORDER BY h.number DESC",
                authors::COLUMNS,
                wanted.sql,
                query.limit
            ),
            wanted.values(),
            |row| {
                Ok(Event {
                    number: row.get(0)?,
                    of: row.get(1)?,
                    at: row.get(2)?,
                    what: row.get(3)?,
                    old: row.get(4)?,
                    new: row.get(5)?,
                    reason: row.get(6)?,
                    author: authors::parse(row, 7)?,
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
}
