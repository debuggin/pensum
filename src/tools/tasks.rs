//! Making, reading, changing and deleting tasks.

use super::attachments::{NewAttachment, add as add_attachment, mode_schema};
use super::{
    get_bool, get_i32, get_string, get_strings, make_tool, require_string, require_strings,
};
use crate::config::{Config, DependenciesConfig, StatesConfig};
use crate::db::Database;
use crate::db::deps::Direction;
use crate::db::tasks::{ListTasksQuery, NewTask, TaskChange};
use crate::error::ToolError;
use crate::types::{MAX_TITLE_LEN, Task, TaskTreeInput, title_from};
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Value, json};

pub fn get_tools(states: &StatesConfig) -> Vec<Tool> {
    let status = |description: &str| json!({ "type": "string", "enum": states.state_names(), "description": description });
    let text = |description: &str| json!({ "type": "string", "description": description });
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    let number = |description: &str| json!({ "type": "integer", "description": description });
    let texts = |description: &str| json!({ "type": "array", "items": { "type": "string" }, "description": description });
    let priority = || number("How urgent it is, 0 to 10; 10 is the most urgent (default: 5)");
    vec![
        make_tool(
            "create",
            "Make a task. Give a title, a description, or both; link it to others with link.",
            json!({
                "id": text("An id of your own; leave it out to get one"),
                "title": text("A short title (default: the first line of the description)"),
                "description": text("What is to be done"),
                "parent": text("The task it belongs to"),
                "priority": priority(),
                "points": number("Story points / complexity estimate"),
                "time_estimate_ms": number("Estimated duration in milliseconds"),
                "tags": texts("Words to find it by")
            }),
            &[],
        ),
        make_tool(
            "create_tree",
            "Make a task with its children, and theirs, in one change.",
            json!({
                "tree": {
                    "type": "object",
                    "description": "The task at the top",
                    "properties": {
                        "ref": text("The id of an existing task that takes this place"),
                        "id": text("An id of your own; leave it out to get one"),
                        "title": text("A short title (default: the first line of the description)"),
                        "description": text("What is to be done"),
                        "priority": priority(),
                        "points": number("Story points / complexity estimate"),
                        "time_estimate_ms": number("Estimated duration in milliseconds"),
                        "tags": texts("Words to find it by"),
                        "blocked_by": texts("Tasks it waits for: from earlier in this tree, or existing ones"),
                        "children": { "type": "array", "description": "Tasks of the same form that belong to it" }
                    }
                },
                "parent": text("The existing task the whole tree belongs to"),
                "child_type": text("The link from each task to its children (default: contains)"),
                "sibling_type": text("The link from each child to the next one, for example follows (default: none)")
            }),
            &["tree"],
        ),
        make_tool(
            "get",
            "Read one task: its fields, what it waits for, and a list of its attachments without their contents.",
            json!({ "task": text("The task") }),
            &["task"],
        ),
        make_tool(
            "list_tasks",
            "List tasks. Use one of ready, blocked, claimed, or parent with recursive, or the other filters together.",
            json!({
                "status": {
                    "oneOf": [
                        { "type": "string", "enum": states.state_names() },
                        { "type": "array", "items": { "type": "string" } }
                    ],
                    "description": "Only tasks in this state"
                },
                "ready": flag("Only new tasks that can be claimed now, the most urgent first"),
                "blocked": flag("Only new tasks that wait for unfinished ones"),
                "claimed": flag("Only tasks that a worker holds"),
                "owner": text("Only tasks this worker holds"),
                "parent": text("Only the children of this task; 'null' for tasks without a parent"),
                "recursive": flag("With parent: everything below it, not only its children"),
                "tags_any": texts("Only tasks with at least one of these tags"),
                "tags_all": texts("Only tasks with all of these tags"),
                "sort_by": { "type": "string", "enum": ["priority", "created_at", "updated_at"], "description": "What to sort by (default: created_at)" },
                "sort_order": { "type": "string", "enum": ["asc", "desc"], "description": "asc or desc (default: desc)" },
                "limit": number("How many to return (default: all)"),
                "offset": number("How many to pass over (default: 0)")
            }),
            &[],
        ),
        make_tool(
            "update",
            "Change a task. The state decides who holds it: to a timed state (working) you claim it, to any other you let it go. With assignee it goes to another worker, who still has to claim it. Only the holder changes a claimed task, unless forced.",
            json!({
                "worker_id": text("Your id"),
                "task": text("The task"),
                "assignee": text("The worker to give it to; it goes to the state assigned"),
                "status": status("The new state"),
                "title": text("The new title"),
                "description": text("The new description"),
                "priority": number("How urgent it is, 0 to 10; 10 is the most urgent"),
                "points": number("New points estimate"),
                "time_estimate_ms": number("Estimated duration in milliseconds"),
                "tags": texts("The new tags; they replace the old ones"),
                "reason": text("Why; kept in the history with a change of state"),
                "force": flag("Go over the claim of another worker, over unfinished blockers and over gates that allow it (default: false)"),
                "cascade": flag("When cancelling: cancel everything below it that is not finished too (default: false)"),
                "attachments": {
                    "type": "array",
                    "description": "What to keep with the task, as with attach",
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": text("What it is, for example note or commit"),
                            "name": text("A label"),
                            "content": text("The text"),
                            "mime": text("The MIME type"),
                            "mode": mode_schema()
                        },
                        "required": ["type", "content"]
                    }
                }
            }),
            &["worker_id", "task"],
        ),
        make_tool(
            "bulk_update",
            "Bring several tasks into one state. Each goes by itself: the answer says which did and which did not, and why.",
            json!({
                "worker_id": text("Your id"),
                "tasks": texts("The tasks"),
                "status": status("The new state"),
                "reason": text("Why; kept in the history"),
                "force": flag("As with update (default: false)")
            }),
            &["worker_id", "tasks", "status"],
        ),
        make_tool(
            "delete",
            "Delete a task. It is marked as deleted and leaves the lists; with obliterate it is gone for good, with its links, attachments and history.",
            json!({
                "worker_id": text("Your id"),
                "task": text("The task"),
                "cascade": flag("Delete everything below it too; without this a task with children stays (default: false)"),
                "reason": text("Why; kept with the task"),
                "obliterate": flag("Take it out of the store for good (default: false)"),
                "force": flag("Delete it although another worker holds it (default: false)")
            }),
            &["worker_id", "task"],
        ),
        make_tool(
            "scan",
            "Follow the links from a task. Each direction takes a number of steps: 0 for none, -1 for all.",
            json!({
                "task": text("The task to start from"),
                "before": number("Towards what it waits for (default: 0)"),
                "after": number("Towards what waits for it (default: 0)"),
                "above": number("Towards its parent and theirs (default: 0)"),
                "below": number("Towards its children and theirs (default: 0)")
            }),
            &["task"],
        ),
        make_tool(
            "status_summary",
            "Count the tasks in each state.",
            json!({ "parent": text("Count only this task and everything below it") }),
            &[],
        ),
    ]
}

