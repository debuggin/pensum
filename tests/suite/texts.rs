//! What an agent reads before it calls anything.

use crate::common::{Caller, HASH};
use pensum::tools;
use serde_json::{Value, json};

#[test]
fn there_are_nine_tools_and_each_says_what_it_is_for() {
    let caller = Caller::new();
    let tools = tools::all(caller.db.config());
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(
        names,
        [
            "next", "read", "find", "add", "claim", "comment", "change", "complete", "close"
        ]
    );
    for tool in &tools {
        assert!(
            tool.description
                .as_ref()
                .is_some_and(|help| help.len() > 40)
        );
        let schema = &tool.input_schema;
        assert_eq!(schema["additionalProperties"], false);
        let args = schema["properties"].as_object().unwrap();
        for needed in schema["required"].as_array().unwrap() {
            assert!(args.contains_key(needed.as_str().unwrap()));
        }
        // The fields are explained where an item is made and where it is finished; change does not say it again.
        let explained = args
            .iter()
            .filter(|(_, arg)| arg["description"].is_string());
        let bare = args.len() - explained.count();
        assert!(bare == 0 || tool.name == "change", "{}", tool.name);
    }
}

/// A client may send a call once more when its connection broke, if the tool says that this does no harm.
#[test]
fn a_tool_that_may_be_repeated_does_nothing_the_second_time() {
    let caller = Caller::new();
    let mut repeatable = Vec::new();
    for tool in tools::all(caller.db.config()) {
        let meta = tool.meta.unwrap();
        assert!(meta["anthropic/alwaysLoad"] == true && meta["antigravity/alwaysLoad"] == true);
        let hints = tool.annotations.unwrap();
        if hints.read_only_hint != Some(true) && hints.idempotent_hint != Some(false) {
            repeatable.push(tool.name.to_string());
        }
    }
    assert_eq!(repeatable, ["complete", "close"]);
    let epic = caller.make("epic", "e", "Alpha");
    for (name, args) in [
        (
            "complete",
            json!({ "implementation": "built", "commits": [HASH] }),
        ),
        ("close", json!({ "reason": "not needed" })),
    ] {
        let mut args = args;
        args["id"] = json!(caller.make("task", name, &epic));
        let id = args["id"].as_str().unwrap().to_string();
        caller.ok(name, args.clone());
        let all = |id: &str| (caller.get(id), caller.history(id), caller.history(&epic));
        let before = all(&id);
        caller.ok(name, args);
        assert_eq!(all(&id), before, "{name}");
    }
}

#[test]
fn add_and_complete_say_what_each_kind_needs_and_what_each_priority_means() {
    let caller = Caller::with_gates();
    let tools = tools::all(caller.db.config());
    let of = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap();
    let help = |name: &str| of(name).description.as_ref().unwrap().to_string();
    let add = help("add");
    for part in [
        "a kind (epic, task, bug, research)",
        "a title, belongs_to and, but for an epic, a priority from 0 to 4",
        "a task needs description, acceptance",
        "a bug needs symptom",
        "a research needs question",
        "an epic needs purpose",
    ] {
        assert!(add.contains(part), "{part} is not in: {add}");
    }
    let complete = help("complete");
    for part in [
        "A task needs implementation, commits",
        "a bug needs defect, failing_before, passing_after, commits",
        "a research needs answer, evidence",
    ] {
        assert!(complete.contains(part), "{part} is not in: {complete}");
    }
    let args = &of("add").input_schema["properties"];
    let text = |arg: &Value| arg["description"].as_str().unwrap().to_string();
    let config = caller.db.config();
    for (level, why) in &config.priorities {
        assert!(text(&args["priority"]).contains(&format!("{level}: {why}")));
    }
    // Whoever makes or changes an item reads that an epic takes none.
    for name in ["add", "change"] {
        let told = text(&of(name).input_schema["properties"]["priority"]);
        assert!(
            told.starts_with("task, bug, research: ") && told.contains("Not for an epic"),
            "{name}: {told}"
        );
    }
    // Each field says of which kind it is.
    for (kind, definition) in &config.kinds {
        for (name, field) in definition.fields.iter().filter(|(_, field)| !field.at_end) {
            assert!(
                text(&args[name]).contains(&format!("{kind}: {}", field.help)),
                "{name}"
            );
        }
    }
}

#[test]
fn one_who_guesses_an_argument_is_told_what_the_tool_is_and_takes() {
    let caller = Caller::new();
    let tools = tools::all(caller.db.config());
    for tool in &tools {
        let told = caller.refused(&tool.name, serde_json::json!({ "guessed": "x" }));
        assert!(told.contains("has no argument 'guessed'"), "{told}");
        assert!(
            told.contains(tool.description.as_deref().unwrap()),
            "{told}"
        );
        for arg in tool.input_schema["properties"].as_object().unwrap().keys() {
            assert!(told.contains(&format!("- {arg} (")), "{arg}: {told}");
        }
    }
}
