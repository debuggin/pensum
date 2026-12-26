//! What an item must have, at every change, and the state of an epic, which follows from what it holds.

use crate::common::{Caller, whole};
use pensum::error::ToolError;
use pensum::tools;
use serde_json::{Value, json};

const GATES: [&str; 3] = ["epic", "task", "bug"];

fn epic(caller: &Caller) -> String {
    caller.make_whole("epic", "e", "Alpha")
}

/// All arguments that make a whole item.
fn args(kind: &str, place: &str) -> Value {
    let mut args = whole(kind);
    for (key, value) in [
        ("kind", json!(kind)),
        ("title", json!("t")),
        ("priority", json!(2)),
        ("belongs_to", json!(place)),
    ] {
        args[key] = value;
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
    for kind in GATES {
        // An epic inherits no memories in the project itself.
        let place = if kind == "epic" { "Alpha" } else { &epic };
        let all = args(kind, place);
        caller.ok("create", all.clone());
        for left_out in all.as_object().unwrap().keys().filter(|key| *key != "kind") {
            let mut some = all.clone();
            some.as_object_mut().unwrap().shift_remove(left_out);
            let told = caller.refused("create", some.clone());
            assert!(
                told.contains(&format!("Missing: {left_out} (")),
                "{kind}: {told}"
            );
            // Given but empty is not given.
            if all[left_out].is_string() && left_out != "belongs_to" {
                some[left_out] = json!(" ");
                let told = caller.refused("create", some);
                assert!(told.contains(&format!("Missing: {left_out} (")), "{told}");
            }
        }
    }
    assert_eq!(caller.ok("summary", json!({}))["total"], 4);
}

#[test]
fn the_refusal_of_a_new_item_names_all_at_once_with_why_and_the_call() {
    let caller = Caller::with_gates();
    let told = caller.refused("create", json!({ "kind": "task" }));
    assert_eq!(
        told,
        "The new item cannot be made. Missing: \
         priority, belongs_to (Without them nobody can tell how much it matters or what it is part of); \
         description, design, acceptance (Who takes it has to know what to do, how, and when it is done, without asking); \
         title (Every item has that). \
         To put it right: create(<what you gave>, priority=<number>, belongs_to=\"<what it stands in>\", \
         description=\"...\", design=\"...\", acceptance=\"...\", title=\"...\")."
    );
    // The first cause of a bug need not be known.
    let told = caller.refused("create", json!({ "kind": "bug", "title": "b" }));
    assert!(
        told.contains("symptom") && !told.contains("defect"),
        "{told}"
    );
}

#[test]
fn without_any_gate_an_item_still_has_title_priority_and_place() {
    let told = Caller::new().refused("create", json!({ "kind": "task" }));
    assert!(
        told.contains("Missing: title, priority, belongs_to (Every item has that)"),
        "{told}"
    );
}

#[test]
fn a_refusal_is_told_as_data_too() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    let task = caller.make_whole("task", "t", &epic);
    let args = json!({ "id": task, "state": "completed" });
    let refused = tools::run(&caller.db, Some(&caller.author), "update", &args).unwrap_err();
    let refused = json!(refused.downcast_ref::<ToolError>().unwrap());
    assert_eq!(refused["code"], "GATE_NOT_MET");
    assert_eq!(
        refused["missing"],
        json!([{
            "id": task,
            "lacks": [{
                "needs": ["implementation", "commits"],
                "why": "Without them nobody can tell what was done or whether it works"
            }],
            "put_right": [format!("update(id=\"{task}\", state=\"completed\", implementation=\"...\", commits=[\"...\"])")]
        }])
    );
}

