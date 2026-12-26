//! Workers: who is connected and what they hold.

use super::history::record_state_transition;
use super::{Database, json_list, now_ms, rows};
use crate::config::StatesConfig;
use crate::types::{Worker, WorkerInfo};
use anyhow::{Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};

pub const MAX_WORKER_ID_LEN: usize = 64;

fn parse_worker_row(row: &Row) -> rusqlite::Result<Worker> {
    Ok(Worker {
        id: row.get("id")?,
        max_claims: row.get("max_claims")?,
        registered_at: row.get("registered_at")?,
    })
}

fn find_worker(conn: &Connection, worker_id: &str) -> Result<Option<Worker>> {
    Ok(conn
        .query_row(
            "SELECT * FROM workers WHERE id = ?1",
            params![worker_id],
            parse_worker_row,
        )
        .optional()?)
}

pub(super) fn require_worker(conn: &Connection, worker_id: &str) -> Result<Worker> {
    find_worker(conn, worker_id)?.ok_or_else(|| anyhow!("Agent '{worker_id}' not found"))
}

/// How many tasks a worker is at work on.
pub(super) fn claim_count(
    conn: &Connection,
    worker_id: &str,
    states: &StatesConfig,
) -> Result<i32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM tasks WHERE worker_id = ?1 AND status IN (SELECT value FROM json_each(?2))",
        params![worker_id, json_list(&states.timed_state_names())],
        |row| row.get(0),
    )?)
}

/// Lets go of all tasks a worker holds and puts them in a state.
fn release_tasks(
    conn: &Connection,
    worker_id: &str,
    status: &str,
    states: &StatesConfig,
) -> Result<Vec<String>> {
    let released: Vec<String> = rows(
        conn,
        "UPDATE tasks SET worker_id = NULL, claimed_at = NULL, status = ?2, updated_at = ?3
         WHERE worker_id = ?1 RETURNING id",
        params![worker_id, status, now_ms()],
        |row| row.get(0),
    )?;
    for id in &released {
        record_state_transition(
            conn,
            id,
            status,
            Some(worker_id),
            Some("the worker disconnected"),
            states,
        )?;
    }
    Ok(released)
}

impl Database {
    /// Registers a worker. `max_claims` is how many tasks it may be at work on at once: one unless given, 0 for any
    /// number. With `force` an id that is taken is taken over, and the tasks held under it are let go.
    pub fn register_worker(
        &self,
        worker_id: Option<String>,
        force: bool,
        max_claims: Option<i32>,
        states: &StatesConfig,
    ) -> Result<Worker> {
        let id = match worker_id {
            Some(id) => id,
            None => super::tasks::new_id()?,
        };
        if id.is_empty() || id.len() > MAX_WORKER_ID_LEN {
            bail!(
                "Worker ID must have 1 to {} characters, got {}",
                MAX_WORKER_ID_LEN,
                id.len()
            );
        }
        let worker = Worker {
            id,
            max_claims: match max_claims {
                Some(0) => i32::MAX,
                Some(n) => n,
                None => 1,
            },
            registered_at: now_ms(),
        };
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            if find_worker(&tx, &worker.id)?.is_some() {
                if !force {
                    bail!(
                        "Worker ID '{}' already registered. Use force=true to reconnect.",
                        worker.id
                    );
                }
                release_tasks(&tx, &worker.id, &states.disconnect_state, states)?;
                tx.execute("DELETE FROM workers WHERE id = ?1", params![worker.id])?;
            }
            tx.execute(
                "INSERT INTO workers (id, tags, max_claims, registered_at, last_heartbeat) VALUES (?1, '[]', ?2, ?3, ?3)",
                params![worker.id, worker.max_claims, worker.registered_at],
            )?;
            tx.commit()?;
            Ok(worker)
        })
    }

    pub fn get_worker(&self, worker_id: &str) -> Result<Option<Worker>> {
        self.with_conn(|conn| find_worker(conn, worker_id))
    }

    /// Takes a worker out and lets go of its tasks. Returns their ids.
    pub fn unregister_worker(
        &self,
        worker_id: &str,
        final_status: &str,
        states: &StatesConfig,
    ) -> Result<Vec<String>> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            require_worker(&tx, worker_id)?;
            let released = release_tasks(&tx, worker_id, final_status, states)?;
            tx.execute("DELETE FROM workers WHERE id = ?1", params![worker_id])?;
            tx.commit()?;
            Ok(released)
        })
    }

    /// All connected workers, the newest first.
    pub fn list_workers(&self, states: &StatesConfig) -> Result<Vec<WorkerInfo>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT * FROM workers ORDER BY registered_at DESC",
                [],
                parse_worker_row,
            )?
            .into_iter()
            .map(|worker| {
                Ok(WorkerInfo {
                    claim_count: claim_count(conn, &worker.id, states)?,
                    worker,
                })
            })
            .collect()
        })
    }
}
