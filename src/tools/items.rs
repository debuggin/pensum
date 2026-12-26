//! Making, reading and changing items.

use super::{
    flag_arg, get_bool, get_number, get_string, get_strings, list_arg, make_reader, make_tool,
    number_arg, one_or_more, one_or_more_of, project, require_string, text_arg,
};
use crate::config::{Config, a};
use crate::db::{Database, Direction, ItemChange, ListQuery, NewItem, Updated};
use crate::error::ToolError;
use crate::store::Store;
use crate::types::{Author, Item, Neighbour, Urgency};
use anyhow::Result;
use rmcp::model::Tool;
use serde_json::{Map, Value, json};

pub const CREATE: &str = "create";
pub const BULK_UPDATE: &str = "bulk_update";

/// How many items a list has unless more are asked for.
const LIMIT: i64 = 50;

pub fn get_tools(config: &Config) -> Vec<Tool> {
    let (order, place) = (&config.links.order, &config.links.place);
    let states = &config.states;
    let kinds: Vec<&str> = config.kinds.keys().map(String::as_str).collect();
    let priority = || {
        let levels = config
            .priorities
            .iter()
            .map(|(level, why)| format!("{level}: {why}"));
        number_arg(&format!(
            "How much its own lack hurts. {}. What others wait for counts as urgent as the most urgent of them, by itself",
            levels.collect::<Vec<_>>().join("; ")
        ))
    };
    let of_kinds: Vec<String> = config
        .kinds
        .iter()
        .map(|(name, kind)| {
            let fields: Vec<&str> = kind.fields.keys().map(String::as_str).collect();
            let gates = config.gates_of(name, &states.new);
            let needs: Vec<&str> = gates
                .flat_map(|gate| gate.needs.iter().map(|need| need.subject().as_str()))
                .collect();
            let needs = if needs.is_empty() {
                String::new()
            } else {
                format!("; cannot be without {}", needs.join(", "))
            };
            format!("{name} ({}; has {}{needs})", kind.help, fields.join(", "))
        })
        .collect();
    let state = |description: &str| json!({ "type": "string", "enum": states.names(), "description": description });

    let mut create = vec![
        (
            "kind",
            json!({ "type": "string", "enum": kinds, "description": of_kinds.join("; ") }),
        ),
        ("title", text_arg("What it is, in one line")),
        ("priority", priority()),
        (
            place.name.as_str(),
            text_arg(
                "The id of the item it stands in; for one that holds others also the name of the project",
            ),
        ),
        (
            order.name.as_str(),
            one_or_more("What must be finished before it can start"),
        ),
        (order.back.as_str(), one_or_more("What waits for it")),
        (
            "memories",
            list_arg(
                "The ids of the memories it rests on; those of what it stands in and of its project hold for it anyway",
            ),
        ),
    ];
    let mut update = vec![
        ("id", text_arg("The item")),
        ("title", text_arg("The new title")),
        (
            "state",
            state(&format!(
                "The new state. '{}' makes you its holder, any other lets it go",
                states.held
            )),
        ),
        ("reason", text_arg("Why; kept in the history")),
        ("priority", priority()),
        (
            place.name.as_str(),
            text_arg(
                "The item, or the project, it stands in from now on; all it holds goes with it",
            ),
        ),
        (
            "memories",
            list_arg("All its own memories from now on; they take the place of those it has"),
        ),
    ];
    for field in config.field_names() {
        let helps = config
            .owners(field)
            .map(|(kind, field)| format!("Of {}: {}", a(kind), field.help));
        let help = helps.collect::<Vec<_>>().join(". ");
        let list = config.owners(field).any(|(_, field)| field.list);
        let schema = if list {
            one_or_more(&help)
        } else {
            text_arg(&help)
        };
        create.push((field, schema.clone()));
        update.push((field, schema));
    }
    update.push((
        "force",
        flag_arg(
            "Change it although another holds it, or claim it although it waits (default: false)",
        ),
    ));

    vec![
        make_tool(
            CREATE,
            "Make an item with everything it needs, in one call. The store gives it its id.",
            create,
            &["kind", "title", "priority", &place.name],
        ),
        make_reader(
            "get",
            "Read one item whole: its texts, its place, what it waits for, what waits for it, the memories that hold for it with where each comes from, and the comments.",
            vec![(
                "id",
                text_arg("The item; a part of the id does if it fits only one"),
            )],
            &["id"],
        ),
        make_reader(
            "list",
            "List items of a project, the newest first. Everything given must hold together. ready=true shows what can start now: the nearest stage first, then the most urgent.",
            vec![
                (
                    "project",
                    text_arg("The project (default: the only one there is; with memory, all)"),
                ),
                (
                    "ready",
                    flag_arg("Only work that nobody has begun and that waits for nothing"),
                ),
                (
                    "blocked",
                    flag_arg("Only what waits for something unfinished"),
                ),
                ("claimed", flag_arg("Only what somebody holds")),
                (
                    "lacking",
                    flag_arg(
                        "Only what lacks something that is asked of it, with what puts it right",
                    ),
                ),
                ("kind", one_or_more_of(&kinds, "Only these kinds")),
                (
                    "state",
                    one_or_more_of(&states.names(), "Only in one of these states"),
                ),
                (
                    place.name.as_str(),
                    text_arg("Only what stands in this item, or directly in this project"),
                ),
                (
                    "recursive",
                    flag_arg(&format!(
                        "With {}: everything below it, not only what stands directly in it",
                        place.name
                    )),
                ),
                (
                    order.name.as_str(),
                    text_arg("Only what waits for this item"),
                ),
                (
                    "memory",
                    one_or_more(
                        "Only what names one of these memories itself, as when it was replaced; what stands in such an item inherits it. The projects that name it are told too",
                    ),
                ),
                ("limit", number_arg("How many to return (default: 50)")),
                ("offset", number_arg("How many to pass over (default: 0)")),
            ],
            &[],
        ),
        make_tool(
            "claim",
            "Take an item and work on it. Returns it whole, as get does. Refused when another holds it or when it waits for something.",
            vec![
                ("id", text_arg("The item")),
                (
                    "force",
                    flag_arg("Claim it in spite of that (default: false)"),
                ),
            ],
            &["id"],
        ),
        make_tool(
            "update",
            "Change an item. What is not given stays as it is; an empty text takes a field away. Only who holds a claimed item changes it, unless forced.",
            update,
            &["id"],
        ),
        make_tool(
            BULK_UPDATE,
            "Bring several items into one state. Each goes by itself: the answer says which did and which did not, and why.",
            vec![
                ("ids", list_arg("The items")),
                ("state", state("The new state")),
                ("reason", text_arg("Why; kept in the history")),
                ("force", flag_arg("As with update (default: false)")),
            ],
            &["ids", "state"],
        ),
        make_reader(
            "scan",
            "Follow the links from an item. Each direction takes a number of steps: 0 for none, -1 for all.",
            vec![
                ("id", text_arg("The item to start from")),
                (
                    "before",
                    number_arg("Towards what it waits for (default: 0)"),
                ),
                (
                    "after",
                    number_arg("Towards what waits for it (default: 0)"),
                ),
                (
                    "above",
                    number_arg("Towards what it stands in (default: 0)"),
                ),
                ("below", number_arg("Towards what it holds (default: 0)")),
            ],
            &["id"],
        ),
        make_reader(
            "summary",
            "Count the items of a project in each state.",
            vec![(
                "project",
                text_arg("The project (default: the only one there is)"),
            )],
            &[],
        ),
    ]
}