#[test]
fn a_change_that_takes_away_what_is_needed_is_refused_whole() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for (kind, fields) in [
        ("epic", vec!["purpose", "memories"]),
        ("task", vec!["description", "design", "acceptance"]),
        ("bug", vec!["symptom"]),
    ] {
        let place = if kind == "epic" { "Alpha" } else { &epic };
        let item = caller.make_whole(kind, "x", place);
        for field in fields {
            let empty = if field == "memories" {
                json!([])
            } else {
                json!("")
            };
            let told = caller.refused("update", json!({ "id": item, "title": "y", field: empty }));
            assert!(
                told.contains(&format!("{item} cannot be left so. Missing: {field} (")),
                "{told}"
            );
            let other = if field == "memories" {
                json!(["n"])
            } else {
                json!("other")
            };
            caller.ok("update", json!({ "id": item, field: other }));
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
    let told = caller.refused("create", args("task", &epic));
    assert!(
        told.contains("Missing: makes_possible (What for)"),
        "{told}"
    );
    let new = |kind| caller.make_with(kind, "x", &epic, json!({ "makes_possible": goal }));
    let (a, b) = (new("task"), new("bug"));
    let told = caller.refused("unlink", json!({ "id": goal, "depends_on": [a, b] }));
    for item in [&a, &b] {
        assert!(
            told.contains(&format!(
                "{item} cannot be left so. Missing: makes_possible"
            )) && told.contains(&format!(
                "link(id=\"<what waits for it>\", depends_on=\"{item}\")"
            )),
            "{told}"
        );
    }
    assert_eq!(caller.get(&goal)["depends_on"].as_array().unwrap().len(), 2);
    // With another one it can go.
    caller.ok("link", json!({ "id": b, "depends_on": a }));
    caller.ok("unlink", json!({ "id": goal, "depends_on": a }));
}

#[test]
fn a_task_is_completed_with_its_implementation_and_commits() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    let task = caller.make_whole("task", "t", &epic);
    caller.ok("claim", json!({ "id": task }));
    for (given, missing) in [
        (json!({ "implementation": "built" }), "commits"),
        (json!({ "commits": "abc1234" }), "implementation"),
    ] {
        for force in [false, true] {
            let mut args = given.clone();
            args["id"] = json!(task);
            args["state"] = json!("completed");
            args["force"] = json!(force);
            let told = caller.refused("update", args);
            assert!(
                told.contains(&format!("{task} cannot be completed. Missing: {missing} (")),
                "{told}"
            );
        }
    }
    // What was refused is refused whole.
    let shown = caller.get(&task);
    assert_eq!(shown["state"], "claimed");
    assert!(shown.get("implementation").is_none());
    caller.complete(&task);
    // And it keeps them.
    let told = caller.refused("update", json!({ "id": task, "commits": [] }));
    assert!(told.contains("Missing: commits"), "{told}");
}

#[test]
fn a_bug_is_completed_with_its_cause_and_both_runs() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    let bug = caller.make_whole("bug", "b", &epic);
    let all = json!({ "id": bug, "state": "completed", "defect": "d", "failing_before": "f", "passing_after": "p", "commits": "abc1234" });
    for left_out in ["defect", "failing_before", "passing_after", "commits"] {
        let mut some = all.clone();
        some.as_object_mut().unwrap().shift_remove(left_out);
        let told = caller.refused("update", some);
        assert!(
            told.contains(&format!("{bug} cannot be completed. Missing: {left_out} (")),
            "{told}"
        );
    }
    caller.ok("update", all);
}

#[test]
fn closing_needs_a_reason_and_nothing_else() {
    let caller = Caller::with_gates();
    let epic = epic(&caller);
    for kind in GATES {
        let item = caller.make_whole(kind, "x", &epic);
        for args in [
            json!({ "id": item, "state": "closed" }),
            json!({ "id": item, "state": "closed", "reason": " " }),
        ] {
            let told = caller.refused("update", args);
            assert!(
                told.contains("cannot be closed. Missing: reason ("),
                "{told}"
            );
        }
        caller.close(&item);
        assert_eq!(caller.get(&item)["reason"], "not needed");
        // The reason stays with it when something else changes.
        caller.ok("update", json!({ "id": item, "title": "y" }));
    }
}

