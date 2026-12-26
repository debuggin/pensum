//! Connecting, disconnecting and seeing who is there.

use super::{get_bool, get_i32, get_string, make_reader, make_tool, require_string};
use crate::config::{Config, StatesConfig};
use crate::db::Database;
use crate::error::ToolError;
use crate::types::ms_to_iso;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools(states: &StatesConfig) -> Vec<Tool> {
    vec![
        make_tool(
            "connect",
            "Connect as a worker. Call this first and keep the worker_id it returns for the other calls. Also returns the states and the types of links in use.",
            json!({
                "worker_id": {
                    "type": "string",
                    "description": "Your id, if you were given one. Leave it out to get one."
                },
                "force": {
                    "type": "boolean",
                    "description": "Take over an id that is connected already; the tasks held under it are let go (default: false)"
                },
                "max_claims": {
                    "type": "integer",
                    "description": "How many tasks you may be at work on at once (default: 1, 0 for any number)"
                }
            }),
            &[],
        ),
        make_tool(
            "disconnect",
            "Disconnect a worker and let go of all tasks it holds.",
            json!({
                "worker_id": { "type": "string", "description": "The worker to disconnect" },
                "final_status": {
                    "type": "string",
                    "enum": states.untimed_state_names(),
                    "description": format!("The state the tasks it holds go to (default: {})", states.disconnect_state)
                }
            }),
            &["worker_id"],
        ),
        make_reader(
            "list_agents",
            "List the connected workers and how many tasks each is at work on.",
            json!({}),
            &[],
        ),
    ]
}

pub fn connect(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let states = &config.states;
    let worker = db.register_worker(
        get_string(&args, "worker_id"),
        get_bool(&args, "force"),
        get_i32(&args, "max_claims"),
        states,
    )?;
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "worker_id": worker.id,
        "max_claims": worker.max_claims,
        "registered_at": ms_to_iso(worker.registered_at),
        "config": {
            "states": states.state_names(),
            "initial_state": states.initial,
            "timed_states": states.timed_state_names(),
            "blocking_states": states.blocking_states,
            "dependency_types": config.dependencies.dep_type_names()
        }
    }))
}

pub fn disconnect(db: &Database, states: &StatesConfig, args: Value) -> Result<Value> {
    let worker_id = require_string(&args, "worker_id")?;
    let final_status =
        get_string(&args, "final_status").unwrap_or_else(|| states.disconnect_state.clone());
    if !states
        .untimed_state_names()
        .contains(&final_status.as_str())
    {
        return Err(ToolError::invalid_value(
            "final_status",
            format!(
                "must be one of {:?}, got '{final_status}'",
                states.untimed_state_names()
            ),
        )
        .into());
    }
    let released = db.unregister_worker(&worker_id, &final_status)?;
    Ok(json!({ "released": released, "final_status": final_status }))
}

pub fn list_agents(db: &Database, states: &StatesConfig) -> Result<Value> {
    Ok(json!({ "workers": db.list_workers(states)? }))
}
