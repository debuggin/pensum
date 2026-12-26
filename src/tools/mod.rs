//! The MCP tools.

pub mod agents;
pub mod attachments;
pub mod claiming;
pub mod deps;
pub mod history;
pub mod search;
pub mod snapshot;
pub mod tasks;

use crate::config::Config;
use crate::db::Database;
use crate::error::{ErrorCode, ToolError};
use anyhow::Result;
use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

pub struct ToolHandler {
    db: Database,
    config: Config,
}

impl ToolHandler {
    pub fn new(db: Database, config: Config) -> Self {
        Self { db, config }
    }

    pub fn tools(&self) -> Vec<Tool> {
        [
            agents::get_tools(&self.config.states),
            tasks::get_tools(&self.config.states),
            claiming::get_tools(),
            deps::get_tools(&self.config.dependencies),
            attachments::get_tools(),
            search::get_tools(),
            history::get_tools(&self.config.states),
            snapshot::get_tools(),
        ]
        .concat()
    }

    pub fn call(&self, name: &str, args: Value) -> Result<Value> {
        self.check_arguments(name, &args)?;
        let (db, config) = (&self.db, &self.config);
        match name {
            "connect" => agents::connect(db, config, args),
            "disconnect" => agents::disconnect(db, &config.states, args),
            "list_agents" => agents::list_agents(db, &config.states),

            "create" => tasks::create(db, &config.states, args),
            "create_tree" => tasks::create_tree(db, config, args),
            "get" => tasks::get(db, &config.dependencies, args),
            "list_tasks" => tasks::list_tasks(db, &config.states, &config.dependencies, args),
            "update" => tasks::update(db, config, args),
            "bulk_update" => tasks::bulk_update(db, config, args),
            "delete" => tasks::delete(db, args),
            "scan" => tasks::scan(db, &config.dependencies, args),
            "status_summary" => tasks::status_summary(db, &config.states, args),
            "claim" => claiming::claim(db, config, args),

            "link" => deps::link(db, &config.dependencies, args),
            "unlink" => deps::unlink(db, args),
            "relink" => deps::relink(db, &config.dependencies, args),

            "attach" => attachments::attach(db, config, args),
            "attachments" => attachments::attachments(db, args),
            "detach" => attachments::detach(db, &config.media_dir, args),

            "search" => search::search(db, args),
            "task_history" => history::task_history(db, &config.states, args),
            "project_history" => history::project_history(db, args),

            "export" => snapshot::export(db, &config.export_dir, args),
            "import" => snapshot::import(db, &config.export_dir, args),

            _ => Err(ToolError::unknown_tool(name).into()),
        }
    }

    /// Refuses an argument the tool does not have, so that a misspelt one is not passed over in silence.
    fn check_arguments(&self, name: &str, args: &Value) -> Result<()> {
        let tool = self
            .tools()
            .into_iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| ToolError::unknown_tool(name))?;
        let known = tool.input_schema["properties"].as_object();
        for key in args.as_object().into_iter().flat_map(|a| a.keys()) {
            if !known.is_some_and(|known| known.contains_key(key)) {
                let names: Vec<&String> = known.into_iter().flat_map(|k| k.keys()).collect();
                return Err(ToolError::invalid_value(
                    key,
                    format!("{name} has no argument '{key}'. It takes: {names:?}"),
                )
                .into());
            }
        }
        Ok(())
    }
}

pub fn make_tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Tool {
    let schema = JsonObject::from_iter([
        ("type".to_string(), json!("object")),
        ("properties".to_string(), properties),
        ("required".to_string(), json!(required)),
    ]);
    Tool::new(name.to_string(), description.to_string(), schema)
}

/// The schema of an argument that is one string or several.
fn one_or_more(description: &str) -> Value {
    json!({
        "oneOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }],
        "description": description
    })
}

pub fn get_string(args: &Value, key: &str) -> Option<String> {
    args.get(key)?.as_str().map(String::from)
}

pub fn require_string(args: &Value, key: &str) -> Result<String> {
    get_string(args, key).ok_or_else(|| ToolError::missing_field(key).into())
}

pub fn get_i32(args: &Value, key: &str) -> Option<i32> {
    args.get(key)?.as_i64().and_then(|n| n.try_into().ok())
}

pub fn get_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// One string, or a list of them, as a list.
pub fn get_strings(args: &Value, key: &str) -> Option<Vec<String>> {
    match args.get(key)? {
        Value::String(s) => Some(vec![s.clone()]),
        Value::Array(a) => Some(
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
        ),
        _ => None,
    }
}

/// The same for an argument that must name at least one.
pub fn require_strings(args: &Value, key: &str) -> Result<Vec<String>> {
    match get_strings(args, key) {
        Some(values) if !values.is_empty() => Ok(values),
        Some(_) => Err(ToolError::new(
            ErrorCode::InvalidFieldValue,
            format!("{key} must name at least one"),
        )
        .into()),
        None => Err(ToolError::missing_field(key).into()),
    }
}
