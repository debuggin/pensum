//! What find and next show.

use crate::common::{Caller, agent, titles};
use serde_json::{Value, json};
use std::time::Duration;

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
    assert_eq!(
        caller.titles(json!({ "state": ["open"] })),
        ["bug", "open", "epic"]
    );
    // One alone need not be a list.
    assert_eq!(
        caller.titles(json!({ "state": "completed" })),
        ["completed"]
    );
    for both in [["open", "completed"], ["completed", "open"]] {
        let found = caller.titles(json!({ "state": both }));
        assert_eq!(found, ["bug", "completed", "open", "epic"]);
    }
    let words = json!({ "questions": ["open completed closed"], "state": ["closed", "completed"] });
    assert_eq!(caller.titles(words).len(), 2);
}

#[test]
fn every_filter_holds_together_with_the_others() {
    let caller = Caller::new();
    let epic = some(&caller);
    caller.make_with("task", "low", &epic, json!({ "memories": ["m"] }));
    caller.make_with("bug", "deep", &epic, json!({ "memories": ["m"] }));
    assert_eq!(caller.titles(json!({ "memory": ["m"] })), ["deep", "low"]);
    assert_eq!(
        caller.titles(json!({ "memory": ["m"], "kind": ["task"] })),
        ["low"]
    );
    assert_eq!(
        caller.titles(json!({ "kind": ["bug", "epic"], "state": ["open"] })),
        ["deep", "bug", "epic"]
    );
    let words = json!({ "questions": ["low deep bug"], "kind": ["bug"], "memory": ["m"] });
    assert_eq!(caller.titles(words), ["deep"]);
}

#[test]
fn an_answer_without_items_says_so_and_announces_none() {
    let caller = Caller::new();
    let read = || caller.ok("read", json!({ "id": "Alpha" }));
    assert_eq!(
        caller.ok("find", json!({})),
        "No item fits what was asked for."
    );
    assert!(
        read().ends_with("\nNothing stands in it yet."),
        "{}",
        read()
    );
    let epic = caller.make("epic", "e", "Alpha");
    caller.close(&epic);
    assert!(
        read().ends_with("\nWhat it holds is finished: 1 item; find shows them."),
        "{}",
        read()
    );
    assert!(
        caller
            .ok("find", json!({}))
            .starts_with("1 item, the newest first:\n")
    );
}

#[test]
fn a_cut_list_says_how_much_there_is() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for number in 0..7 {
        caller.make("task", &format!("t{number}"), &epic);
    }
    let found = caller.ok("find", json!({ "limit": 3, "kind": ["task"] }));
    assert_eq!(titles(&found), ["t6", "t5", "t4"]);
    assert!(
        found.starts_with("7 items") && found.ends_with("and 4 more"),
        "{found}"
    );
    let next = caller.ok("next", json!({ "limit": 3 }));
    assert_eq!(titles(&next), ["t0", "t1", "t2"]);
    assert!(next.contains("and 4 more"), "{next}");
}

#[test]
fn find_looks_for_any_of_the_words_in_titles_texts_and_comments() {
    let caller = Caller::new();
    let epic = caller.make_with("epic", "harbour", "Alpha", json!({ "purpose": "boats" }));
    let task = caller.make_with(
        "task",
        "crane",
        &epic,
        json!({ "description": "lifts boats", "acceptance": "steel" }),
    );
    caller.ok(
        "comment",
        json!({ "id": task, "text": "the lantern is broken" }),
    );
    let find = |question: &str| caller.titles(json!({ "questions": [question] }));
    assert_eq!(find("harbour"), ["harbour"]);
    assert_eq!(find("boats").len(), 2);
    assert_eq!(find("lantern"), ["crane"]);
    // What has more of the words comes first, and one word of a whole sentence is enough.
    assert_eq!(find("steel boats"), ["crane", "harbour"]);
    assert_eq!(find("is there something about a boat's steel?")[0], "crane");
    // A word is found in its other forms, and signs in a question mean nothing.
    assert_eq!(find("lifting"), ["crane"]);
    assert_eq!(find("\"lift* AND (acceptance:"), ["crane"]);
    assert_eq!(find("zebra"), Vec::<String>::new());
    assert_eq!(find("?!"), Vec::<String>::new());
    // However often it is found, an item comes once, with the place where it was found.
    caller.ok("comment", json!({ "id": task, "text": "another lantern" }));
    let found = caller.ok("find", json!({ "questions": ["lantern broken"] }));
    assert_eq!(titles(&found), ["crane"]);
    assert!(found.contains("| the lantern is broken"), "{found}");
    caller.ok(
        "change",
        json!({ "id": task, "old": "crane", "new": "winch" }),
    );
    assert_eq!(find("crane"), Vec::<String>::new());
    assert_eq!(find("winch"), ["winch"]);
    // Each question by itself; what was found before is only named.
    let found = caller.ok("find", json!({ "questions": ["winch", "steel", "zebra"] }));
    assert!(
        found.contains(&format!(
            "## 2. steel\n{task} | see 1\n## 3. zebra\nnothing is like this among what was asked for"
        )),
        "{found}"
    );
}

