//! The history of the tasks: every change of state, with who made it, when and why.

use super::{Database, json_list, now_ms, rows};
use crate::config::StatesConfig;
use crate::types::TaskSequenceEvent;
use anyhow::Result;
use rusqlite::OptionalExtension;
use rusqlite::{Connection, Row, params};

/// Closes the entry of the state a task leaves and opens one for the state it goes to.
pub(super) fn record_state_transition(
    conn: &Connection,
    task_id: &str,
    status: &str,
    worker_id: Option<&str>,
    reason: Option<&str>,
    states: &StatesConfig,
) -> Result<()> {
    let now = now_ms();
    let left: Option<(String, i64)> = conn
        .query_row(
            "UPDATE task_sequence SET end_timestamp = ?1 WHERE task_id = ?2 AND end_timestamp IS NULL
             RETURNING status, timestamp",
            params![now, task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((status, since)) = left
        && states.is_timed_state(&status)
    {
        conn.execute(
            "UPDATE tasks SET time_actual_ms = COALESCE(time_actual_ms, 0) + ?1 WHERE id = ?2",
            params![now - since, task_id],
        )?;
    }
    conn.execute(
        "INSERT INTO task_sequence (task_id, worker_id, status, reason, timestamp) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_id, worker_id, status, reason, now],
    )?;
    Ok(())
}

fn parse_event_row(row: &Row) -> rusqlite::Result<TaskSequenceEvent> {
    Ok(TaskSequenceEvent {
        id: row.get("id")?,
        task_id: row.get("task_id")?,
        worker_id: row.get("worker_id")?,
        status: row.get("status")?,
        reason: row.get("reason")?,
        timestamp: row.get("timestamp")?,
        end_timestamp: row.get("end_timestamp")?,
    })
}

impl Database {
    /// The changes of state of one task, the oldest first.
    pub fn get_task_state_history(&self, task_id: &str) -> Result<Vec<TaskSequenceEvent>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT * FROM task_sequence WHERE task_id = ?1 ORDER BY id",
                params![task_id],
                parse_event_row,
            )
        })
    }

    /// For how long a task has been in its state, if that is one in which a worker holds it.
    pub fn get_current_state_duration(
        &self,
        task_id: &str,
        states: &StatesConfig,
    ) -> Result<Option<i64>> {
        Ok(self
            .get_task_state_history(task_id)?
            .last()
            .filter(|event| states.is_timed_state(&event.status))
            .map(|event| now_ms() - event.timestamp))
    }

    /// The changes of state of all tasks between two times and into some states, the newest first.
    pub fn get_project_state_history(
        &self,
        from: Option<i64>,
        to: Option<i64>,
        states: Option<&[String]>,
        limit: Option<i64>,
    ) -> Result<Vec<TaskSequenceEvent>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT * FROM task_sequence
                 WHERE (?1 IS NULL OR timestamp >= ?1) AND (?2 IS NULL OR timestamp <= ?2)
                 AND (?3 IS NULL OR status IN (SELECT value FROM json_each(?3)))
                 ORDER BY timestamp DESC, id DESC LIMIT ?4",
                params![
                    from,
                    to,
                    states.filter(|s| !s.is_empty()).map(json_list),
                    limit.unwrap_or(-1)
                ],
                parse_event_row,
            )
        })
    }
}
