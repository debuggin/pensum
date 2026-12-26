//! The tools that change something: add, claim, comment, change, complete and close.

use super::{get_number, get_string, get_strings, require_string, show};
use crate::config::{Config, PROJECT};
use crate::db::{Database, Direction, ItemChange, NewItem, Updated};
use crate::error::{ErrorCode, ToolError};
use crate::types::Author;
use anyhow::Result;
use serde_json::Value;

/// The fields among the arguments, whatever kind they belong to. The words of a list stand one on each line.
fn fields(config: &Config, args: &Value) -> Vec<(String, String)> {
    let names = config.field_names().into_iter();
    let given = names.filter_map(|name| {
        let text = match args.get(name)? {
            Value::Array(_) => get_strings(args, name).join("\n"),
            text => text.as_str()?.to_string(),
        };
        Some((name.to_string(), text))
    });
    given.collect()
}

/// The answer to a change: what was done, and what followed from it.
fn answer(done: String, updated: &Updated) -> String {
    let mut lines = vec![done];
    lines.extend(show::followed(updated));
    lines.join("\n")
}

pub fn add(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let config = db.config();
    let kind = require_string(args, "kind")?;
    if kind == PROJECT {
        return add_project(db, author, args);
    }
    if args.get("prefix").is_some() {
        return Err(ToolError::invalid_value("prefix", "only a project has one").into());
    }
    let new = NewItem {
        title: get_string(args, "title").unwrap_or_default(),
        priority: get_number(args, "priority"),
        place: get_string(args, &config.links.place.name),
        needs: get_strings(args, &config.links.order.name),
        needed_by: get_strings(args, &config.links.order.back),
        memories: get_strings(args, "memories"),
        fields: fields(config, args),
        kind,
    };
    let updated = db.create(author, new)?;
    let item = &updated.item;
    let mut done = format!(
        "added {}, in {}",
        show::head(item, item.priority),
        item.stands_in
    );
    let blockers = db.blockers_of(item)?;
    if !blockers.is_empty() {
        done.push_str(&format!("; it waits for {}", blockers.join(", ")));
    }
    let waiting = db.neighbours(item.number, Direction::After)?;
    if !waiting.is_empty() {
        let waiting: Vec<String> = waiting.into_iter().map(|other| other.id).collect();
        done.push_str(&format!("; waiting for it: {}", waiting.join(", ")));
    }
    Ok(answer(done, &updated))
}

fn add_project(db: &Database, author: &Author, args: &Value) -> Result<String> {
    only_these(args, &["kind", "title", "prefix", "memories"])?;
    let (Some(name), Some(prefix)) = (get_string(args, "title"), get_string(args, "prefix")) else {
        return Err(ToolError::new(
            ErrorCode::Invalid,
            "A project needs both: add(kind=\"project\", title=\"<its name>\", prefix=\"<what the ids in it begin with, up to 8 small letters and digits>\")",
        )
        .into());
    };
    let made = db.create_project(author, &name, &prefix, &get_strings(args, "memories"))?;
    Ok(format!(
        "added the project {}; its ids begin with {}-",
        made.name, made.prefix
    ))
}

/// Refuses what a project does not have.
fn only_these(args: &Value, names: &[&str]) -> Result<()> {
    let given = args.as_object().into_iter().flat_map(|args| args.keys());
    let foreign: Vec<&String> = given
        .filter(|name| !names.contains(&name.as_str()))
        .collect();
    match foreign.first() {
        None => Ok(()),
        Some(_) => Err(ToolError::new(
            ErrorCode::Invalid,
            format!("A project has no {foreign:?}; it has a title, a prefix and memories"),
        )
        .into()),
    }
}

pub fn claim(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let states = &db.config().states;
    let id = require_string(args, "id")?;
    if let Some(text) = get_string(args, "give_back") {
        let item = db.find(&id)?;
        if item.holder.is_none() {
            return Err(ToolError::new(
                ErrorCode::Invalid,
                format!(
                    "{} is {}, and nobody holds it. comment says something about it",
                    item.id, item.state
                ),
            )
            .into());
        }
        let change = ItemChange {
            state: Some(states.new.clone()),
            comment: Some(text),
            ..Default::default()
        };
        let updated = db.update(author, &id, change)?;
        let done = format!(
            "{} is {} again and can be claimed by others",
            updated.item.id, states.new
        );
        return Ok(answer(done, &updated));
    }
    let change = ItemChange {
        state: Some(states.held.clone()),
        ..Default::default()
    };
    let claimed = db.update(author, &id, change)?.item;
    Ok(format!(
        "{}\n\nIt is yours. comment what the next one needs to know; complete it when all of it is shown, or give it back with claim(id=\"{}\", give_back=\"...\").",
        show::brief(db, &claimed, Some(author), false)?,
        claimed.id
    ))
}

