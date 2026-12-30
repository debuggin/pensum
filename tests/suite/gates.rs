//! What an item must have, at every change, and the state of an epic, which follows from what it holds.

use crate::common::{Caller, HASH, whole};
use serde_json::{Value, json};

const KINDS: [&str; 4] = ["epic", "task", "bug", "research"];

fn epic(caller: &Caller) -> String {
    caller.make_whole("epic", "e", "Alpha")
}

/// All arguments that make a whole item.
fn args(kind: &str, place: &str) -> Value {
    let mut args = whole(kind);
    for (key, value) in [
        ("kind", json!(kind)),
        ("title", json!("t")),
        ("belongs_to", json!(place)),
    ] {
        args[key] = value;
    }
    if kind != "epic" {
        args["priority"] = json!(2);
    }
    args
}

fn states(caller: &Caller, ids: &[&String]) -> Vec<String> {
    ids.iter()
        .map(|id| caller.get(id)["state"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_new_item_is_refused_without_any_one_of_what_its_kind_needs() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for kind in KINDS {
        // An epic inherits no memories in the project itself.
        let place = if kind == "epic" { "Alpha" } else { &epic };
        let all = args(kind, place);
        caller.ok("add", all.clone());
        for left_out in all.as_object().unwrap().keys().filter(|key| *key != "kind") {
            let mut some = all.clone();
            some.as_object_mut().unwrap().shift_remove(left_out);
            let told = caller.refused("add", some.clone());
            assert!(
                told.contains(&format!("missing:\n- {left_out}")),
                "{kind}: {told}"
            );
            // Given but empty is not given.
            if all[left_out].is_string() && left_out != "belongs_to" {
                some[left_out] = json!(" ");
                let told = caller.refused("add", some);
                assert!(told.contains(&format!("missing:\n- {left_out}")), "{told}");
            }
        }
    }
    assert_eq!(caller.titles(json!({ "limit": 100 })).len(), 5);
}

#[test]
fn the_refusal_of_a_new_item_names_all_at_once_with_why_and_the_call() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    let told = caller.refused("add", json!({ "kind": "task" }));
    assert_eq!(
        told,
        format!(
            "Nothing was added; missing:\n\
             - priority (0: Something that worked is broken, or somebody is stopped by it; 1: Its stage cannot be \
             reached without it; 2: Its lack is met every day; 3: Better, faster or cleaner with it; 4: Its lack \
             hardly matters), belongs_to (it stands in one of these: {epic} e). Without them nobody can tell how much \
             it matters or what it is part of.\n\
             - description (What is to be done, and why; and what is settled or was found out about the way to do it), \
             acceptance (When it is done, and how that is shown). Who takes it has to know what to do and when it is \
             done, without asking.\n\
             - title. Every item has that.\n\
             To put it right: add again with all you gave and priority=<number>, belongs_to=\"<id>\", \
             description=\"...\", acceptance=\"...\", title=\"...\""
        )
    );
    // The first cause of a bug need not be known.
    let told = caller.refused("add", json!({ "kind": "bug", "title": "b" }));
    assert!(
        told.contains("symptom") && !told.contains("defect"),
        "{told}"
    );
}

#[test]
fn without_any_gate_an_item_still_has_title_priority_and_place() {
    let told = Caller::new().refused("add", json!({ "kind": "task" }));
    assert!(
        told.contains("missing:\n- title, priority (0: ") && told.contains("Every item has that"),
        "{told}"
    );
    let told = Caller::new().refused("add", json!({ "kind": "epic" }));
    assert!(
        told.contains("missing:\n- title, belongs_to (") && !told.contains("priority"),
        "{told}"
    );
}

#[test]
fn the_refusal_of_a_completion_shows_the_call_for_the_kind() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for (kind, call) in [
        ("task", "implementation=\"...\", commits=[\"...\"]"),
        (
            "bug",
            "defect=\"...\", failing_before=\"...\", passing_after=\"...\", commits=[\"...\"]",
        ),
        ("research", "answer=\"...\", evidence=\"...\""),
    ] {
        let item = caller.make_whole(kind, "x", &epic);
        let told = caller.refused("complete", json!({ "id": item }));
        assert!(
            told.starts_with(&format!("{item} cannot be completed; missing:\n- ")),
            "{told}"
        );
        let call = format!("To put it right: complete again with all you gave and {call}");
        assert!(told.ends_with(&call), "{told}");
    }
}

