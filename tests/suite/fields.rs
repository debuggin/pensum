//! The fields of each kind, and the refusal of those of another.

use crate::common::Caller;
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
    assert_eq!(pairs.len(), 9 + 5 + 5, "{pairs:?}");
    for (kind, field) in pairs {
        let item = caller.make(&kind, "x", &epic);
        let new = json!({ "kind": kind, "title": "y", "priority": 3, "belongs_to": epic, field.as_str(): "z" });
        for told in [
            caller.refused("update", json!({ "id": item, field.as_str(): "z" })),
            caller.refused("create", new),
        ] {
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
    for (item, field, own) in [
        (&bug, "description", "symptom"),
        (&bug, "design", "defect"),
        (&bug, "acceptance", "passing_after"),
        (&bug, "purpose", "symptom"),
        (&task, "symptom", "description"),
        (&task, "defect", "design"),
        (&task, "passing_after", "acceptance"),
        (&epic, "description", "purpose"),
        (&epic, "symptom", "purpose"),
    ] {
        let told = caller.refused("update", json!({ "id": item, field: "z" }));
        assert!(
            told.contains(&format!("for that it has '{own}'")),
            "{field}: {told}"
        );
    }
    // All of them at once.
    let told = caller.refused(
        "update",
        json!({ "id": bug, "design": "z", "acceptance": "z" }),
    );
    assert!(
        told.contains("'defect'") && told.contains("'passing_after'"),
        "{told}"
    );
}

#[test]
fn every_field_is_stored_read_changed_searched_and_taken_away() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let kinds = caller.db.config().kinds.clone();
    let mut number = 0;
    for (kind, definition) in &kinds {
        for (field, about) in &definition.fields {
            number += 1;
            let (first, second) = (format!("first{number}"), format!("second{number}"));
            let shown = |words: &str| -> Value {
                if about.list {
                    json!([words])
                } else {
                    json!(words)
                }
            };
            let item = caller.make_with(kind, "x", &epic, json!({ field.as_str(): first }));
            assert_eq!(caller.get(&item)[field], shown(&first), "{kind}.{field}");
            caller.ok("update", json!({ "id": item, field.as_str(): second }));
            assert_eq!(caller.get(&item)[field], shown(&second), "{kind}.{field}");
            let search = |word: &str| {
                caller.ok("search", json!({ "query": format!("{field}:{word}") }))["items"].clone()
            };
            assert_eq!(search(&second)[0]["id"], json!(item), "{kind}.{field}");
            assert_eq!(search(&first), json!([]), "{kind}.{field}");
            caller.ok("update", json!({ "id": item, field.as_str(): "" }));
            assert!(caller.get(&item).get(field).is_none(), "{kind}.{field}");
            let changes =
                caller.ok("history", json!({ "id": item, "what": field }))["changes"].clone();
            assert_eq!(changes[0]["old"], json!(second));
            assert_eq!(changes[1]["new"], json!(second));
        }
    }
    assert_eq!(number, 11);
}

#[test]
fn commits_are_a_list_of_words() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with("task", "t", &epic, json!({ "commits": ["abc1", "def2"] }));
    assert_eq!(caller.get(&task)["commits"], json!(["abc1", "def2"]));
    let told = caller.refused("update", json!({ "id": task, "commits": "abc1 def2" }));
    assert!(told.contains("'abc1 def2' is none"), "{told}");
    caller.ok("update", json!({ "id": task, "commits": [] }));
    assert!(caller.get(&task).get("commits").is_none());
}

#[test]
fn an_argument_of_the_wrong_type_or_name_is_refused() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for (args, why) in [
        (json!({ "id": epic, "titel": "x" }), "no argument 'titel'"),
        (
            json!({ "id": epic, "title": 5 }),
            "title must be of the type string",
        ),
        (
            json!({ "id": epic, "priority": "high" }),
            "priority must be of the type integer",
        ),
        (
            json!({ "id": epic, "force": "yes" }),
            "force must be of the type boolean",
        ),
        (
            json!({ "id": epic, "memories": "m1" }),
            "memories must be of the type array",
        ),
        (
            json!({ "id": epic, "state": "done" }),
            "state cannot be \"done\"; it is one of",
        ),
        (json!({ "id": epic, "priority": 7 }), "no priority 7. 0: "),
        (json!({ "id": epic, "title": "two\nlines" }), "one line"),
        (json!({ "title": "x" }), "update needs id"),
    ] {
        let told = caller.refused("update", args);
        assert!(told.contains(why), "{told}");
    }
    let told = caller.refused("create", json!({ "title": "x" }));
    assert!(
        told.contains("kind (") && told.contains("priority (") && told.contains("belongs_to ("),
        "{told}"
    );
}
