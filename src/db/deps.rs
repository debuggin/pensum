//! Links between tasks: making and removing them, and the questions about what waits for what.

use super::tasks::{find_task, order_clause, parse_task_row};
use super::{Database, json_list, rows};
use crate::config::{DependenciesConfig, DependencyDisplay, StatesConfig};
use crate::error::ToolError;
use crate::types::{Dependency, Task};
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;

/// Which way a walk through the graph goes.
#[derive(Debug, Clone, Copy)]
pub enum Direction {
    /// To the tasks this one waits for.
    Before,
    /// To the tasks that wait for this one.
    After,
    /// To the parent and its parents.
    Above,
    /// To the children and theirs.
    Below,
}

/// The links a move took away and the ones it made, each from one task to another.
#[derive(Debug, Default)]
pub struct Relinked {
    pub unlinked: Vec<(String, String)>,
    pub linked: Vec<(String, String)>,
}

fn parse_dependency_row(row: &Row) -> rusqlite::Result<Dependency> {
    Ok(Dependency {
        from_task_id: row.get(0)?,
        to_task_id: row.get(1)?,
        dep_type: row.get(2)?,
    })
}

fn text(row: &Row) -> rusqlite::Result<String> {
    row.get(0)
}

/// Makes a link between two tasks that exist. Returns false when it was there already.
pub(super) fn link(conn: &Connection, from: &str, to: &str, dep_type: &str) -> Result<bool> {
    for id in [from, to] {
        if find_task(conn, id)?.is_none() {
            return Err(ToolError::task_not_found(id).into());
        }
    }
    let made = conn.execute(
        "INSERT OR IGNORE INTO dependencies (from_task_id, to_task_id, dep_type) VALUES (?1, ?2, ?3)",
        params![from, to, dep_type],
    )?;
    Ok(made > 0)
}

/// Makes a link that keeps the rules: a known type, one parent for each task, and no circle.
pub(super) fn link_checked(
    conn: &Connection,
    from: &str,
    to: &str,
    dep_type: &str,
    deps: &DependenciesConfig,
) -> Result<bool> {
    let vertical = deps.get_definition(dep_type)?.display == DependencyDisplay::Vertical;
    if vertical
        && let Some(parent) = parent_of(conn, to)?
        && parent != from
    {
        bail!("Task {to} already has parent {parent}");
    }
    let types = if vertical {
        deps.vertical_types()
    } else {
        deps.start_blocking_types()
    };
    if from == to || reaches(conn, to, from, &types)? {
        bail!("Adding dependency {from} -> {to} would create a cycle");
    }
    link(conn, from, to, dep_type)
}

/// Whether a way leads from one task to another along links of these types.
fn reaches(conn: &Connection, from: &str, to: &str, types: &[&str]) -> Result<bool> {
    Ok(conn.query_row(
        "WITH RECURSIVE way(id) AS (
             SELECT ?1 UNION
             SELECT d.to_task_id FROM dependencies d JOIN way ON d.from_task_id = way.id
             WHERE d.dep_type IN (SELECT value FROM json_each(?3)))
         SELECT EXISTS(SELECT 1 FROM way WHERE id = ?2)",
        params![from, to, json_list(types)],
        |row| row.get(0),
    )?)
}

pub(super) fn parent_of(conn: &Connection, task_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT parent.id FROM dependencies d JOIN live_tasks parent ON d.from_task_id = parent.id
             WHERE d.to_task_id = ?1 AND d.dep_type = 'contains'",
            params![task_id],
            text,
        )
        .optional()?)
}

/// The tasks this one waits for that are not done yet.
pub(super) fn unsatisfied_start_blockers(
    conn: &Connection,
    task_id: &str,
    states: &StatesConfig,
    deps: &DependenciesConfig,
) -> Result<Vec<String>> {
    rows(
        conn,
        "SELECT blocker.id FROM dependencies d JOIN live_tasks blocker ON d.from_task_id = blocker.id
         WHERE d.to_task_id = ?1 AND d.dep_type IN (SELECT value FROM json_each(?2))
         AND blocker.status IN (SELECT value FROM json_each(?3))",
        params![
            task_id,
            json_list(&deps.start_blocking_types()),
            json_list(&states.blocking_states)
        ],
        text,
    )
}