#[test]
fn a_word_in_the_title_counts_more() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let text = |words: &str| json!({ "description": words });
    caller.make_with("task", "one", &epic, text("the kettle whistles"));
    caller.make_with("task", "the kettle", &epic, text("it whistles loudly"));
    assert_eq!(
        caller.titles(json!({ "questions": ["kettle"] }))[0],
        "the kettle"
    );
}

#[test]
fn next_says_why_each_stands_where_it_stands() {
    let caller = Caller::new();
    let [one, two, other] = ["one", "two", "other"].map(|t| caller.make("epic", t, "Alpha"));
    caller.ok("change", json!({ "id": two, "depends_on": [one] }));
    let task = |title: &str, place: &str, priority: i64| {
        caller.make_with("task", title, place, json!({ "priority": priority }))
    };
    let far = task("far", &two, 2);
    let near = task("near", &one, 2);
    let first = task("first", &other, 4);
    let urgent = caller.make_with(
        "task",
        "urgent",
        &other,
        json!({ "priority": 0, "depends_on": [first] }),
    );
    let plain = task("plain", &other, 2);
    let shown = caller.ok("next", json!({}));
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!(
        lines[1..6],
        [
            "P0. Something that worked is broken, or somebody is stopped by it:",
            &format!("{first} task: first | {urgent} waits for it: urgent"),
            "P2. Its lack is met every day:",
            &format!("{near} task: near | for {one}: one"),
            &format!("{plain} task: plain"),
        ]
    );
    // It waits with the stage it stands in, and comes when that one can start.
    assert!(!shown.contains(&far), "{shown}");
    caller.complete(&near);
    assert_eq!(caller.next(), ["first", "far", "plain"]);
}

fn other() -> pensum::types::Author {
    agent("model-1", "talk-2")
}

/// So that what is said next is later than all before it.
fn later() {
    std::thread::sleep(Duration::from_millis(2));
}

/// What next shows of the caller's own.
fn own(caller: &Caller) -> String {
    let shown = caller.ok("next", json!({}));
    match shown.split_once("\n\n") {
        Some((own, _)) => own.strip_prefix("Yours:\n").unwrap().to_string(),
        None => String::new(),
    }
}

#[test]
fn next_shows_what_of_the_callers_own_lies() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    assert_eq!(own(&caller), "");
    // Another takes what the caller made: nothing to do about it. Then it is given back.
    later();
    caller
        .call_as(&other(), "claim", json!({ "id": task }))
        .unwrap();
    assert_eq!(own(&caller), "");
    let back = json!({ "id": task, "give_back": "half of it is there" });
    caller.call_as(&other(), "claim", back).unwrap();
    let shown = own(&caller);
    assert!(
        shown.contains("given back by somewhere/model-1/talk-2")
            && shown.contains("says: half of it is there"),
        "{shown}"
    );
    // It lies until the caller does something about it, not longer.
    later();
    caller.ok("comment", json!({ "id": task, "text": "I take the rest" }));
    assert_eq!(own(&caller), "");
    // What the caller holds stands there all the time, with what others say about it.
    caller.ok("claim", json!({ "id": task }));
    assert!(own(&caller).contains("claimed by you since"));
    later();
    let question = json!({ "id": task, "text": "by when?" });
    caller.call_as(&other(), "comment", question).unwrap();
    assert!(own(&caller).ends_with("somewhere/model-1/talk-2 says: by when?"));
    // It is of nobody else's concern, and gone when it is finished.
    let others = caller.call_as(&other(), "next", json!({})).unwrap();
    assert!(!others.contains("Yours"), "{others}");
    caller.complete(&task);
    assert_eq!(own(&caller), "");
    // What is said about finished work does not bring it back.
    later();
    let thanks = json!({ "id": task, "text": "thanks" });
    caller.call_as(&other(), "comment", thanks).unwrap();
    assert_eq!(own(&caller), "");
}