/// The fields among the arguments, whatever kind they belong to.
fn fields(config: &Config, args: &Value) -> Result<Vec<(String, String)>> {
    let mut fields = Vec::new();
    for name in config.field_names() {
        let Some(values) = get_strings(args, name) else {
            continue;
        };
        let list = config.owners(name).any(|(_, field)| field.list);
        if list
            && let Some(word) = values
                .iter()
                .find(|v| v.trim().is_empty() || v.contains(char::is_whitespace))
        {
            // One empty text takes the field away, as with any other.
            if values.len() > 1 || !word.is_empty() {
                return Err(ToolError::invalid_value(
                    name,
                    format!(
                        "{name} is a list of single words; '{word}' is none. Give several as a list"
                    ),
                )
                .into());
            }
        }
        fields.push((name.to_string(), values.join("\n")));
    }
    Ok(fields)
}

/// An item as it stands in a list.
fn line(
    db: &Database,
    item: &Item,
    urgency: &Urgency,
    blocked_by: &[String],
) -> Result<Map<String, Value>> {
    let mut line = Map::new();
    let mut put = |key: &str, value: Value| line.insert(key.to_string(), value);
    put("id", json!(item.id));
    put("kind", json!(item.kind));
    put("title", json!(item.title));
    put("state", json!(item.state));
    put("priority", json!(urgency.priority));
    if let Some(from) = &urgency.from {
        put("own_priority", json!(item.priority));
        put("priority_from", json!(from));
    }
    put(&db.config().links.place.name, json!(item.stands_in));
    if let Some(holder) = item.holder {
        put("claimed_by", json!(db.author(holder)?));
    }
    if !blocked_by.is_empty() {
        put("blocked_by", json!(blocked_by));
    }
    Ok(line)
}

