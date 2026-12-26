//! A store to try things on, and somebody who calls the tools.

use pensum::config::Config;
use pensum::db::Database;
use pensum::tools;
use pensum::types::Author;
use serde_json::{Value, json};
use std::sync::Arc;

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
        caller.ok("create_project", json!({ "name": "Alpha", "prefix": "al" }));
        caller
    }

    /// Calls a tool as the server does. The error is what the caller reads.
    pub fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        self.call_as(&self.author, name, args)
    }

    pub fn call_as(&self, author: &Author, name: &str, args: Value) -> Result<Value, String> {
        let tools = tools::all(self.db.config());
        let tool = tools
            .iter()
            .find(|tool| tool.name == name)
            .expect("there is such a tool");
        tools::checked(tool, args)
            .and_then(|args| tools::run(&self.db, Some(author), name, &args))
            .map_err(|e| e.to_string())
    }

    pub fn ok(&self, name: &str, args: Value) -> Value {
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
        id(&self.ok("create", args))
    }

    /// Makes an item with all that the built-in gates ask of its kind.
    pub fn make_whole(&self, kind: &str, title: &str, place: &str, makes_possible: &str) -> String {
        self.make_with(kind, title, place, whole(kind, makes_possible))
    }

    pub fn get(&self, id: &str) -> Value {
        self.ok("get", json!({ "id": id }))
    }

    /// The titles of the items in a list.
    pub fn titles(&self, args: Value) -> Vec<String> {
        self.ok("list", args)["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["title"].as_str().unwrap().to_string())
            .collect()
    }

    /// Finishes a task with all that is asked for.
    pub fn complete(&self, id: &str) -> Value {
        let args = json!({ "id": id, "state": "completed", "implementation": "built", "commits": ["abc1234"] });
        self.ok("update", args)
    }

    pub fn close(&self, id: &str) -> Value {
        self.ok(
            "update",
            json!({ "id": id, "state": "closed", "reason": "not needed" }),
        )
    }
}

/// What the built-in gates ask of a new item beside its title, priority and place.
pub fn whole(kind: &str, makes_possible: &str) -> Value {
    match kind {
        "epic" => json!({ "purpose": "p", "memories": ["m"] }),
        "bug" => json!({ "symptom": "s", "makes_possible": makes_possible }),
        _ => {
            json!({ "description": "d", "design": "e", "acceptance": "a", "makes_possible": makes_possible })
        }
    }
}

pub fn id(answer: &Value) -> String {
    answer["id"].as_str().unwrap().to_string()
}
