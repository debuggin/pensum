//! What is kept with a task: notes, commits, results.

use super::{get_string, make_reader, make_tool, one_or_more, require_string, require_strings};
use crate::config::{AttachmentMode, Config};
use crate::db::Database;
use crate::error::{ErrorCode, ToolError};
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools() -> Vec<Tool> {
    vec![
        make_tool(
            "attach",
            "Keep something with a task: a note, a commit, a result.",
            json!({
                "task": one_or_more("The task or tasks"),
                "type": {
                    "type": "string",
                    "description": "What it is, for example note, commit or result. Attachments are numbered within their type."
                },
                "name": { "type": "string", "description": "A label" },
                "content": { "type": "string", "description": "The text" },
                "mime": { "type": "string", "description": "The MIME type (default: that of the type, else text/plain)" },
                "mode": mode_schema()
            }),
            &["task", "type", "content"],
        ),
        make_reader(
            "attachments",
            "Read the attachments of a task with their contents.",
            json!({
                "task": { "type": "string", "description": "The task" },
                "type": { "type": "string", "description": "Only types that fit this; * stands for any characters, ? for one" },
                "mime": { "type": "string", "description": "Only MIME types that start with this, for example image/" }
            }),
            &["task"],
        ),
        make_tool(
            "detach",
            "Delete all attachments of a type from a task.",
            json!({
                "task": { "type": "string", "description": "The task" },
                "type": { "type": "string", "description": "The type to delete" }
            }),
            &["task", "type"],
        ),
    ]
}

pub(super) fn mode_schema() -> Value {
    json!({
        "type": "string",
        "enum": ["append", "replace"],
        "description": "append adds one, replace takes the earlier ones of the type away first (default: that of the type, else append)"
    })
}

/// Validate a MIME type string per RFC 6838 basics.
///
/// Requires exactly one `/` separating non-empty type and subtype,
/// each at most 127 bytes, using only restricted-name characters:
/// alphanumeric, `!`, `#`, `$`, `&`, `-`, `^`, `_`, `.`, `+`.
fn validate_mime_type(mime: &str) -> Result<()> {
    let parts: Vec<&str> = mime.split('/').collect();
    if parts.len() != 2 {
        return Err(ToolError::new(
            ErrorCode::InvalidFieldValue,
            format!("Invalid MIME type '{}': must contain exactly one '/'", mime),
        )
        .into());
    }
    let (type_part, subtype_part) = (parts[0], parts[1]);
    if type_part.is_empty() || subtype_part.is_empty() {
        return Err(ToolError::new(
            ErrorCode::InvalidFieldValue,
            format!(
                "Invalid MIME type '{}': type and subtype must be non-empty",
                mime
            ),
        )
        .into());
    }
    if type_part.len() > 127 || subtype_part.len() > 127 {
        return Err(ToolError::new(
            ErrorCode::InvalidFieldValue,
            format!(
                "Invalid MIME type '{}': type and subtype must be at most 127 bytes",
                mime
            ),
        )
        .into());
    }
    let is_valid_char = |c: char| -> bool {
        c.is_ascii_alphanumeric()
            || matches!(c, '!' | '#' | '$' | '&' | '-' | '^' | '_' | '.' | '+')
    };
    for (label, part) in [("type", type_part), ("subtype", subtype_part)] {
        if let Some(bad) = part.chars().find(|c| !is_valid_char(*c)) {
            return Err(ToolError::new(
                ErrorCode::InvalidFieldValue,
                format!(
                    "Invalid MIME type '{}': {} contains invalid character '{}'",
                    mime, label, bad
                ),
            )
            .into());
        }
    }
    Ok(())
}

/// An attachment to be kept with a task.
pub(super) struct NewAttachment<'a> {
    pub attachment_type: &'a str,
    pub name: &'a str,
    pub content: &'a str,
    pub mime: Option<&'a str>,
    pub mode: Option<&'a str>,
}