/// The answer to a new task, with a hint when its title is too long to be read in a list.
fn made(task: &Task) -> Value {
    let mut answer = json!(task);
    if task.title.len() > MAX_TITLE_LEN || task.title.contains('\n') {
        answer["title_warning"] = json!(format!(
            "The title is longer than {MAX_TITLE_LEN} characters or one line; keep it short and put the rest into the description."
        ));
    }
    answer
}

pub fn create(db: &Database, states: &StatesConfig, args: Value) -> Result<Value> {
    let description = get_string(&args, "description");
    let title = get_string(&args, "title")
        .or_else(|| description.as_deref().map(title_from))
        .ok_or_else(|| ToolError::missing_field("title or description"))?;
    let new = NewTask {
        id: get_string(&args, "id"),
        title,
        description,
        parent: get_string(&args, "parent"),
        priority: get_i32(&args, "priority"),
        points: get_i32(&args, "points"),
        time_estimate_ms: args.get("time_estimate_ms").and_then(Value::as_i64),
        tags: get_strings(&args, "tags").unwrap_or_default(),
    };
    Ok(made(&db.create_task(new, states)?))
}

pub fn create_tree(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let tree: TaskTreeInput = match args.get("tree") {
        Some(tree) => serde_json::from_value(tree.clone())
            .map_err(|e| ToolError::invalid_value("tree", e.to_string()))?,
        None => return Err(ToolError::missing_field("tree").into()),
    };
    let ids = db.create_task_tree(
        tree,
        get_string(&args, "parent").as_deref(),
        get_string(&args, "child_type")
            .as_deref()
            .unwrap_or("contains"),
        get_string(&args, "sibling_type").as_deref(),
        &config.states,
        &config.dependencies,
    )?;
    Ok(json!({ "root": ids[0], "all_ids": ids, "count": ids.len() }))
}

