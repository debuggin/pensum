//! Projects, epics to any depth, and the memories that hold for what stands in them.

use crate::common::{Caller, titles};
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
        "change",
        json!({ "id": "Alpha", "memories": ["m-project"] }),
    );
    let [top, middle, low, task] = three_deep(&caller);
    assert_eq!(
        caller.get(&task)["memories"],
        json!([
            ["m-own", task],
            ["m-low", low],
            ["m-middle", middle],
            ["m-top", top],
            ["m-project", "Alpha"]
        ])
    );
}

#[test]
fn a_moved_epic_brings_its_tasks_under_other_memories() {
    let caller = Caller::new();
    let [_, _, low, task] = three_deep(&caller);
    let other = caller.make_with("epic", "other", "Alpha", json!({ "memories": ["m-other"] }));
    caller.ok("change", json!({ "id": low, "belongs_to": other }));
    let memories = caller.get(&task)["memories"].clone();
    let memories = memories.as_array().unwrap().iter();
    let memories: Vec<&Value> = memories.map(|memory| &memory[0]).collect();
    assert_eq!(memories, ["m-own", "m-low", "m-other"]);
    assert_eq!(caller.get(&low)["belongs_to"], json!(other));
    caller.ok("change", json!({ "id": low, "belongs_to": "Alpha" }));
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
    caller.ok(
        "change",
        json!({ "id": two, "memories": ["m-3"], "remove": ["m-2"] }),
    );
    assert_eq!(caller.titles(json!({ "memory": "m-2" })), ["three", "one"]);
    assert_eq!(caller.titles(json!({ "memory": "m-3" })), ["two"]);
}

#[test]
fn a_circle_of_epics_is_refused() {
    let caller = Caller::new();
    let [top, middle, low, _] = three_deep(&caller);
    for (item, place) in [(&top, &low), (&top, &middle), (&middle, &low), (&top, &top)] {
        let told = caller.refused("change", json!({ "id": item, "belongs_to": place }));
        assert!(told.contains("circle"), "{told}");
    }
    assert_eq!(caller.get(&top)["belongs_to"], "Alpha");
    assert_eq!(caller.get(&middle)["belongs_to"], json!(top));
}

#[test]
fn work_holds_nothing_and_stands_in_an_epic() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let work = ["task", "bug", "research"];
    for holder in work {
        let holder = caller.make(holder, "leaf", &epic);
        for kind in ["epic", "task", "bug", "research"] {
            let args = json!({ "kind": kind, "title": "x", "priority": 1, "belongs_to": holder });
            assert!(caller.refused("add", args).contains("cannot hold"));
            let item = caller.make(kind, "x", &epic);
            let told = caller.refused("change", json!({ "id": item, "belongs_to": holder }));
            assert!(told.contains("cannot hold"), "{told}");
        }
    }
    for kind in work {
        let args = json!({ "kind": kind, "title": "x", "priority": 1, "belongs_to": "Alpha" });
        let told = caller.refused("add", args);
        assert!(told.contains("not directly in a project"), "{told}");
    }
}

#[test]
fn who_names_no_place_or_a_wrong_one_is_told_which_there_are() {
    let caller = Caller::with_gates();
    let args = |kind: &str| json!({ "kind": kind, "title": "x", "priority": 1 });
    let told = caller.refused("add", args("task"));
    assert!(told.contains("there is none yet: add one first"), "{told}");
    let epic = caller.make_whole("epic", "the harbour", "Alpha");
    let done = caller.make_whole("epic", "the old pier", "Alpha");
    caller.close(&done);
    for place in [None, Some("P1"), Some("the harbour")] {
        for kind in ["task", "epic"] {
            let mut args = args(kind);
            args["belongs_to"] = json!(place);
            args["memories"] = json!(["m"]);
            args["purpose"] = if kind == "epic" {
                json!("p")
            } else {
                Value::Null
            };
            if kind == "task" {
                for field in ["description", "design", "acceptance"] {
                    args[field] = json!("d");
                }
            }
            let told = caller.refused("add", args);
            assert!(told.contains(&format!("{epic} the harbour")), "{told}");
            assert!(!told.contains("the old pier"), "{told}");
            assert_eq!(
                told.contains("in the project Alpha"),
                kind == "epic",
                "{told}"
            );
        }
    }
}

