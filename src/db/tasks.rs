//! Tasks: making, changing, claiming, listing and deleting them.

use super::deps::{link, newly_unblocked, unsatisfied_start_blockers};
use super::history::record_state_transition;
use super::{Database, json_list, now_ms, rows};
use crate::config::{DependenciesConfig, StatesConfig};
use crate::error::ToolError;
use crate::types::parse_priority;
use crate::types::{PRIORITY_DEFAULT, Priority, Task, TaskTreeInput, clamp_priority};
use anyhow::{Result, anyhow, bail};
use petname::{Generator, Petnames};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, params};
use std::collections::BTreeMap;

/// What a new task is made from.
#[derive(Debug, Default)]
pub struct NewTask {
    /// Made by the store when it is not given.
    pub id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    /// Becomes a `contains` link from the parent.
    pub parent: Option<String>,
    pub priority: Option<Priority>,
    pub points: Option<i32>,
    pub time_estimate_ms: Option<i64>,
    pub tags: Vec<String>,
}

/// What changes in a task. What is not given stays as it is.
#[derive(Debug, Default)]
pub struct TaskChange {
    /// The worker the task is given to; it still has to claim it.
    pub assignee: Option<String>,
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub status: Option<String>,
    pub priority: Option<Priority>,
    pub points: Option<Option<i32>>,
    pub time_estimate_ms: Option<i64>,
    pub tags: Option<Vec<String>>,
    /// Kept in the history with the change of state.
    pub reason: Option<String>,
    /// Go over the claim of another worker, over unfinished blockers and over the limit of claims.
    pub force: bool,
}

/// The changed task, the ids of the tasks that can start now, and the id and title of each parent that was completed
/// because all its children are done.
pub type UpdateResult = (Task, Vec<String>, Vec<(String, String)>);

#[derive(Debug, Default)]
pub struct ListTasksQuery<'a> {
    pub status: Option<&'a str>,
    pub owner: Option<&'a str>,
    /// `Some(None)` asks for the tasks without a parent.
    pub parent_id: Option<Option<&'a str>>,
    pub limit: Option<i32>,
    pub offset: i32,
    pub sort_by: Option<&'a str>,
    pub sort_order: Option<&'a str>,
}

/// An id of two words, for a task or a worker.
pub(super) fn new_id() -> Result<String> {
    Petnames::medium()
        .generate_one(2, "-")
        .ok_or_else(|| anyhow!("no words to make an id from"))
}

/// The ORDER BY expression for a list: the newest first unless something else is asked for.
pub(super) fn order_clause(sort_by: Option<&str>, sort_order: Option<&str>) -> String {
    let field = match sort_by {
        Some("priority") => "CAST(t.priority AS INTEGER)",
        Some("updated_at") => "t.updated_at",
        _ => "t.created_at",
    };
    let order = match sort_order {
        Some("asc") => "ASC",
        _ => "DESC",
    };
    format!("{field} {order}")
}

