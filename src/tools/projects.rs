//! Projects: making, changing and seeing them.

use super::{get_string, get_strings, list_arg, make_reader, make_tool, require_string, text_arg};
use crate::db::Database;
use crate::types::Author;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    let memories = || list_arg("The ids of the memories that hold for everything in the project");
    vec![
        make_reader(
            "projects",
            "List the projects, with the memories that hold in each.",
            vec![],
            &[],
        ),
        make_tool(
            "create_project",
            "Make a project, the top of everything that belongs to one piece of work.",
            vec![
                (
                    "name",
                    text_arg("Its name, by which every other call knows it"),
                ),
                (
                    "prefix",
                    text_arg(
                        "What the ids of its items begin with: 1 to 8 small letters and digits. It never changes",
                    ),
                ),
                ("memories", memories()),
            ],
            &["name", "prefix"],
        ),
        make_tool(
            "update_project",
            "Change the name or the memories of a project.",
            vec![
                ("project", text_arg("The name it has now")),
                ("name", text_arg("The new name")),
                (
                    "memories",
                    list_arg("All its memories from now on; they take the place of those it has"),
                ),
                ("reason", text_arg("Why; kept in the history")),
            ],
            &["project"],
        ),
    ]
}

pub fn projects(db: &Database) -> Result<Value> {
    Ok(json!({ "projects": db.projects()? }))
}

pub fn create(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let memories = get_strings(args, "memories").unwrap_or_default();
    let (name, prefix) = (
        require_string(args, "name")?,
        require_string(args, "prefix")?,
    );
    Ok(json!(db.create_project(author, &name, &prefix, &memories)?))
}

pub fn update(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    Ok(json!(db.update_project(
        author,
        &require_string(args, "project")?,
        get_string(args, "name").as_deref(),
        get_strings(args, "memories").as_deref(),
        get_string(args, "reason").as_deref(),
    )?))
}
