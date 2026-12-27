//! Who is calling. The program an agent runs in says it by itself, each make in its own way, so that nobody types it and
//! an agent never passes for the one that started it. One of a make unknown here, and a person, say it in the headers.

use crate::tools::Caller;
use crate::types::Author;
use anyhow::{Context, Result};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const RUNNER: &str = "Pensum-Runner";
const MODEL: &str = "Pensum-Model";
const CONVERSATION: &str = "Pensum-Conversation";
/// For a person, who has none of the three.
const PERSON: &str = "Pensum-Person";

/// The project the caller works in.
const PROJECT: &str = "Project";

/// What the makes put into the `_meta` of a call. Codex and Antigravity name the conversation, which is another for each
/// agent; Claude Code only numbers its calls, and a hook tells who makes them.
const CODEX: &str = "x-codex-turn-metadata";
const ANTIGRAVITY: &str = "antigravity.google/conversation_id";
const CLAUDE_CALL: &str = "claudecode/toolUseId";

/// How long a note is kept. The call follows it at once, or when the user has allowed it, and may be sent once more.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// What the hook of Claude Code tells before a call; all else that it sends is passed over.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Note {
    #[serde(rename = "tool_use_id")]
    call: String,
    session_id: String,
    /// Only a subagent has one.
    agent_id: Option<String>,
    model: Option<String>,
}

/// The notes, kept by one task.
#[derive(Clone)]
pub struct Notes(mpsc::UnboundedSender<Asked>);

enum Asked {
    Keep(Note),
    Find(String, oneshot::Sender<Option<Note>>),
}

impl Notes {
    pub fn new() -> Self {
        let (asked, mut queue) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut kept = Kept::default();
            while let Some(asked) = queue.recv().await {
                match asked {
                    Asked::Keep(note) => kept.keep(note, Instant::now()),
                    // Nobody may be waiting for it any more.
                    Asked::Find(call, answer) => drop(answer.send(kept.notes.get(&call).cloned())),
                }
            }
        });
        Self(asked)
    }

    /// Keeps the note in the body of a hook's request.
    pub fn keep(&self, body: &[u8]) -> Result<()> {
        let note = serde_json::from_slice(body).context("not the note of a PreToolUse hook")?;
        self.0.send(Asked::Keep(note)).context("nobody keeps notes")
    }

    /// Who calls, by the headers of a request and the `_meta` of its call.
    pub async fn caller(&self, headers: &HeaderMap, meta: &Map<String, Value>) -> Caller {
        let note = match text(meta, CLAUDE_CALL) {
            Some(call) => self.find(call).await,
            None => None,
        };
        caller(headers, meta, note)
    }

    async fn find(&self, call: String) -> Option<Note> {
        let (answer, answered) = oneshot::channel();
        self.0.send(Asked::Find(call, answer)).ok()?;
        answered.await.ok()?
    }
}

