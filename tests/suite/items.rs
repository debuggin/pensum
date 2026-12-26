//! The life of an item: made, claimed, changed, finished, opened again.

use crate::common::{Caller, agent};
use serde_json::json;

#[test]
fn a_new_item_has_what_it_was_given() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with(
        "task",
        "paint the door",
        &epic,
        json!({ "priority": 1, "description": "red", "design": "two coats", "acceptance": "it is red", "memories": ["m"] }),
    );
    let shown = caller.get(&task);
    for (key, value) in [
        ("id", json!(task)),
        ("kind", json!("task")),
        ("title", json!("paint the door")),
        ("state", json!("open")),
        ("priority", json!(1)),
        ("project", json!("Alpha")),
        ("belongs_to", json!(epic)),
        ("description", json!("red")),
        ("design", json!("two coats")),
        ("acceptance", json!("it is red")),
        ("depends_on", json!([])),
        ("makes_possible", json!([])),
        ("comments", json!([])),
    ] {
        assert_eq!(shown[key], value, "{key}");
    }
    assert!(shown.get("claimed_by").is_none() && shown.get("reason").is_none());
    assert_eq!(caller.get(&epic)["holds"][0]["id"], json!(task));
}

#[test]
fn an_item_is_found_by_either_id_and_by_a_part_that_fits_one() {
    let caller = Caller::new();
    let epic = caller.make("epic", "first", "Alpha");
    let shown = caller.get(&epic);
    let long = shown["long_id"].as_str().unwrap();
    assert_eq!(long.len(), 32);
    assert_eq!(caller.get(long)["id"], json!(epic));
    assert_eq!(caller.get(&epic[3..])["id"], json!(epic));
    let other = caller.make("epic", "second", "Alpha");
    let told = caller.refused("get", json!({ "id": "al-" }));
    assert!(
        told.contains("fits 2 items") && told.contains(&epic) && told.contains(&other),
        "{told}"
    );
    assert!(
        caller
            .refused("get", json!({ "id": "al-aaaaa" }))
            .contains("no item")
    );
    assert!(
        caller
            .refused("get", json!({ "id": "" }))
            .contains("no item")
    );
}

#[test]
fn nobody_gives_an_item_its_id() {
    let caller = Caller::new();
    let args = json!({ "id": "al-mine", "kind": "epic", "title": "x", "priority": 1, "belongs_to": "Alpha" });
    assert!(caller.refused("create", args).contains("no argument 'id'"));
}

#[test]
fn a_claimed_item_is_changed_by_its_holder_only() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let claimed = caller.ok("claim", json!({ "id": task }));
    assert_eq!(claimed["state"], "claimed");
    assert_eq!(
        claimed["claimed_by"],
        json!({ "runner": "somewhere", "model": "model-1", "conversation": "talk-1" })
    );
    // The holder may claim it again and change it.
    caller.ok("claim", json!({ "id": task }));
    caller.ok("update", json!({ "id": task, "title": "u" }));

    let other = agent("model-1", "talk-2");
    for (tool, args) in [
        ("claim", json!({ "id": task })),
        ("update", json!({ "id": task, "title": "v" })),
        ("update", json!({ "id": task, "state": "open" })),
    ] {
        let told = caller.call_as(&other, tool, args).unwrap_err();
        assert!(
            told.contains("claimed by") && told.contains("talk-1"),
            "{told}"
        );
    }
    // Everybody may say something about it.
    caller
        .call_as(
            &other,
            "comment",
            json!({ "id": task, "text": "still at it?" }),
        )
        .unwrap();
    // Whoever knows that the holder is gone frees it.
    caller
        .call_as(
            &other,
            "update",
            json!({ "id": task, "state": "open", "force": true }),
        )
        .unwrap();
    assert!(caller.get(&task).get("claimed_by").is_none());
    caller
        .call_as(&other, "claim", json!({ "id": task }))
        .unwrap();
    caller.ok("claim", json!({ "id": task, "force": true }));
    assert_eq!(caller.get(&task)["claimed_by"]["conversation"], "talk-1");
}

