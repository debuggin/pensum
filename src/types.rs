//! What the store holds, as the tools show it.

use serde::{Deserialize, Serialize, Serializer};

/// Milliseconds since 1970 as ISO 8601, for example "2025-03-01T14:00:00Z".
pub fn ms_to_iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn iso<S: Serializer>(ms: &i64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&ms_to_iso(*ms))
}

fn iso_opt<S: Serializer>(ms: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
    ms.map(ms_to_iso).serialize(s)
}

/// How urgent a task is, from 0 to 10; 10 is the most urgent.
pub type Priority = i32;

pub const PRIORITY_DEFAULT: Priority = 5;

pub fn parse_priority(s: &str) -> Priority {
    clamp_priority(s.parse().unwrap_or(PRIORITY_DEFAULT))
}

pub fn clamp_priority(p: Priority) -> Priority {
    p.clamp(0, 10)
}

pub const MAX_TITLE_LEN: usize = 80;

/// A title from a description: its first line, cut to the length of a title.
pub fn title_from(description: &str) -> String {
    let line = description.lines().next().unwrap_or_default().trim();
    if line.len() <= MAX_TITLE_LEN {
        return line.to_string();
    }
    let cut = &line[..line.floor_char_boundary(MAX_TITLE_LEN)];
    format!("{}...", cut.trim_end())
}

#[derive(Debug, Clone, Serialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub status: String,
    pub priority: Priority,
    /// Who holds the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "iso_opt")]
    pub claimed_at: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_estimate_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_actual_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "iso_opt")]
    pub started_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "iso_opt")]
    pub completed_at: Option<i64>,
    #[serde(serialize_with = "iso")]
    pub created_at: i64,
    #[serde(serialize_with = "iso")]
    pub updated_at: i64,
}

/// A task to be made together with its children.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskTreeInput {
    /// The id of a task that exists already and takes this place; nothing else but `children` and `blocked_by` counts.
    #[serde(rename = "ref")]
    pub ref_id: Option<String>,
    pub id: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<Priority>,
    pub points: Option<i32>,
    pub time_estimate_ms: Option<i64>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Tasks this one waits for: from earlier in the same tree, or from the store.
    #[serde(default)]
    pub blocked_by: Vec<String>,
    #[serde(default)]
    pub children: Vec<TaskTreeInput>,
}

/// A link between two tasks.
#[derive(Debug, Clone, Serialize)]
pub struct Dependency {
    #[serde(rename = "from")]
    pub from_task_id: String,
    #[serde(rename = "to")]
    pub to_task_id: String,
    #[serde(rename = "type")]
    pub dep_type: String,
}

/// One state a task was in: from when, until when, who brought it there, and why.
#[derive(Debug, Clone, Serialize)]
pub struct TaskSequenceEvent {
    pub id: i64,
    pub task_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(serialize_with = "iso")]
    pub timestamp: i64,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "iso_opt")]
    pub end_timestamp: Option<i64>,
}

/// Something kept with a task, numbered within its type.
#[derive(Debug, Clone, Serialize)]
pub struct Attachment {
    pub task_id: String,
    #[serde(rename = "type")]
    pub attachment_type: String,
    pub sequence: i32,
    pub name: String,
    pub mime_type: String,
    pub content: String,
    /// The file that holds the content, when it is not in the store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(serialize_with = "iso")]
    pub created_at: i64,
}

/// Someone who is connected and can hold tasks.
#[derive(Debug, Clone, Serialize)]
pub struct Worker {
    pub id: String,
    /// How many tasks it may be at work on at once.
    pub max_claims: i32,
    #[serde(serialize_with = "iso")]
    pub registered_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkerInfo {
    #[serde(flatten)]
    pub worker: Worker,
    /// How many tasks it is at work on.
    pub claim_count: i32,
}