pub fn get(db: &Database, deps: &DependenciesConfig, args: Value) -> Result<Value> {
    let task_id = require_string(&args, "task")?;
    let task = db
        .get_task(&task_id)?
        .ok_or_else(|| ToolError::task_not_found(&task_id))?;
    let mut answer = json!(task);
    answer["blocked_by"] = json!(db.get_blockers(&task_id, deps)?);
    answer["attachments"] = db
        .get_attachments(&task_id)?
        .iter()
        .map(|attachment| {
            let mut entry = json!(attachment);
            if let Some(fields) = entry.as_object_mut() {
                fields.remove("content");
                fields.remove("task_id");
            }
            entry
        })
        .collect();
    Ok(answer)
}

pub fn list_tasks(
    db: &Database,
    states: &StatesConfig,
    deps: &DependenciesConfig,
    args: Value,
) -> Result<Value> {
    let limit = get_i32(&args, "limit");
    let offset = get_i32(&args, "offset").unwrap_or(0).max(0);
    let status = get_strings(&args, "status");
    let owner = get_string(&args, "owner");
    let parent = get_string(&args, "parent");
    let (tags_any, tags_all) = (
        get_strings(&args, "tags_any"),
        get_strings(&args, "tags_all"),
    );
    let sort_by = get_string(&args, "sort_by");
    let sort_order = get_string(&args, "sort_order");
    let (by, order) = (sort_by.as_deref(), sort_order.as_deref());

    // These lists come whole and are cut to the page here; the general one is cut by the store.
    let whole = match &parent {
        Some(parent) if parent != "null" && get_bool(&args, "recursive") => {
            let mut below = db.walk(parent, Direction::Below, -1, deps)?;
            if let Some(status) = status.as_ref().filter(|s| !s.is_empty()) {
                below.retain(|t| status.contains(&t.status));
            }
            if owner.is_some() {
                below.retain(|t| t.worker_id == owner);
            }
            Some(below)
        }
        _ if get_bool(&args, "ready") => Some(db.get_ready_tasks(states, deps, by, order)?),
        _ if get_bool(&args, "blocked") => Some(db.get_blocked_tasks(states, deps, by, order)?),
        _ if get_bool(&args, "claimed") => Some(db.get_claimed_tasks(None)?),
        _ => None,
    };
    let mut tasks = match whole {
        Some(tasks) => tasks.into_iter().skip(offset as usize).collect(),
        None => {
            let query = ListTasksQuery {
                status: status.as_ref().and_then(|s| s.first()).map(String::as_str),
                owner: owner.as_deref(),
                parent_id: parent.as_deref().map(|p| (p != "null").then_some(p)),
                // One more than asked for shows whether there are more.
                limit: limit.map(|l| l + 1),
                offset,
                sort_by: by,
                sort_order: order,
            };
            if tags_any.is_some() || tags_all.is_some() {
                db.list_tasks_with_tag_filters(status.clone(), tags_any, tags_all, query)?
            } else {
                db.list_tasks(query)?
            }
        }
    };
    let has_more = limit.is_some_and(|l| tasks.len() > l as usize);
    if let Some(limit) = limit {
        tasks.truncate(limit as usize);
    }
    let tasks = tasks
        .iter()
        .map(|task| {
            let blockers = db.get_unsatisfied_blockers(&task.id, states, deps)?;
            let mut entry = json!(task);
            entry["blocked"] = json!(!blockers.is_empty());
            entry["blocked_by"] = json!(blockers);
            Ok(entry)
        })
        .collect::<Result<Vec<Value>>>()?;
    Ok(json!({ "tasks": tasks, "has_more": has_more, "offset": offset, "limit": limit }))
}