#[test]
fn a_change_that_takes_away_what_is_needed_is_refused_whole() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for (kind, fields) in [
        ("epic", vec!["purpose", "memories"]),
        ("task", vec!["description", "acceptance"]),
        ("bug", vec!["symptom"]),
        ("research", vec!["question"]),
    ] {
        let place = if kind == "epic" { "Alpha" } else { &epic };
        let item = caller.make_whole(kind, "x", place);
        for field in fields {
            let (without, instead) = if field == "memories" {
                (
                    json!({ "remove": ["m"], "old": "x", "new": "y" }),
                    json!({ "remove": ["m"], "memories": ["n"] }),
                )
            } else {
                let old = &caller.get(&item)[field];
                (
                    json!({ "old": old, "new": "", "memories": ["n"] }),
                    json!({ "old": old, "new": "other" }),
                )
            };
            let with = |mut args: Value| {
                args["id"] = json!(item);
                args
            };
            let before = caller.get(&item);
            let told = caller.refused("change", with(without));
            assert!(
                told.contains(&format!("{item} cannot be left so; missing:\n- {field}")),
                "{told}"
            );
            assert_eq!(caller.get(&item), before);
            caller.ok("change", with(instead));
        }
        assert_eq!(caller.get(&item)["title"], "x");
    }
}

#[test]
fn a_link_that_a_gate_asks_for_cannot_be_taken_away() {
    let caller = Caller::with_alpha(
        "gates:\n  - { kinds: [task, bug], needs: [makes_possible], why: What for }\n",
    );
    let (epic, goal) = (
        caller.make("epic", "e", "Alpha"),
        caller.make("epic", "goal", "Alpha"),
    );
    let told = caller.refused("add", args("task", &epic));
    assert!(told.contains("- makes_possible. What for."), "{told}");
    let new = |kind| caller.make_with(kind, "x", &epic, json!({ "makes_possible": [goal] }));
    let (a, b) = (new("task"), new("bug"));
    let told = caller.refused("change", json!({ "id": goal, "remove": [a, b] }));
    for item in [&a, &b] {
        assert!(
            told.contains(&format!(
                "{item} cannot be left so; missing:\n- makes_possible"
            )) && told.contains(&format!("change(id=\"{item}\", makes_possible=[\"...\"])")),
            "{told}"
        );
    }
    assert_eq!(caller.get(&goal)["depends_on"].as_array().unwrap().len(), 2);
    // With another one it can go.
    caller.ok("change", json!({ "id": b, "depends_on": [a] }));
    caller.ok("change", json!({ "id": goal, "remove": [a] }));
}

#[test]
fn work_is_completed_with_all_that_shows_it_and_nothing_less() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for (kind, all) in [
        ("task", json!({ "implementation": "i", "commits": [HASH] })),
        (
            "bug",
            json!({ "defect": "d", "failing_before": "f", "passing_after": "p", "commits": [HASH] }),
        ),
        ("research", json!({ "answer": "no", "evidence": "a run" })),
    ] {
        let item = caller.make_whole(kind, "x", &epic);
        caller.ok("claim", json!({ "id": item }));
        let mut all = all;
        all["id"] = json!(item);
        let needed: Vec<String> = all.as_object().unwrap().keys().cloned().collect();
        let needed = needed.iter().filter(|key| *key != "id");
        for left_out in needed {
            let mut some = all.clone();
            some.as_object_mut().unwrap().shift_remove(left_out);
            let told = caller.refused("complete", some);
            assert!(
                told.contains(&format!(
                    "{item} cannot be completed; missing:\n- {left_out} ("
                )),
                "{told}"
            );
            assert!(
                told.ends_with(&format!("all you gave and {}", call(left_out))),
                "{told}"
            );
        }
        // What was refused is refused whole.
        let there = caller.get(&item);
        assert_eq!(there["state"], "claimed");
        for field in caller.db.config().field_names() {
            assert!(
                there.get(field).is_none() || whole(kind).get(field).is_some(),
                "{field}"
            );
        }
        caller.ok("complete", all);
        assert_eq!(caller.get(&item)["state"], "completed");
        // And it keeps them.
        if kind != "research" {
            let told = caller.refused("change", json!({ "id": item, "remove": [HASH] }));
            assert!(told.contains("missing:\n- commits ("), "{told}");
        }
    }
}

