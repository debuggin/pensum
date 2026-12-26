//! What an item must have, at every change, and the state of an epic, which follows from what it holds.

use crate::common::{Caller, whole};
use pensum::error::ToolError;
use pensum::tools;
use serde_json::{Value, json};

const GATES: [&str; 3] = ["epic", "task", "bug"];

/// An epic to work in and one that all work in it makes possible.
fn two(caller: &Caller) -> (String, String) {
    (
        caller.make_whole("epic", "e", "Alpha", ""),
        caller.make_whole("epic", "goal", "Alpha", ""),
    )
}

/// All arguments that make a whole item.
fn args(kind: &str, place: &str, goal: &str) -> Value {
    let mut args = whole(kind, goal);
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
    let (epic, goal) = two(&caller);
    for kind in GATES {
        let all = args(kind, &epic, &goal);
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
            if all[left_out].is_string() && left_out != "belongs_to" && left_out != "makes_possible"
            {
                some[left_out] = json!(" ");
                let told = caller.refused("create", some);
                assert!(told.contains(&format!("Missing: {left_out} (")), "{told}");
            }
        }
    }
    assert_eq!(caller.ok("summary", json!({}))["total"], 5);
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
         makes_possible (Work that nothing waits for has no place in the order, and nobody sees what it is for); \
         title (Every item has that). \
         To put it right: create(<what you gave>, priority=<number>, belongs_to=\"<what it stands in>\", \
         description=\"...\", design=\"...\", acceptance=\"...\", makes_possible=\"<what waits for it>\", title=\"...\")."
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
    let (epic, goal) = two(&caller);
    let task = caller.make_whole("task", "t", &epic, &goal);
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
    let (epic, goal) = two(&caller);
    for (kind, fields) in [
        ("epic", vec!["purpose", "memories"]),
        ("task", vec!["description", "design", "acceptance"]),
        ("bug", vec!["symptom"]),
    ] {
        let item = caller.make_whole(kind, "x", &epic, &goal);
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
fn the_last_link_to_what_an_item_makes_possible_stays() {
    let caller = Caller::with_gates();
    let (epic, goal) = two(&caller);
    let a = caller.make_whole("task", "a", &epic, &goal);
    let b = caller.make_whole("bug", "b", &epic, &goal);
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
    let (epic, goal) = two(&caller);
    let task = caller.make_whole("task", "t", &epic, &goal);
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
    let (epic, goal) = two(&caller);
    let bug = caller.make_whole("bug", "b", &epic, &goal);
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
    let (epic, goal) = two(&caller);
    for kind in GATES {
        let item = caller.make_whole(kind, "x", &epic, &goal);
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
    let (top, goal) = two(&caller);
    let low = caller.make_whole("epic", "low", &top, "");
    let task = caller.make_whole("task", "t", &low, &goal);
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
    let told = caller.refused("update", json!({ "id": goal, "state": "completed" }));
    assert!(told.contains("holds something that is completed"), "{told}");
    // One finished thing in it is not enough while another is open.
    let other = caller.make_whole("task", "o", &low, &goal);
    caller.complete(&other);
    let told = caller.refused("update", json!({ "id": low, "state": "completed" }));
    assert!(told.contains(&format!("unlike {task} (")), "{told}");
    assert_eq!(states(&caller, &[&top, &low, &goal]), ["open"; 3]);
    // With all of it done it goes through, by itself, without implementation or commits.
    let done = caller.complete(&task);
    assert_eq!(done["finished_with_it"].as_array().unwrap().len(), 2);
    assert_eq!(states(&caller, &[&top, &low]), ["completed"; 2]);
}

#[test]
fn three_epics_deep_the_last_task_finishes_all_and_opens_all_again() {
    let caller = Caller::with_gates();
    let (top, goal) = two(&caller);
    let middle = caller.make_whole("epic", "middle", &top, "");
    let low = caller.make_whole("epic", "low", &middle, "");
    let task = caller.make_whole("task", "t", &low, &goal);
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
    let made = caller.ok("create", args("task", &low, &goal));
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
    let goal = old.make_with("epic", "goal", "Alpha", whole("epic", ""));
    let epic = old.make_with("epic", "e", "Alpha", whole("epic", ""));
    let bare = old.make("task", "bare", &epic);
    let dropped = old.make_with("task", "dropped", &epic, whole("task", &goal));
    old.ok("update", json!({ "id": dropped, "state": "closed" }));
    old.make_with("task", "whole", &epic, whole("task", &goal));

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
        json!([
            format!("link(id=\"<what waits for it>\", depends_on=\"{bare}\")"),
            format!(
                "update(id=\"{bare}\", description=\"...\", design=\"...\", acceptance=\"...\")"
            )
        ])
    );
    // The calls in their order.
    caller.ok("update", json!({ "id": dropped, "state": "open" }));
    caller.close(&dropped);
    caller.ok("link", json!({ "id": goal, "depends_on": bare }));
    caller.ok(
        "update",
        json!({ "id": bare, "description": "d", "design": "e", "acceptance": "a" }),
    );
    assert_eq!(lacking()["total"], 0);
}

#[test]
fn an_import_is_held_to_the_gates() {
    let whole_one = Caller::with_gates();
    let (epic, goal) = two(&whole_one);
    let task = whole_one.make_whole("task", "t", &epic, &goal);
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
        told.contains("1 items lack something")
            && told.contains(&format!("{task} cannot be taken in. Missing: design (")),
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