pub fn update(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let worker_id = require_string(&args, "worker_id")?;
    let task_id = require_string(&args, "task")?;
    let force = get_bool(&args, "force");
    let status = get_string(&args, "status");

    let mut attached: Vec<Value> = Vec::new();
    let mut attachment_warnings: Vec<String> = Vec::new();
    for entry in args
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key: &str| entry.get(key).and_then(Value::as_str);
        let (Some(attachment_type), Some(content)) = (field("type"), field("content")) else {
            attachment_warnings.push("Skipped an attachment without type or content".to_string());
            continue;
        };
        let new = NewAttachment {
            attachment_type,
            name: field("name").unwrap_or_default(),
            content,
            mime: field("mime"),
            mode: field("mode"),
            file: None,
            store_as_file: false,
        };
        match add_attachment(db, config, &task_id, &new) {
            Ok(added) => attached.push(added),
            Err(e) => {
                attachment_warnings.push(format!("Skipped attachment '{attachment_type}': {e}"))
            }
        }
    }

    let mut gates = crate::gates::Passed::default();
    if let Some(status) = &status {
        let task = db
            .get_task(&task_id)?
            .ok_or_else(|| ToolError::task_not_found(&task_id))?;
        if task.status != *status {
            gates = crate::gates::check_exit(db, config, &task, force)?;
        }
    }
    let mut reason: Vec<String> = get_string(&args, "reason").into_iter().collect();
    if !gates.skipped.is_empty() {
        reason.push(format!(
            "without these gates (force=true): {}",
            gates.skipped.join(", ")
        ));
    }

    let change = TaskChange {
        assignee: get_string(&args, "assignee"),
        title: get_string(&args, "title"),
        description: args
            .get("description")
            .map(|d| d.as_str().map(String::from)),
        status,
        priority: get_i32(&args, "priority"),
        points: args.get("points").map(|p| p.as_i64().map(|p| p as i32)),
        time_estimate_ms: args.get("time_estimate_ms").and_then(Value::as_i64),
        tags: get_strings(&args, "tags"),
        reason: (!reason.is_empty()).then(|| reason.join("; ")),
        force,
    };
    let (states, deps) = (&config.states, &config.dependencies);
    let (task, unblocked, completed_parents) =
        db.update_task(&task_id, &worker_id, change, states, deps)?;

    let mut cancelled = Vec::new();
    if get_bool(&args, "cascade") && task.status == "cancelled" {
        for below in db.walk(&task_id, Direction::Below, -1, deps)? {
            if !states.is_valid_transition(&below.status, "cancelled") {
                continue;
            }
            let change = TaskChange {
                status: Some("cancelled".to_string()),
                reason: Some(format!("cancelled with '{task_id}' above it")),
                force: true,
                ..Default::default()
            };
            db.update_task(&below.id, &worker_id, change, states, deps)?;
            cancelled.push(below.id);
        }
    }

    let mut answer = json!(task);
    let completed_parents: Vec<Value> = completed_parents
        .into_iter()
        .map(|(id, title)| json!({ "id": id, "title": title }))
        .collect();
    for (key, value) in [
        ("unblocked", json!(unblocked)),
        ("auto_completed", json!(completed_parents)),
        ("cascaded", json!(cancelled)),
        ("attachments_added", json!(attached)),
        ("attachment_warnings", json!(attachment_warnings)),
        ("gate_warnings", json!(gates.warnings)),
    ] {
        if value.as_array().is_some_and(|list| !list.is_empty()) {
            answer[key] = value;
        }
    }
    Ok(answer)
}

pub fn bulk_update(db: &Database, config: &Config, args: Value) -> Result<Value> {
    let task_ids = require_strings(&args, "tasks")?;
    require_string(&args, "worker_id")?;
    require_string(&args, "status")?;
    let (mut succeeded, mut failed) = (Vec::new(), Vec::new());
    for task_id in &task_ids {
        let mut one = args.clone();
        if let Some(fields) = one.as_object_mut() {
            fields.remove("tasks");
        }
        one["task"] = json!(task_id);
        match update(db, config, one) {
            Ok(task) => succeeded.push(json!({
                "id": task_id,
                "title": task["title"],
                "status": task["status"]
            })),
            Err(e) => failed.push(json!({ "id": task_id, "error": e.to_string() })),
        }
    }
    Ok(json!({ "succeeded": succeeded, "failed": failed, "total": task_ids.len() }))
}

pub fn delete(db: &Database, args: Value) -> Result<Value> {
    let obliterate = get_bool(&args, "obliterate");
    db.delete_task(
        &require_string(&args, "task")?,
        &require_string(&args, "worker_id")?,
        get_bool(&args, "cascade"),
        get_string(&args, "reason"),
        obliterate,
        get_bool(&args, "force"),
    )?;
    Ok(json!({ "success": true, "soft_deleted": !obliterate }))
}

pub fn scan(db: &Database, deps: &DependenciesConfig, args: Value) -> Result<Value> {
    let task_id = require_string(&args, "task")?;
    let root = db
        .get_task(&task_id)?
        .ok_or_else(|| ToolError::task_not_found(&task_id))?;
    let mut answer = json!({ "root": root });
    for (key, direction) in [
        ("before", Direction::Before),
        ("after", Direction::After),
        ("above", Direction::Above),
        ("below", Direction::Below),
    ] {
        let depth = get_i32(&args, key).unwrap_or(0);
        answer[key] = json!(db.walk(&task_id, direction, depth, deps)?);
    }
    Ok(answer)
}

pub fn status_summary(db: &Database, states: &StatesConfig, args: Value) -> Result<Value> {
    let (counts, total) = db.get_status_summary(get_string(&args, "parent").as_deref(), states)?;
    Ok(json!({ "counts": counts, "total": total }))
}