pub fn comment(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let change = ItemChange {
        comment: Some(require_string(args, "text")?),
        ..Default::default()
    };
    let updated = db.update(author, &require_string(args, "id")?, change)?;
    let item = &updated.item;
    let mut done = format!("comment added to {} {}", item.id, item.title);
    if let Some(holder) = &updated.held_by {
        done.push_str(&format!(
            "; {holder}, who has claimed it, sees it with next"
        ));
    }
    Ok(done)
}

pub fn change(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let config = db.config();
    let id = require_string(args, "id")?;
    adds_something(args)?;
    if db.projects()?.iter().any(|project| project.name == id) {
        return change_project(db, author, &id, args);
    }
    let passage = match (get_string(args, "old"), get_string(args, "new")) {
        (Some(old), Some(new)) => Some((old, new)),
        (None, None) => None,
        _ => {
            return Err(ToolError::invalid_value(
                "old and new",
                "they go together: the passage as it stands, and what stands there instead",
            )
            .into());
        }
    };
    let change = ItemChange {
        title: get_string(args, "title"),
        priority: get_number(args, "priority"),
        place: get_string(args, &config.links.place.name),
        needs: get_strings(args, &config.links.order.name),
        needed_by: get_strings(args, &config.links.order.back),
        memories: get_strings(args, "memories"),
        fields: fields(config, args),
        remove: get_strings(args, "remove"),
        passage,
        state: get_string(args, "state"),
        reason: get_string(args, "reason"),
        comment: None,
    };
    let updated = db.update(author, &id, change)?;
    let item = &updated.item;
    let done = if updated.changed.is_empty() {
        format!("nothing changed: {} {} was so already", item.id, item.title)
    } else {
        format!(
            "changed {} {}: {}",
            item.id,
            item.title,
            updated.changed.join(", ")
        )
    };
    Ok(answer(done, &updated))
}

/// Refuses an empty list. Lists are only added to, so whoever gives one means to take something away.
fn adds_something(args: &Value) -> Result<()> {
    let mut given = args.as_object().into_iter().flatten();
    match given.find(|(_, value)| value.as_array().is_some_and(Vec::is_empty)) {
        Some((name, _)) => Err(ToolError::invalid_value(
            name,
            "what is given is added to what is there, and this is nothing. remove=[\"...\"] takes away",
        )
        .into()),
        None => Ok(()),
    }
}

fn change_project(db: &Database, author: &Author, name: &str, args: &Value) -> Result<String> {
    only_these(args, &["id", "title", "memories", "remove", "reason"])?;
    let changed = db.update_project(
        author,
        name,
        get_string(args, "title").as_deref(),
        &get_strings(args, "memories"),
        &get_strings(args, "remove"),
        get_string(args, "reason").as_deref(),
    )?;
    show::project(db, &changed)
}

pub fn complete(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let config = db.config();
    finish(
        db,
        author,
        args,
        &config.states.done,
        fields(config, args),
        None,
    )
}

pub fn close(db: &Database, author: &Author, args: &Value) -> Result<String> {
    let reason = get_string(args, "reason");
    finish(
        db,
        author,
        args,
        &db.config().states.dropped,
        Vec::new(),
        reason,
    )
}

fn finish(
    db: &Database,
    author: &Author,
    args: &Value,
    state: &str,
    fields: Vec<(String, String)>,
    reason: Option<String>,
) -> Result<String> {
    let change = ItemChange {
        state: Some(state.to_string()),
        fields,
        reason,
        ..Default::default()
    };
    let updated = db.update(author, &require_string(args, "id")?, change)?;
    let done = format!("{state} {} {}", updated.item.id, updated.item.title);
    Ok(answer(done, &updated))
}
