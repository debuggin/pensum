//! Who is calling, as the settings of the caller's MCP client say it: given once, sent along with every request.

use crate::error::{ErrorCode, ToolError};
use crate::types::Author;
use axum::http::HeaderMap;

const RUNNER: &str = "Pensum-Runner";
const MODEL: &str = "Pensum-Model";
const CONVERSATION: &str = "Pensum-Conversation";
/// For a person, who has none of the three.
const PERSON: &str = "Pensum-Person";

/// The author in the headers of a request, or what is missing.
pub fn from_headers(headers: &HeaderMap) -> Result<Author, ToolError> {
    let part = |name: &str| {
        let value = headers.get(name)?;
        let text = std::str::from_utf8(value.as_bytes()).ok()?.trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    let refuse = |why: String| {
        ToolError::new(
            ErrorCode::NoAuthor,
            format!(
                "{why} An agent is told apart by {RUNNER}, {MODEL} and {CONVERSATION}, a person by {PERSON}. They \
                 are headers in the settings of the MCP client, given once for each agent; a call does not take them."
            ),
        )
    };
    let agent = [RUNNER, MODEL, CONVERSATION].map(|name| (name, part(name)));
    if let Some(person) = part(PERSON) {
        if agent.iter().any(|(_, value)| value.is_some()) {
            return Err(refuse(
                "This change names a person and an agent.".to_string(),
            ));
        }
        return Ok(Author::Person { person });
    }
    if let [(_, Some(runner)), (_, Some(model)), (_, Some(conversation))] = agent {
        return Ok(Author::Agent {
            runner,
            model,
            conversation,
        });
    }
    let missing: Vec<&str> = agent
        .iter()
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| *name)
        .collect();
    Err(refuse(format!(
        "This change has no full author; missing: {}.",
        missing.join(", ")
    )))
}