pub(super) fn parse_task_row(row: &Row) -> rusqlite::Result<Task> {
    let tags: String = row.get("tags")?;
    Ok(Task {
        id: row.get("id")?,
        title: row.get("title")?,
        description: row.get("description")?,
        status: row.get("status")?,
        priority: parse_priority(&row.get::<_, String>("priority")?),
        worker_id: row.get("worker_id")?,
        claimed_at: row.get("claimed_at")?,
        tags: serde_json::from_str(&tags).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
        })?,
        points: row.get("points")?,
        time_estimate_ms: row.get("time_estimate_ms")?,
        time_actual_ms: row.get("time_actual_ms")?,
        started_at: row.get("started_at")?,
        completed_at: row.get("completed_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub(super) fn find_task(conn: &Connection, task_id: &str) -> Result<Option<Task>> {
    Ok(conn
        .prepare_cached("SELECT * FROM tasks WHERE id = ?1")?
        .query_row(params![task_id], parse_task_row)
        .optional()?)
}

fn require_task(conn: &Connection, task_id: &str) -> Result<Task> {
    find_task(conn, task_id)?.ok_or_else(|| ToolError::task_not_found(task_id).into())
}

/// Keeps the table behind the search by tag in step with the task.
fn sync_task_tags(conn: &Connection, task_id: &str, tags: &[String]) -> Result<()> {
    conn.execute("DELETE FROM task_tags WHERE task_id = ?1", params![task_id])?;
    for tag in tags {
        conn.execute(
            "INSERT OR IGNORE INTO task_tags (task_id, tag) VALUES (?1, ?2)",
            params![task_id, tag],
        )?;
    }
    Ok(())
}

fn insert_task(conn: &Connection, new: NewTask, states: &StatesConfig) -> Result<Task> {
    let now = now_ms();
    let task = Task {
        id: match new.id {
            Some(id) => id,
            None => new_id()?,
        },
        title: new.title,
        description: new.description,
        status: states.initial.clone(),
        priority: clamp_priority(new.priority.unwrap_or(PRIORITY_DEFAULT)),
        worker_id: None,
        claimed_at: None,
        tags: new.tags,
        points: new.points,
        time_estimate_ms: new.time_estimate_ms,
        time_actual_ms: None,
        started_at: None,
        completed_at: None,
        created_at: now,
        updated_at: now,
    };
    conn.execute(
        "INSERT INTO tasks (id, title, description, status, priority, tags, points, time_estimate_ms, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![
            task.id,
            task.title,
            task.description,
            task.status,
            task.priority.to_string(),
            serde_json::to_string(&task.tags)?,
            task.points,
            task.time_estimate_ms,
            now,
        ],
    )?;
    sync_task_tags(conn, &task.id, &task.tags)?;
    record_state_transition(conn, &task.id, &task.status, None, None, states)?;
    if let Some(parent) = &new.parent {
        link(conn, parent, &task.id, "contains")?;
    }
    Ok(task)
}

