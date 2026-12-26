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
use crate::store::Store;
use anyhow::Result;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Value, json};
use std::sync::Arc;

/// What a caller may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

pub struct ToolHandler {
    store: Store,
    config: Arc<Config>,
    tools: Vec<Tool>,
}

impl ToolHandler {
    pub fn new(store: Store, config: Config) -> Self {
        let tools = [
            agents::get_tools(&config.states),
            tasks::get_tools(&config.states),
            claiming::get_tools(),
            deps::get_tools(&config.dependencies),
            attachments::get_tools(),
            search::get_tools(),
            history::get_tools(&config.states),
            snapshot::get_tools(),
        ]
        .concat();
        Self {
            store,
            config: Arc::new(config),
            tools,
        }
    }

    /// The tools a caller may use.
    pub fn tools(&self, access: Access) -> Vec<Tool> {
        self.tools
            .iter()
            .filter(|tool| access == Access::Write || only_reads(tool))
            .cloned()
            .collect()
    }

    /// Runs a tool and returns its answer as text.
    pub async fn call(&self, access: Access, name: &str, args: Value) -> Result<String> {
        let tool = self
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| ToolError::unknown_tool(name))?;
        if access == Access::Read && !only_reads(tool) {
            return Err(ToolError::read_only(name).into());
        }
        check_arguments(tool, &args)?;
        let config = self.config.clone();
        match name {
            "bulk_update" => tasks::bulk_update(&self.store, &config, args)
                .await
                .map(text),
            "link" => deps::link(&self.store, &config, args).await.map(text),
            _ => {
                let (name, reads) = (name.to_string(), only_reads(tool));
                let run = move |db: &Database| run(db, &config, &name, args).map(text);
                if reads {
                    self.store.ask(run).await
                } else {
                    self.store.change(run).await
                }
            }
        }
    }
}

fn text(answer: Value) -> String {
    format!("{answer:#}")
}

/// The tools that are one question or one change.
fn run(db: &Database, config: &Config, name: &str, args: Value) -> Result<Value> {
    match name {
        "connect" => agents::connect(db, config, args),
        "disconnect" => agents::disconnect(db, &config.states, args),
        "list_agents" => agents::list_agents(db, &config.states),

        "create" => tasks::create(db, &config.states, args),
        "create_tree" => tasks::create_tree(db, config, args),
        "get" => tasks::get(db, &config.dependencies, args),
        "list_tasks" => tasks::list_tasks(db, &config.states, &config.dependencies, args),
        "update" => tasks::update(db, config, args),
        "delete" => tasks::delete(db, args),
        "scan" => tasks::scan(db, &config.dependencies, args),
        "status_summary" => tasks::status_summary(db, &config.states, args),
        "claim" => claiming::claim(db, config, args),

        "unlink" => deps::unlink(db, args),
        "relink" => deps::relink(db, &config.dependencies, args),

        "attach" => attachments::attach(db, config, args),
        "attachments" => attachments::attachments(db, args),
        "detach" => attachments::detach(db, args),

        "search" => search::search(db, args),
        "task_history" => history::task_history(db, &config.states, args),
        "project_history" => history::project_history(db, args),

        "export" => snapshot::export(db, &config.export_dir, args),
        "import" => snapshot::import(db, &config.export_dir, args),

        _ => Err(ToolError::unknown_tool(name).into()),
    }
}

/// Refuses an argument the tool does not have, so that a misspelt one is not passed over in silence.
fn check_arguments(tool: &Tool, args: &Value) -> Result<()> {
    let known = tool.input_schema["properties"].as_object();
    for key in args.as_object().into_iter().flat_map(|a| a.keys()) {
        if !known.is_some_and(|known| known.contains_key(key)) {
            let names: Vec<&String> = known.into_iter().flat_map(|k| k.keys()).collect();
            return Err(ToolError::invalid_value(
                key,
                format!("{} has no argument '{key}'. It takes: {names:?}", tool.name),
            )
            .into());
        }
    }
    Ok(())
}

/// The description of a tool that changes something.
pub fn make_tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Tool {
    let schema = JsonObject::from_iter([
        ("type".to_string(), json!("object")),
        ("properties".to_string(), properties),
        ("required".to_string(), json!(required)),
    ]);
    Tool::new(name.to_string(), description.to_string(), schema)
        .with_annotations(ToolAnnotations::new().read_only(false))
}

/// The description of a tool that only reads.
pub fn make_reader(name: &str, description: &str, properties: Value, required: &[&str]) -> Tool {
    make_tool(name, description, properties, required)
        .with_annotations(ToolAnnotations::new().read_only(true))
}

fn only_reads(tool: &Tool) -> bool {
    tool.annotations
        .as_ref()
        .is_some_and(|a| a.read_only_hint == Some(true))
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
