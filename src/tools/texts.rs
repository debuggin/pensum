//! What an agent reads about the tools: their descriptions and their arguments. The fields, the priorities and the names
//! of links and states come from the settings.

use crate::config::{Config, Field, MEMORIES_HELP, PROJECT, a};
use rmcp::model::{JsonObject, MetaObject, Tool, ToolAnnotations};
use serde_json::{Value, json};

/// What an agent is told when it connects.
pub const INSTRUCTIONS: &str = "\
The task store: what is to be done, in which order, who does it, and what became of it. next shows what to do now. \
Keep an item true while you work on it: claim it when you start, comment what you find, change what is no longer so, \
complete it when it is shown to be done. Before you change something, find what uses it: that has to hold \
afterwards as well.";

fn text(help: &str) -> Value {
    if help.is_empty() {
        json!({ "type": "string" })
    } else {
        json!({ "type": "string", "description": help })
    }
}

fn number(help: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "description": help })
}

fn list(help: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": help })
}

fn list_of(names: &[&str], help: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string", "enum": names }, "description": help })
}

/// The changes that do nothing when the same call comes a second time.
const SAFE_TO_REPEAT: [&str; 2] = ["complete", "close"];

/// Claude Code and Antigravity show an agent only the names of the tools at first, unless a tool has this mark.
const SHOWN_AT_ONCE: [&str; 2] = ["anthropic/alwaysLoad", "antigravity/alwaysLoad"];

fn tool(name: &str, reads: bool, help: &str, args: Vec<(&str, Value)>, needed: &[&str]) -> Tool {
    let args = args.into_iter();
    let args: JsonObject = args.map(|(name, arg)| (name.to_string(), arg)).collect();
    let schema = JsonObject::from_iter([
        ("type".to_string(), json!("object")),
        ("properties".to_string(), Value::Object(args)),
        ("required".to_string(), json!(needed)),
        ("additionalProperties".to_string(), json!(false)),
    ]);
    let hints = ToolAnnotations::new()
        .read_only(reads)
        .idempotent(reads || SAFE_TO_REPEAT.contains(&name));
    let shown = SHOWN_AT_ONCE.map(|mark| (mark.to_string(), json!(true)));
    Tool::new(name.to_string(), help.to_string(), schema)
        .with_annotations(hints)
        .with_meta(MetaObject(JsonObject::from_iter(shown)))
}

/// The arguments for these fields, each with the kinds that have it and what it is there.
fn fields(config: &Config, wanted: impl Fn(&str, &str, &Field) -> bool) -> Vec<(&str, Value)> {
    let mut fields = Vec::new();
    for name in config.field_names() {
        let owners = config
            .owners(name)
            .filter(|(kind, field)| wanted(kind, name, field));
        let owners: Vec<(&str, &Field)> = owners.collect();
        let Some((_, first)) = owners.first() else {
            continue;
        };
        let helps = owners
            .iter()
            .map(|(kind, field)| format!("{kind}: {}", field.help));
        let help = helps.collect::<Vec<_>>().join(". ");
        fields.push((name, if first.list { list(&help) } else { text(&help) }));
    }
    fields
}

/// The kinds with what they are and what each cannot be without in this state.
fn kinds(config: &Config, state: &str) -> Vec<String> {
    let kinds = config.kinds.iter().map(|(kind, definition)| {
        let gates = config
            .gates_of(kind, state)
            .filter(|gate| state == config.states.new || gate.state.is_some());
        let needs = gates.flat_map(|gate| gate.needs.iter().map(|need| need.subject().as_str()));
        let needs = needs.filter(|need| definition.fields.contains_key(*need));
        let needs: Vec<&str> = needs.collect();
        (kind, needs)
    });
    kinds
        .filter(|(_, needs)| !needs.is_empty())
        .map(|(kind, needs)| format!("{} needs {}", a(kind), needs.join(", ")))
        .collect()
}

