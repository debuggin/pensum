//! Errors a tool answers with: a code for programs and a sentence for readers.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    MissingRequiredField,
    InvalidFieldValue,
    NotFound,
    /// The part of an id that was given fits several items.
    SeveralFit,
    /// It would wait for itself.
    Circle,
    /// Another holds it.
    Held,
    Waits,
    GateNotMet,
    NoAuthor,
    UnknownTool,
    ReadOnly,
}

#[derive(Debug, Serialize)]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
        }
    }

    pub fn invalid_value(field: &str, reason: impl Into<String>) -> Self {
        Self {
            field: Some(field.to_string()),
            ..Self::new(ErrorCode::InvalidFieldValue, reason)
        }
    }

    pub fn read_only(name: &str) -> Self {
        Self::new(
            ErrorCode::ReadOnly,
            format!("{name} changes the store, and your token may only read"),
        )
    }

    pub fn unknown_tool(name: &str) -> Self {
        Self::new(ErrorCode::UnknownTool, format!("Unknown tool: {name}"))
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}
