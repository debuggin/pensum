//! What waits for what, circles, and the priority that flows along the links.

use crate::common::Caller;
use serde_json::json;

fn epic(caller: &Caller) -> String {
    caller.make("epic", "e", "Alpha")
}

/// The priority that counts, the item's own, and where the first comes from.
fn priority(caller: &Caller, id: &str) -> (i64, i64, Option<String>) {
    let there = caller.get(id);
    let number = |key: &str| there[key].as_i64().unwrap();
    // A list shows the same as the item itself.
    let listed = caller.ok("find", json!({ "limit": 1000 }));
    let line = listed.lines().find(|line| line.starts_with(id)).unwrap();
    assert!(
        line.contains(&format!(", P{}: ", number("priority"))),
        "{line}"
    );
    (
        number("priority"),
        number("own_priority"),
        there["priority_from"].as_str().map(String::from),
    )
}

#[test]
fn urgency_flows_through_a_chain_and_falls_back() {
    let caller = Caller::new();
    let e = epic(&caller);
    let first = caller.make_with("task", "first", &e, json!({ "priority": 4 }));
    let second = caller.make_with(
        "task",
        "second",
        &e,
        json!({ "priority": 3, "depends_on": first }),
    );
    let third = caller.make_with(
        "task",
        "third",
        &e,
        json!({ "priority": 1, "depends_on": second }),
    );
    assert_eq!(priority(&caller, &first), (1, 4, Some(third.clone())));
    assert_eq!(priority(&caller, &second), (1, 3, Some(third.clone())));
    assert_eq!(priority(&caller, &third), (1, 1, None));

    // Two ends of different urgency: the more urgent counts.
    let urgent = caller.make_with(
        "task",
        "urgent",
        &e,
        json!({ "priority": 0, "depends_on": first }),
    );
    assert_eq!(priority(&caller, &first), (0, 4, Some(urgent.clone())));
    assert_eq!(priority(&caller, &second), (1, 3, Some(third.clone())));

    // The urgent end closed, a link removed, a priority changed: it falls back by itself.
    caller.close(&urgent);
    assert_eq!(priority(&caller, &first), (1, 4, Some(third.clone())));
    caller.ok("change", json!({ "id": third, "priority": 2 }));
    assert_eq!(priority(&caller, &first), (2, 4, Some(third.clone())));
    caller.ok("change", json!({ "id": third, "remove": [second] }));
    assert_eq!(priority(&caller, &first), (3, 4, Some(second.clone())));
    assert_eq!(priority(&caller, &second), (3, 3, None));
}

#[test]
fn urgency_does_not_pour_from_an_epic_over_what_belongs_to_it() {
    let caller = Caller::new();
    let e = caller.make_with("epic", "urgent epic", "Alpha", json!({ "priority": 0 }));
    let task = caller.make_with("task", "t", &e, json!({ "priority": 4 }));
    assert_eq!(priority(&caller, &task), (4, 4, None));
}

#[test]
fn a_circle_of_any_links_is_refused() {
    let caller = Caller::new();
    let (e, f) = (epic(&caller), epic(&caller));
    let a = caller.make("task", "a", &e);
    let b = caller.make_with("task", "b", &e, json!({ "depends_on": a }));
    let c = caller.make_with("task", "c", &f, json!({ "depends_on": b }));
    let refused = |item: &str, needs: &str| {
        let told = caller.refused("change", json!({ "id": item, "depends_on": [needs] }));
        assert!(told.contains("neither could start"), "{told}");
    };
    refused(&a, &a);
    refused(&a, &b);
    refused(&a, &c);
    // What is in an epic cannot wait for it. The epic waits for all in it by its place already.
    refused(&a, &e);
    refused(&e, &a);
    // f holds c, which waits for b in e: e cannot wait for f as well.
    refused(&e, &f);
    // The other way round is one more order of the same kind.
    caller.ok("change", json!({ "id": f, "depends_on": [e] }));
    // And now c, which waits for what is in e, cannot go into e's place of f's end.
    let told = caller.refused("change", json!({ "id": e, "belongs_to": f }));
    assert!(told.contains("circle"), "{told}");
    assert_eq!(caller.get(&a)["depends_on"], json!([]));
}

#[test]
fn a_new_item_that_would_close_a_circle_is_not_made() {
    let caller = Caller::new();
    let e = epic(&caller);
    let a = caller.make("task", "a", &e);
    let b = caller.make_with("task", "b", &e, json!({ "depends_on": a }));
    let args = json!({ "kind": "task", "title": "c", "priority": 1, "belongs_to": e, "depends_on": b, "makes_possible": a });
    assert!(caller.refused("add", args).contains("neither could start"));
    assert_eq!(caller.titles(json!({})), ["b", "a", "e"]);
    let between = json!({ "kind": "task", "title": "c", "priority": 1, "belongs_to": e, "depends_on": a, "makes_possible": b });
    let c = crate::common::id(&caller.ok("add", between));
    assert_eq!(caller.get(&c)["depends_on"][0], json!(a));
    assert_eq!(caller.get(&c)["makes_possible"][0], json!(b));
}

