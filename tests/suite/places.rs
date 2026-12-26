//! Projects, epics to any depth, and the memories that hold for what stands in them.

use crate::common::Caller;
use serde_json::{Value, json};

/// Three epics, one in the other, with a task at the bottom.
fn three_deep(caller: &Caller) -> [String; 4] {
    let top = caller.make_with("epic", "top", "Alpha", json!({ "memories": ["m-top"] }));
    let middle = caller.make_with("epic", "middle", &top, json!({ "memories": ["m-middle"] }));
    let low = caller.make_with("epic", "low", &middle, json!({ "memories": ["m-low"] }));
    let task = caller.make_with("task", "work", &low, json!({ "memories": ["m-own"] }));
    [top, middle, low, task]
}

#[test]
fn a_task_shows_the_memories_of_all_epics_above_it_and_of_the_project() {
    let caller = Caller::new();
    caller.ok(
        "update_project",
        json!({ "project": "Alpha", "memories": ["m-project"] }),
    );
    let [top, middle, low, task] = three_deep(&caller);
    assert_eq!(
        caller.get(&task)["memories"],
        json!([
            { "memory": "m-own", "from": task },
            { "memory": "m-low", "from": low },
            { "memory": "m-middle", "from": middle },
            { "memory": "m-top", "from": top },
            { "memory": "m-project", "from": "Alpha" }
        ])
    );
}

#[test]
fn a_moved_epic_brings_its_tasks_under_other_memories() {
    let caller = Caller::new();
    let [_, _, low, task] = three_deep(&caller);
    let other = caller.make_with("epic", "other", "Alpha", json!({ "memories": ["m-other"] }));
    caller.ok("update", json!({ "id": low, "belongs_to": other }));
    let of = |memory: &Value| memory["memory"].as_str().unwrap().to_string();
    let memories: Vec<String> = caller.get(&task)["memories"]
        .as_array()
        .unwrap()
        .iter()
        .map(of)
        .collect();
    assert_eq!(memories, ["m-own", "m-low", "m-other"]);
    assert_eq!(caller.get(&low)["belongs_to"], json!(other));
    caller.ok("update", json!({ "id": low, "belongs_to": "Alpha" }));
    assert_eq!(caller.get(&low)["belongs_to"], "Alpha");
}

#[test]
fn open_items_are_found_by_a_memory() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    caller.make_with("task", "one", &epic, json!({ "memories": ["m-1", "m-2"] }));
    let two = caller.make_with("task", "two", &epic, json!({ "memories": ["m-2"] }));
    let three = caller.make_with("bug", "three", &epic, json!({ "memories": ["m-2"] }));
    caller.close(&three);
    assert_eq!(
        caller.titles(json!({ "memory": "m-2", "state": ["open", "claimed"] })),
        ["two", "one"]
    );
    caller.ok("update", json!({ "id": two, "memories": ["m-3"] }));
    assert_eq!(caller.titles(json!({ "memory": "m-2" })), ["three", "one"]);
    assert_eq!(caller.titles(json!({ "memory": "m-3" })), ["two"]);
}

#[test]
fn a_circle_of_epics_is_refused() {
    let caller = Caller::new();
    let [top, middle, low, _] = three_deep(&caller);
    for (item, place) in [(&top, &low), (&top, &middle), (&middle, &low), (&top, &top)] {
        let told = caller.refused("update", json!({ "id": item, "belongs_to": place }));
        assert!(told.contains("circle"), "{told}");
    }
    assert_eq!(caller.get(&top)["belongs_to"], "Alpha");
    assert_eq!(caller.get(&middle)["belongs_to"], json!(top));
}

#[test]
fn a_task_and_a_bug_hold_nothing_and_stand_in_an_epic() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for holder in ["task", "bug"] {
        let holder = caller.make(holder, "leaf", &epic);
        for kind in ["epic", "task", "bug"] {
            let args = json!({ "kind": kind, "title": "x", "priority": 1, "belongs_to": holder });
            assert!(caller.refused("create", args).contains("cannot hold"));
            let item = caller.make(kind, "x", &epic);
            assert!(
                caller
                    .refused("update", json!({ "id": item, "belongs_to": holder }))
                    .contains("cannot hold")
            );
        }
        assert!(caller.get(&holder).get("holds").is_none());
    }
    for kind in ["task", "bug"] {
        let args = json!({ "kind": kind, "title": "x", "priority": 1, "belongs_to": "Alpha" });
        let told = caller.refused("create", args);
        assert!(told.contains("not directly in a project"), "{told}");
    }
    let args = json!({ "kind": "task", "title": "x", "priority": 1, "belongs_to": "nowhere" });
    assert!(
        caller
            .refused("create", args)
            .contains("neither an item nor a project")
    );
}

