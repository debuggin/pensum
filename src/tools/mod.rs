//! The MCP tools. Their arguments follow from the settings, so a field added there is an argument here.

pub mod comments;
pub mod history;
pub mod items;
pub mod links;
pub mod projects;
pub mod search;
pub mod snapshot;

use crate::config::Config;
use crate::db::{AuthorFilter, Database};
use crate::error::{ErrorCode, ToolError};
use crate::store::Store;
use crate::types::Author;
use anyhow::Result;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{Map, Value, json};

/// What a caller may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

pub struct ToolHandler {
    store: Store,
    tools: Vec<Tool>,
}

/// All tools, as these settings make them.
pub fn all(config: &Config) -> Vec<Tool> {
    [
        projects::get_tools(),
        items::get_tools(config),
        links::get_tools(config),
        comments::get_tools(),
        search::get_tools(config),
        history::get_tools(),
        snapshot::get_tools(),
    ]
    .concat()
}

impl ToolHandler {
    pub fn new(store: Store, config: &Config) -> Self {
        Self {
            store,
            tools: all(config),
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

    /// Whether a tool only reads, so that it can be broken off without harm.
    pub fn only_reads(&self, name: &str) -> bool {
        self.tools
            .iter()
            .any(|tool| tool.name == name && only_reads(tool))
    }

    /// Runs a tool and returns its answer as text. Who calls has to be known only for a change.
    pub async fn call(
        &self,
        access: Access,
        author: Result<Author, ToolError>,
        name: &str,
        args: Value,
    ) -> Result<String> {
        let tool = self
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| ToolError::unknown_tool(name))?;
        let reads = only_reads(tool);
        if access == Access::Read && !reads {
            return Err(ToolError::read_only(name).into());
        }
        let author = match author {
            Ok(author) => Some(author),
            Err(_) if reads => None,
            Err(refused) => return Err(refused.into()),
        };
        let args = checked(tool, args)?;
        if let (items::BULK_UPDATE, Some(author)) = (name, &author) {
            return items::bulk_update(&self.store, author, args)
                .await
                .map(text);
        }
        let name = name.to_string();
        let run = move |db: &Database| run(db, author.as_ref(), &name, &args).map(text);
        if reads {
            self.store.ask(run).await
        } else {
            self.store.change(run).await
        }
    }
}

fn text(answer: Value) -> String {
    format!("{answer:#}")
}

/// Runs a tool that is one question or one change. Its arguments are checked already.
pub fn run(db: &Database, author: Option<&Author>, name: &str, args: &Value) -> Result<Value> {
    match name {
        "projects" => projects::projects(db),
        "get" => items::get(db, args),
        "list" => items::list(db, args),
        "scan" => items::scan(db, args),
        "summary" => items::summary(db, args),
        "search" => search::search(db, args),
        "history" => history::history(db, args),
        "activity" => comments::activity(db, author, args),
        _ => {
            let Some(author) = author else {
                return Err(ToolError::unknown_tool(name).into());
            };
            match name {
                "create_project" => projects::create(db, author, args),
                "update_project" => projects::update(db, author, args),
                "create" => items::create(db, author, args),
                "claim" => items::claim(db, author, args),
                "update" => items::update(db, author, args),
                "link" => links::link(db, author, args),
                "unlink" => links::unlink(db, author, args),
                "comment" => comments::comment(db, author, args),
                "export" => snapshot::export(db, args),
                "import" => snapshot::import(db, args),
                _ => Err(ToolError::unknown_tool(name).into()),
            }
        }
    }
}

/// The arguments without those that are null, after a check that the tool has them, that none is missing and that
/// each is of its type. So nothing misspelt or misplaced is passed over in silence.
pub fn checked(tool: &Tool, args: Value) -> Result<Value> {
    let Value::Object(mut args) = args else {
        return Err(
            ToolError::new(ErrorCode::InvalidFieldValue, "the arguments are no object").into(),
        );
    };
    args.retain(|_, value| !value.is_null());
    let schema = &tool.input_schema;
    let none = Map::new();
    let known = schema["properties"].as_object().unwrap_or(&none);
    for (key, value) in &args {
        let Some(property) = known.get(key) else {
            let names: Vec<&String> = known.keys().collect();
            return Err(ToolError::invalid_value(
                key,
                format!("{} has no argument '{key}'. It takes: {names:?}", tool.name),
            )
            .into());
        };
        if let Err(why) = check_type(property, value) {
            return Err(ToolError::invalid_value(key, format!("{key} {why}")).into());
        }
    }
    // What a new item of a known kind lacks is told by the gates, with all else they ask for.
    let asked_later = tool.name == items::CREATE && args.contains_key("kind");
    let required = schema["required"].as_array().filter(|_| !asked_later);
    let required = required.into_iter().flatten();
    let missing: Vec<&str> = required
        .filter_map(Value::as_str)
        .filter(|key| !args.contains_key(*key))
        .collect();
    if let Some(first) = missing.first() {
        let told: Vec<String> = missing
            .iter()
            .map(|key| {
                let help = known[*key]["description"].as_str().unwrap_or_default();
                format!("{key} ({help})")
            })
            .collect();
        return Err(ToolError {
            field: Some(first.to_string()),
            ..ToolError::new(
                ErrorCode::MissingRequiredField,
                format!("{} needs {}", tool.name, told.join(", ")),
            )
        }
        .into());
    }
    Ok(Value::Object(args))
}

fn check_type(property: &Value, value: &Value) -> Result<(), String> {
    let one_or_more = property.get("oneOf").is_some();
    let wanted = property["type"].as_str().unwrap_or("text");
    let texts = || {
        value
            .as_array()
            .is_some_and(|all| all.iter().all(Value::is_string))
    };
    let fits = match wanted {
        _ if one_or_more => value.is_string() || texts(),
        "integer" => value.is_i64(),
        "boolean" => value.is_boolean(),
        "array" => texts(),
        _ => value.is_string(),
    };
    if !fits {
        let wanted = if one_or_more {
            "text or list of texts"
        } else {
            wanted
        };
        return Err(format!("must be of the type {wanted}, not {value}"));
    }
    let Some(names) = property.get("enum").and_then(Value::as_array) else {
        return Ok(());
    };
    let given = value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice);
    match given.iter().find(|one| !names.contains(one)) {
        Some(unknown) => Err(format!(
            "cannot be {unknown}; it is one of {}",
            json!(names)
        )),
        None => Ok(()),
    }
}

