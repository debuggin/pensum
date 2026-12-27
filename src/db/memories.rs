//! The memories an item or a project rests on. Those of a project and of what an item stands in hold for it too.

use super::{Change, Database, rows, run};
use crate::config::MEMORIES;
use crate::error::ToolError;
use crate::ids::of_another_tool;
use crate::types::{Item, Memory};
use anyhow::Result;
use rusqlite::{Connection, params};

/// What the ids of memories begin with.
const MEMORY_LETTER: u8 = b't';

/// Whose memories they are.
#[derive(Clone, Copy)]
pub(super) enum Of {
    Item(i64),
    Project(i64),
}

impl Of {
    fn columns(self) -> (Option<i64>, Option<i64>) {
        match self {
            Of::Item(number) => (Some(number), None),
            Of::Project(number) => (None, Some(number)),
        }
    }
}

pub(super) fn named_by(conn: &Connection, of: Of) -> Result<Vec<String>> {
    let sql = match of {
        Of::Item(_) => "SELECT memory FROM memories WHERE item = ?1 ORDER BY number",
        Of::Project(_) => "SELECT memory FROM memories WHERE project = ?1 ORDER BY number",
    };
    let (Of::Item(number) | Of::Project(number)) = of;
    rows(conn, sql, [number], |row| row.get(0))
}

/// Refuses what cannot be the id of a memory, given in this argument.
pub(super) fn check(argument: &str, memory: &str) -> Result<()> {
    let why = if memory.is_empty() || memory.contains(char::is_whitespace) {
        format!("'{memory}' is neither the id of a memory nor a place without spaces")
    } else if let Some(told) = of_another_tool(memory, MEMORY_LETTER) {
        told
    } else {
        return Ok(());
    };
    Err(ToolError::invalid_value(argument, why).into())
}

impl Change<'_> {
    /// Puts these memories in place of those there are.
    pub(super) fn set_memories(&self, of: Of, memories: &[String]) -> Result<()> {
        let (item, project) = of.columns();
        let old = named_by(self.conn, of)?;
        if old == memories {
            return Ok(());
        }
        run(
            self.conn,
            "DELETE FROM memories WHERE item = ?1 OR project = ?2",
            params![item, project],
        )?;
        for memory in memories {
            check(MEMORIES, memory)?;
            run(
                self.conn,
                "INSERT OR IGNORE INTO memories (item, project, memory) VALUES (?1, ?2, ?3)",
                params![item, project, memory],
            )?;
        }
        let list = |memories: &[String]| (!memories.is_empty()).then(|| memories.join(" "));
        let (old, new) = (list(&old), list(memories));
        match of {
            Of::Item(number) => self.record(number, "memories", old.as_deref(), new.as_deref()),
            Of::Project(number) => {
                self.record_project(number, "memories", old.as_deref(), new.as_deref())
            }
        }
    }
}

impl Database {
    /// The memories that hold for an item: its own, those of everything it stands in, the nearest first, and those
    /// of its project.
    pub fn memories(&self, item: &Item) -> Result<Vec<Memory>> {
        rows(
            &self.conn,
            "WITH RECURSIVE above(n, step) AS (
                 SELECT ?1, 0
                 UNION ALL SELECT i.place, step + 1 FROM above JOIN items i ON i.number = above.n
                     WHERE i.place IS NOT NULL)
             SELECT m.memory, i.id, above.step, m.number FROM above
             JOIN memories m ON m.item = above.n JOIN items i ON i.number = above.n
             UNION ALL
             SELECT m.memory, p.name, 1000000, m.number FROM memories m JOIN projects p ON p.number = m.project
             WHERE m.project = ?2
             ORDER BY 3, 4",
            params![item.number, item.project],
            |row| {
                Ok(Memory {
                    memory: row.get(0)?,
                    from: row.get(1)?,
                })
            },
        )
    }
}
