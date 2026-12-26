//! What the store holds.

use serde::{Serialize, Serializer};

/// Milliseconds since 1970 as ISO 8601, for example "2025-03-01T14:00:00Z".
pub fn ms_to_iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn iso<S: Serializer>(ms: &i64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&ms_to_iso(*ms))
}

/// Who makes a change: an agent by where it runs, its model and its conversation, or a person by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(untagged)]
pub enum Author {
    Agent {
        /// Free: only who started the agent knows what it stands for.
        runner: String,
        model: String,
        conversation: String,
    },
    Person {
        person: String,
    },
}

#[derive(Debug, Clone)]
pub struct Project {
    pub number: i64,
    pub name: String,
    /// What the ids of its items begin with.
    pub prefix: String,
}

/// An item without its texts and links.
#[derive(Debug, Clone)]
pub struct Item {
    pub number: i64,
    /// The short id, which everybody uses.
    pub id: String,
    pub long_id: String,
    pub project: i64,
    /// The item it stands in; without one it stands in its project.
    pub place: Option<i64>,
    /// The id of that item, or the name of the project.
    pub stands_in: String,
    pub kind: String,
    pub title: String,
    pub state: String,
    /// How much its own lack hurts.
    pub priority: i64,
    /// Who works on it.
    pub holder: Option<i64>,
}

/// The other end of a link.
#[derive(Debug, Clone, Serialize)]
pub struct Neighbour {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub state: String,
}

/// The priority that counts: that of the most urgent item among this one and all that wait for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Urgency {
    pub priority: i64,
    /// The waiting item it comes from, unless it is the item's own.
    pub from: Option<String>,
}

/// A memory an item rests on, with the item or project that names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Memory {
    pub memory: String,
    pub from: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comment {
    pub number: i64,
    pub item: String,
    #[serde(serialize_with = "iso")]
    pub at: i64,
    pub author: Author,
    pub text: String,
    /// Whether it asks something.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub question: bool,
    /// The question it answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<i64>,
}

/// One change of an item or a project.
#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub number: i64,
    /// The id of the item, or the name of the project.
    pub of: String,
    #[serde(serialize_with = "iso")]
    pub at: i64,
    pub author: Author,
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
