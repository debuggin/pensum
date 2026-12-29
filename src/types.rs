//! What the store holds.

use std::fmt;

/// Milliseconds since 1970 as a time that is short to read, for example "2025-03-01 14:00Z".
pub fn ms_to_text(ms: i64) -> String {
    let time = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default();
    time.format("%Y-%m-%d %H:%MZ").to_string()
}

/// Who makes a change: an agent by where it runs, its model and its conversation, or a person by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Author {
    Agent {
        /// Free: only who started the agent knows what it stands for.
        runner: String,
        /// Empty when the agent's program does not tell it.
        model: String,
        conversation: String,
    },
    Person {
        person: String,
    },
}

impl Author {
    /// Whether both are one conversation, whatever model speaks in it, or one person.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Agent { conversation, .. },
                Self::Agent {
                    conversation: other,
                    ..
                },
            ) => conversation == other,
            (Self::Person { person }, Self::Person { person: other }) => person == other,
            _ => false,
        }
    }
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Agent {
                runner,
                model,
                conversation,
            } => {
                let model = if model.is_empty() {
                    "model not told"
                } else {
                    model
                };
                write!(f, "{runner}/{model}/{conversation}")
            }
            Self::Person { person } => f.write_str(person),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Project {
    pub number: i64,
    pub name: String,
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
    /// How much its own lack hurts. What organises others has none.
    pub priority: Option<i64>,
    /// Who works on it.
    pub holder: Option<i64>,
}

/// The other end of a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbour {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub state: String,
}

/// The priority that counts: that of the most urgent item among this one, all it holds and all that wait for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Urgency {
    /// None for what organises others while nothing unfinished is in it and nothing waits for it.
    pub priority: Option<i64>,
    /// The item it comes from, unless it is the item's own.
    pub from: Option<String>,
}

/// A memory an item rests on, with the item or project that names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub memory: String,
    pub from: String,
}

#[derive(Debug, Clone)]
pub struct Comment {
    pub number: i64,
    pub at: i64,
    pub author: Author,
    pub text: String,
}

/// What the name of a comment begins with; its number follows. No tool begins its ids so, and no hash has a hyphen.
const COMMENT: &str = "c-";

impl Comment {
    /// The short name by which it is taken away, and under which its changes stand in the history: "c-12".
    pub fn name(&self) -> String {
        format!("{COMMENT}{}", self.number)
    }

    /// The number in the name of a comment, if this is one.
    pub fn number_in(name: &str) -> Option<i64> {
        name.strip_prefix(COMMENT)?.parse().ok()
    }
}

/// One change of an item or a project.
#[derive(Debug, Clone)]
pub struct Event {
    pub at: i64,
    pub author: Author,
    pub what: String,
    pub old: Option<String>,
    pub new: Option<String>,
    pub reason: Option<String>,
}