#[test]
fn two_projects_show_nothing_of_each_other() {
    let caller = Caller::new();
    caller.project("Beta", "be");
    let (alpha, beta) = (
        caller.make("epic", "ea", "Alpha"),
        caller.make("epic", "eb", "Beta"),
    );
    let a = caller.make_with("task", "a kettle", &alpha, json!({ "memories": ["m"] }));
    let b = caller.make_with("task", "b kettle", &beta, json!({ "memories": ["m"] }));
    assert!(a.starts_with("al-") && b.starts_with("be-"));

    for (project, own, epic) in [("Alpha", "a kettle", "ea"), ("Beta", "b kettle", "eb")] {
        // The project is named by the call, or once by the settings of the client.
        let from = |own: Option<&str>, tool: &str, mut args: Value| {
            if own.is_none() {
                args["project"] = json!(project);
            }
            titles(&caller.call_from(own, &caller.author, tool, args).unwrap())
        };
        for settings in [None, Some(project)] {
            assert_eq!(from(settings, "find", json!({})), [own, epic]);
            assert_eq!(
                from(settings, "find", json!({ "questions": ["kettle"] })),
                [own]
            );
            assert_eq!(from(settings, "next", json!({})), [own]);
        }
        assert_eq!(from(None, "find", json!({ "memory": "m" })), [own]);
    }
    // A call goes before the settings.
    let other = caller.call_from(
        Some("Alpha"),
        &caller.author,
        "next",
        json!({ "project": "Beta" }),
    );
    assert_eq!(titles(&other.unwrap()), ["b kettle"]);
    // It is never guessed.
    for tool in ["find", "next"] {
        let told = caller.refused(tool, json!({}));
        assert!(told.contains("Alpha or Beta"), "{told}");
        let told = caller.call_from(Some("Gamma"), &caller.author, tool, json!({}));
        let told = told.unwrap_err();
        assert!(
            told.contains("no project 'Gamma'") && told.contains("Alpha, Beta"),
            "{told}"
        );
    }
    let told = caller.refused("change", json!({ "id": a, "belongs_to": beta }));
    assert!(told.contains("another project"), "{told}");
}

#[test]
fn a_link_across_projects_orders_the_work_and_carries_the_urgency() {
    let caller = Caller::new();
    caller.project("Beta", "be");
    let (alpha, beta) = (
        caller.make("epic", "ea", "Alpha"),
        caller.make("epic", "eb", "Beta"),
    );
    let first = caller.make("task", "first", &alpha);
    let then = caller.make_with(
        "task",
        "then",
        &beta,
        json!({ "depends_on": [first], "priority": 0 }),
    );
    let next = || titles(&caller.ok("next", json!({ "project": "Beta" })));
    assert_eq!(next(), Vec::<String>::new());
    let there = caller.get(&first);
    assert_eq!(
        (
            &there["priority"],
            &there["own_priority"],
            &there["priority_from"]
        ),
        (&json!(0), &json!(3), &json!(then))
    );
    let told = caller.complete(&first);
    assert!(
        told.contains(&format!("Can start now: {then} then")),
        "{told}"
    );
    assert_eq!(next(), ["then"]);
}

#[test]
fn a_project_is_made_read_and_changed_like_an_item() {
    let caller = Caller::with("");
    let told = caller.refused("next", json!({}));
    assert!(told.contains("add(kind=\"project\""), "{told}");
    let told = caller.refused("add", json!({ "kind": "project", "title": "Alpha" }));
    assert!(told.contains("prefix="), "{told}");
    caller.project("Alpha", "al");
    for (name, prefix, why) in [
        ("Alpha", "x", "already"),
        ("Beta", "al", "already"),
        ("Beta", "Be", "small letters"),
        ("Beta", "", "small letters"),
        (" Beta", "be", "one line"),
    ] {
        let args = json!({ "kind": "project", "title": name, "prefix": prefix });
        let told = caller.refused("add", args);
        assert!(told.contains(why), "{told}");
    }
    let args = json!({ "kind": "project", "title": "Beta", "prefix": "be", "priority": 1 });
    assert!(
        caller
            .refused("add", args)
            .contains("has no [\"priority\"]")
    );

    caller.ok(
        "change",
        json!({ "id": "Alpha", "title": "Gamma", "memories": ["m", "n"], "reason": "clearer" }),
    );
    caller.ok(
        "change",
        json!({ "id": "Gamma", "remove": ["m"], "memories": ["n"] }),
    );
    let top = caller.make_whole("epic", "top", "Gamma");
    let low = caller.make_whole("epic", "low", &top);
    caller.make_whole("task", "t", &low);
    assert_eq!(
        caller.ok("read", json!({ "id": "Gamma" })),
        format!(
            "Gamma, a project; its ids begin with al-; not finished in it: 3\n\
             memories that hold for all in it: n\n- {top} epic P3: top\n  - {low} epic P3: low"
        )
    );
    let told = caller.refused("change", json!({ "id": "Gamma", "remove": ["m"] }));
    assert!(told.contains("'m' is none of the memories"), "{told}");
}