fn short(db: &Database, item: &Item) -> Result<Map<String, Value>> {
    line(db, item, &db.urgency(item)?, &db.blockers_of(item)?)
}

/// An item with everything that belongs to it.
fn whole(db: &Database, item: &Item) -> Result<Value> {
    let config = db.config();
    let (order, place) = (&config.links.order, &config.links.place);
    let mut view = short(db, item)?;
    let mut put = |key: &str, value: Value| view.insert(key.to_string(), value);
    put("long_id", json!(item.long_id));
    put("project", json!(db.project_of(item.project)?.name));
    if config.states.is_finished(&item.state)
        && let Some(reason) = db.reason_of_state(item.number)?
    {
        put("reason", json!(reason));
    }
    let definitions = &config.kind(&item.kind)?.fields;
    for (field, text) in db.fields(item)? {
        let list = definitions.get(&field).is_some_and(|field| field.list);
        let value = if list {
            json!(text.lines().collect::<Vec<_>>())
        } else {
            json!(text)
        };
        put(&field, value);
    }
    let around =
        |direction: Direction| -> Result<Vec<Neighbour>> { db.neighbours(item.number, direction) };
    put(&order.name, json!(around(Direction::Before)?));
    put(&order.back, json!(around(Direction::After)?));
    if config.kind(&item.kind)?.organises() {
        put(&place.back, json!(around(Direction::Below)?));
    }
    put("memories", json!(db.memories(item)?));
    put("comments", json!(db.comments(item.number)?));
    Ok(Value::Object(view))
}

pub fn create(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let config = db.config();
    let (order, place) = (&config.links.order, &config.links.place);
    let new = NewItem {
        kind: require_string(args, "kind")?,
        title: get_string(args, "title").unwrap_or_default(),
        priority: get_number(args, "priority"),
        place: get_string(args, &place.name),
        needs: get_strings(args, &order.name).unwrap_or_default(),
        needed_by: get_strings(args, &order.back).unwrap_or_default(),
        memories: get_strings(args, "memories").unwrap_or_default(),
        fields: fields(config, args)?,
    };
    changed(db, db.create(author, new)?)
}

pub fn get(db: &Database, args: &Value) -> Result<Value> {
    whole(db, &db.find(&require_string(args, "id")?)?)
}

pub fn list(db: &Database, args: &Value) -> Result<Value> {
    let config = db.config();
    let memories = get_strings(args, "memory").unwrap_or_default();
    // What rests on a memory is asked for when that one was replaced, wherever it is.
    let everywhere = !memories.is_empty() && get_string(args, "project").is_none();
    let project = (!everywhere).then(|| project(db, args)).transpose()?;
    let number = |key, default| get_number(args, key).unwrap_or(default).max(0) as usize;
    let (limit, offset) = (number("limit", LIMIT), number("offset", 0));
    let found = db.list(&ListQuery {
        project: project.clone(),
        kinds: get_strings(args, "kind").unwrap_or_default(),
        states: get_strings(args, "state").unwrap_or_default(),
        place: get_string(args, &config.links.place.name),
        recursive: get_bool(args, "recursive"),
        needs: get_string(args, &config.links.order.name),
        memories: memories.clone(),
        claimed: get_bool(args, "claimed"),
        ready: get_bool(args, "ready"),
        blocked: get_bool(args, "blocked"),
        lacking: get_bool(args, "lacking"),
        limit,
        offset,
    })?;
    let items = found
        .items
        .iter()
        .map(|listed| {
            let mut line = line(db, &listed.item, &listed.urgency, &listed.blocked_by)?;
            if let Some(missing) = &listed.missing {
                line.insert(
                    "missing".to_string(),
                    json!({ "lacks": missing.lacks, "put_right": missing.put_right }),
                );
            }
            Ok(Value::Object(line))
        })
        .collect::<Result<Vec<Value>>>()?;
    let mut answer = json!({ "total": found.total, "offset": offset, "items": items });
    if !memories.is_empty() {
        let projects = db.projects()?.into_iter().filter(|one| {
            project.as_ref().is_none_or(|name| *name == one.name)
                && one.memories.iter().any(|memory| memories.contains(memory))
        });
        answer["projects"] = projects.map(|one| json!(one.name)).collect();
    }
    Ok(answer)
}

