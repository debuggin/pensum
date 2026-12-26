//! What happened to the tasks, and how long they were in each state.

use super::{get_i32, get_string, get_strings, make_reader, require_string};
use crate::config::StatesConfig;
use crate::db::{Database, now_ms};
use crate::error::ToolError;
use crate::types::TaskSequenceEvent;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn get_tools(states: &StatesConfig) -> Vec<Tool> {
    let filter = json!({
        "type": "array",
        "items": { "type": "string", "enum": states.state_names() },
        "description": "Only the times in these states"
    });
    vec![
        make_reader(
            "task_history",
            "Show every state a task was in: from when, until when, who brought it there and why, and the time spent in each state and by each worker.",
            json!({
                "task": { "type": "string", "description": "The task" },
                "states": filter
            }),
            &["task"],
        ),
        make_reader(
            "project_history",
            "Show the changes of state of all tasks in a span of time, the newest first, with counts and times for each state and each worker.",
            json!({
                "from": { "type": "string", "description": "Start of the span: 2025-03-01, 2025-03-01T14:00:00Z, or milliseconds since 1970" },
                "to": { "type": "string", "description": "End of the span, in the same forms" },
                "states": filter,
                "limit": { "type": "integer", "description": "How many changes to list (default: 100). The counts and times are of all of them." }
            }),
            &[],
        ),
    ]
}

/// The milliseconds spent in each state and by each worker. A state a task is still in counts up to now if a worker
/// holds the task in it.
fn times<'a>(
    events: &'a [TaskSequenceEvent],
    still_counts: impl Fn(&str) -> bool,
) -> (BTreeMap<&'a str, i64>, BTreeMap<&'a str, i64>) {
    let (mut by_status, mut by_worker) = (BTreeMap::new(), BTreeMap::new());
    for event in events {
        let end = match event.end_timestamp {
            Some(end) => end,
            None if still_counts(&event.status) => now_ms(),
            None => continue,
        };
        let time = end - event.timestamp;
        *by_status.entry(event.status.as_str()).or_default() += time;
        if let Some(worker) = &event.worker_id {
            *by_worker.entry(worker.as_str()).or_default() += time;
        }
    }
    (by_status, by_worker)
}

pub fn task_history(db: &Database, states: &StatesConfig, args: Value) -> Result<Value> {
    let task_id = require_string(&args, "task")?;
    if db.get_task(&task_id)?.is_none() {
        return Err(ToolError::task_not_found(&task_id).into());
    }
    let mut history = db.get_task_state_history(&task_id)?;
    if let Some(wanted) = get_strings(&args, "states") {
        history.retain(|event| wanted.contains(&event.status));
    }
    let (by_status, by_worker) = times(&history, |status| states.is_timed_state(status));
    Ok(json!({
        "time_per_status_ms": by_status,
        "time_per_agent_ms": by_worker,
        "current_duration_ms": db.get_current_state_duration(&task_id, states)?,
        "history": history
    }))
}

pub fn project_history(db: &Database, args: Value) -> Result<Value> {
    let time = |key: &str| {
        get_string(&args, key)
            .map(|s| parse_time(key, &s))
            .transpose()
    };
    let mut history = db.get_project_state_history(
        time("from")?,
        time("to")?,
        get_strings(&args, "states").as_deref(),
        None,
    )?;
    let mut by_status: BTreeMap<&str, i64> = BTreeMap::new();
    let mut by_worker: BTreeMap<&str, i64> = BTreeMap::new();
    for event in &history {
        *by_status.entry(&event.status).or_default() += 1;
        if let Some(worker) = &event.worker_id {
            *by_worker.entry(worker).or_default() += 1;
        }
    }
    let (time_by_status, time_by_worker) = times(&history, |_| false);
    let tasks: BTreeSet<&str> = history.iter().map(|e| e.task_id.as_str()).collect();
    let mut answer = json!({
        "total_transitions": history.len(),
        "tasks_affected": tasks.len(),
        "transitions_by_status": by_status,
        "transitions_by_agent": by_worker,
        "time_by_status_ms": time_by_status,
        "time_by_agent_ms": time_by_worker
    });
    history.truncate(get_i32(&args, "limit").unwrap_or(100).max(0) as usize);
    answer["transitions"] = json!(history);
    Ok(answer)
}

fn parse_time(field: &str, s: &str) -> Result<i64, ToolError> {
    if let Ok(ms) = s.parse() {
        return Ok(ms);
    }
    if let Ok(time) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(time.timestamp_millis());
    }
    let day = format!("{s}T00:00:00Z");
    chrono::DateTime::parse_from_rfc3339(&day)
        .map(|time| time.timestamp_millis())
        .map_err(|_| {
            ToolError::invalid_value(
                field,
                format!("'{s}' is no time; write 2025-03-01, 2025-03-01T14:00:00Z, or milliseconds since 1970"),
            )
        })
}