#[test]
fn two_projects_show_nothing_of_each_other() {
    let caller = Caller::new();
    caller.ok("create_project", json!({ "name": "Beta", "prefix": "be" }));
    let (alpha, beta) = (
        caller.make("epic", "ea", "Alpha"),
        caller.make("epic", "eb", "Beta"),
    );
    let a = caller.make_with("task", "a kettle", &alpha, json!({ "memories": ["m"] }));
    let b = caller.make_with("task", "b kettle", &beta, json!({ "memories": ["m"] }));
    assert!(a.starts_with("al-") && b.starts_with("be-"));

    for (project, own, epic) in [("Alpha", "a kettle", "ea"), ("Beta", "b kettle", "eb")] {
        assert_eq!(caller.titles(json!({ "project": project })), [own, epic]);
        assert_eq!(
            caller.titles(json!({ "project": project, "ready": true })),
            [own]
        );
        assert_eq!(
            caller.titles(json!({ "project": project, "memory": "m" })),
            [own]
        );
        let found = caller.ok("search", json!({ "project": project, "query": "kettle" }));
        assert_eq!(found["items"].as_array().unwrap().len(), 1);
        assert_eq!(found["items"][0]["title"], own);
        assert_eq!(
            caller.ok("summary", json!({ "project": project }))["total"],
            2
        );
    }
    let told = caller.refused("list", json!({}));
    assert!(told.contains("Alpha") && told.contains("Beta"), "{told}");
    let told = caller.refused("update", json!({ "id": a, "belongs_to": beta }));
    assert!(told.contains("another project"), "{told}");
}

#[test]
fn a_link_across_projects_orders_the_work_and_carries_the_urgency() {
    let caller = Caller::new();
    caller.ok("create_project", json!({ "name": "Beta", "prefix": "be" }));
    let (alpha, beta) = (
        caller.make("epic", "ea", "Alpha"),
        caller.make("epic", "eb", "Beta"),
    );
    let first = caller.make("task", "first", &alpha);
    let then = caller.make_with(
        "task",
        "then",
        &beta,
        json!({ "depends_on": first, "priority": 0 }),
    );
    assert_eq!(
        caller.titles(json!({ "project": "Beta", "ready": true })),
        Vec::<String>::new()
    );
    let shown = caller.get(&first);
    assert_eq!(
        (&shown["priority"], &shown["own_priority"]),
        (&json!(0), &json!(3))
    );
    assert_eq!(shown["priority_from"], json!(then));
    assert_eq!(caller.complete(&first)["can_start_now"], json!([then]));
    assert_eq!(
        caller.titles(json!({ "project": "Beta", "ready": true })),
        ["then"]
    );
}

#[test]
fn a_project_has_one_name_and_one_prefix() {
    let caller = Caller::new();
    for (name, prefix, why) in [
        ("Alpha", "x", "already"),
        ("Beta", "al", "already"),
        ("Beta", "Be", "small letters"),
        ("Beta", "", "small letters"),
        (" Beta", "be", "one line"),
    ] {
        let told = caller.refused("create_project", json!({ "name": name, "prefix": prefix }));
        assert!(told.contains(why), "{told}");
    }
    caller.ok(
        "update_project",
        json!({ "project": "Alpha", "name": "Gamma", "memories": ["m"], "reason": "clearer" }),
    );
    let shown = json!({ "projects": [{ "name": "Gamma", "prefix": "al", "memories": ["m"], "unfinished": 0 }] });
    assert_eq!(caller.ok("projects", json!({})), shown);
    let changes = caller.ok("history", json!({ "project": "Gamma" }))["changes"].clone();
    let what: Vec<&str> = changes
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["what"].as_str().unwrap())
        .collect();
    assert_eq!(what, ["memories", "name", "created"]);
    assert_eq!(changes[1]["reason"], "clearer");
}
