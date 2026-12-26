//! Taking the whole store out into a file, and filling a new one from it.

use super::{make_tool, require_string};
use crate::db::Database;
use crate::db::snapshot::Snapshot;
use crate::error::{ErrorCode, ToolError};
use anyhow::{Context, Result};
use rmcp::model::Tool;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn get_tools() -> Vec<Tool> {
    let name = json!({
        "type": "string",
        "description": "The name of the export: letters, digits, - and _. The file is <name>.json in the server's folder for exports."
    });
    vec![
        make_tool(
            "export",
            "Write the whole store into a new file: workers, tasks with the deleted ones, links, attachments and history. Contents kept as files beside the store are named in it, not contained.",
            json!({ "name": name }),
            &["name"],
        ),
        make_tool(
            "import",
            "Fill an empty store from an export. Refused when anything is in the store, a connected worker included; if a row is wrong, nothing comes in.",
            json!({ "name": name }),
            &["name"],
        ),
    ]
}

/// The file of an export. The name cannot lead out of the folder.
fn file(export_dir: &Path, args: &Value) -> Result<PathBuf> {
    let name = require_string(args, "name")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(plain) {
        return Err(
            ToolError::invalid_value("name", "only letters, digits, - and _ are possible").into(),
        );
    }
    Ok(export_dir.join(name + ".json"))
}

pub fn export(db: &Database, export_dir: &Path, args: Value) -> Result<Value> {
    let path = file(export_dir, &args)?;
    if path.exists() {
        return Err(ToolError::invalid_value(
            "name",
            format!("{} is there already; choose another name", path.display()),
        )
        .into());
    }
    let snapshot = db.export_snapshot()?;
    std::fs::create_dir_all(export_dir)?;
    // Written whole under another name first: what bears the name of the export is complete.
    let part = path.with_extension("json.part");
    std::fs::write(&part, serde_json::to_vec_pretty(&snapshot)?)
        .and_then(|()| std::fs::rename(&part, &path))
        .with_context(|| path.display().to_string())?;
    Ok(json!({ "file": path, "rows": snapshot.counts() }))
}

pub fn import(db: &Database, export_dir: &Path, args: Value) -> Result<Value> {
    let path = file(export_dir, &args)?;
    if !path.exists() {
        return Err(ToolError::new(
            ErrorCode::FileNotFound,
            format!("There is no {}", path.display()),
        )
        .into());
    }
    let snapshot: Snapshot = serde_json::from_slice(&std::fs::read(&path)?)
        .with_context(|| path.display().to_string())?;
    db.import_snapshot(&snapshot)?;
    Ok(json!({ "file": path, "rows": snapshot.counts() }))
}