fn call(field: &str) -> String {
    let value = if field == "commits" {
        "[\"...\"]"
    } else {
        "\"...\""
    };
    format!("{field}={value}")
}

#[test]
fn closing_needs_a_reason_and_nothing_else() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for kind in KINDS {
        let item = caller.make_whole(kind, "x", &epic);
        let told = caller.refused("close", json!({ "id": item }));
        assert!(told.contains("reason is missing"), "{told}");
        let told = caller.refused("close", json!({ "id": item, "reason": " " }));
        assert!(
            told.contains("cannot be closed; missing:\n- reason."),
            "{told}"
        );
        caller.close(&item);
        assert_eq!(caller.get(&item)["reason"], "not needed");
        // The reason stays with it when something else changes.
        caller.ok("change", json!({ "id": item, "old": "x", "new": "y" }));
    }
}

#[test]
fn an_epic_with_open_work_in_it_is_not_finished_by_hand() {
    let caller = Caller::with_gates();
    let top = epic(&caller);
    let low = caller.make_whole("epic", "low", &top);
    let task = caller.make_whole("task", "t", &low);
    for (epic, unlike) in [(&low, &task), (&top, &low)] {
        for (tool, args) in [
            ("complete", json!({ "id": epic })),
            ("close", json!({ "id": epic, "reason": "r" })),
        ] {
            let told = caller.refused(tool, args);
            assert!(
                told.contains(&format!(
                    "holds only what is completed or closed, unlike {unlike}"
                )),
                "{told}"
            );
        }
    }
    // One that holds nothing has nothing done, but it may turn out not to be needed.
    let empty = caller.make_whole("epic", "empty", "Alpha");
    let told = caller.refused("complete", json!({ "id": empty }));
    assert!(told.contains("holds something that is completed"), "{told}");
    // One finished thing in it is not enough while another is open.
    let other = caller.make_whole("task", "o", &low);
    caller.complete(&other);
    let told = caller.refused("complete", json!({ "id": low }));
    assert!(told.contains(&format!("unlike {task}. An epic")), "{told}");
    assert!(
        told.ends_with(&format!(
            "complete(id=\"{task}\", ...) or close(id=\"{task}\", ...)"
        )),
        "{told}"
    );
    assert_eq!(states(&caller, &[&top, &low]), ["open"; 2]);
    // With all of it done it goes through, by itself, without implementation or commits.
    let done = caller.complete(&task);
    assert!(
        done.contains(&format!("{low} low (completed); {top} e (completed)")),
        "{done}"
    );
    assert_eq!(states(&caller, &[&top, &low]), ["completed"; 2]);
}

#[test]
fn three_epics_deep_the_last_task_finishes_all_and_opens_all_again() {
    let caller = Caller::with_gates();
    let top = epic(&caller);
    let middle = caller.make_whole("epic", "middle", &top);
    let low = caller.make_whole("epic", "low", &middle);
    let task = caller.make_whole("task", "t", &low);
    let epics = [&low, &middle, &top];
    let named =
        |state: &str| format!("{low} low ({state}); {middle} middle ({state}); {top} e ({state})");
    let done = caller.complete(&task);
    assert!(
        done.contains(&format!("Finished with it: {}", named("completed"))),
        "{done}"
    );
    assert_eq!(states(&caller, &epics), ["completed"; 3]);

    let again = caller.open(&task);
    assert!(
        again.contains(&format!("Open again with it: {}", named("open"))),
        "{again}"
    );
    assert_eq!(states(&caller, &epics), ["open"; 3]);
    caller.ok("complete", json!({ "id": task }));

    // New work in a finished epic opens it as well.
    let made = caller.ok("add", args("task", &low));
    assert!(
        made.contains(&format!("Open again with it: {}", named("open"))),
        "{made}"
    );
    assert_eq!(states(&caller, &epics), ["open"; 3]);
    let last = caller.history(&top).pop().unwrap();
    assert_eq!(last["reason"], "something that it holds is not finished");
}

