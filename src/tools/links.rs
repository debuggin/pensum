//! Linking items in the order they have to be done.

use super::{get_string, get_strings, make_tool, one_or_more, text_arg};
use crate::config::Config;
use crate::db::{Database, Linked};
use crate::types::Author;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Map, Value, json};

pub fn get_tools(config: &Config) -> Vec<Tool> {
    let order = config.links.order.name.as_str();
    vec![
        make_tool(
            "link",
            &format!(
                "Say that an item waits for another: it can start when that one is finished. For an item that holds others this goes for all it holds. A circle is refused. The place of an item is changed with update({}=...).",
                config.links.place.name
            ),
            vec![
                ("id", one_or_more("The item or items that wait")),
                (order, one_or_more("What must be finished first")),
            ],
            &["id", order],
        ),
        make_tool(
            "unlink",
            "Say that an item no longer waits for another.",
            vec![
                ("id", one_or_more("The item or items that waited")),
                (order, one_or_more("What they need no more")),
                ("reason", text_arg("Why; kept in the history")),
            ],
            &["id", order],
        ),
    ]
}

pub fn link(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let (items, needs) = ends(db, args);
    let linked = db.link(author, &items, &needs)?;
    Ok(answer(db, linked, "linked", "were_linked_already"))
}

pub fn unlink(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let (items, needs) = ends(db, args);
    let reason = get_string(args, "reason");
    let linked = db.unlink(author, &items, &needs, reason.as_deref())?;
    Ok(answer(db, linked, "unlinked", "were_not_linked"))
}

fn ends(db: &Database, args: &Value) -> (Vec<String>, Vec<String>) {
    let list = |key: &str| get_strings(args, key).unwrap_or_default();
    (list("id"), list(&db.config().links.order.name))
}

fn answer(db: &Database, linked: Linked, changed: &str, unchanged: &str) -> Value {
    let order = db.config().links.order.name.as_str();
    let pairs = |pairs: &[(String, String)]| -> Value {
        let pairs = pairs.iter();
        pairs
            .map(|(item, needs)| json!({ "id": item, order: needs }))
            .collect()
    };
    let mut answer = Map::from_iter([(changed.to_string(), pairs(&linked.changed))]);
    if !linked.unchanged.is_empty() {
        answer.insert(unchanged.to_string(), pairs(&linked.unchanged));
    }
    Value::Object(answer)
}
