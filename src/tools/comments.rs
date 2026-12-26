//! Saying something about an item, and seeing what one author holds, said and asked.

use super::{
    author_args, author_filter, flag_arg, get_bool, get_number, make_reader, make_tool, number_arg,
    require_string, text_arg,
};
use crate::db::{AuthorFilter, Database, NewComment};
use crate::error::ToolError;
use crate::types::Author;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    let mut activity = author_args();
    activity.push((
        "limit",
        number_arg("How many comments to list (default: 20)"),
    ));
    vec![
        make_tool(
            "comment",
            "Say something about an item: what was found, where it stands, a question, or the answer to one.",
            vec![
                ("id", text_arg("The item")),
                ("text", text_arg("What there is to say")),
                (
                    "question",
                    flag_arg(
                        "It asks something, and is shown as open until somebody answers it (default: false)",
                    ),
                ),
                (
                    "answers",
                    number_arg("The number of the question that this answers"),
                ),
            ],
            &["id", "text"],
        ),
        make_reader(
            "activity",
            "Show what somebody holds, their newest comments, and their questions that nobody has answered yet; of your own conversation unless you name another.",
            activity,
            &[],
        ),
    ]
}

pub fn comment(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let new = NewComment {
        item: require_string(args, "id")?,
        text: require_string(args, "text")?,
        question: get_bool(args, "question"),
        answers: get_number(args, "answers"),
    };
    Ok(json!(db.comment(author, new)?))
}

pub fn activity(db: &Database, author: Option<&Author>, args: &Value) -> Result<Value> {
    let mut filter = author_filter(args);
    if filter.is_empty() {
        filter = match author {
            Some(Author::Agent { conversation, .. }) => AuthorFilter {
                conversation: Some(conversation.clone()),
                ..Default::default()
            },
            Some(Author::Person { person }) => AuthorFilter {
                person: Some(person.clone()),
                ..Default::default()
            },
            None => {
                return Err(ToolError::invalid_value(
                    "conversation",
                    "Say whose: runner, model, conversation or person",
                )
                .into());
            }
        };
    }
    let limit = get_number(args, "limit").unwrap_or(20).max(0);
    let activity = db.activity(&filter, limit)?;
    let claims = activity
        .claims
        .iter()
        .map(|item| {
            let holder = item.holder.map(|holder| db.author(holder)).transpose()?;
            Ok(json!({ "id": item.id, "kind": item.kind, "title": item.title, "claimed_by": holder }))
        })
        .collect::<Result<Vec<Value>>>()?;
    Ok(json!({
        "claims": claims,
        "unanswered_questions": activity.unanswered,
        "comments": activity.comments
    }))
}