#[test]
fn an_epic_follows_what_is_moved_in_and_out() {
    let caller = Caller::new();
    let (from, to) = (
        caller.make("epic", "from", "Alpha"),
        caller.make("epic", "to", "Alpha"),
    );
    let done = caller.make("task", "done", &from);
    let open = caller.make("task", "open", &from);
    let dropped = caller.make("task", "dropped", &from);
    let there = caller.make("task", "there", &to);
    for id in [&done, &there] {
        caller.complete(id);
    }
    caller.close(&dropped);
    assert_eq!(states(&caller, &[&from, &to]), ["open", "completed"]);
    // The last open thing goes: what is left is finished, and where it went is not any more.
    let moved = caller.ok("change", json!({ "id": open, "belongs_to": to }));
    assert!(
        moved.contains(&format!("Finished with it: {from} from (completed)")),
        "{moved}"
    );
    assert!(
        moved.contains(&format!("Open again with it: {to} to (open)")),
        "{moved}"
    );
    assert_eq!(states(&caller, &[&from, &to]), ["completed", "open"]);
    // Without what was done in it nothing was needed, and without anything it is open.
    caller.ok("change", json!({ "id": done, "belongs_to": to }));
    assert_eq!(states(&caller, &[&from]), ["closed"]);
    caller.ok("change", json!({ "id": done, "belongs_to": from }));
    assert_eq!(states(&caller, &[&from]), ["completed"]);
    caller.ok("change", json!({ "id": dropped, "belongs_to": to }));
    caller.ok("change", json!({ "id": done, "belongs_to": to }));
    assert_eq!(states(&caller, &[&from]), ["open"]);
}

#[test]
fn a_gate_changed_in_the_file_changes_what_is_refused() {
    let caller = Caller::with_alpha(
        "gates:\n  - { state: claimed, kinds: [task], needs: [acceptance], why: Think first }\n  - { state: completed, kinds: [task], needs: [{ every: depends_on, in: [completed] }], why: Not before the other }\n",
    );
    let epic = caller.make("epic", "e", "Alpha");
    let first = caller.make("task", "first", &epic);
    let task = caller.make_with("task", "t", &epic, json!({ "depends_on": first }));
    let told = caller.refused("complete", json!({ "id": task }));
    assert!(
        told.contains(&format!(
            "depends_on only what is completed, unlike {first}"
        )),
        "{told}"
    );
    caller.ok("complete", json!({ "id": first }));
    let told = caller.refused("claim", json!({ "id": task }));
    assert!(
        told.contains("acceptance (When it is done, and how that is shown). Think first."),
        "{told}"
    );
    // The call that is shown for it is one that can be made.
    caller.ok("change", json!({ "id": task, "acceptance": "so" }));
    caller.ok("claim", json!({ "id": task }));
    caller.ok("complete", json!({ "id": task }));
}

#[test]
fn an_import_is_held_to_the_gates() {
    let whole_one = Caller::with_gates();
    let epic = epic(&whole_one);
    let task = whole_one.make_whole("task", "t", &epic);
    Caller::with("")
        .db
        .import(&whole_one.db.export().unwrap())
        .unwrap();

    let mut snapshot = whole_one.db.export().unwrap();
    let fields = snapshot.tables.get_mut("fields").unwrap();
    fields.retain(|row| row["field"] != "acceptance");
    let new = Caller::with("");
    let told = format!("{:#}", new.db.import(&snapshot).unwrap_err());
    assert!(
        told.contains(&format!(
            "{task} cannot be left so; missing:\n- acceptance ("
        )),
        "{told}"
    );
    assert_eq!(new.db.export().unwrap().counts()["items"], 0);
}

#[test]
fn a_gate_of_ones_own_holds_for_a_new_item_and_for_an_epic_that_finishes_by_itself() {
    let caller = Caller::with_alpha(
        "gates:\n  - { kinds: [bug], needs: [{ some: depends_on, in: [completed] }], why: One before it }\n  - { state: completed, kinds: [epic], needs: [purpose], why: What for }\n",
    );
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let bug = json!({ "kind": "bug", "title": "b", "priority": 1, "belongs_to": epic, "depends_on": task });
    let told = caller.refused("add", bug.clone());
    assert!(
        told.contains("depends_on something that is completed. One before it."),
        "{told}"
    );
    let told = caller.refused("complete", json!({ "id": task }));
    assert!(
        told.contains(&format!(
            "{epic} cannot be left so; missing:\n- purpose (What it is for). What for."
        )) && told.ends_with(&format!("change(id=\"{epic}\", purpose=\"...\")")),
        "{told}"
    );
    assert_eq!(states(&caller, &[&task, &epic]), ["open"; 2]);
    caller.ok("change", json!({ "id": epic, "purpose": "p" }));
    caller.ok("complete", json!({ "id": task }));
    caller.ok("add", bug);
}

