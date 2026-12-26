//! Searching the text of items.

use super::{
    get_number, get_strings, make_reader, number_arg, one_or_more_of, project, require_string,
    text_arg,
};
use crate::config::Config;
use crate::db::Database;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools(config: &Config) -> Vec<Tool> {
    vec![make_reader(
        "search",
        "Find items by the words in their titles, texts and comments, the best match first, with the words marked.",
        vec![
            (
                "query",
                text_arg(&format!(
                    "Words, \"a phrase\", prefix*, AND / OR / NOT, and title:word, comments:word or a field before a word ({}). Put words with other signs in them, such as foo-bar, in quotes",
                    config.field_names().join(", ")
                )),
            ),
            (
                "project",
                text_arg("The project (default: the only one there is)"),
            ),
            (
                "state",
                one_or_more_of(&config.states.names(), "Only in one of these states"),
            ),
            ("limit", number_arg("How many to return (default: 20)")),
            ("offset", number_arg("How many to pass over (default: 0)")),
        ],
        &["query"],
    )]
}

pub fn search(db: &Database, args: &Value) -> Result<Value> {
    let limit = get_number(args, "limit").unwrap_or(20).max(0) as usize;
    let offset = get_number(args, "offset").unwrap_or(0).max(0) as usize;
    // One more than asked for shows whether there are more.
    let mut found = db.search(
        &require_string(args, "query")?,
        &project(db, args)?,
        &get_strings(args, "state").unwrap_or_default(),
        limit + 1,
        offset,
    )?;
    let more = found.len() > limit;
    found.truncate(limit);
    let items: Vec<Value> = found
        .iter()
        .map(|found| {
            json!({
                "id": found.item.id,
                "kind": found.item.kind,
                "title": found.item.title,
                "state": found.item.state,
                "text": found.text
            })
        })
        .collect();
    Ok(json!({ "items": items, "more": more }))
}
