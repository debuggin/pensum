//! The nine tools. What an agent reads about them is in `texts`, what they answer in `show`. Their arguments follow from
//! the settings, so a field added there is an argument here.

mod acts;
mod asks;
mod show;
mod texts;

pub use texts::{INSTRUCTIONS, all};

use crate::config::{Config, PROJECT};
use crate::db::Database;
use crate::error::{ErrorCode, ToolError};
use crate::meaning::Meaning;
use crate::store::Store;
use crate::types::Author;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Map, Value};
use std::sync::Arc;

/// What a caller may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// Who calls, as its program or the settings of its MCP client say.
#[derive(Debug, Clone)]
pub struct Caller {
    /// Needed only for a change.
    pub author: Result<Author, String>,
    /// The project it works in.
    pub project: Option<String>,
}

pub struct ToolHandler {
    config: Arc<Config>,
    store: Store,
    meaning: Meaning,
    tools: Vec<Tool>,
}

impl ToolHandler {
    pub fn new(store: Store, meaning: Meaning, config: &Arc<Config>) -> Self {
        Self {
            config: config.clone(),
            store,
            meaning,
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

    /// Runs a tool and returns its answer.
    pub async fn call(
        &self,
        access: Access,
        caller: Caller,
        name: &str,
        args: Value,
    ) -> Result<String> {
        let tool = self.tools.iter().find(|tool| tool.name == name);
        let tool = tool.ok_or_else(|| ToolError::unknown_tool(name))?;
        let reads = only_reads(tool);
        if access == Access::Read && !reads {
            return Err(ToolError::read_only(name).into());
        }
        if let (false, Err(why)) = (reads, &caller.author) {
            return Err(ToolError::new(ErrorCode::NoAuthor, why).into());
        }
        let args = checked(&self.config, tool, args)?;
        match name {
            "find" => {
                let near = self.meaning.near(&get_strings(&args, "questions")).await?;
                let find = move |db: &Database| asks::find(db, &caller, &args, &near);
                self.store.ask(find).await
            }
            "add" => self.add(caller, args).await,
            _ => {
                let name = name.to_string();
                let run = move |db: &Database| run(db, &caller, &name, &args);
                if reads {
                    return self.store.ask(run).await;
                }
                let answer = self.store.change(run).await;
                self.meaning.look();
                answer
            }
        }
    }

    /// Makes an item and, once it is on the disk, names what others made that lies nearest to it.
    async fn add(&self, caller: Caller, args: Value) -> Result<String> {
        let asker = caller.clone();
        let add = move |db: &Database| {
            let answer = run(db, &caller, "add", &args)?;
            let made = (args["kind"] != PROJECT).then(|| db.newest()).transpose()?;
            Ok((answer, made))
        };
        let (answer, made) = self.store.change(add).await?;
        let Some(item) = made else {
            return Ok(answer);
        };
        let nearest = match self.meaning.near_item(item).await {
            Ok(near) => {
                let nearest = move |db: &Database| asks::nearest(db, &asker, item, &near);
                self.store.ask(nearest).await
            }
            Err(e) => Err(e),
        };
        // The item is made, whatever became of this.
        Ok(match nearest {
            Ok(nearest) => format!("{answer}{nearest}"),
            Err(e) => format!(
                "{answer}\nWhether something like it is there already could not be looked up: {e:#}"
            ),
        })
    }
}

/// Runs a tool, as one question or one change, with nothing but the store. Its arguments are checked already.
pub fn run(db: &Database, caller: &Caller, name: &str, args: &Value) -> Result<String> {
    match name {
        "next" => asks::next(db, caller, args),
        "read" => asks::read(db, caller, args),
        "find" => asks::find(db, caller, args, &[]),
        _ => {
            let author = caller.author.as_ref();
            let author = author.map_err(|why| ToolError::new(ErrorCode::NoAuthor, why))?;
            match name {
                "add" => acts::add(db, author, args),
                "claim" => acts::claim(db, author, args),
                "comment" => acts::comment(db, author, args),
                "change" => acts::change(db, author, args),
                "complete" => acts::complete(db, author, args),
                "close" => acts::close(db, author, args),
                _ => Err(ToolError::unknown_tool(name).into()),
            }
        }
    }
}

fn only_reads(tool: &Tool) -> bool {
    tool.annotations
        .as_ref()
        .is_some_and(|a| a.read_only_hint == Some(true))
}

/// The arguments without those that are null, after a check that the tool has them, that none is missing and that
/// each is of its type; a list may be given as its only entry. So nothing misspelt or misplaced is passed over in
/// silence. What is wrong is told all at once, with the arguments that would be right.
pub fn checked(config: &Config, tool: &Tool, args: Value) -> Result<Value> {
    let Value::Object(mut args) = args else {
        return Err(ToolError::new(ErrorCode::Invalid, "the arguments are no object").into());
    };
    args.retain(|_, value| !value.is_null());
    let schema = &tool.input_schema;
    let none = Map::new();
    let known = schema["properties"].as_object().unwrap_or(&none);
    let mut wrong = Vec::new();
    let mut unknown = false;
    let mut misfits = Vec::new();
    for (key, value) in &mut args {
        let Some(property) = known.get(key) else {
            if let Some(told) = config.meant(key) {
                wrong.push(told);
                continue;
            }
            wrong.push(format!("{} has no argument '{key}'", tool.name));
            unknown = true;
            continue;
        };
        if property["type"] == "array" && value.is_string() {
            *value = Value::Array(vec![value.take()]);
        }
        if let Some(why) = misfit(property, value) {
            wrong.push(format!("{key} {why}"));
            misfits.push(key.clone());
        }
    }
    let needed = schema["required"].as_array().into_iter().flatten();
    let needed: Vec<&str> = needed.filter_map(Value::as_str).collect();
    // What a new item lacks is told by the gates, with all else they ask for, once its kind is known.
    let told_later = tool.name == "add" && args.contains_key("kind");
    let missing = needed
        .iter()
        .filter(|key| !args.contains_key(**key) && !told_later);
    wrong.extend(missing.map(|key| format!("{key} is missing")));
    if wrong.is_empty() {
        return Ok(Value::Object(args));
    }
    // One who guessed a name has not seen what there is.
    let shown = known
        .iter()
        .filter(|(key, _)| unknown || needed.contains(&key.as_str()) || misfits.contains(key));
    let shown: Vec<String> = shown
        .map(|(key, property)| {
            let need = if needed.contains(&key.as_str()) {
                ", needed"
            } else {
                ""
            };
            let kind = property["type"].as_str().unwrap_or_default();
            let help = property["description"].as_str().unwrap_or_default();
            let first = help.split(". ").next().unwrap_or_default();
            let help = if misfits.contains(key) { help } else { first };
            format!("- {key} ({kind}{need}): {help}")
        })
        .collect();
    let about = tool.description.as_deref().filter(|_| unknown);
    let about = about.map(|about| format!("\n{}: {about}", tool.name));
    let takes = format!(
        ".{}\n{} takes:\n{}",
        about.unwrap_or_default(),
        tool.name,
        shown.join("\n")
    );
    Err(ToolError::new(ErrorCode::Invalid, format!("{}{takes}", wrong.join("; "))).into())
}

/// Why a value does not fit an argument.
fn misfit(property: &Value, value: &Value) -> Option<String> {
    let wanted = property["type"].as_str().unwrap_or_default();
    let fits = match wanted {
        "integer" => value.is_i64(),
        "boolean" => value.is_boolean(),
        "array" => value
            .as_array()
            .is_some_and(|all| all.iter().all(Value::is_string)),
        _ => value.is_string(),
    };
    if !fits {
        let wanted = match wanted {
            "integer" => "whole number",
            "array" => "list of strings",
            other => other,
        };
        return Some(format!("must be a {wanted}, not {value}"));
    }
    if value
        .as_i64()
        .zip(property["minimum"].as_i64())
        .is_some_and(|(n, least)| n < least)
    {
        return Some(format!("must be at least {}", property["minimum"]));
    }
    let names = property["enum"]
        .as_array()
        .or(property["items"]["enum"].as_array())?;
    let given = value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice);
    let unknown = given.iter().find(|one| !names.contains(one))?;
    let names: Vec<String> = names.iter().map(Value::to_string).collect();
    Some(format!("cannot be {unknown}; it is {}", names.join(" or ")))
}

fn get_string(args: &Value, key: &str) -> Option<String> {
    args.get(key)?.as_str().map(String::from)
}

/// An argument that the schema requires, so that it is there.
fn require_string(args: &Value, key: &str) -> Result<String> {
    get_string(args, key)
        .ok_or_else(|| ToolError::new(ErrorCode::Invalid, format!("{key} is missing")).into())
}

fn get_number(args: &Value, key: &str) -> Option<i64> {
    args.get(key)?.as_i64()
}

fn get_strings(args: &Value, key: &str) -> Vec<String> {
    let given = args
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    given.filter_map(Value::as_str).map(String::from).collect()
}