impl Database {
    pub fn create_task(&self, new: NewTask, states: &StatesConfig) -> Result<Task> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let task = insert_task(&tx, new, states)?;
            tx.commit()?;
            Ok(task)
        })
    }

    /// Makes a task with its children, and theirs, in one change. Returns the ids, the root's first.
    ///
    /// `child_type` links each parent to its children, `sibling_type` each child to the next one.
    pub fn create_task_tree(
        &self,
        tree: TaskTreeInput,
        parent: Option<&str>,
        child_type: &str,
        sibling_type: Option<&str>,
        states: &StatesConfig,
        deps: &DependenciesConfig,
    ) -> Result<Vec<String>> {
        for dep_type in std::iter::once(child_type).chain(sibling_type) {
            deps.get_definition(dep_type)?;
        }
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let mut ids = Vec::new();
            insert_tree(
                &tx,
                tree,
                parent,
                child_type,
                sibling_type,
                states,
                &mut ids,
            )?;
            tx.commit()?;
            Ok(ids)
        })
    }

    pub fn get_task(&self, task_id: &str) -> Result<Option<Task>> {
        self.with_conn(|conn| find_task(conn, task_id))
    }

    /// Changes a task. Its state decides who holds it: going to a timed state claims it for the worker, leaving one
    /// lets it go, and an assignee gets it without having started. Only the holder may change a claimed task, unless
    /// the change is forced.
    pub fn update_task(
        &self,
        task_id: &str,
        worker_id: &str,
        change: TaskChange,
        states: &StatesConfig,
        deps: &DependenciesConfig,
    ) -> Result<UpdateResult> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let result = change_task(&tx, task_id, worker_id, change, states, deps)?;
            tx.commit()?;
            Ok(result)
        })
    }

    /// Deletes a task: marks it as deleted, or with `obliterate` takes it out of the store for good.
    pub fn delete_task(
        &self,
        task_id: &str,
        worker_id: &str,
        cascade: bool,
        reason: Option<String>,
        obliterate: bool,
        force: bool,
    ) -> Result<()> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            let task = require_task(&tx, task_id)?;
            if let Some(owner) = &task.worker_id
                && owner != worker_id
                && !force
            {
                bail!("Task is claimed by worker '{owner}'. Use force=true to override.");
            }
            let has_children: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM dependencies WHERE from_task_id = ?1 AND dep_type = 'contains')",
                params![task_id],
                |row| row.get(0),
            )?;
            if has_children && !cascade {
                bail!("Task has children; use cascade=true to delete");
            }
            // Without `cascade` there are no children, so the task and all below it is the same as the task.
            if obliterate {
                tx.execute(
                    "WITH RECURSIVE tree(id) AS (
                         SELECT ?1 UNION
                         SELECT d.to_task_id FROM dependencies d JOIN tree ON d.from_task_id = tree.id
                         WHERE d.dep_type = 'contains')
                     DELETE FROM tasks WHERE id IN (SELECT id FROM tree)",
                    params![task_id],
                )?;
            } else {
                tx.execute(
                    "WITH RECURSIVE tree(id) AS (
                         SELECT ?1 UNION
                         SELECT d.to_task_id FROM dependencies d JOIN tree ON d.from_task_id = tree.id
                         WHERE d.dep_type = 'contains')
                     UPDATE tasks SET deleted_at = ?2, deleted_by = ?3, deleted_reason = ?4, updated_at = ?2
                     WHERE id IN (SELECT id FROM tree) AND deleted_at IS NULL",
                    params![task_id, now_ms(), worker_id, reason],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    pub fn list_tasks(&self, query: ListTasksQuery<'_>) -> Result<Vec<Task>> {
        let status = query.status.map(|s| vec![s.to_string()]);
        self.list_tasks_with_tag_filters(status, None, None, query)
    }

    /// Lists tasks that have one of `tags_any`, all of `tags_all`, and one of the states.
    pub fn list_tasks_with_tag_filters(
        &self,
        status: Option<Vec<String>>,
        tags_any: Option<Vec<String>>,
        tags_all: Option<Vec<String>>,
        query: ListTasksQuery<'_>,
    ) -> Result<Vec<Task>> {
        let mut sql = String::from("SELECT t.* FROM tasks t WHERE t.deleted_at IS NULL");
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        let mut filter = |condition: &str, value: Box<dyn ToSql>| {
            sql.push_str(" AND ");
            sql.push_str(condition);
            values.push(value);
        };
        if let Some(states) = status.filter(|s| !s.is_empty()) {
            filter(
                "t.status IN (SELECT value FROM json_each(?))",
                Box::new(json_list(&states)),
            );
        }
        if let Some(owner) = query.owner {
            filter("t.worker_id = ?", Box::new(owner.to_string()));
        }
        if let Some(Some(parent)) = query.parent_id {
            filter(
                "t.id IN (SELECT to_task_id FROM dependencies WHERE from_task_id = ? AND dep_type = 'contains')",
                Box::new(parent.to_string()),
            );
        }
        if let Some(tags) = tags_any.filter(|t| !t.is_empty()) {
            filter(
                "EXISTS (SELECT 1 FROM json_each(t.tags) WHERE value IN (SELECT value FROM json_each(?)))",
                Box::new(json_list(&tags)),
            );
        }
        for tag in tags_all.into_iter().flatten() {
            filter(
                "EXISTS (SELECT 1 FROM json_each(t.tags) WHERE value = ?)",
                Box::new(tag),
            );
        }
        if let Some(None) = query.parent_id {
            sql.push_str(" AND t.id NOT IN (SELECT to_task_id FROM dependencies WHERE dep_type = 'contains')");
        }
        sql.push_str(&format!(
            " ORDER BY {} LIMIT {} OFFSET {}",
            order_clause(query.sort_by, query.sort_order),
            query.limit.unwrap_or(-1), // -1: all of them
            query.offset
        ));
        self.with_conn(|conn| {
            rows(
                conn,
                &sql,
                rusqlite::params_from_iter(values.iter()),
                parse_task_row,
            )
        })
    }

    /// The tasks a worker holds, or that any worker holds.
    pub fn get_claimed_tasks(&self, worker_id: Option<&str>) -> Result<Vec<Task>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT * FROM tasks WHERE worker_id IS NOT NULL AND (?1 IS NULL OR worker_id = ?1)
                 AND deleted_at IS NULL ORDER BY claimed_at",
                params![worker_id],
                parse_task_row,
            )
        })
    }

    /// How many tasks are in each state, of all or of a task and everything below it, and how many together.
    pub fn get_status_summary(
        &self,
        parent: Option<&str>,
        states: &StatesConfig,
    ) -> Result<(BTreeMap<String, i64>, i64)> {
        let mut counts: BTreeMap<String, i64> = states
            .state_names()
            .into_iter()
            .map(|state| (state.to_string(), 0))
            .collect();
        let found: Vec<(String, i64)> = self.with_conn(|conn| {
            rows(
                conn,
                "WITH RECURSIVE tree(id) AS (
                     SELECT ?1 UNION
                     SELECT d.to_task_id FROM dependencies d JOIN tree ON d.from_task_id = tree.id
                     WHERE d.dep_type = 'contains')
                 SELECT status, COUNT(*) FROM tasks
                 WHERE (?1 IS NULL OR id IN (SELECT id FROM tree)) GROUP BY status",
                params![parent],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })?;
        counts.extend(found);
        let total = counts.values().sum();
        Ok((counts, total))
    }
}

