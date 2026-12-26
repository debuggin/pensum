//! Lists, search and counts.

use crate::common::Caller;
use serde_json::json;

/// An epic with a task in each state and an open bug.
fn some(caller: &Caller) -> String {
    let epic = caller.make("epic", "epic", "Alpha");
    caller.make("task", "open", &epic);
    let claimed = caller.make("task", "claimed", &epic);
    caller.ok("claim", json!({ "id": claimed }));
    let done = caller.make("task", "completed", &epic);
    caller.complete(&done);
    let closed = caller.make("task", "closed", &epic);
    caller.close(&closed);
    caller.make("bug", "bug", &epic);
    epic
}

#[test]
fn a_list_for_two_states_has_what_the_two_lists_have() {
    let caller = Caller::new();
    some(&caller);
    let count = |states| {
        caller.ok("list", json!({ "state": states }))["total"]
            .as_i64()
            .unwrap()
    };
    let (open, done) = (count(json!("open")), count(json!("completed")));
    assert_eq!((open, done), (3, 1));
    assert_eq!(count(json!(["open", "completed"])), open + done);
    assert_eq!(count(json!(["completed", "open"])), open + done);
}

#[test]
fn every_filter_holds_together_with_the_others() {
    let caller = Caller::new();
    let epic = some(&caller);
    let inner = caller.make("epic", "inner", &epic);
    let low = caller.make_with("task", "low", &inner, json!({ "memories": ["m"] }));
    caller.make_with("task", "waiting", &inner, json!({ "depends_on": low }));
    assert_eq!(caller.titles(json!({ "belongs_to": "Alpha" })), ["epic"]);
    assert_eq!(
        caller.titles(json!({ "belongs_to": inner })),
        ["waiting", "low"]
    );
    assert_eq!(
        caller.titles(json!({ "belongs_to": epic, "kind": ["bug", "epic"] })),
        ["inner", "bug"]
    );
    assert_eq!(
        caller.titles(
            json!({ "belongs_to": epic, "recursive": true, "kind": "task", "state": "open" })
        ),
        ["waiting", "low", "open"]
    );
    assert_eq!(
        caller.titles(json!({ "ready": true, "kind": "bug" })),
        ["bug"]
    );
    assert_eq!(
        caller.titles(json!({ "ready": true, "belongs_to": inner })),
        ["low"]
    );
    assert_eq!(
        caller.titles(json!({ "ready": true, "memory": "m" })),
        ["low"]
    );
    assert_eq!(caller.titles(json!({ "blocked": true })), ["waiting"]);
    assert_eq!(
        caller.titles(json!({ "blocked": true, "belongs_to": epic })),
        Vec::<String>::new()
    );
    assert_eq!(caller.titles(json!({ "claimed": true })), ["claimed"]);
    assert_eq!(
        caller.titles(json!({ "claimed": true, "kind": "bug" })),
        Vec::<String>::new()
    );
}

#[test]
fn pages_cover_a_list_without_gap_or_overlap() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for number in 0..7 {
        caller.make("task", &format!("t{number}"), &epic);
    }
    for args in [json!({ "kind": "task" }), json!({ "ready": true })] {
        let whole = caller.titles(args.clone());
        assert_eq!(whole.len(), 7);
        let mut pages = Vec::new();
        for offset in [0, 3, 6, 9] {
            let mut page = args.clone();
            page["limit"] = json!(3);
            page["offset"] = json!(offset);
            assert_eq!(caller.ok("list", page.clone())["total"], 7);
            pages.extend(caller.titles(page));
        }
        assert_eq!(pages, whole);
    }
}

#[test]
fn search_finds_titles_texts_and_comments() {
    let caller = Caller::new();
    let epic = caller.make_with("epic", "harbour", "Alpha", json!({ "purpose": "boats" }));
    let task = caller.make_with(
        "task",
        "crane",
        &epic,
        json!({ "description": "lifts boats", "design": "steel" }),
    );
    caller.ok(
        "comment",
        json!({ "id": task, "text": "the lantern is broken" }),
    );
    let find = |args| -> Vec<String> {
        let found = caller.ok("search", args);
        found["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(find(json!({ "query": "harbour" })), ["harbour"]);
    assert_eq!(find(json!({ "query": "boats" })).len(), 2);
    assert_eq!(find(json!({ "query": "lantern" })), ["crane"]);
    // Words from different fields of one item find it; a comment is a text of its own.
    assert_eq!(find(json!({ "query": "steel boats crane" })), ["crane"]);
    assert_eq!(
        find(json!({ "query": "design:boats" })),
        Vec::<String>::new()
    );
    assert_eq!(find(json!({ "query": "description:boats" })), ["crane"]);
    // However often it is found, an item comes once, with the best place in it.
    caller.ok("comment", json!({ "id": task, "text": "another lantern" }));
    assert_eq!(find(json!({ "query": "lantern" })), ["crane"]);
    assert_eq!(find(json!({ "query": "comments:lantern" })), ["crane"]);
    let marked =
        caller.ok("search", json!({ "query": "lantern broken" }))["items"][0]["text"].clone();
    assert_eq!(marked, "the <mark>lantern</mark> is <mark>broken</mark>");
    caller.ok("update", json!({ "id": task, "title": "winch" }));
    assert_eq!(find(json!({ "query": "crane" })), Vec::<String>::new());
    assert_eq!(find(json!({ "query": "winch" })), ["winch"]);
    caller.close(&task);
    assert_eq!(
        find(json!({ "query": "boats", "state": "open" })),
        Vec::<String>::new()
    );
    let first = caller.ok("search", json!({ "query": "boats", "limit": 1 }));
    assert_eq!(
        (first["items"].as_array().unwrap().len(), &first["more"]),
        (1, &json!(true))
    );
    assert_eq!(
        find(json!({ "query": "boats", "limit": 1, "offset": 1 })).len(),
        1
    );
}

#[test]
fn a_summary_counts_every_state() {
    let caller = Caller::new();
    some(&caller);
    let counted = caller.ok("summary", json!({}));
    assert_eq!(
        counted,
        json!({
            "project": "Alpha",
            "counts": { "claimed": 1, "closed": 1, "completed": 1, "open": 3 },
            "total": 6
        })
    );
}
