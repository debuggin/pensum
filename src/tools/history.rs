//! What was changed, by whom, when and why.

use super::{
    author_args, author_filter, get_number, get_string, make_reader, number_arg, text_arg,
};
use crate::db::{Database, HistoryQuery};
use crate::error::ToolError;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    let mut arguments = vec![
        ("id", text_arg("Only changes of this item")),
        (
            "project",
            text_arg("Only changes of this project and of its items"),
        ),
        (
            "what",
            text_arg("Only changes of this: state, title, a field, a link, or created"),
        ),
        (
            "from",
            text_arg("Only since then: 2025-03-01, or 2025-03-01T14:00:00Z"),
        ),
        ("to", text_arg("Only until then, in the same forms")),
        ("limit", number_arg("How many to list (default: 50)")),
    ];
    arguments.extend(author_args());
    vec![make_reader(
        "history",
        "Show the changes there were, the newest first: what was changed from what to what, by whom, when and why. Everything given must hold together.",
        arguments,
        &[],
    )]
}

pub fn history(db: &Database, args: &Value) -> Result<Value> {
    let time = |key: &str| {
        get_string(args, key)
            .map(|s| parse_time(key, &s))
            .transpose()
    };
    let changes = db.history(&HistoryQuery {
        item: get_string(args, "id"),
        project: get_string(args, "project"),
        author: author_filter(args),
        what: get_string(args, "what"),
        from: time("from")?,
        to: time("to")?,
        limit: get_number(args, "limit").unwrap_or(50).max(0),
    })?;
    Ok(json!({ "changes": changes }))
}

fn parse_time(field: &str, s: &str) -> Result<i64, ToolError> {
    let day = format!("{s}T00:00:00Z");
    chrono::DateTime::parse_from_rfc3339(s)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(&day))
        .map(|time| time.timestamp_millis())
        .map_err(|_| {
            ToolError::invalid_value(
                field,
                format!("'{s}' is no time; write 2025-03-01 or 2025-03-01T14:00:00Z"),
            )
        })
}