pub fn claim(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let change = ItemChange {
        state: Some(db.config().states.held.clone()),
        force: get_bool(args, "force"),
        ..Default::default()
    };
    let claimed = db.update(author, &require_string(args, "id")?, change)?;
    whole(db, &claimed.item)
}

pub fn update(db: &Database, author: &Author, args: &Value) -> Result<Value> {
    let config = db.config();
    let change = ItemChange {
        title: get_string(args, "title"),
        priority: get_number(args, "priority"),
        place: get_string(args, &config.links.place.name),
        memories: get_strings(args, "memories"),
        fields: fields(config, args)?,
        state: get_string(args, "state"),
        reason: get_string(args, "reason"),
        force: get_bool(args, "force"),
    };
    changed(db, db.update(author, &require_string(args, "id")?, change)?)
}

/// A changed item with what followed from it.
fn changed(db: &Database, updated: Updated) -> Result<Value> {
    let mut answer = short(db, &updated.item)?;
    for (key, items) in [
        ("finished_with_it", &updated.finished_with_it),
        ("opened_with_it", &updated.opened_with_it),
    ] {
        if !items.is_empty() {
            let items = items
                .iter()
                .map(|item| json!({ "id": item.id, "title": item.title, "state": item.state }));
            answer.insert(key.to_string(), items.collect());
        }
    }
    if !updated.can_start_now.is_empty() {
        answer.insert("can_start_now".to_string(), json!(updated.can_start_now));
    }
    Ok(Value::Object(answer))
}

/// How many changes of one call stand in the queue at once. Those of others get in between, and wait for these few only.
const AT_ONCE: usize = 10;

/// Each item is a change of its own.
pub async fn bulk_update(store: &Store, author: &Author, args: Value) -> Result<Value> {
    let ids = get_strings(&args, "ids").unwrap_or_default();
    let (mut succeeded, mut failed) = (Vec::new(), Vec::new());
    for some in ids.chunks(AT_ONCE) {
        let mut waiting = Vec::with_capacity(some.len());
        for id in some {
            let mut one = args.clone();
            if let Some(fields) = one.as_object_mut() {
                fields.shift_remove("ids");
            }
            one["id"] = json!(id);
            let author = author.clone();
            waiting.push((id, store.hand_in(move |db| update(db, &author, &one))?));
        }
        for (id, answer) in waiting {
            match answer.get().await {
                Ok(item) => succeeded.push(
                    json!({ "id": item["id"], "title": item["title"], "state": item["state"] }),
                ),
                Err(e) => failed.push(json!({ "id": id, "error": e.to_string() })),
            }
        }
    }
    Ok(json!({ "succeeded": succeeded, "failed": failed }))
}

pub fn scan(db: &Database, args: &Value) -> Result<Value> {
    let item = db.find(&require_string(args, "id")?)?;
    let mut answer = json!({ "root": short(db, &item)? });
    for (key, direction) in [
        ("before", Direction::Before),
        ("after", Direction::After),
        ("above", Direction::Above),
        ("below", Direction::Below),
    ] {
        let depth = get_number(args, key).unwrap_or(0);
        if depth != 0 {
            answer[key] = json!(db.walk(item.number, direction, depth)?);
        }
    }
    Ok(answer)
}

pub fn summary(db: &Database, args: &Value) -> Result<Value> {
    let project = project(db, args)?;
    let counts = db.summary(&project)?;
    let total: i64 = counts.values().sum();
    Ok(json!({ "project": project, "counts": counts, "total": total }))
}