/// Keeps an attachment with a task, with the MIME type and mode the settings give its type unless it brings its own.
pub(super) fn add(
    db: &Database,
    config: &Config,
    task_id: &str,
    new: &NewAttachment<'_>,
) -> Result<Value> {
    let attachment_type = new.attachment_type;
    let warning = config.attachments.check_type(attachment_type)?;
    let (default_mime, default_mode) = config.attachments.defaults_for(attachment_type);
    let mime = new.mime.unwrap_or(default_mime);
    validate_mime_type(mime)?;
    let mode = match new.mode {
        None => default_mode,
        Some("append") => AttachmentMode::Append,
        Some("replace") => AttachmentMode::Replace,
        Some(_) => {
            return Err(
                ToolError::invalid_value("mode", "mode must be 'append' or 'replace'").into(),
            );
        }
    };
    if db.get_task(task_id)?.is_none() {
        return Err(ToolError::task_not_found(task_id).into());
    }
    if mode == AttachmentMode::Replace {
        db.delete_attachments_by_type(task_id, attachment_type)?;
    }
    let sequence = db.add_attachment(
        task_id,
        attachment_type.to_string(),
        new.name.to_string(),
        new.content.to_string(),
        Some(mime.to_string()),
    )?;
    let mut added = json!({
        "task_id": task_id,
        "type": attachment_type,
        "sequence": sequence,
        "mime_type": mime
    });
    if let Some(warning) = warning {
        added["warning"] = json!(warning);
    }
    Ok(added)
}

pub fn attach(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let task_ids = require_strings(&args, "task")?;
    let attachment_type = require_string(&args, "type")?;
    let text = |key: &str| get_string(&args, key);
    let content = require_string(&args, "content")?;
    let (name, mime, mode) = (text("name"), text("mime"), text("mode"));
    let new = NewAttachment {
        attachment_type: &attachment_type,
        name: name.as_deref().unwrap_or_default(),
        content: &content,
        mime: mime.as_deref(),
        mode: mode.as_deref(),
    };
    let added = task_ids
        .iter()
        .map(|task_id| add(db, config, task_id, &new))
        .collect::<Result<Vec<Value>>>()?;
    Ok(json!({ "attachments": added }))
}

pub fn attachments(db: &Database, args: Value) -> Result<Value> {
    let task_id = require_string(&args, "task")?;
    let found = db.get_attachments_filtered(
        &task_id,
        get_string(&args, "type").as_deref(),
        get_string(&args, "mime").as_deref(),
    )?;
    Ok(json!({ "attachments": found }))
}

pub fn detach(db: &Database, args: Value) -> Result<Value> {
    let removed = db.delete_attachments_by_type(
        &require_string(&args, "task")?,
        &require_string(&args, "type")?,
    )?;
    Ok(json!({ "deleted_count": removed.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mime_valid_standard() {
        assert!(validate_mime_type("text/plain").is_ok());
        assert!(validate_mime_type("application/json").is_ok());
        assert!(validate_mime_type("image/png").is_ok());
    }

    #[test]
    fn test_mime_valid_special_chars() {
        // dot, dash, plus are valid restricted-name-chars
        assert!(validate_mime_type("text/git.hash").is_ok());
        assert!(validate_mime_type("text/x-diff").is_ok());
        assert!(validate_mime_type("text/p4.changelist").is_ok());
        assert!(validate_mime_type("application/vnd.api+json").is_ok());
    }

    #[test]
    fn test_mime_missing_slash() {
        assert!(validate_mime_type("textplain").is_err());
    }

    #[test]
    fn test_mime_empty_parts() {
        assert!(validate_mime_type("/plain").is_err());
        assert!(validate_mime_type("text/").is_err());
        assert!(validate_mime_type("/").is_err());
    }

    #[test]
    fn test_mime_multiple_slashes() {
        assert!(validate_mime_type("text/plain/extra").is_err());
    }

    #[test]
    fn test_mime_invalid_chars() {
        assert!(validate_mime_type("text/pla in").is_err()); // space
        assert!(validate_mime_type("text/pla@in").is_err()); // @
        assert!(validate_mime_type("text/pla{in").is_err()); // {
    }

    #[test]
    fn test_mime_too_long_parts() {
        let long = "a".repeat(128);
        assert!(validate_mime_type(&format!("{}/plain", long)).is_err());
        assert!(validate_mime_type(&format!("text/{}", long)).is_err());
        // Exactly 127 is fine
        let max = "a".repeat(127);
        assert!(validate_mime_type(&format!("{}/plain", max)).is_ok());
    }
}
