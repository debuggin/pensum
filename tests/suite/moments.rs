//! The four moments at which an item stops being true unless it is changed: its work starts, who does it is gone, its
//! work lands, and a memory it rests on is replaced.

use crate::common::{Caller, agent};
use serde_json::{Value, json};

fn ids(items: &Value) -> Vec<&str> {
    let items = items.as_array().unwrap().iter();
    items.map(|item| item["id"].as_str().unwrap()).collect()
}

#[test]
fn work_that_starts_bears_its_conversation_and_does_not_start_too_early() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let first = caller.make_whole("task", "first", &epic);
    let then = caller.make_whole("task", "then", &epic);
    caller.ok("link", json!({ "id": then, "depends_on": first }));
    let worker = agent("m", "talk-7");
    let told = caller.call_as(&worker, "claim", json!({ "id": then }));
    assert!(
        told.unwrap_err()
            .contains(&format!("{then} waits for {first}"))
    );
    let claimed = caller
        .call_as(&worker, "claim", json!({ "id": first }))
        .unwrap();
    assert_eq!(claimed["claimed_by"]["conversation"], "talk-7");
}

#[test]
fn what_a_conversation_left_behind_is_found_and_freed() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let gone = agent("m", "gone");
    let left = caller.make_whole("task", "left", &epic);
    let held = caller.make_whole("task", "held", &epic);
    caller
        .call_as(&gone, "claim", json!({ "id": left }))
        .unwrap();
    caller.ok("claim", json!({ "id": held }));
    // Who knows which conversations live sees whose each claim is.
    let claims = caller.ok("list", json!({ "claimed": true }))["items"].clone();
    let of: Vec<&Value> = claims
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["claimed_by"]["conversation"])
        .collect();
    assert_eq!(of, ["talk-1", "gone"]);
    let claims = caller.ok("activity", json!({ "conversation": "gone" }))["claims"].clone();
    assert_eq!(ids(&claims), [left.as_str()]);
    caller.ok(
        "update",
        json!({ "id": left, "state": "open", "force": true, "reason": "its conversation ended" }),
    );
    assert_eq!(caller.titles(json!({ "ready": true })), ["left"]);
}

#[test]
fn what_has_landed_is_completed_in_one_call_by_who_landed_it() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let task = caller.make_whole("task", "t", &epic);
    let worker = agent("m", "talk-7");
    caller
        .call_as(&worker, "claim", json!({ "id": task }))
        .unwrap();
    caller
        .call_as(
            &worker,
            "update",
            json!({ "id": task, "implementation": "built" }),
        )
        .unwrap();
    let landed = caller.ok("update", json!({ "id": task, "state": "completed", "commits": ["abc1234", "def5678"], "force": true }));
    assert_eq!(ids(&landed["finished_with_it"]), [epic.as_str()]);
    let shown = caller.get(&task);
    assert_eq!(shown["commits"], json!(["abc1234", "def5678"]));
    assert!(shown.get("claimed_by").is_none());
}

#[test]
fn all_that_rests_on_replaced_memories_is_found_in_one_call() {
    let caller = Caller::with_gates();
    for (name, prefix, memories) in [("Beta", "be", json!([])), ("Gamma", "ga", json!(["old-1"]))] {
        caller.ok(
            "create_project",
            json!({ "name": name, "prefix": prefix, "memories": memories }),
        );
    }
    let epic = |place: &str, memory: &str| {
        caller.make_with(
            "epic",
            "e",
            place,
            json!({ "purpose": "p", "memories": [memory] }),
        )
    };
    let (a, b) = (epic("Alpha", "old-1"), epic("Beta", "old-2"));
    let other = epic("Beta", "stays");
    let task = caller.make_whole("task", "t", &other);
    caller.ok(
        "update",
        json!({ "id": task, "memories": ["stays", "old-1"] }),
    );
    let done = caller.make_whole("task", "done", &other);
    caller.ok("update", json!({ "id": done, "memories": ["old-1"] }));
    caller.complete(&done);

    let unfinished = json!(["open", "claimed"]);
    let found = caller.ok(
        "list",
        json!({ "memory": ["old-1", "old-2"], "state": unfinished }),
    );
    assert_eq!(ids(&found["items"]), [&task, &b, &a]);
    assert_eq!(found["projects"], json!(["Gamma"]));
    let found = caller.ok(
        "list",
        json!({ "memory": "old-1", "state": unfinished, "project": "Alpha" }),
    );
    assert_eq!(ids(&found["items"]), [&a]);
    assert_eq!(found["projects"], json!([]));
    // Without a memory a list is still of one project.
    assert!(
        caller
            .refused("list", json!({}))
            .contains("Say which project")
    );
}
