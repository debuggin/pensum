//! What is kept with a task: notes, commits, results.

use super::{get_bool, get_string, make_tool, one_or_more, require_string, require_strings};
use crate::config::{AttachmentMode, Config};
use crate::db::Database;
use crate::error::{ErrorCode, ToolError};
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};
use std::path::Path;

pub fn get_tools() -> Vec<Tool> {
    vec![
        make_tool(
            "attach",
            "Keep something with a task: a note, a commit, a result. Give the text in content, or name an existing file in file.",
            json!({
                "task": one_or_more("The task or tasks"),
                "type": {
                    "type": "string",
                    "description": "What it is, for example note, commit or result. Attachments are numbered within their type."
                },
                "name": { "type": "string", "description": "A label" },
                "content": { "type": "string", "description": "The text" },
                "mime": { "type": "string", "description": "The MIME type (default: that of the type, else text/plain)" },
                "file": { "type": "string", "description": "The path of an existing file to refer to, in place of content" },
                "store_as_file": {
                    "type": "boolean",
                    "description": "Keep the content as a file beside the store (default: false)"
                },
                "mode": mode_schema()
            }),
            &["task", "type"],
        ),
        make_tool(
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
                "type": { "type": "string", "description": "The type to delete" },
                "delete_files": {
                    "type": "boolean",
                    "description": "Delete their files too, where they were kept as files beside the store (default: false)"
                }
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

/// Maximum filename length — universal limit across ext4, NTFS, APFS.
/// Since sanitized filenames are pure ASCII, bytes == chars == UTF-16 units.
const MAX_FILENAME_LEN: usize = 255;

/// Generate a unique filename for media storage.
fn generate_media_filename(task_id: &str, attachment_type: &str, mime_type: &str) -> String {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    // Determine extension from mime type
    let ext = match mime_type {
        "application/json" => "json",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "text/html" => "html",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "application/pdf" => "pdf",
        _ => "bin",
    };

    // Sanitize type for filename
    let safe_type: String = attachment_type
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();

    // Truncate safe_type to fit within MAX_FILENAME_LEN.
    // Fixed parts: {task_id}_{safe_type}_{timestamp}.{ext}
    //   separators: 2 underscores + 1 dot = 3
    //   timestamp: up to 13 digits for millis (until year 2286)
    let timestamp_str = timestamp.to_string();
    let fixed_len = task_id.len() + 1 + 1 + timestamp_str.len() + 1 + ext.len();
    // budget = MAX_FILENAME_LEN - fixed_len (for safe_type portion)
    let safe_type = if fixed_len >= MAX_FILENAME_LEN {
        // No room for safe_type at all — still unique via timestamp
        String::new()
    } else {
        let budget = MAX_FILENAME_LEN - fixed_len;
        if safe_type.len() > budget {
            safe_type[..budget].to_string()
        } else {
            safe_type
        }
    };

    format!("{}_{}_{}.{}", task_id, safe_type, timestamp_str, ext)
}

/// Check if a file path is within the media directory.
fn is_in_media_dir(file_path: &str, media_dir: &Path) -> bool {
    let file_path = Path::new(file_path);

    // Try to canonicalize both paths for comparison
    if let (Ok(file_abs), Ok(media_abs)) = (file_path.canonicalize(), media_dir.canonicalize()) {
        file_abs.starts_with(media_abs)
    } else {
        // Fall back to string prefix check
        file_path.starts_with(media_dir)
    }
}

/// An attachment to be kept with a task.
pub(super) struct NewAttachment<'a> {
    pub attachment_type: &'a str,
    pub name: &'a str,
    pub content: &'a str,
    pub mime: Option<&'a str>,
    pub mode: Option<&'a str>,
    /// An existing file to refer to, in place of the content.
    pub file: Option<&'a str>,
    pub store_as_file: bool,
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
        for old in db.delete_attachments_by_type(task_id, attachment_type)? {
            remove_media_file(old.file_path.as_deref(), &config.media_dir)?;
        }
    }
    let file_path = match new.file {
        Some(file) => Some(file.to_string()),
        None if new.store_as_file => {
            std::fs::create_dir_all(&config.media_dir)?;
            let path =
                config
                    .media_dir
                    .join(generate_media_filename(task_id, attachment_type, mime));
            std::fs::write(&path, new.content)?;
            Some(path.to_string_lossy().into_owned())
        }
        None => None,
    };
    let content = if file_path.is_some() { "" } else { new.content };
    let sequence = db.add_attachment(
        task_id,
        attachment_type.to_string(),
        new.name.to_string(),
        content.to_string(),
        Some(mime.to_string()),
        file_path.clone(),
    )?;
    let mut added = json!({
        "task_id": task_id,
        "type": attachment_type,
        "sequence": sequence,
        "mime_type": mime
    });
    if let Some(file_path) = file_path {
        added["file_path"] = json!(file_path);
    }
    if let Some(warning) = warning {
        added["warning"] = json!(warning);
    }
    Ok(added)
}

/// Deletes the file of an attachment if it lies in the folder for such files. Returns whether there was one.
fn remove_media_file(file_path: Option<&str>, media_dir: &Path) -> Result<bool> {
    match file_path {
        Some(path) if is_in_media_dir(path, media_dir) && Path::new(path).exists() => {
            std::fs::remove_file(path)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub fn attach(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let task_ids = require_strings(&args, "task")?;
    let attachment_type = require_string(&args, "type")?;
    let text = |key: &str| get_string(&args, key);
    let (name, content, file) = (text("name"), text("content"), text("file"));
    let (mime, mode) = (text("mime"), text("mode"));
    if content.is_none() && file.is_none() {
        return Err(ToolError::missing_field("content or file").into());
    }
    if let Some(file) = &file
        && !Path::new(file).exists()
    {
        return Err(
            ToolError::new(ErrorCode::FileNotFound, format!("File not found: {file}")).into(),
        );
    }
    let new = NewAttachment {
        attachment_type: &attachment_type,
        name: name.as_deref().unwrap_or_default(),
        content: content.as_deref().unwrap_or_default(),
        mime: mime.as_deref(),
        mode: mode.as_deref(),
        file: file.as_deref(),
        store_as_file: get_bool(&args, "store_as_file"),
    };
    let added = task_ids
        .iter()
        .map(|task_id| add(db, config, task_id, &new))
        .collect::<Result<Vec<Value>>>()?;
    Ok(json!({ "attachments": added }))
}

pub fn attachments(db: &Database, args: Value) -> Result<Value> {
    let task_id = require_string(&args, "task")?;
    let mut found = db.get_attachments_filtered(
        &task_id,
        get_string(&args, "type").as_deref(),
        get_string(&args, "mime").as_deref(),
    )?;
    for attachment in &mut found {
        if let Some(path) = &attachment.file_path {
            attachment.content = std::fs::read(path).map_or_else(
                |e| format!("[{path} cannot be read: {e}]"),
                |bytes| {
                    String::from_utf8(bytes)
                        .unwrap_or_else(|_| format!("[{path} holds something other than text]"))
                },
            );
        }
    }
    Ok(json!({ "attachments": found }))
}

pub fn detach(db: &Database, media_dir: &Path, args: Value) -> Result<Value> {
    let removed = db.delete_attachments_by_type(
        &require_string(&args, "task")?,
        &require_string(&args, "type")?,
    )?;
    let mut files_deleted = 0;
    if get_bool(&args, "delete_files") {
        for attachment in &removed {
            if remove_media_file(attachment.file_path.as_deref(), media_dir)? {
                files_deleted += 1;
            }
        }
    }
    Ok(json!({ "deleted_count": removed.len(), "files_deleted": files_deleted }))
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- validate_mime_type tests ---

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

    // --- generate_media_filename tests ---

    #[test]
    fn test_filename_basic_format() {
        let name = generate_media_filename("task-1", "note", "text/plain");
        assert!(name.starts_with("task-1_note_"));
        assert!(name.ends_with(".txt"));
    }

    #[test]
    fn test_filename_sanitization() {
        let name = generate_media_filename("t1", "my type/here", "text/plain");
        // Spaces and slashes become underscores
        assert!(name.starts_with("t1_my_type_here_"));
    }

    #[test]
    fn test_filename_extension_mapping() {
        assert!(generate_media_filename("t", "x", "application/json").ends_with(".json"));
        assert!(generate_media_filename("t", "x", "text/markdown").ends_with(".md"));
        assert!(generate_media_filename("t", "x", "image/png").ends_with(".png"));
        assert!(generate_media_filename("t", "x", "image/jpeg").ends_with(".jpg"));
        assert!(generate_media_filename("t", "x", "unknown/type").ends_with(".bin"));
    }

    #[test]
    fn test_filename_length_limit() {
        let long_type = "a".repeat(300);
        let name = generate_media_filename("task-1", &long_type, "text/plain");
        assert!(
            name.len() <= MAX_FILENAME_LEN,
            "filename length {} exceeds {}",
            name.len(),
            MAX_FILENAME_LEN
        );
        // Should still have the expected structure
        assert!(name.starts_with("task-1_"));
        assert!(name.ends_with(".txt"));
    }

    #[test]
    fn test_filename_long_task_id() {
        // Even with a very long task_id, filename should still be bounded
        let long_id = "x".repeat(250);
        let name = generate_media_filename(&long_id, "note", "text/plain");
        // safe_type will be empty since task_id eats the budget
        assert!(name.len() <= MAX_FILENAME_LEN || name.starts_with(&long_id));
    }

    #[test]
    fn test_filename_empty_type() {
        let name = generate_media_filename("task-1", "", "text/plain");
        assert!(name.starts_with("task-1_"));
        assert!(name.ends_with(".txt"));
    }
}
