//! Projects, epics to any depth, and the memories that hold for what stands in them.

use crate::common::{Caller, agent, titles};
use pensum::types::Author;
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
fn an_item_shows_its_own_memories_and_counts_the_others_where_they_are_shown() {
    let caller = Caller::new();
    caller.ok(
        "change",
        json!({ "id": "Alpha", "memories": ["m-project", "m-other"] }),
    );
    let [top, middle, low, task] = three_deep(&caller);
    let bare = caller.make("task", "bare", &low);
    let shown = |id: &str| {
        let brief = caller.ok("read", json!({ "id": id }));
        let from = brief.find("\nmemories").unwrap() + 1;
        brief[from..].split("\n\n").next().unwrap().to_string()
    };
    let first = "memories, to be read before anything is decided:";
    let above = format!("1 from {middle}, 1 from {top}, 2 from Alpha; read of each shows them");
    assert_eq!(
        shown(&task),
        format!("{first}\n- m-own\ninherited: 1 from {low}, {above}")
    );
    assert_eq!(
        shown(&bare),
        format!("memories: none of its own\ninherited: 1 from {low}, {above}")
    );
    // Where the line leads, they are shown.
    assert_eq!(shown(&low), format!("{first}\n- m-low\ninherited: {above}"));
    let project = caller.ok("read", json!({ "id": "Alpha" }));
    assert!(project.contains("m-project, m-other"), "{project}");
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
            let mut args = json!({ "kind": kind, "title": "x", "belongs_to": holder });
            if kind != "epic" {
                args["priority"] = json!(1);
            }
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
    let args = |kind: &str| match kind {
        "epic" => json!({ "kind": kind, "title": "x" }),
        _ => json!({ "kind": kind, "title": "x", "priority": 1 }),
    };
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
                for field in ["description", "acceptance"] {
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
    caller.project("Beta");
    let (alpha, beta) = (
        caller.make("epic", "ea", "Alpha"),
        caller.make("epic", "eb", "Beta"),
    );
    caller.make_with("task", "a kettle", &alpha, json!({ "memories": ["m"] }));
    caller.make_with("task", "b kettle", &beta, json!({ "memories": ["m"] }));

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
    // Each program is told where it reads it from.
    for (runner, set) in [
        ("codex", ".codex/config.toml"),
        ("antigravity", "each call names it"),
    ] {
        let author = Author::Agent {
            runner: runner.into(),
            model: "m".into(),
            conversation: "c".into(),
        };
        let told = caller.call_as(&author, "next", json!({})).unwrap();
        assert!(
            told.contains("Alpha or Beta. ") && told.contains(set),
            "{told}"
        );
        assert!(!told.contains(".mcp.json"), "{told}");
    }
    // It is never guessed.
    let told = caller.ok("next", json!({}));
    assert!(titles(&told).is_empty(), "{told}");
    assert!(
        told.contains("Alpha or Beta") && told.contains(".mcp.json"),
        "{told}"
    );
    assert_eq!(caller.refused("find", json!({})), told);
    for tool in ["find", "next"] {
        let told = caller.call_from(Some("Gamma"), &caller.author, tool, json!({}));
        let told = told.unwrap_err();
        assert!(
            told.contains("no project 'Gamma'") && told.contains("Alpha, Beta"),
            "{told}"
        );
    }
}

#[test]
fn who_names_no_project_is_shown_its_own_of_every_project() {
    let caller = Caller::new();
    caller.project("Beta");
    let [a, b] = ["Alpha", "Beta"].map(|project| {
        let epic = caller.make("epic", "e", project);
        let task = caller.make("task", &format!("of {project}"), &epic);
        caller.ok("claim", json!({ "id": task }));
        task
    });
    let told = caller.ok("next", json!({}));
    let (own, rest) = told.split_once("\n\n").unwrap();
    assert!(
        own.starts_with("Yours:\n") && own.contains(&a) && own.contains(&b),
        "{told}"
    );
    assert!(rest.contains("Alpha or Beta"), "{told}");
    // Another holds nothing, and is told nothing of what these are.
    let other = agent("model-1", "talk-2");
    let told = caller.call_as(&other, "next", json!({})).unwrap();
    assert!(!told.contains("Yours"), "{told}");
}

#[test]
fn an_item_goes_to_another_project_with_all_it_holds_its_ids_and_its_links() {
    let caller = Caller::new();
    caller.project("Beta");
    for (project, memory) in [("Alpha", "m-alpha"), ("Beta", "m-beta")] {
        caller.ok("change", json!({ "id": project, "memories": [memory] }));
    }
    let [top, middle, low, task] = three_deep(&caller);
    let before = caller.make("task", "before", &top);
    let after = caller.make_with("task", "after", &top, json!({ "depends_on": [task] }));
    caller.ok("change", json!({ "id": task, "depends_on": [before] }));
    caller.ok("comment", json!({ "id": task, "text": "said" }));
    let there = [&middle, &low, &task].map(|id| (caller.get(id), caller.history(id)));

    // From its place in an epic to the top of the other project.
    caller.ok("change", json!({ "id": middle, "belongs_to": "Beta" }));
    assert_eq!(caller.get(&middle)["belongs_to"], "Beta");
    let moved = caller.history(&middle).pop().unwrap();
    assert_eq!(
        [&moved["old"], &moved["new"]],
        [&json!(top), &json!("Beta")]
    );
    for (id, (was, history)) in [&middle, &low, &task].into_iter().zip(&there) {
        let is = caller.get(id);
        for same in [
            "id",
            "long_id",
            "depends_on",
            "makes_possible",
            "holds",
            "comments",
        ] {
            assert_eq!(is[same], was[same], "{same}");
        }
        assert_eq!(caller.history(id)[..history.len()], history[..]);
        let memories = is["memories"].as_array().unwrap();
        assert_eq!(memories.last().unwrap(), &json!(["m-beta", "Beta"]));
        assert!(!memories.contains(&json!(["m-alpha", "Alpha"])));
    }
    assert_eq!(caller.get(&task)["depends_on"], json!([before]));
    assert_eq!(caller.get(&task)["makes_possible"], json!([after]));
    let of = |project: &str| caller.titles(json!({ "project": project }));
    assert_eq!(of("Beta"), ["work", "low", "middle"]);
    assert_eq!(of("Alpha"), ["after", "before", "top"]);

    // From the top of one to the top of the other, and a single one into an epic there.
    caller.ok("change", json!({ "id": middle, "belongs_to": "Alpha" }));
    assert_eq!(of("Beta"), Vec::<String>::new());
    caller.ok("change", json!({ "id": middle, "belongs_to": "Beta" }));
    caller.ok("change", json!({ "id": after, "belongs_to": low }));
    assert_eq!(of("Beta"), ["after", "work", "low", "middle"]);
    // What is exported so comes in again.
    let other = Caller::with("gates: []");
    other.db.import(&caller.db.export().unwrap()).unwrap();
    assert_eq!(other.get(&task), caller.get(&task));
}

#[test]
fn an_id_of_another_tool_is_refused_with_whose_it_is() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let long = |start: &str| format!("{start}{}", "0".repeat(30));
    let new = |more: Value| {
        let mut args = json!({ "kind": "task", "title": "x", "priority": 1, "belongs_to": epic });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        args
    };
    for (id, whose) in [
        ("t-2z25b".to_string(), "tabula"),
        (long("74"), "tabula"),
        ("f-2z25b".to_string(), "forma"),
    ] {
        for (tool, args) in [
            ("read", json!({ "id": id })),
            ("claim", json!({ "id": id })),
            ("change", json!({ "id": task, "depends_on": [id] })),
            ("change", json!({ "id": task, "belongs_to": id })),
            ("add", new(json!({ "makes_possible": [id] }))),
        ] {
            let told = caller.refused(tool, args);
            assert!(
                told.contains(&format!("'{id}' is an id of {whose}")),
                "{told}"
            );
        }
    }
    let long_id = caller.get(&task)["long_id"].as_str().unwrap().to_string();
    for (id, whose) in [
        (task.as_str(), "pensum"),
        (long_id.as_str(), "pensum"),
        ("f-2z25b", "forma"),
    ] {
        for (tool, args) in [
            ("add", new(json!({ "memories": [id] }))),
            ("change", json!({ "id": task, "memories": [id] })),
            ("change", json!({ "id": "Alpha", "memories": [id] })),
            ("find", json!({ "memory": [id] })),
        ] {
            let told = caller.refused(tool, args);
            assert!(
                told.contains(&format!("'{id}' is an id of {whose}")),
                "{told}"
            );
        }
    }
    for id in ["t-2z25b".to_string(), long("74")] {
        caller.ok("change", json!({ "id": task, "memories": [id] }));
    }
}

