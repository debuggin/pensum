//! What waits for what, circles, and the priority that flows along the links.

use crate::common::Caller;
use serde_json::{Value, json};

fn epic(caller: &Caller) -> String {
    caller.make("epic", "e", "Alpha")
}

/// The priority that counts, the item's own, and where the first comes from.
fn priority(caller: &Caller, id: &str) -> (i64, i64, Option<String>) {
    let shown = caller.get(id);
    let counts = shown["priority"].as_i64().unwrap();
    let own = shown
        .get("own_priority")
        .map_or(counts, |own| own.as_i64().unwrap());
    // A list shows the same as the item itself.
    let listed = caller.ok("list", json!({ "limit": 1000 }));
    let line = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["id"] == id)
        .cloned()
        .unwrap();
    for key in ["priority", "own_priority", "priority_from", "blocked_by"] {
        assert_eq!(line.get(key), shown.get(key), "{key}");
    }
    (
        counts,
        own,
        shown
            .get("priority_from")
            .and_then(Value::as_str)
            .map(String::from),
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
    caller.ok("update", json!({ "id": third, "priority": 2 }));
    assert_eq!(priority(&caller, &first), (2, 4, Some(third.clone())));
    caller.ok("unlink", json!({ "id": third, "depends_on": second }));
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
        let told = caller.refused("link", json!({ "id": item, "depends_on": needs }));
        assert!(told.contains("neither could start"), "{told}");
    };
    refused(&a, &a);
    refused(&a, &b);
    refused(&a, &c);
    // An epic and what is in it wait for each other by their places already.
    refused(&e, &a);
    refused(&a, &e);
    // f holds c, which waits for b in e: e cannot wait for f as well.
    refused(&e, &f);
    // The other way round is one more order of the same kind.
    caller.ok("link", json!({ "id": f, "depends_on": e }));
    // And now c, which waits for what is in e, cannot go into e's place of f's end.
    let told = caller.refused("update", json!({ "id": e, "belongs_to": f }));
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
    assert!(
        caller
            .refused("create", args)
            .contains("neither could start")
    );
    assert_eq!(caller.titles(json!({})), ["b", "a", "e"]);
    let between = json!({ "kind": "task", "title": "c", "priority": 1, "belongs_to": e, "depends_on": a, "makes_possible": b });
    let c = crate::common::id(&caller.ok("create", between));
    assert_eq!(caller.get(&c)["depends_on"][0]["id"], json!(a));
    assert_eq!(caller.get(&c)["makes_possible"][0]["id"], json!(b));
}

#[test]
fn a_moved_item_leaves_the_links_of_its_old_place_behind() {
    let caller = Caller::new();
    let (e, f) = (epic(&caller), epic(&caller));
    let a = caller.make("task", "a", &e);
    // f waits for e. While a stands in e it comes before f; it can still move there.
    caller.ok("link", json!({ "id": f, "depends_on": e }));
    caller.ok("update", json!({ "id": a, "belongs_to": f }));
    assert_eq!(caller.get(&a)["belongs_to"], json!(f));
    assert_eq!(caller.get(&a)["blocked_by"], json!([e]));
}

#[test]
fn links_are_made_all_or_none_and_taken_away() {
    let caller = Caller::new();
    let e = epic(&caller);
    let ids: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|t| caller.make("task", t, &e))
        .collect();
    // The last pair would close a circle, so none is made.
    caller.refused(
        "link",
        json!({ "id": [ids[0], ids[1]], "depends_on": [ids[2], ids[0]] }),
    );
    assert_eq!(caller.get(&ids[0])["depends_on"], json!([]));
    let made = caller.ok(
        "link",
        json!({ "id": [ids[0], ids[1]], "depends_on": ids[2] }),
    );
    assert_eq!(made["linked"].as_array().unwrap().len(), 2);
    let again = caller.ok("link", json!({ "id": ids[0], "depends_on": ids[2] }));
    assert_eq!(again["linked"], json!([]));
    assert_eq!(again["were_linked_already"].as_array().unwrap().len(), 1);
    assert_eq!(caller.titles(json!({ "depends_on": ids[2] })), ["b", "a"]);
    let gone = caller.ok(
        "unlink",
        json!({ "id": [ids[0], ids[1]], "depends_on": ids[2], "reason": "not so" }),
    );
    assert_eq!(gone["unlinked"].as_array().unwrap().len(), 2);
    assert_eq!(
        caller.titles(json!({ "depends_on": ids[2] })),
        Vec::<String>::new()
    );
    let last =
        caller.ok("history", json!({ "id": ids[1], "what": "depends_on" }))["changes"][0].clone();
    assert_eq!(
        (&last["old"], &last["reason"]),
        (&json!(ids[2]), &json!("not so"))
    );
}

