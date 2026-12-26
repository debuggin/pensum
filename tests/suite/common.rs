//! A store to try things on, and somebody who calls the tools.

use pensum::config::Config;
use pensum::db::{Database, Direction};
use pensum::tools;
use pensum::types::Author;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Two commits.
pub const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
pub const OTHER_HASH: &str = "89abcdef0123456789abcdef0123456789abcdef";

pub fn agent(model: &str, conversation: &str) -> Author {
    Author::Agent {
        runner: "somewhere".into(),
        model: model.into(),
        conversation: conversation.into(),
    }
}

/// A caller with a store of its own in memory.
pub struct Caller {
    pub db: Database,
    pub author: Author,
}

impl Caller {
    /// With an empty store and settings that differ from the built-in ones by this text.
    pub fn with(settings: &str) -> Self {
        let config = Arc::new(Config::from_text(settings).unwrap());
        Self {
            db: Database::open_in_memory(config).unwrap(),
            author: agent("model-1", "talk-1"),
        }
    }

    /// With the project Alpha and nothing in it, and no gates, so that a test makes only what it is about.
    pub fn new() -> Self {
        Self::with_alpha("gates: []")
    }

    /// With the project Alpha and the settings as they are built in.
    pub fn with_gates() -> Self {
        Self::with_alpha("")
    }

    pub fn with_alpha(settings: &str) -> Self {
        let caller = Self::with(settings);
        caller.project("Alpha", "al");
        caller
    }

    pub fn project(&self, name: &str, prefix: &str) {
        self.ok(
            "add",
            json!({ "kind": "project", "title": name, "prefix": prefix }),
        );
    }

    /// Calls a tool as the server does. The error is what the caller reads.
    pub fn call(&self, name: &str, args: Value) -> Result<String, String> {
        self.call_as(&self.author, name, args)
    }

    pub fn call_as(&self, author: &Author, name: &str, args: Value) -> Result<String, String> {
        self.call_from(None, author, name, args)
    }

    /// Calls a tool as one whose settings name a project.
    pub fn call_from(
        &self,
        project: Option<&str>,
        author: &Author,
        name: &str,
        args: Value,
    ) -> Result<String, String> {
        let tools = tools::all(self.db.config());
        let tool = tools.iter().find(|tool| tool.name == name);
        let tool = tool.unwrap_or_else(|| panic!("there is no tool {name}"));
        let caller = tools::Caller {
            author: Ok(author.clone()),
            project: project.map(String::from),
        };
        tools::checked(self.db.config(), tool, args)
            .and_then(|args| tools::run(&self.db, &caller, name, &args))
            .map_err(|e| format!("{e:#}"))
    }

    pub fn ok(&self, name: &str, args: Value) -> String {
        self.call(name, args.clone())
            .unwrap_or_else(|e| panic!("{name}({args}) was refused: {e}"))
    }

    pub fn refused(&self, name: &str, args: Value) -> String {
        match self.call(name, args.clone()) {
            Ok(answer) => panic!("{name}({args}) was not refused: {answer}"),
            Err(why) => why,
        }
    }

    /// Makes an item and returns its id.
    pub fn make(&self, kind: &str, title: &str, place: &str) -> String {
        self.make_with(kind, title, place, json!({}))
    }

    pub fn make_with(&self, kind: &str, title: &str, place: &str, more: Value) -> String {
        let mut args = json!({ "kind": kind, "title": title, "priority": 3, "belongs_to": place });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        id(&self.ok("add", args))
    }

    /// Makes an item with all that the built-in gates ask of its kind.
    pub fn make_whole(&self, kind: &str, title: &str, place: &str) -> String {
        self.make_with(kind, title, place, whole(kind))
    }