#[test]
fn an_epic_needs_memories_and_those_it_inherits_count() {
    let caller = Caller::with_gates();
    let bare = json!({ "purpose": "p" });
    let new =
        |place: &str| json!({ "kind": "epic", "title": "x", "belongs_to": place, "purpose": "p" });
    // At the top with none anywhere it is refused.
    let told = caller.refused("add", new("Alpha"));
    assert!(told.contains("- memories ("), "{told}");
    // One without a store of memories reads there what does, and it goes through; what nobody could look up does not.
    assert!(
        told.contains("without a store of memories, the places where the rules are written down, without spaces, such as docs/payments.md"),
        "{told}"
    );
    let with = |memory: &str| {
        let mut args = new("Alpha");
        args["memories"] = json!([memory]);
        args
    };
    let told = caller.refused("add", with("the payment rules"));
    assert!(
        told.contains("neither the id of a memory nor a place without spaces"),
        "{told}"
    );
    caller.ok("add", with("docs/payments.md"));
    // A place that is not there is told as that.
    let told = caller.refused("add", new("p-nowhere"));
    assert!(told.contains("neither an item nor a project"), "{told}");
    let top = caller.make_whole("epic", "top", "Alpha");
    let low = caller.make_with("epic", "low", &top, bare.clone());
    let lowest = caller.make_with("epic", "lowest", &low, bare.clone());

    // What they inherit cannot be taken from under them, neither at its source nor by a move.
    for args in [
        json!({ "id": top, "remove": ["m"] }),
        json!({ "id": low, "belongs_to": "Alpha" }),
    ] {
        let told = caller.refused("change", args);
        assert!(
            told.contains("cannot be left so; missing:\n- memories ("),
            "{told}"
        );
    }
    let project = |key: &str| caller.call("change", json!({ "id": "Alpha", key: ["m-project"] }));
    project("memories").unwrap();
    caller.ok("change", json!({ "id": top, "remove": ["m"] }));
    caller.ok("change", json!({ "id": low, "belongs_to": "Alpha" }));
    let other = caller.make_with("epic", "other", "Alpha", bare);
    let told = project("remove").unwrap_err();
    for id in [&top, &low, &lowest, &other] {
        assert!(told.contains(&format!("{id} cannot be left so")), "{told}");
    }
    // With their own they stand without the project's.
    for id in [&top, &low, &other] {
        caller.ok("change", json!({ "id": id, "memories": ["n"] }));
    }
    project("remove").unwrap();
    assert_eq!(caller.get(&lowest)["memories"], json!([["n", low]]));
}

#[test]
fn a_task_that_must_rest_on_a_memory_keeps_the_one_it_inherits() {
    let caller = Caller::with_alpha(
        "gates:\n  - { kinds: [task], needs: [memories], why: By which rule }\n",
    );
    let top = caller.make_with("epic", "top", "Alpha", json!({ "memories": ["m"] }));
    let low = caller.make("epic", "low", &top);
    let task = caller.make("task", "t", &low);
    for args in [
        json!({ "id": top, "remove": ["m"] }),
        json!({ "id": low, "belongs_to": "Alpha" }),
    ] {
        let told = caller.refused("change", args);
        assert!(
            told.contains(&format!("{task} cannot be left so; missing:\n- memories (")),
            "{told}"
        );
    }
}

#[test]
fn a_refusal_about_many_items_names_the_first_and_how_many_there_are() {
    let caller = Caller::with_gates();
    caller.ok("change", json!({ "id": "Alpha", "memories": ["m"] }));
    for number in 0..12 {
        caller.make_with(
            "epic",
            &number.to_string(),
            "Alpha",
            json!({ "purpose": "p" }),
        );
    }
    let told = caller.refused("change", json!({ "id": "Alpha", "remove": ["m"] }));
    assert_eq!(told.matches("cannot be left so").count(), 10, "{told}");
    assert!(
        told.ends_with("So it is with 12 items; these are the first."),
        "{told}"
    );
}