/// The description of a tool that changes something. The arguments come in the order they are given.
fn make_tool(
    name: &str,
    description: &str,
    properties: Vec<(&str, Value)>,
    required: &[&str],
) -> Tool {
    let properties: JsonObject = properties
        .into_iter()
        .map(|(name, schema)| (name.to_string(), schema))
        .collect();
    let schema = JsonObject::from_iter([
        ("type".to_string(), json!("object")),
        ("properties".to_string(), Value::Object(properties)),
        ("required".to_string(), json!(required)),
    ]);
    Tool::new(name.to_string(), description.to_string(), schema)
        .with_annotations(ToolAnnotations::new().read_only(false))
}

/// The description of a tool that only reads.
fn make_reader(
    name: &str,
    description: &str,
    properties: Vec<(&str, Value)>,
    required: &[&str],
) -> Tool {
    make_tool(name, description, properties, required)
        .with_annotations(ToolAnnotations::new().read_only(true))
}

fn only_reads(tool: &Tool) -> bool {
    tool.annotations
        .as_ref()
        .is_some_and(|a| a.read_only_hint == Some(true))
}

fn text_arg(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn number_arg(description: &str) -> Value {
    json!({ "type": "integer", "description": description })
}

fn flag_arg(description: &str) -> Value {
    json!({ "type": "boolean", "description": description })
}

fn list_arg(description: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": description })
}

/// An argument that is one text or several.
fn one_or_more(description: &str) -> Value {
    json!({
        "oneOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }],
        "description": description
    })
}

/// The same with only these names.
fn one_or_more_of(names: &[&str], description: &str) -> Value {
    let mut schema = one_or_more(description);
    schema["enum"] = json!(names);
    schema
}

/// The arguments that say whose changes are meant.
fn author_args() -> Vec<(&'static str, Value)> {
    vec![
        ("runner", text_arg("Only by agents that run there")),
        ("model", text_arg("Only by this model")),
        ("conversation", text_arg("Only from this conversation")),
        ("person", text_arg("Only by this person")),
    ]
}

fn author_filter(args: &Value) -> AuthorFilter {
    AuthorFilter {
        person: get_string(args, "person"),
        runner: get_string(args, "runner"),
        model: get_string(args, "model"),
        conversation: get_string(args, "conversation"),
    }
}

/// The project that is meant: the one named, or the only one there is.
fn project(db: &Database, args: &Value) -> Result<String> {
    get_string(args, "project").map_or_else(|| db.only_project(), Ok)
}

fn get_string(args: &Value, key: &str) -> Option<String> {
    args.get(key)?.as_str().map(String::from)
}

/// An argument that the schema requires, so that it is there.
fn require_string(args: &Value, key: &str) -> Result<String> {
    get_string(args, key).ok_or_else(|| {
        ToolError::new(
            ErrorCode::MissingRequiredField,
            format!("{key} is required"),
        )
        .into()
    })
}

fn get_number(args: &Value, key: &str) -> Option<i64> {
    args.get(key)?.as_i64()
}

fn get_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// One text, or several, as a list.
fn get_strings(args: &Value, key: &str) -> Option<Vec<String>> {
    match args.get(key)? {
        Value::String(s) => Some(vec![s.clone()]),
        Value::Array(all) => Some(
            all.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect(),
        ),
        _ => None,
    }
}