#[test]
fn an_epic_with_open_work_in_it_is_not_finished_by_hand() {
    let caller = Caller::with_gates();
    let top = epic(&caller);
    let low = caller.make_whole("epic", "low", &top);
    let task = caller.make_whole("task", "t", &low);
    for (epic, unlike) in [(&low, &task), (&top, &low)] {
        for state in ["completed", "closed"] {
            let told = caller.refused(
                "update",
                json!({ "id": epic, "state": state, "reason": "r", "force": true }),
            );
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
    let told = caller.refused("update", json!({ "id": empty, "state": "completed" }));
    assert!(told.contains("holds something that is completed"), "{told}");
    // One finished thing in it is not enough while another is open.
    let other = caller.make_whole("task", "o", &low);
    caller.complete(&other);
    let told = caller.refused("update", json!({ "id": low, "state": "completed" }));
    assert!(told.contains(&format!("unlike {task} (")), "{told}");
    assert_eq!(states(&caller, &[&top, &low]), ["open"; 2]);
    // With all of it done it goes through, by itself, without implementation or commits.
    let done = caller.complete(&task);
    assert_eq!(done["finished_with_it"].as_array().unwrap().len(), 2);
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
    let named = |answer: &Value, key: &str| -> Vec<Value> {
        let items = answer[key].as_array().unwrap().iter();
        items.map(|item| item["id"].clone()).collect()
    };
    let done = caller.complete(&task);
    assert_eq!(named(&done, "finished_with_it"), epics.map(|id| json!(id)));
    assert_eq!(states(&caller, &epics), ["completed"; 3]);

    let again = caller.ok("update", json!({ "id": task, "state": "open" }));
    assert_eq!(named(&again, "opened_with_it"), epics.map(|id| json!(id)));
    assert_eq!(states(&caller, &epics), ["open"; 3]);
    caller.ok("update", json!({ "id": task, "state": "completed" }));

    // New work in a finished epic opens it as well.
    let made = caller.ok("create", args("task", &low));
    assert_eq!(named(&made, "opened_with_it"), epics.map(|id| json!(id)));
    assert_eq!(states(&caller, &epics), ["open"; 3]);
    let last = caller.ok("history", json!({ "id": top, "what": "state" }))["changes"][0].clone();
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
    let moved = caller.ok("update", json!({ "id": open, "belongs_to": to }));
    assert_eq!(moved["finished_with_it"][0]["id"], json!(from));
    assert_eq!(moved["opened_with_it"][0]["id"], json!(to));
    assert_eq!(states(&caller, &[&from, &to]), ["completed", "open"]);
    // Without what was done in it nothing was needed, and without anything it is open.
    caller.ok("update", json!({ "id": done, "belongs_to": to }));
    assert_eq!(states(&caller, &[&from]), ["closed"]);
    caller.ok("update", json!({ "id": done, "belongs_to": from }));
    assert_eq!(states(&caller, &[&from]), ["completed"]);
    caller.ok("update", json!({ "id": dropped, "belongs_to": to }));
    caller.ok("update", json!({ "id": done, "belongs_to": to }));
    assert_eq!(states(&caller, &[&from]), ["open"]);
}

#[test]
fn a_gate_changed_in_the_file_changes_what_is_refused() {
    let caller = Caller::with_alpha(
        "gates:\n  - { state: claimed, kinds: [task], needs: [design], why: Think first }\n  - { state: completed, kinds: [task], needs: [{ every: depends_on, in: [completed] }], why: Not before the other }\n",
    );
    let epic = caller.make("epic", "e", "Alpha");
    let first = caller.make("task", "first", &epic);
    let task = caller.make_with("task", "t", &epic, json!({ "depends_on": first }));
    let told = caller.refused("claim", json!({ "id": task, "force": true }));
    assert!(told.contains("design (Think first)"), "{told}");
    caller.ok("update", json!({ "id": task, "design": "so" }));
    caller.ok("claim", json!({ "id": task, "force": true }));
    let told = caller.refused("update", json!({ "id": task, "state": "completed" }));
    assert!(
        told.contains(&format!(
            "depends_on only what is completed, unlike {first}"
        )),
        "{told}"
    );
    caller.ok("update", json!({ "id": first, "state": "completed" }));
    caller.ok("update", json!({ "id": task, "state": "completed" }));
}

/// A store made without gates, taken over by one that has them, as when the settings became stricter.
fn stricter(old: &Caller) -> Caller {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("stricter-{}.db", pensum::db::now_ms()));
    let open = |settings: &str| {
        let config = pensum::config::Config::from_text(settings).unwrap();
        pensum::db::Database::open(&path, std::sync::Arc::new(config)).unwrap()
    };
    open("gates: []").import(&old.db.export().unwrap()).unwrap();
    Caller {
        db: open(""),
        author: old.author.clone(),
    }
}

#[test]
fn one_list_shows_all_that_lacks_something_and_its_calls_put_it_right() {
    let old = Caller::new();
    let epic = old.make_with("epic", "e", "Alpha", whole("epic"));
    let bare = old.make("task", "bare", &epic);
    let dropped = old.make_with("task", "dropped", &epic, whole("task"));
    old.ok("update", json!({ "id": dropped, "state": "closed" }));
    old.make_with("task", "whole", &epic, whole("task"));

    let caller = stricter(&old);
    let lacking = || caller.ok("list", json!({ "lacking": true }));
    let found = lacking();
    assert_eq!(found["total"], 2);
    let (first, second) = (&found["items"][0], &found["items"][1]);
    assert_eq!(
        (&first["id"], &second["id"]),
        (&json!(dropped), &json!(bare))
    );
    assert_eq!(
        first["missing"]["put_right"],
        json!([
            format!("update(id=\"{dropped}\", state=\"open\")"),
            format!("update(id=\"{dropped}\", state=\"closed\", reason=\"...\")")
        ])
    );
    assert_eq!(
        second["missing"]["lacks"][0]["needs"],
        json!(["description", "design", "acceptance"])
    );
    assert_eq!(
        second["missing"]["put_right"],
        json!([format!(
            "update(id=\"{bare}\", description=\"...\", design=\"...\", acceptance=\"...\")"
        )])
    );
    // The calls in their order.
    caller.ok("update", json!({ "id": dropped, "state": "open" }));
    caller.close(&dropped);
    caller.ok(
        "update",
        json!({ "id": bare, "description": "d", "design": "e", "acceptance": "a" }),
    );
    assert_eq!(lacking()["total"], 0);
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
    fields.retain(|row| row["field"] != "design");
    let new = Caller::with("");
    let told = format!("{:#}", new.db.import(&snapshot).unwrap_err());
    assert!(
        told.contains(&format!("{task} cannot be taken in. Missing: design (")),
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
    let told = caller.refused("create", bug.clone());
    assert!(
        told.contains("depends_on something that is completed (One before it)"),
        "{told}"
    );
    let told = caller.refused("update", json!({ "id": task, "state": "completed" }));
    assert!(
        told.contains(&format!(
            "{epic} cannot be completed. Missing: purpose (What for)"
        )),
        "{told}"
    );
    assert_eq!(states(&caller, &[&task, &epic]), ["open"; 2]);
    caller.ok("update", json!({ "id": epic, "purpose": "p" }));
    caller.ok("update", json!({ "id": task, "state": "completed" }));
    caller.ok("create", bug);
}

#[test]
fn an_epic_needs_memories_and_those_it_inherits_count() {
    let caller = Caller::with_gates();
    let bare = json!({ "purpose": "p" });
    let new = |place: &str| json!({ "kind": "epic", "title": "x", "priority": 2, "belongs_to": place, "purpose": "p" });
    // At the top with none anywhere it is refused.
    let told = caller.refused("create", new("Alpha"));
    assert!(told.contains("Missing: memories ("), "{told}");
    // A place that is not there is told as that.
    let told = caller.refused("create", new("al-nowhere"));
    assert!(told.contains("neither an item nor a project"), "{told}");
    let top = caller.make_whole("epic", "top", "Alpha");
    let low = caller.make_with("epic", "low", &top, bare.clone());
    let lowest = caller.make_with("epic", "lowest", &low, bare.clone());

    // What they inherit cannot be taken from under them, neither at its source nor by a move.
    for args in [
        json!({ "id": top, "memories": [] }),
        json!({ "id": low, "belongs_to": "Alpha" }),
    ] {
        let told = caller.refused("update", args);
        assert!(
            told.contains("cannot be left so. Missing: memories ("),
            "{told}"
        );
    }
    let with = |memories: Value| json!({ "project": "Alpha", "memories": memories });
    caller.ok("update_project", with(json!(["m-project"])));
    caller.ok("update", json!({ "id": top, "memories": [] }));
    caller.ok("update", json!({ "id": low, "belongs_to": "Alpha" }));
    let other = caller.make_with("epic", "other", "Alpha", bare);
    let told = caller.refused("update_project", with(json!([])));
    for id in [&top, &low, &lowest, &other] {
        assert!(told.contains(&format!("{id} cannot be left so")), "{told}");
    }
    // With their own they stand without the project's.
    for id in [&top, &low, &other] {
        caller.ok("update", json!({ "id": id, "memories": ["n"] }));
    }
    caller.ok("update_project", with(json!([])));
    assert_eq!(
        caller.get(&lowest)["memories"],
        json!([{ "memory": "n", "from": low }])
    );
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
        json!({ "id": top, "memories": [] }),
        json!({ "id": low, "belongs_to": "Alpha" }),
    ] {
        let told = caller.refused("update", args);
        assert!(
            told.contains(&format!("{task} cannot be left so. Missing: memories (By")),
            "{told}"
        );
    }
}

#[test]
fn a_refusal_about_many_items_names_the_first_and_how_many_there_are() {
    let caller = Caller::with_gates();
    let with = |memories: Value| json!({ "project": "Alpha", "memories": memories });
    caller.ok("update_project", with(json!(["m"])));
    for number in 0..12 {
        caller.make_with(
            "epic",
            &number.to_string(),
            "Alpha",
            json!({ "purpose": "p" }),
        );
    }
    let told = caller.refused("update_project", with(json!([])));
    assert_eq!(told.matches("cannot be left so").count(), 10, "{told}");
    assert!(
        told.ends_with("So it is with 12 items; these are the first."),
        "{told}"
    );
}
