//! Linking tasks.

use super::{get_string, make_tool, one_or_more, require_strings};
use crate::config::{Config, DependenciesConfig};
use crate::db::Database;
use crate::error::ToolError;
use crate::store::Store;
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};
use std::sync::Arc;

pub fn get_tools(deps: &DependenciesConfig) -> Vec<Tool> {
    let link_type = |default: &str| {
        json!({
            "type": "string",
            "enum": deps.dep_type_names(),
            "description": format!("The type of the link (default: '{default}')")
        })
    };
    vec![
        make_tool(
            "link",
            "Link tasks: each in from with each in to. link(from='A', to='B', type='blocks') says that B waits for A; type='contains' makes A the parent of B.",
            json!({
                "from": one_or_more("The task or tasks that come first, or the parent"),
                "to": one_or_more("The task or tasks that wait, or the children"),
                "type": link_type("blocks")
            }),
            &["from", "to"],
        ),
        make_tool(
            "unlink",
            "Remove links of one type. '*' stands for any task on one of the two sides: unlink(from='A', to='*') removes all that lead away from A.",
            json!({
                "from": one_or_more("The task or tasks the links come from, or '*'"),
                "to": one_or_more("The task or tasks the links go to, or '*'"),
                "type": link_type("blocks")
            }),
            &["from", "to"],
        ),
        make_tool(
            "relink",
            "Remove links and make others in one change, for example to move children to another parent. If one cannot be made, nothing changes.",
            json!({
                "prev_from": one_or_more("Where the links to remove come from"),
                "prev_to": one_or_more("Where the links to remove go to"),
                "from": one_or_more("Where the new links come from"),
                "to": one_or_more("Where the new links go to"),
                "type": link_type("contains")
            }),
            &["prev_from", "prev_to", "from", "to"],
        ),
    ]
}

/// Each link is a change of its own, so that the changes of others go in between.
pub async fn link(store: &Store, config: &Arc<Config>, args: Value) -> Result<Value> {
    let dep_type = get_string(&args, "type").unwrap_or_else(|| "blocks".to_string());
    let to_ids = require_strings(&args, "to")?;
    let (mut created, mut existing, mut errors) = (vec![], vec![], vec![]);
    for from in &require_strings(&args, "from")? {
        for to in &to_ids {
            let pair = json!({ "from": from, "to": to });
            let (from, to) = (from.clone(), to.clone());
            let (dep_type, config) = (dep_type.clone(), config.clone());
            let made = store
                .change(move |db| db.add_dependency(&from, &to, &dep_type, &config.dependencies))
                .await;
            match made {
                Ok(true) => created.push(pair),
                Ok(false) => existing.push(pair),
                Err(e) => {
                    let mut failed = pair;
                    failed["error"] = json!(e.to_string());
                    errors.push(failed);
                }
            }
        }
    }
    Ok(json!({
        "success": errors.is_empty(),
        "type": dep_type,
        "created": created,
        "already_there": existing,
        "errors": errors
    }))
}

pub fn unlink(db: &Database, args: Value) -> Result<Value> {
    let dep_type = get_string(&args, "type").unwrap_or_else(|| "blocks".to_string());
    let (from_ids, to_ids) = (
        require_strings(&args, "from")?,
        require_strings(&args, "to")?,
    );
    let any = |ids: &[String]| ids.iter().any(|id| id == "*");
    if any(&from_ids) && any(&to_ids) {
        return Err(
            ToolError::invalid_value("to", "'*' can stand on one side only, not on both").into(),
        );
    }
    let named = |id: &String| (id != "*").then(|| id.clone());
    let mut removed = Vec::new();
    for from in from_ids.iter().map(named) {
        for to in to_ids.iter().map(named) {
            removed.extend(db.remove_dependencies(from.as_deref(), to.as_deref(), &dep_type)?);
        }
    }
    Ok(json!({ "removed_count": removed.len(), "removed": removed }))
}

pub fn relink(db: &Database, deps: &DependenciesConfig, args: Value) -> Result<Value> {
    let dep_type = get_string(&args, "type").unwrap_or_else(|| "contains".to_string());
    let result = db.relink(
        &require_strings(&args, "prev_from")?,
        &require_strings(&args, "prev_to")?,
        &require_strings(&args, "from")?,
        &require_strings(&args, "to")?,
        &dep_type,
        deps,
    )?;
    let list = |pairs: Vec<(String, String)>| -> Vec<Value> {
        pairs
            .into_iter()
            .map(|(from, to)| json!({ "from": from, "to": to }))
            .collect()
    };
    Ok(json!({
        "type": dep_type,
        "unlinked": list(result.unlinked),
        "linked": list(result.linked)
    }))
}
