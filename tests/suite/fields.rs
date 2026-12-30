//! The fields of each kind, and the refusal of those of another.

use crate::common::{Caller, HASH, OTHER_HASH};
use serde_json::{Value, json};

/// Every kind with every field that only others have.
fn foreign(caller: &Caller) -> Vec<(String, String)> {
    let config = caller.db.config();
    let mut pairs = Vec::new();
    for (kind, definition) in &config.kinds {
        for field in config.field_names() {
            if !definition.fields.contains_key(field) {
                pairs.push((kind.clone(), field.to_string()));
            }
        }
    }
    pairs
}

#[test]
fn every_field_of_another_kind_is_refused_with_the_kinds_own() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let pairs = foreign(&caller);
    assert_eq!(pairs.len(), 11 + 8 + 7 + 9, "{pairs:?}");
    for (kind, field) in pairs {
        let item = caller.make(&kind, "x", &epic);
        let new = json!({ "kind": kind, "title": "y", "priority": 3, "belongs_to": epic, field.as_str(): "z" });
        let mut refused =
            vec![caller.refused("change", json!({ "id": item, field.as_str(): "z" }))];
        let at_end = caller
            .db
            .config()
            .owners(&field)
            .any(|(_, field)| field.at_end);
        if !at_end {
            refused.push(caller.refused("add", new));
        }
        for told in refused {
            assert!(
                told.contains(&format!(
                    "There is no '{field}' in {}",
                    pensum::config::a(&kind)
                )),
                "{told}"
            );
            let own = &caller.db.config().kinds[&kind].fields;
            assert!(
                own.keys().any(|own| told.contains(&format!("'{own}' ("))),
                "{told}"
            );
        }
        assert!(caller.get(&item).get(&field).is_none());
    }
}

#[test]
fn the_refusal_names_the_field_for_the_same_thing() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let bug = caller.make("bug", "b", &epic);
    let research = caller.make("research", "r", &epic);
    for (item, field, own) in [
        (&bug, "description", "symptom"),
        (&bug, "acceptance", "passing_after"),
        (&bug, "purpose", "symptom"),
        (&task, "symptom", "description"),
        (&task, "passing_after", "acceptance"),
        (&epic, "description", "purpose"),
        (&epic, "symptom", "purpose"),
        (&research, "description", "question"),
        (&research, "implementation", "answer"),
        (&bug, "evidence", "passing_after"),
    ] {
        let told = caller.refused("change", json!({ "id": item, field: "z" }));
        assert!(
            told.contains(&format!("for that it has '{own}'")),
            "{field}: {told}"
        );
    }
    // All of them at once.
    let told = caller.refused(
        "change",
        json!({ "id": bug, "description": "z", "acceptance": "z" }),
    );
    assert!(
        told.contains("'symptom'") && told.contains("'passing_after'"),
        "{told}"
    );
}

#[test]
fn one_who_gives_a_design_is_told_where_it_goes() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let add =
        json!({ "kind": "task", "title": "t", "priority": 1, "belongs_to": epic, "design": "z" });
    let change = json!({ "id": task, "design": "z" });
    for (tool, args) in [("add", add), ("change", change)] {
        let told = caller.refused(tool, args);
        let right = "There is no 'design'; a task has that in its 'description' (What is to be done, and why; and what \
                     is settled or was found out about the way to do it)";
        assert!(told.starts_with(right), "{told}");
        assert!(!told.contains("acceptance"), "{told}");
    }
}

#[test]
fn every_field_is_stored_read_changed_found_and_taken_away() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let kinds = caller.db.config().kinds.clone();
    let mut number = 0;
    for (kind, definition) in &kinds {
        for (field, about) in &definition.fields {
            if about.list {
                continue;
            }
            number += 1;
            let name = format!("{kind}.{field}");
            let (first, second) = (format!("first{number}"), format!("second{number}"));
            let item = caller.make(kind, "x", &epic);
            caller.ok("change", json!({ "id": item, field.as_str(): first }));
            assert_eq!(caller.get(&item)[field], json!(first), "{name}");
            caller.ok("change", json!({ "id": item, "old": first, "new": second }));
            assert_eq!(caller.get(&item)[field], json!(second), "{name}");
            let shown = caller.ok("read", json!({ "id": item }));
            assert!(
                format!("{shown}\n").contains(&format!("\n{field}:\n{second}\n")),
                "{shown}"
            );
            let find = |word: &str| caller.titles(json!({ "questions": [word] }));
            assert_eq!(find(&second), ["x"], "{name}");
            assert_eq!(find(&first), Vec::<String>::new(), "{name}");
            caller.ok("change", json!({ "id": item, "old": second, "new": "" }));
            assert!(caller.get(&item).get(field).is_none(), "{name}");
            let last = caller.history(&item).pop().unwrap();
            assert_eq!(
                (&last["what"], &last["old"]),
                (&json!(field), &json!(second))
            );
        }
    }
    assert_eq!(number, 11);
}

