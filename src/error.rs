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
    /// What the gates ask for and these items do not have.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<Missing>,
}

/// What an item lacks, all of it, and the calls that put it right.
#[derive(Debug, Clone, Serialize)]
pub struct Missing {
    /// None for an item that is not made yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub lacks: Vec<Lack>,
    pub put_right: Vec<String>,
}

/// What one gate asks for in vain, and why it asks.
#[derive(Debug, Clone, Serialize)]
pub struct Lack {
    pub needs: Vec<String>,
    pub why: String,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lacks = self.lacks.iter();
        let lacks: Vec<String> = lacks
            .map(|lack| format!("{} ({})", lack.needs.join(", "), lack.why))
            .collect();
        let calls = self.put_right.join(", then ");
        write!(
            f,
            "Missing: {}. To put it right: {calls}.",
            lacks.join("; ")
        )
    }
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
            missing: Vec::new(),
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