    /// What the store has of an item, as data.
    pub fn get(&self, id: &str) -> Value {
        let db = &self.db;
        let item = db.find(id).unwrap();
        let mut view = Map::new();
        let mut put = |key: &str, value: Value| view.insert(key.to_string(), value);
        for (key, value) in [
            ("id", &item.id),
            ("long_id", &item.long_id),
            ("kind", &item.kind),
            ("title", &item.title),
            ("state", &item.state),
            ("belongs_to", &item.stands_in),
        ] {
            put(key, json!(value));
        }
        put("own_priority", json!(item.priority));
        let urgency = db.urgency(&item).unwrap();
        put("priority", json!(urgency.priority));
        put("priority_from", json!(urgency.from));
        put("blocked_by", json!(db.blockers_of(&item).unwrap()));
        let holder = item.holder.map(|holder| db.author(holder).unwrap());
        put("claimed_by", json!(holder.map(|holder| holder.to_string())));
        put("reason", json!(db.reason_of_state(item.number).unwrap()));
        let kinds = &db.config().kinds;
        for (field, text) in db.fields(&item).unwrap() {
            let list = kinds[&item.kind].fields[&field].list;
            put(
                &field,
                if list {
                    json!(text.lines().collect::<Vec<_>>())
                } else {
                    json!(text)
                },
            );
        }
        for (key, direction) in [
            ("depends_on", Direction::Before),
            ("makes_possible", Direction::After),
            ("holds", Direction::Below),
        ] {
            let others = db.neighbours(item.number, direction).unwrap();
            put(key, others.into_iter().map(|other| other.id).collect());
        }
        let memories = db.memories(&item).unwrap();
        let memories = memories.iter().map(|m| json!([m.memory, m.from]));
        put("memories", memories.collect());
        let comments = db.comments(item.number).unwrap();
        let comments = comments
            .iter()
            .map(|c| json!([c.author.to_string(), c.text]));
        put("comments", comments.collect());
        Value::Object(view)
    }

    /// What was changed in an item, the oldest first: what, from what, to what, by whom and why.
    pub fn history(&self, id: &str) -> Vec<Value> {
        let item = self.db.find(id).unwrap();
        let events = self.db.history(item.number).unwrap();
        let events = events.into_iter();
        events
            .map(|e| json!({ "what": e.what, "old": e.old, "new": e.new, "author": e.author.to_string(), "reason": e.reason }))
            .collect()
    }

    /// The titles of the items that find lists.
    pub fn titles(&self, args: Value) -> Vec<String> {
        titles(&self.ok("find", args))
    }

    /// The titles of what can start.
    pub fn next(&self) -> Vec<String> {
        titles(&self.ok("next", json!({ "limit": 100 })))
    }

    /// Finishes a task with all that is asked for.
    pub fn complete(&self, id: &str) -> String {
        self.ok(
            "complete",
            json!({ "id": id, "implementation": "built", "commits": [HASH] }),
        )
    }

    pub fn close(&self, id: &str) -> String {
        self.ok("close", json!({ "id": id, "reason": "not needed" }))
    }

    pub fn open(&self, id: &str) -> String {
        self.ok("change", json!({ "id": id, "state": "open" }))
    }
}

/// The titles in the lines of a list, of which each is "<id> <kind>...: <title> | ...". What of the caller's own lies
/// stands before an empty line and is left out.
pub fn titles(answer: &str) -> Vec<String> {
    let lines = answer.rsplit("\n\n").next().unwrap_or_default().lines();
    let lines = lines.filter(|line| line.split('-').next().is_some_and(|start| start.len() == 2));
    let titles = lines.filter_map(|line| line.split(" | ").next()?.split_once(": "));
    titles.map(|(_, title)| title.to_string()).collect()
}

/// What the built-in gates ask of a new item beside its title, priority and place.
pub fn whole(kind: &str) -> Value {
    match kind {
        "epic" => json!({ "purpose": "p", "memories": ["m"] }),
        "bug" => json!({ "symptom": "s" }),
        "research" => json!({ "question": "q" }),
        _ => json!({ "description": "d", "acceptance": "a" }),
    }
}

/// The id in the answer to add: "added <id> ...".
pub fn id(answer: &str) -> String {
    answer.split(' ').nth(1).unwrap().to_string()
}