/// The tasks that waited for this one and can start now: new, held by nobody, and waiting for nothing else.
pub(super) fn newly_unblocked(
    conn: &Connection,
    task_id: &str,
    states: &StatesConfig,
    deps: &DependenciesConfig,
) -> Result<Vec<String>> {
    let waiting: Vec<String> = rows(
        conn,
        "SELECT t.id FROM dependencies d JOIN live_tasks t ON d.to_task_id = t.id
         WHERE d.from_task_id = ?1 AND d.dep_type IN (SELECT value FROM json_each(?2))
         AND t.status = ?3 AND t.worker_id IS NULL",
        params![
            task_id,
            json_list(&deps.start_blocking_types()),
            states.initial
        ],
        text,
    )?;
    let mut ready = Vec::new();
    for id in waiting {
        if unsatisfied_start_blockers(conn, &id, states, deps)?.is_empty() {
            ready.push(id);
        }
    }
    Ok(ready)
}

impl Database {
    /// Makes a link. Returns false when it was there already.
    pub fn add_dependency(
        &self,
        from: &str,
        to: &str,
        dep_type: &str,
        deps: &DependenciesConfig,
    ) -> Result<bool> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let made = link_checked(&tx, from, to, dep_type, deps)?;
            tx.commit()?;
            Ok(made)
        })
    }

    /// Removes the links of a type from one task to another; without `from` or `to`, those from or to any task.
    /// Returns what was removed.
    pub fn remove_dependencies(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        dep_type: &str,
    ) -> Result<Vec<Dependency>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "DELETE FROM dependencies
                 WHERE (?1 IS NULL OR from_task_id = ?1) AND (?2 IS NULL OR to_task_id = ?2) AND dep_type = ?3
                 RETURNING from_task_id, to_task_id, dep_type",
                params![from, to, dep_type],
                parse_dependency_row,
            )
        })
    }

    /// Takes links away and makes others in one change: all of it, or nothing.
    pub fn relink(
        &self,
        prev_from: &[String],
        prev_to: &[String],
        from: &[String],
        to: &[String],
        dep_type: &str,
        deps: &DependenciesConfig,
    ) -> Result<Relinked> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let mut result = Relinked::default();
            for (a, b) in pairs(prev_from, prev_to) {
                let removed = tx.execute(
                    "DELETE FROM dependencies WHERE from_task_id = ?1 AND to_task_id = ?2 AND dep_type = ?3",
                    params![a, b, dep_type],
                )?;
                if removed > 0 {
                    result.unlinked.push((a.clone(), b.clone()));
                }
            }
            for (a, b) in pairs(from, to) {
                link_checked(&tx, a, b, dep_type, deps)?;
                result.linked.push((a.clone(), b.clone()));
            }
            tx.commit()?;
            Ok(result)
        })
    }

    pub fn get_children(&self, parent_id: &str) -> Result<Vec<Task>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT t.* FROM live_tasks t JOIN dependencies d ON t.id = d.to_task_id
                 WHERE d.from_task_id = ?1 AND d.dep_type = 'contains' ORDER BY t.created_at",
                params![parent_id],
                parse_task_row,
            )
        })
    }

    /// All tasks this one waits for, done or not.
    pub fn get_blockers(&self, task_id: &str, deps: &DependenciesConfig) -> Result<Vec<String>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT blocker.id FROM dependencies d JOIN live_tasks blocker ON d.from_task_id = blocker.id
                 WHERE d.to_task_id = ?1 AND d.dep_type IN (SELECT value FROM json_each(?2))",
                params![task_id, json_list(&deps.start_blocking_types())],
                text,
            )
        })
    }

    /// The tasks this one waits for that are not done yet.
    pub fn get_unsatisfied_blockers(
        &self,
        task_id: &str,
        states: &StatesConfig,
        deps: &DependenciesConfig,
    ) -> Result<Vec<String>> {
        self.with_conn(|conn| unsatisfied_start_blockers(conn, task_id, states, deps))
    }

    /// New tasks that wait for others.
    pub fn get_blocked_tasks(
        &self,
        states: &StatesConfig,
        deps: &DependenciesConfig,
        sort_by: Option<&str>,
        sort_order: Option<&str>,
    ) -> Result<Vec<Task>> {
        self.new_tasks("EXISTS", states, deps, &order_clause(sort_by, sort_order))
    }

    /// New tasks that can be claimed: held by nobody, waiting for nothing, and without children of their own. The
    /// most urgent come first unless another order is asked for.
    pub fn get_ready_tasks(
        &self,
        states: &StatesConfig,
        deps: &DependenciesConfig,
        sort_by: Option<&str>,
        sort_order: Option<&str>,
    ) -> Result<Vec<Task>> {
        let order = match sort_by {
            Some(_) => order_clause(sort_by, sort_order),
            None => format!(
                "{}, t.created_at DESC",
                order_clause(Some("priority"), None)
            ),
        };
        self.new_tasks(
            "t.worker_id IS NULL
             AND NOT EXISTS (SELECT 1 FROM dependencies d JOIN live_tasks child ON d.to_task_id = child.id
                 WHERE d.from_task_id = t.id AND d.dep_type = 'contains')
             AND NOT EXISTS",
            states,
            deps,
            &order,
        )
    }

    /// Tasks in the initial state for which `condition` holds, put before the question for unfinished blockers.
    fn new_tasks(
        &self,
        condition: &str,
        states: &StatesConfig,
        deps: &DependenciesConfig,
        order: &str,
    ) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT t.* FROM live_tasks t WHERE t.status = ?1 AND {condition} (
                 SELECT 1 FROM dependencies d JOIN live_tasks blocker ON d.from_task_id = blocker.id
                 WHERE d.to_task_id = t.id AND d.dep_type IN (SELECT value FROM json_each(?2))
                 AND blocker.status IN (SELECT value FROM json_each(?3)))
             ORDER BY {order}"
        );
        self.with_conn(|conn| {
            rows(
                conn,
                &sql,
                params![
                    states.initial,
                    json_list(&deps.start_blocking_types()),
                    json_list(&states.blocking_states)
                ],
                parse_task_row,
            )
        })
    }

    /// The tasks reached from this one, the nearest first. `depth` is the number of steps, -1 for all of them.
    pub fn walk(
        &self,
        task_id: &str,
        direction: Direction,
        depth: i32,
        deps: &DependenciesConfig,
    ) -> Result<Vec<Task>> {
        let (here, there, types) = match direction {
            Direction::Before => ("to_task_id", "from_task_id", deps.start_blocking_types()),
            Direction::After => ("from_task_id", "to_task_id", deps.start_blocking_types()),
            Direction::Above => ("to_task_id", "from_task_id", vec!["contains"]),
            Direction::Below => ("from_task_id", "to_task_id", vec!["contains"]),
        };
        let sql = format!(
            "SELECT {there} FROM dependencies
             WHERE {here} = ?1 AND dep_type IN (SELECT value FROM json_each(?2))"
        );
        let types = json_list(&types);
        self.with_conn(|conn| {
            let mut seen = HashSet::from([task_id.to_string()]);
            let mut found = Vec::new();
            let mut level = vec![task_id.to_string()];
            let mut left = depth;
            while left != 0 && !level.is_empty() {
                let mut next = Vec::new();
                for id in &level {
                    for id in rows(conn, &sql, params![id, types], text)? {
                        if seen.insert(id.clone())
                            && let Some(task) = find_task(conn, &id)?
                        {
                            found.push(task);
                            next.push(id);
                        }
                    }
                }
                level = next;
                left -= 1;
            }
            Ok(found)
        })
    }
}

fn pairs<'a>(
    from: &'a [String],
    to: &'a [String],
) -> impl Iterator<Item = (&'a String, &'a String)> {
    from.iter()
        .flat_map(move |a| to.iter().map(move |b| (a, b)))
}