#[test]
fn a_whole_text_is_taken_only_for_an_empty_field() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller.ok("change", json!({ "id": task, "description": "first" }));
    assert_eq!(caller.get(&task)["description"], "first");

    let all = || (caller.get(&task), caller.history(&task));
    let before = all();
    for (field, text) in [
        ("description", "second"),
        ("description", ""),
        ("description", "first"),
        ("title", "another"),
    ] {
        let args = json!({ "id": task, "priority": 1, "acceptance": "new", field: text });
        let told = caller.refused("change", args);
        assert!(
            told.contains(field) && told.contains("old and new"),
            "{told}"
        );
        assert_eq!(all(), before);
    }
}

#[test]
fn a_new_item_is_not_asked_for_what_is_known_only_at_the_end() {
    let caller = Caller::new();
    let tools = pensum::tools::all(caller.db.config());
    let takes = |name: &str| {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        let args = tool.input_schema["properties"].as_object().unwrap();
        args.keys().cloned().collect::<Vec<_>>()
    };
    let (add, complete, change) = (takes("add"), takes("complete"), takes("change"));
    for field in caller.db.config().field_names() {
        let at_end = caller
            .db
            .config()
            .owners(field)
            .any(|(_, field)| field.at_end);
        assert_eq!(!add.iter().any(|arg| arg == field), at_end, "{field}");
        assert!(
            !at_end || complete.iter().any(|arg| arg == field),
            "{field}"
        );
        assert!(change.iter().any(|arg| arg == field), "{field}");
    }
}

#[test]
fn a_commit_is_given_by_its_full_hash() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for kind in ["task", "bug"] {
        let item = caller.make(kind, "x", &epic);
        let long = "a".repeat(64);
        let change = |commits: Value| json!({ "id": item, "commits": commits });
        caller.ok("change", change(json!([HASH, long])));
        assert_eq!(caller.get(&item)["commits"], json!([HASH, long]));
        for wrong in [
            "abc1234",
            "HEAD",
            &HASH[1..],
            &format!("{HASH}0"),
            &HASH.to_uppercase(),
        ] {
            for tool in ["change", "complete"] {
                let told = caller.refused(tool, change(json!([OTHER_HASH, wrong])));
                assert!(
                    told.contains(&format!("'{wrong}' is not the full hash"))
                        && told.ends_with(&format!("git rev-parse {wrong}")),
                    "{told}"
                );
            }
        }
        // All that are wrong at once.
        let told = caller.refused("change", change(json!(["abc1234", HASH, "def5678"])));
        assert!(told.contains("'abc1234', 'def5678'"), "{told}");
        assert!(told.ends_with("git rev-parse abc1234 def5678"), "{told}");
        let told = caller.refused("change", change(json!([format!("{HASH} {OTHER_HASH}")])));
        assert!(told.contains("is not one word"), "{told}");
        assert_eq!(caller.get(&item)["commits"], json!([HASH, long]));
    }
}

#[test]
fn an_argument_of_the_wrong_type_or_name_is_refused_with_what_is_right() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for (args, why) in [
        (json!({ "id": epic, "titel": "x" }), "no argument 'titel'"),
        (json!({ "id": epic, "title": 5 }), "title must be a string"),
        (
            json!({ "id": epic, "priority": "high" }),
            "priority must be a whole number",
        ),
        (
            json!({ "id": epic, "memories": [1] }),
            "memories must be a list of strings",
        ),
        (
            json!({ "id": epic, "state": "done" }),
            "state cannot be \"done\"; it is \"open\"",
        ),
        (
            json!({ "id": caller.make("task", "t", &epic), "priority": 7 }),
            "priority: there is no 7. 0: ",
        ),
        (
            json!({ "id": epic, "old": "e", "new": "two\nlines" }),
            "one line",
        ),
        (json!({ "title": "x" }), "id is missing"),
    ] {
        let told = caller.refused("change", args);
        assert!(told.contains(why), "{told}");
    }
    // One who guessed is shown all there is, and all that is wrong at once.
    let told = caller.refused("find", json!({ "query": "x", "limit": 0 }));
    for part in [
        "no argument 'query'",
        "limit must be at least 1",
        "- questions (array): ",
    ] {
        assert!(told.contains(part), "{told}");
    }
    let told = caller.refused("comment", json!({}));
    assert!(
        told.contains("id is missing; text is missing") && told.contains("- id (string, needed): "),
        "{told}"
    );
    let told = caller.refused("add", json!({ "title": "x" }));
    assert!(told.contains("- kind (string, needed): "), "{told}");
}