#[test]
fn an_epic_that_waits_holds_up_all_that_stands_in_it() {
    let caller = Caller::new();
    let (now, later) = (epic(&caller), epic(&caller));
    let inner = caller.make("epic", "inner", &later);
    caller.ok("link", json!({ "id": later, "depends_on": now }));
    let first = caller.make("task", "first", &now);
    let second = caller.make("task", "second", &inner);
    assert_eq!(caller.titles(json!({ "ready": true })), ["first"]);
    assert_eq!(caller.get(&second)["blocked_by"], json!([now]));
    assert!(
        caller
            .refused("claim", json!({ "id": second }))
            .contains("waits for")
    );
    // The last task of an epic finishes it, and that lets the next one start.
    let done = caller.complete(&first);
    assert_eq!(done["finished_with_it"][0]["id"], json!(now));
    assert_eq!(done["can_start_now"], json!([second]));
    caller.ok("claim", json!({ "id": second }));
}

#[test]
fn what_can_start_comes_by_the_nearest_stage_and_then_by_urgency() {
    let caller = Caller::new();
    let stage = |name: &str| caller.make("epic", name, "Alpha");
    let (one, two, three, other) = (stage("one"), stage("two"), stage("three"), stage("other"));
    caller.ok("link", json!({ "id": two, "depends_on": one }));
    caller.ok("link", json!({ "id": three, "depends_on": two }));
    let task = |title: &str, place: &str, priority: i64, waiting: &[&str]| {
        caller.make_with(
            "task",
            title,
            place,
            json!({ "priority": priority, "makes_possible": waiting }),
        )
    };
    task("serves nothing", &other, 0, &[]);
    task("for three", &other, 0, &[&three]);
    task("for two", &other, 1, &[&two]);
    task("one, later", &one, 4, &[]);
    task("one, now", &one, 2, &[]);
    let through = task("for one, through another", &other, 4, &[]);
    caller.make_with(
        "task",
        "waits",
        &one,
        json!({ "priority": 1, "depends_on": through }),
    );
    assert_eq!(
        caller.titles(json!({ "ready": true })),
        [
            "for one, through another",
            "one, now",
            "one, later",
            "for two",
            "for three",
            "serves nothing"
        ]
    );
}

#[test]
fn scan_follows_the_links_as_far_as_asked() {
    let caller = Caller::new();
    let e = epic(&caller);
    let a = caller.make("task", "a", &e);
    let b = caller.make_with("task", "b", &e, json!({ "depends_on": a }));
    let c = caller.make_with("task", "c", &e, json!({ "depends_on": b }));
    let titles = |answer: &Value, key: &str| -> Vec<String> {
        let found = answer[key].as_array().unwrap().iter();
        found
            .map(|item| item["title"].as_str().unwrap().to_string())
            .collect()
    };
    let one = caller.ok("scan", json!({ "id": c, "before": 1, "above": -1 }));
    assert_eq!(
        (titles(&one, "before"), titles(&one, "above")),
        (vec!["b".into()], vec!["e".into()])
    );
    assert_eq!(
        titles(
            &caller.ok("scan", json!({ "id": c, "before": -1 })),
            "before"
        ),
        ["b", "a"]
    );
    assert_eq!(
        titles(&caller.ok("scan", json!({ "id": a, "after": -1 })), "after"),
        ["b", "c"]
    );
    assert_eq!(
        titles(&caller.ok("scan", json!({ "id": e, "below": -1 })), "below"),
        ["a", "b", "c"]
    );
}
