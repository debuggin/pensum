//! Claiming a task: the update that brings it into the state in which a worker holds it.

use super::{get_bool, make_tool, require_string};
use crate::config::Config;
use crate::db::Database;
use crate::db::tasks::TaskChange;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    vec![make_tool(
        "claim",
        "Take a task and start on it. Refused when another worker holds it, when it waits for unfinished tasks, or when you are at work on as many as you may.",
        json!({
            "worker_id": { "type": "string", "description": "Your id" },
            "task": { "type": "string", "description": "The task to claim" },
            "force": {
                "type": "boolean",
                "description": "Claim it in spite of that (default: false)"
            }
        }),
        &["worker_id", "task"],
    )]
}

pub fn claim(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let change = TaskChange {
        status: Some(config.states.claim_state()?.to_string()),
        force: get_bool(&args, "force"),
        ..Default::default()
    };
    let (task, _, _) = db.update_task(
        &require_string(&args, "task")?,
        &require_string(&args, "worker_id")?,
        change,
        &config.states,
        &config.dependencies,
    )?;
    Ok(json!(task))
}