/// All tools, as these settings make them.
pub fn all(config: &Config) -> Vec<Tool> {
    let (order, place, states) = (&config.links.order, &config.links.place, &config.states);
    let id = || text("The item's id");
    // Its description begins with the kinds that have it, like that of a field.
    let work = config.work_kinds().join(", ");
    let organising: Vec<String> = config
        .organising_kinds()
        .iter()
        .map(|kind| a(kind))
        .collect();
    let organising = organising.join(" or ");
    let none =
        format!("Not for {organising}, which counts as urgent as the most urgent item in it");
    let priority = || json!({ "type": "integer", "description": format!("{work}: How much its lack hurts, on its own. {none}. {}", config.levels()) });
    let before = || list("The items that must be finished before this one can start");
    let after = || list("The items that wait for this one; none, when nothing does");
    let project = || text("Another project than your own");
    let kind_names: Vec<&str> = config.kinds.keys().map(String::as_str).collect();
    let with_project = [kind_names.as_slice(), &[PROJECT]].concat();
    let what: Vec<String> = config
        .kinds
        .iter()
        .map(|(name, kind)| format!("{name}: {}", kind.help))
        .collect();
    let what = format!(
        "{}. {PROJECT}: the top of everything, with a title",
        what.join(". ")
    );

    let mut add = vec![
        (
            "kind",
            json!({ "type": "string", "enum": with_project, "description": what }),
        ),
        ("title", text("What it is, in one line")),
        ("priority", priority()),
        (
            place.name.as_str(),
            text("The item it stands in, or for one that holds others also the project"),
        ),
        (order.name.as_str(), before()),
        (order.back.as_str(), after()),
        ("memories", list(MEMORIES_HELP)),
    ];
    add.extend(fields(config, |_, _, field| !field.at_end));

    let mut change = vec![
        ("id", id()),
        ("title", text("")),
        (
            "priority",
            json!({ "type": "integer", "description": format!("{work}: How much its lack hurts, on its own. {none}") }),
        ),
        (
            place.name.as_str(),
            text("The item it stands in from now on"),
        ),
        (
            order.name.as_str(),
            list("More that must be finished before it can start"),
        ),
        (order.back.as_str(), list("More that waits for it")),
        ("memories", list("More memories it rests on")),
    ];
    for name in config.field_names() {
        let is_list = config.owners(name).any(|(_, field)| field.list);
        change.push((
            name,
            if is_list {
                list("More of them")
            } else {
                text("")
            },
        ));
    }
    change.extend([
        ("remove", list("What goes from its links, memories, lists and comments: the ids or hashes, or the names of comments, such as c-12")),
        ("old", text("One passage of its texts or comments, exactly as it stands there, to change it alone")),
        ("new", text("What stands there instead")),
        (
            "state",
            json!({ "type": "string", "enum": [states.new], "description": "Opens again what is finished. claim, complete and close are tools of their own" }),
        ),
        ("reason", text("Why, for the history")),
    ]);

    let mut complete = vec![("id", id())];
    complete.extend(fields(config, |kind, name, field| {
        field.at_end || config.asks_at_end(kind, name)
    }));

    vec![
        tool(
            "next",
            true,
            "First your own items across all projects, claimed, given back or with news. Then what can start in one project, most urgent first, each with why. If several projects exist and none is set or named, it asks which one after showing yours.",
            vec![("limit", number("How many (10)")), ("project", project())],
            &[],
        ),
        tool(
            "read",
            true,
            "One item as a whole brief: its texts, the few memories nearest to it, whose links lead to the rest, what it waits for, what it makes possible, and the comments, each with its name, all as it is now. With old_texts also what was changed. With the name of a project: what is in it.",
            vec![
                ("id", text("The item's id, or the name of a project")),
                (
                    "old_texts",
                    json!({ "type": "boolean", "description": "List as well what was changed in it, by whom, when and why, with the old texts of the item and its comments" }),
                ),
            ],
            &["id"],
        ),
        tool(
            "find",
            true,
            "Finds items by what a question means and by the words in them, the best first. Look here before you add one: it may be there already. There is always a nearest one; whether it is what you mean its title tells, or read. Without questions it lists all that fit the rest, the newest first.",
            vec![
                (
                    "questions",
                    list(
                        "One thing in each; each is searched alone. An id, the hash of a commit or one word alone finds what has it",
                    ),
                ),
                ("state", list_of(&states.names(), "Only in these states")),
                ("kind", list_of(&kind_names, "Only these kinds")),
                (
                    "memory",
                    list("Only what names one of these memories, as when it was replaced"),
                ),
                (
                    "limit",
                    number("The most answers for each question (5), or in the list (20)"),
                ),
                ("project", project()),
            ],
            &[],
        ),
        tool(
            "add",
            false,
            &format!(
                "Makes a new item of a kind ({}), with its place and links, in one call. It needs a title, {} and, but for {organising}, a priority from {} to {}; {}. Somebody else will do it with nothing but this item.",
                kind_names.join(", "),
                place.name,
                config.priorities.keys().next().copied().unwrap_or_default(),
                config.priorities.keys().last().copied().unwrap_or_default(),
                kinds(config, &states.new).join("; ")
            ),
            add,
            &["kind", "title"],
        ),
        tool(
            "claim",
            false,
            "Makes an item yours before you start on it, so that nobody else does it too. Gives back the same brief as read. With give_back you let it go again.",
            vec![
                ("id", id()),
                (
                    "give_back",
                    text(
                        "You stop here and others can take it: what was done, what it showed, what is left. This is itself the comment that others will read",
                    ),
                ),
            ],
            &["id"],
        ),
        tool(
            "comment",
            false,
            "Adds a comment to an item, by its id and the text: what you found, a question, where it stands. What makes the item itself untrue is put right with change.",
            vec![("id", id()), ("text", text("What there is to say"))],
            &["id", "text"],
        ),
        tool(
            "change",
            false,
            "Changes any field, link or comment of an item; give only what changes. Give a whole text only for an empty field. Give old and new to replace one passage of a text or comment. What you give for links, memories and lists is added; remove=[ids] takes away, also a comment, by the name that read shows. read with old_texts shows what stood there before.",
            change,
            &["id"],
        ),
        tool(
            "complete",
            false,
            &format!(
                "The work is done and shown, whoever claimed it. {}. Whoever reads it as completed relies on all of it being shown; what is still open is told with comment.",
                sentence(&kinds(config, &states.done))
            ),
            complete,
            &["id"],
        ),
        tool(
            "close",
            false,
            "The item is not needed any more. Work that was done has its end in complete.",
            vec![("id", id()), ("reason", text("Why it is not needed"))],
            &["id", "reason"],
        ),
    ]
}

/// Parts of a sentence, the first with a capital.
fn sentence(parts: &[String]) -> String {
    let joined = parts.join("; ");
    let mut signs = joined.chars();
    signs.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(signs).collect()
    })
}