impl Default for Notes {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
struct Kept {
    notes: HashMap<String, Note>,
    /// Their calls, the oldest first, each with its time.
    order: VecDeque<(Instant, String)>,
}

impl Kept {
    fn keep(&mut self, note: Note, now: Instant) {
        while let Some((at, call)) = self.order.front()
            && now.duration_since(*at) > KEPT
        {
            self.notes.remove(call);
            self.order.pop_front();
        }
        self.order.push_back((now, note.call.clone()));
        self.notes.insert(note.call.clone(), note);
    }
}

fn text(from: &Map<String, Value>, name: &str) -> Option<String> {
    let text = from.get(name)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn part(headers: &HeaderMap, name: &str) -> Option<String> {
    let value = headers.get(name)?;
    let text = std::str::from_utf8(value.as_bytes()).ok()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Who calls, by the headers, the `_meta` of the call and the note there is for it.
pub fn caller(headers: &HeaderMap, meta: &Map<String, Value>, note: Option<Note>) -> Caller {
    Caller {
        author: author(headers, meta, note),
        project: part(headers, PROJECT),
    }
}

/// The author, or what is missing.
fn author(
    headers: &HeaderMap,
    meta: &Map<String, Value>,
    note: Option<Note>,
) -> Result<Author, String> {
    let agent = [RUNNER, MODEL, CONVERSATION].map(|name| (name, part(headers, name)));
    let made = by_make(meta, note);
    if let Some(person) = part(headers, PERSON) {
        if made.is_some() || agent.iter().any(|(_, value)| value.is_some()) {
            return Err(refuse("This change names a person and an agent."));
        }
        return Ok(Author::Person { person });
    }
    let missing: Vec<&str> = agent
        .iter()
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| *name)
        .collect();
    let missing = missing.join(", ");
    let [(_, runner), (_, model), (_, conversation)] = agent;
    if let Some(made) = made {
        let made = made?;
        return Ok(Author::Agent {
            runner: runner.unwrap_or_else(|| made.make.to_string()),
            model: made.model.unwrap_or_default(),
            conversation: made.conversation,
        });
    }
    if let (Some(runner), Some(model), Some(conversation)) = (runner, model, conversation) {
        return Ok(Author::Agent {
            runner,
            model,
            conversation,
        });
    }
    Err(refuse(&format!(
        "This change has no full author; missing: {missing}."
    )))
}

fn refuse(why: &str) -> String {
    format!(
        "{why} An agent is told apart by {RUNNER}, {MODEL} and {CONVERSATION}, a person by {PERSON}. They are headers in \
         the settings of the MCP client, given once for each agent; a call does not take them. Claude Code, Codex and \
         Antigravity need none of them."
    )
}

/// What a make says about the agent that calls.
struct Made {
    make: &'static str,
    conversation: String,
    model: Option<String>,
}

/// None when the call comes from no make that is known here.
fn by_make(meta: &Map<String, Value>, note: Option<Note>) -> Option<Result<Made, String>> {
    if let Some(turn) = meta.get(CODEX).and_then(Value::as_object)
        && let Some(conversation) = text(turn, "thread_id")
    {
        return Some(Ok(Made {
            make: "codex",
            conversation,
            model: text(turn, "model"),
        }));
    }
    if let Some(conversation) = text(meta, ANTIGRAVITY) {
        return Some(Ok(Made {
            make: "antigravity",
            conversation,
            model: None,
        }));
    }
    text(meta, CLAUDE_CALL)?;
    let Some(note) = note else {
        return Some(without_note());
    };
    let conversation = match note.agent_id {
        Some(agent) => format!("{}/{agent}", note.session_id),
        None => note.session_id,
    };
    Some(Ok(Made {
        make: "claude-code",
        conversation,
        model: note.model,
    }))
}

/// A call of Claude Code of which no hook told: whose it is, main's or a subagent's, is not known.
fn without_note() -> Result<Made, String> {
    Err("This change has no author: Claude Code does not say by itself which agent calls, and no hook told it. In its \
         settings.json the entry for Pensum is missing under hooks, PreToolUse: matcher \"mcp__pensum__.*\", type \"http\", \
         url of this server with /caller in place of /mcp, and its token. deploy/install.sh of Pensum puts it there. Tell \
         the user; what only reads works without it."
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_goes_after_its_time() {
        let note = |call: &str| Note {
            call: call.to_string(),
            session_id: "s".into(),
            agent_id: None,
            model: None,
        };
        let (mut kept, start) = (Kept::default(), Instant::now());
        kept.keep(note("one"), start);
        kept.keep(note("two"), start + KEPT);
        assert_eq!(kept.notes.len(), 2);
        kept.keep(note("three"), start + KEPT + Duration::from_secs(1));
        let mut calls: Vec<&String> = kept.notes.keys().collect();
        calls.sort();
        assert_eq!(calls, ["three", "two"]);
        assert_eq!(kept.order.len(), 2);
    }
}