fn change_task(
    tx: &Connection,
    task_id: &str,
    worker_id: &str,
    change: TaskChange,
    states: &StatesConfig,
    deps: &DependenciesConfig,
) -> Result<UpdateResult> {
    let now = now_ms();
    let task = require_task(tx, task_id)?;
    let force = change.force;

    if let Some(owner) = &task.worker_id
        && owner != worker_id
        && !force
    {
        bail!(
            "Task is already claimed by agent '{owner}'. Only the owner can update claimed tasks (use force=true to override)"
        );
    }

    let status = match (change.status, &change.assignee) {
        (Some(status), _) => status,
        (None, Some(_)) => "assigned".to_string(),
        (None, None) => task.status.clone(),
    };
    if !states.is_valid_state(&status) {
        bail!(
            "Invalid state '{}'. Valid states: {:?}",
            status,
            states.state_names()
        );
    }
    let status_changed = task.status != status;
    if status_changed && !states.is_valid_transition(&task.status, &status) {
        bail!(
            "Invalid transition from '{}' to '{}'. Allowed transitions: {:?}",
            task.status,
            status,
            states.exits(&task.status)
        );
    }

    // Who holds the task afterwards, and since when.
    let (owner, claimed_at) = if states.is_timed_state(&status) {
        if task.worker_id.as_deref() == Some(worker_id) {
            (task.worker_id.clone(), task.claimed_at)
        } else {
            check_claim(tx, task_id, worker_id, force, states, deps)?;
            (Some(worker_id.to_string()), Some(now))
        }
    } else if let Some(assignee) = change.assignee {
        super::agents::require_worker(tx, &assignee)?;
        (Some(assignee), Some(now))
    } else if status_changed {
        (None, None)
    } else {
        (task.worker_id.clone(), task.claimed_at)
    };

    let mut task = Task {
        title: change.title.unwrap_or(task.title),
        description: change.description.unwrap_or(task.description),
        priority: clamp_priority(change.priority.unwrap_or(task.priority)),
        points: change.points.unwrap_or(task.points),
        time_estimate_ms: change.time_estimate_ms.or(task.time_estimate_ms),
        tags: change.tags.unwrap_or(task.tags),
        started_at: task
            .started_at
            .or(states.is_timed_state(&status).then_some(now)),
        completed_at: if status == "completed" {
            Some(now)
        } else {
            task.completed_at
        },
        updated_at: now,
        worker_id: owner,
        claimed_at,
        ..task
    };
    tx.execute(
        "UPDATE tasks SET title = ?1, description = ?2, status = ?3, priority = ?4, tags = ?5, worker_id = ?6,
             claimed_at = ?7, started_at = ?8, completed_at = ?9, updated_at = ?10,
             points = ?12, time_estimate_ms = ?13
         WHERE id = ?11",
        params![
            task.title,
            task.description,
            status,
            task.priority.to_string(),
            serde_json::to_string(&task.tags)?,
            task.worker_id,
            task.claimed_at,
            task.started_at,
            task.completed_at,
            now,
            task_id,
            task.points,
            task.time_estimate_ms,
        ],
    )?;
    sync_task_tags(tx, task_id, &task.tags)?;

    let was_blocking = states.is_blocking_state(&task.status);
    task.status = status;
    if !status_changed {
        return Ok((task, vec![], vec![]));
    }
    record_state_transition(
        tx,
        task_id,
        &task.status,
        task.worker_id.as_deref(),
        change.reason.as_deref(),
        states,
    )?;
    if states.is_blocking_state(&task.status) {
        return Ok((task, vec![], vec![]));
    }
    let unblocked = if was_blocking {
        newly_unblocked(tx, task_id, states, deps)?
    } else {
        vec![]
    };
    let completed_parents = complete_parents(tx, task_id, worker_id, states)?;
    Ok((task, unblocked, completed_parents))
}

