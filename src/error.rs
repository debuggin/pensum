//! Errors a tool answers with: a sentence that says what is wrong and which call would be right, and a code for the
//! program itself.

use rmcp::ErrorData;
use rmcp::model::{CallToolResult, ContentBlock, MetaObject};
use serde_json::json;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// An argument that is not there, is unknown, or cannot be so.
    Invalid,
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

#[derive(Debug)]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
}

/// What an item lacks, all of it, and the call that puts it right.
#[derive(Debug)]
pub struct Missing {
    /// What cannot be: "p-2z25b cannot be completed".
    pub what: String,
    pub lacks: Vec<Lack>,
    pub put_right: String,
}

/// What one gate asks for in vain, and why it asks.
#[derive(Debug)]
pub struct Lack {
    /// Each with what it is.
    pub needs: Vec<String>,
    pub why: String,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}; missing:", self.what)?;
        for lack in &self.lacks {
            write!(f, "\n- {}. {}.", lack.needs.join(", "), lack.why)?;
        }
        write!(f, "\n{}", self.put_right)
    }
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// An argument that cannot be so.
    pub fn invalid_value(name: &str, why: impl fmt::Display) -> Self {
        Self::new(ErrorCode::Invalid, format!("{name}: {why}"))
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

/// What a call that gave no answer sends back. The agent reads why in either case; whether Pensum refused or broke is
/// for whoever reads the agents' records. A refusal says so in `_meta`, which no agent is shown but Claude Code and
/// Codex write down. A fault is an error of the protocol, which Codex and Antigravity keep apart from a tool's own no.
pub fn no_answer(why: &anyhow::Error) -> Result<CallToolResult, ErrorData> {
    let text = format!("{why:#}");
    if why.downcast_ref::<ToolError>().is_none() {
        return Err(ErrorData::internal_error(text, None));
    }
    let mut meta = MetaObject::new();
    meta.0.insert("outcome".into(), json!("refused"));
    Ok(CallToolResult::error(vec![ContentBlock::text(text)]).with_meta(Some(meta)))
}
