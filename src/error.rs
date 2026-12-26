//! Errors a tool answers with: a code for programs and a sentence for readers.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    MissingRequiredField,
    InvalidFieldValue,
    TaskNotFound,
    FileNotFound,
    DependencyNotSatisfied,
    GatesNotSatisfied,
    UnknownTool,
    ReadOnly,
}

#[derive(Debug, Serialize)]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
            blocked_by: None,
            suggestion: None,
        }
    }

    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    pub fn missing_field(field: &str) -> Self {
        Self {
            field: Some(field.to_string()),
            ..Self::new(
                ErrorCode::MissingRequiredField,
                format!("{field} is required"),
            )
        }
    }

    pub fn invalid_value(field: &str, reason: impl Into<String>) -> Self {
        Self {
            field: Some(field.to_string()),
            ..Self::new(ErrorCode::InvalidFieldValue, reason)
        }
    }

    pub fn task_not_found(task_id: &str) -> Self {
        Self::new(
            ErrorCode::TaskNotFound,
            format!("Task not found: {task_id}"),
        )
    }

    pub fn deps_not_satisfied(blockers: &[String]) -> Self {
        Self {
            blocked_by: Some(blockers.to_vec()),
            ..Self::new(
                ErrorCode::DependencyNotSatisfied,
                format!(
                    "Task blocked by unsatisfied dependencies: {}",
                    blockers.join(", ")
                ),
            )
        }
        .with_suggestion(
            "Wait until they are done. list_tasks(ready=true) shows what can start now, scan(task=<id>, before=-1) all that this one waits for.",
        )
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