#[test]
fn a_moved_item_leaves_the_links_of_its_old_place_behind() {
    let caller = Caller::new();
    let (e, f) = (epic(&caller), epic(&caller));
    let a = caller.make("task", "a", &e);
    // f waits for e. While a stands in e it comes before f; it can still move there.
    caller.ok("change", json!({ "id": f, "depends_on": [e] }));
    caller.ok("change", json!({ "id": a, "belongs_to": f }));
    assert_eq!(caller.get(&a)["belongs_to"], json!(f));
    assert_eq!(caller.get(&a)["blocked_by"], json!([e]));
}

#[test]
fn an_epic_that_holds_an_item_needs_no_link_to_wait_for_it() {
    let caller = Caller::new();
    let top = epic(&caller);
    let low = caller.make("epic", "low", &top);
    let goal = caller.make("epic", "goal", "Alpha");
    let args = json!({ "kind": "task", "title": "t", "priority": 1, "belongs_to": low, "makes_possible": [low, top, goal] });
    let told = caller.ok("add", args);
    assert!(
        told.contains(&format!("{low}, {top} holds it and so waits")),
        "{told}"
    );
    let task = crate::common::id(&told);
    assert_eq!(caller.get(&task)["makes_possible"], json!([goal]));
    let told = caller.ok("change", json!({ "id": task, "makes_possible": [top] }));
    assert!(told.contains("no link is needed"), "{told}");
}

#[test]
fn links_are_made_all_or_none_and_taken_away() {
    let caller = Caller::new();
    let e = epic(&caller);
    let [a, b, c] = ["a", "b", "c"].map(|title| caller.make("task", title, &e));
    caller.ok("change", json!({ "id": b, "depends_on": [a] }));
    // The last would close a circle, so none is made.
    caller.refused(
        "change",
        json!({ "id": a, "title": "x", "depends_on": [c, b] }),
    );
    assert_eq!(caller.get(&a)["depends_on"], json!([]));
    assert_eq!(caller.get(&a)["title"], "a");
    let told = caller.ok("change", json!({ "id": b, "depends_on": [a] }));
    assert!(told.contains("nothing changed"), "{told}");
    // From either end.
    caller.ok("change", json!({ "id": c, "makes_possible": [a, b] }));
    assert_eq!(caller.get(&b)["depends_on"], json!([a, c]));
    caller.ok(
        "change",
        json!({ "id": c, "remove": [b], "reason": "not so" }),
    );
    caller.ok("change", json!({ "id": b, "remove": [a] }));
    assert_eq!(caller.get(&b)["depends_on"], json!([]));
    let history = caller.history(&b);
    let last = &history[history.len() - 2];
    assert_eq!(
        (&last["old"], &last["reason"]),
        (&json!(c), &json!("not so"))
    );
}

#[test]
fn an_epic_that_waits_holds_up_all_that_stands_in_it() {
    let caller = Caller::new();
    let (now, later) = (epic(&caller), epic(&caller));
    let inner = caller.make("epic", "inner", &later);
    caller.ok("change", json!({ "id": later, "depends_on": [now] }));
    let first = caller.make("task", "first", &now);
    let second = caller.make("task", "second", &inner);
    assert_eq!(caller.next(), ["first"]);
    assert_eq!(caller.get(&second)["blocked_by"], json!([now]));
    assert!(
        caller
            .refused("claim", json!({ "id": second }))
            .contains("waits for")
    );
    // The last task of an epic finishes it, and that lets the next one start.
    let done = caller.complete(&first);
    assert!(
        done.contains(&format!("Finished with it: {now} e (completed)")),
        "{done}"
    );
    assert!(
        done.contains(&format!("Can start now: {second} second")),
        "{done}"
    );
    caller.ok("claim", json!({ "id": second }));
}

#[test]
fn what_can_start_comes_by_urgency_and_then_by_the_nearest_stage() {
    let caller = Caller::new();
    let stage = |name: &str| caller.make("epic", name, "Alpha");
    let (one, two, three, other) = (stage("one"), stage("two"), stage("three"), stage("other"));
    caller.ok("change", json!({ "id": two, "depends_on": [one] }));
    caller.ok("change", json!({ "id": three, "depends_on": [two] }));
    let task = |title: &str, place: &str, priority: i64, waiting: &[&str]| {
        caller.make_with(
            "task",
            title,
            place,
            json!({ "priority": priority, "makes_possible": waiting }),
        )
    };
    task("in no stage, later", &other, 2, &[]);
    task("for three", &other, 2, &[&three]);
    task("for two", &other, 2, &[&two]);
    task("for one", &one, 2, &[]);
    task("for one as well", &one, 2, &[]);
    task("hardly matters", &one, 4, &[]);
    task("something is broken", &other, 0, &[]);
    let through = task("holds up what is urgent", &other, 4, &[]);
    caller.make_with(
        "task",
        "waits",
        &one,
        json!({ "priority": 1, "depends_on": [through] }),
    );
    assert_eq!(
        caller.next(),
        [
            "something is broken",
            "holds up what is urgent",
            "for one",
            "for one as well",
            "for two",
            "for three",
            "in no stage, later",
            "hardly matters",
        ]
    );
}