#[test]
fn what_waits_is_not_claimed_unless_forced() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let first = caller.make("task", "first", &epic);
    let then = caller.make_with("task", "then", &epic, json!({ "depends_on": first }));
    assert!(
        caller
            .refused("claim", json!({ "id": then }))
            .contains(&first)
    );
    caller.ok("claim", json!({ "id": then, "force": true }));
}

#[test]
fn an_epic_is_not_claimed() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    assert!(
        caller
            .refused("claim", json!({ "id": epic, "force": true }))
            .contains("no work of its own")
    );
    assert_eq!(
        caller.titles(json!({ "ready": true })),
        Vec::<String>::new()
    );
}

#[test]
fn finishing_needs_what_the_gates_ask_for() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let told = caller.refused("update", json!({ "id": task, "state": "completed" }));
    assert!(told.contains("implementation, commits"), "{told}");
    let told = caller.refused(
        "update",
        json!({ "id": task, "state": "completed", "implementation": "built" }),
    );
    assert!(told.contains("without commits ("), "{told}");
    // What was refused is refused whole.
    assert!(caller.get(&task).get("implementation").is_none());
    assert_eq!(caller.complete(&task)["state"], "completed");

    let bug = caller.make("bug", "b", &epic);
    let told = caller.refused(
        "update",
        json!({ "id": bug, "state": "completed", "commits": "abc1234" }),
    );
    assert!(
        told.contains("defect, failing_before, passing_after"),
        "{told}"
    );

    let other = caller.make("task", "o", &epic);
    for args in [
        json!({ "id": other, "state": "closed" }),
        json!({ "id": other, "state": "closed", "reason": " " }),
    ] {
        assert!(caller.refused("update", args).contains("without reason"));
    }
    caller.close(&other);
    assert_eq!(caller.get(&other)["reason"], "not needed");
}

#[test]
fn a_gate_changed_in_the_file_changes_what_is_refused() {
    let caller = Caller::with(
        "gates:\n  - { state: claimed, kinds: [task], needs: [design], why: Think first }\n",
    );
    caller.ok("create_project", json!({ "name": "Alpha", "prefix": "al" }));
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let told = caller.refused("claim", json!({ "id": task }));
    assert!(told.contains("design (Think first)"), "{told}");
    caller.ok("update", json!({ "id": task, "design": "so" }));
    caller.ok("claim", json!({ "id": task }));
    caller.ok("update", json!({ "id": task, "state": "completed" }));
}

#[test]
fn only_the_ways_in_the_settings_lead_from_state_to_state() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller.close(&task);
    for state in ["claimed", "completed"] {
        assert!(
            caller
                .refused("update", json!({ "id": task, "state": state }))
                .contains("No way leads")
        );
    }
    caller.ok(
        "update",
        json!({ "id": task, "state": "open", "reason": "needed after all" }),
    );
    let shown = caller.get(&task);
    assert_eq!(shown["state"], "open");
    assert!(shown.get("reason").is_none());
}

#[test]
fn an_epic_finishes_itself_with_the_last_thing_in_it_and_so_on_upwards() {
    let caller = Caller::new();
    let top = caller.make("epic", "top", "Alpha");
    let low = caller.make("epic", "low", &top);
    let a = caller.make("task", "a", &low);
    let b = caller.make("task", "b", &low);
    assert!(caller.close(&a).get("finished_with_it").is_none());
    assert_eq!(caller.get(&low)["state"], "open");
    let done = caller.complete(&b);
    assert_eq!(
        done["finished_with_it"],
        json!([
            { "id": low, "title": "low", "state": "completed" },
            { "id": top, "title": "top", "state": "completed" }
        ])
    );
    assert_eq!(caller.get(&top)["reason"], "all that it holds is finished");

    // Where nothing was done, nothing was needed.
    let empty = caller.make("epic", "empty", "Alpha");
    let c = caller.make("task", "c", &empty);
    caller.close(&c);
    assert_eq!(caller.get(&empty)["state"], "closed");
}

#[test]
fn a_change_to_what_it_is_already_leaves_no_trace() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let same = caller.ok("update", json!({ "id": task, "state": "open" }));
    assert_eq!(same["state"], "open");
    let changes = caller.ok("history", json!({ "id": task }))["changes"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(changes, 1);
}
