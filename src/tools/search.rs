//! Searching the text of tasks and attachments.

use super::{get_bool, get_i32, get_string, make_reader, require_string};
use crate::db::Database;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    vec![make_reader(
        "search",
        "Find tasks by the words in them, the best match first, with the places marked.",
        json!({
            "query": {
                "type": "string",
                "description": "Words, \"a phrase\", prefix*, AND / OR / NOT, and title:word or description:word. Put words with other signs in them, such as foo-bar, in quotes."
            },
            "limit": { "type": "integer", "description": "How many to return (default: 20, at most 100)" },
            "offset": { "type": "integer", "description": "How many to pass over (default: 0)" },
            "include_attachments": {
                "type": "boolean",
                "description": "Search the attachments too; title: and description: are then not possible (default: false)"
            },
            "status_filter": { "type": "string", "description": "Only tasks in this state" }
        }),
        &["query"],
    )]
}

pub fn search(db: &Database, args: Value) -> Result<Value> {
    let query = require_string(&args, "query")?;
    let limit = get_i32(&args, "limit").unwrap_or(20).clamp(1, 100);
    let offset = get_i32(&args, "offset").unwrap_or(0).max(0);
    // One more than asked for shows whether there are more.
    let mut results = db.search_tasks(
        &query,
        Some(limit + 1),
        offset,
        get_bool(&args, "include_attachments"),
        get_string(&args, "status_filter").as_deref(),
    )?;
    let has_more = results.len() > limit as usize;
    results.truncate(limit as usize);
    Ok(json!({
        "query": query,
        "result_count": results.len(),
        "has_more": has_more,
        "offset": offset,
        "limit": limit,
        "results": results
    }))
}