#[test]
fn next_stops_saying_given_back_as_soon_as_somebody_claims_it() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    later();
    let claim = |args| caller.call_as(&other(), "claim", args).unwrap();
    claim(json!({ "id": task }));
    claim(json!({ "id": task, "give_back": "half done" }));
    assert!(own(&caller).contains("given back by"));
    claim(json!({ "id": task }));
    let shown = own(&caller);
    assert!(!shown.contains("given back by"), "{shown}");
    caller
        .call_as(
            &other(),
            "comment",
            json!({ "id": task, "text": "by when?" }),
        )
        .unwrap();
    let shown = own(&caller);
    assert!(
        shown.ends_with("says: by when?") && !shown.contains("given back by"),
        "{shown}"
    );
}

#[test]
fn next_shows_an_agent_its_own_whatever_model_it_runs_on() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for model in ["model-1", "model-2"] {
        let task = caller.make("task", model, &epic);
        let author = agent(model, "talk-1");
        caller
            .call_as(&author, "claim", json!({ "id": task }))
            .unwrap();
    }
    let shown = own(&caller);
    assert!(
        shown.contains("model-1") && shown.contains("model-2"),
        "{shown}"
    );
}

#[test]
fn find_fills_its_answer_with_what_fits() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    // Finished ones that fit the words far better than the one that is asked for.
    for _ in 0..12 {
        let done = caller.make("task", "lantern", &epic);
        caller.complete(&done);
    }
    let long = "It hangs at the far end of the pier and was a lantern once, long ago.";
    caller.make_with("task", "open one", &epic, json!({ "description": long }));
    let query = json!({ "questions": ["lantern"], "state": ["open"], "limit": 1 });
    assert_eq!(caller.titles(query), ["open one"]);
    // One that is found in many places takes the place of one.
    let often = caller.make("task", "anchor", &epic);
    for _ in 0..5 {
        caller.ok("comment", json!({ "id": often, "text": "anchor" }));
    }
    let long = "It hangs at the far end of the pier and was an anchor once, long ago.";
    caller.make_with("task", "once", &epic, json!({ "description": long }));
    let query = json!({ "questions": ["anchor"], "limit": 2 });
    assert_eq!(caller.titles(query), ["anchor", "once"]);
}

#[test]
fn what_stands_in_a_finished_item_still_waits_for_what_that_one_needs() {
    let caller = Caller::new();
    let first = caller.make("epic", "first", "Alpha");
    caller.make("task", "free", &first);
    let then = caller.make_with("epic", "then", "Alpha", json!({ "depends_on": [first] }));
    caller.make("task", "waits", &then);
    caller.close(&then);
    assert_eq!(caller.next(), ["free"]);
}

#[test]
fn next_shows_only_the_first_few_of_the_callers_own() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    for number in 0..8 {
        let task = caller.make("task", &number.to_string(), &epic);
        caller.ok("claim", json!({ "id": task }));
    }
    let shown = own(&caller);
    assert_eq!(shown.lines().count(), 6);
    assert!(shown.ends_with("and 3 more"), "{shown}");
}

#[test]
fn next_says_so_when_nothing_can_start() {
    let caller = Caller::new();
    assert_eq!(
        caller.ok("next", json!({})),
        "Nothing in Alpha can start now."
    );
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller
        .call_as(&other(), "claim", json!({ "id": task }))
        .unwrap();
    let shown = caller.ok("next", json!({}));
    assert!(
        shown.contains("Nothing in Alpha") && shown.contains("1 item;"),
        "{shown}"
    );
}

#[test]
fn an_answer_comes_back_to_who_only_spoke_or_changed_something() {
    let maker = Caller::new();
    let epic = maker.make("epic", "e", "Alpha");
    let (asked, changed) = (
        maker.make("task", "asked", &epic),
        maker.make("task", "changed", &epic),
    );
    let as_other = |tool: &str, args: Value| maker.call_as(&other(), tool, args).unwrap();
    as_other("comment", json!({ "id": asked, "text": "which colour?" }));
    as_other("change", json!({ "id": changed, "priority": 0 }));
    assert!(!as_other("next", json!({})).contains("Yours"));
    later();
    maker.ok("comment", json!({ "id": asked, "text": "green" }));
    maker.ok(
        "comment",
        json!({ "id": changed, "text": "why so urgent?" }),
    );
    let shown = as_other("next", json!({}));
    for answer in ["says: green", "says: why so urgent?"] {
        assert!(shown.contains(answer), "{answer} is not in {shown}");
    }
}