/// Refuses a claim when the task waits for others, or the worker is unknown or holds as many tasks as it may.
fn check_claim(
    tx: &Connection,
    task_id: &str,
    worker_id: &str,
    force: bool,
    states: &StatesConfig,
    deps: &DependenciesConfig,
) -> Result<()> {
    if !force {
        let blockers = unsatisfied_start_blockers(tx, task_id, states, deps)?;
        if !blockers.is_empty() {
            return Err(ToolError::deps_not_satisfied(&blockers).into());
        }
    }
    let worker = super::agents::require_worker(tx, worker_id)?;
    let held = super::agents::claim_count(tx, worker_id, states)?;
    if !force && held >= worker.max_claims {
        bail!(
            "Agent '{}' has reached max_claims limit ({}/{}). Release a task first or use force=true to override.",
            worker_id,
            held,
            worker.max_claims
        );
    }
    Ok(())
}

/// Completes the parent of a task when all its children are done, then the parent's parent, and so on. Returns the id
/// and title of each.
fn complete_parents(
    tx: &Connection,
    task_id: &str,
    worker_id: &str,
    states: &StatesConfig,
) -> Result<Vec<(String, String)>> {
    let mut completed = Vec::new();
    let mut child = task_id.to_string();
    while let Some(parent_id) = super::deps::parent_of(tx, &child)? {
        let parent = require_task(tx, &parent_id)?;
        if !states.is_blocking_state(&parent.status) {
            break;
        }
        let unfinished: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM dependencies d JOIN tasks child ON d.to_task_id = child.id
             WHERE d.from_task_id = ?1 AND d.dep_type = 'contains'
             AND child.status IN (SELECT value FROM json_each(?2)))",
            params![parent_id, json_list(&states.blocking_states)],
            |row| row.get(0),
        )?;
        if unfinished {
            break;
        }
        // It goes through the state in which work is done, as any task does.
        let working = states.claim_state()?;
        let mut steps = Vec::new();
        if !states.is_timed_state(&parent.status) {
            steps.push(working);
        }
        steps.push("completed");
        let mut from = parent.status.as_str();
        if !steps.iter().all(|to| {
            let allowed = states.is_valid_transition(from, to);
            from = to;
            allowed
        }) {
            break;
        }
        for status in steps {
            record_state_transition(
                tx,
                &parent_id,
                status,
                Some(worker_id),
                Some("all children are done"),
                states,
            )?;
        }
        let now = now_ms();
        tx.execute(
            "UPDATE tasks SET status = 'completed', started_at = COALESCE(started_at, ?1), completed_at = ?1,
                 updated_at = ?1, worker_id = NULL, claimed_at = NULL
             WHERE id = ?2",
            params![now, parent_id],
        )?;
        completed.push((parent_id.clone(), parent.title));
        child = parent_id;
    }
    Ok(completed)
}

fn insert_tree(
    tx: &Connection,
    node: TaskTreeInput,
    parent: Option<&str>,
    child_type: &str,
    sibling_type: Option<&str>,
    states: &StatesConfig,
    ids: &mut Vec<String>,
) -> Result<String> {
    let task_id = match node.ref_id {
        Some(id) => require_task(tx, &id)?.id,
        None => {
            let title = match (node.title, &node.description) {
                (Some(title), _) => title,
                (None, Some(description)) => crate::types::title_from(description),
                (None, None) => return Err(ToolError::missing_field("title or description").into()),
            };
            let new = NewTask {
                id: node.id,
                title,
                description: node.description,
                parent: None,
                priority: node.priority,
                points: node.points,
                time_estimate_ms: node.time_estimate_ms,
                tags: node.tags,
            };
            insert_task(tx, new, states)?.id
        }
    };
    if let Some(parent) = parent {
        link(tx, parent, &task_id, child_type)?;
    }
    ids.push(task_id.clone());
    for blocker in &node.blocked_by {
        link(tx, blocker, &task_id, "blocks")?;
    }
    let mut previous: Option<String> = None;
    for child in node.children {
        let child_id = insert_tree(
            tx,
            child,
            Some(&task_id),
            child_type,
            sibling_type,
            states,
            ids,
        )?;
        if let (Some(previous), Some(sibling_type)) = (&previous, sibling_type) {
            link(tx, previous, &child_id, sibling_type)?;
        }
        previous = Some(child_id);
    }
    Ok(task_id)
}