#[test]
fn a_link_across_projects_orders_the_work_and_carries_the_urgency() {
    let caller = Caller::new();
    caller.project("Beta");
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
    // Without any project nobody is shown an empty list of them.
    let none = "There is no project yet. add(kind=\"project\", title=\"...\") makes one";
    assert_eq!(caller.ok("next", json!({})), none);
    for (tool, args) in [
        ("find", json!({ "project": "Alpha" })),
        ("find", json!({ "memory": "m", "project": "Alpha" })),
    ] {
        assert_eq!(caller.refused(tool, args), none);
    }
    let told = caller.refused("add", json!({ "kind": "epic", "title": "x" }));
    assert!(
        told.contains("belongs_to (There is no project yet."),
        "{told}"
    );
    let told = caller.refused("add", json!({ "kind": "project" }));
    assert!(told.contains("needs a title"), "{told}");
    caller.project("Alpha");
    for (name, why) in [("Alpha", "already"), (" Beta", "one line")] {
        let args = json!({ "kind": "project", "title": name });
        let told = caller.refused("add", args);
        assert!(told.contains(why), "{told}");
    }
    let args = json!({ "kind": "project", "title": "Beta", "priority": 1 });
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
            "Gamma, a project; not finished in it: 3\n\
             memories that hold for all in it: n\n- {top} epic P3: top\n  - {low} epic P3: low"
        )
    );
    let told = caller.refused("change", json!({ "id": "Gamma", "remove": ["m"] }));
    assert!(told.contains("'m' is none of the memories"), "{told}");
}
