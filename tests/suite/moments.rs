//! The four moments at which an item stops being true unless it is changed: its work starts, who does it is gone, its
//! work lands, and a memory it rests on is replaced.

use crate::common::{Caller, HASH, OTHER_HASH, agent};
use serde_json::{Value, json};

#[test]
fn work_that_starts_bears_its_conversation_and_does_not_start_too_early() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let first = caller.make_whole("task", "first", &epic);
    let then = caller.make_whole("task", "then", &epic);
    caller.ok("change", json!({ "id": then, "depends_on": [first] }));
    let worker = agent("m", "talk-7");
    let told = caller.call_as(&worker, "claim", json!({ "id": then }));
    assert!(
        told.unwrap_err()
            .contains(&format!("{then} waits for {first}"))
    );
    caller
        .call_as(&worker, "claim", json!({ "id": first }))
        .unwrap();
    assert_eq!(caller.get(&first)["claimed_by"], "somewhere/m/talk-7");
}

#[test]
fn what_a_conversation_left_behind_is_found_and_freed() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let left = caller.make_whole("task", "left", &epic);
    let held = caller.make_whole("task", "held", &epic);
    let gone = agent("m", "gone");
    caller
        .call_as(&gone, "claim", json!({ "id": left }))
        .unwrap();
    caller.ok("claim", json!({ "id": held }));
    // Who knows which conversations live sees whose each claim is.
    let claims = caller.ok("find", json!({ "state": ["claimed"] }));
    assert!(
        claims.contains("held | claimed by somewhere/model-1/talk-1 since")
            && claims.contains("left | claimed by somewhere/m/gone since"),
        "{claims}"
    );
    caller.ok(
        "claim",
        json!({ "id": left, "give_back": "its conversation ended" }),
    );
    assert_eq!(caller.next(), ["left"]);
}

#[test]
fn what_has_landed_is_completed_in_one_call_by_who_landed_it() {
    let caller = Caller::with_gates();
    let epic = caller.make_whole("epic", "e", "Alpha");
    let task = caller.make_whole("task", "t", &epic);
    let worker = agent("m", "talk-7");
    for (tool, args) in [
        ("claim", json!({ "id": task })),
        (
            "change",
            json!({ "id": task, "implementation": "built", "commits": [HASH] }),
        ),
    ] {
        caller.call_as(&worker, tool, args).unwrap();
    }
    let landed = caller.ok("complete", json!({ "id": task, "commits": [OTHER_HASH] }));
    assert!(
        landed.contains(&format!("Finished with it: {epic}")),
        "{landed}"
    );
    let there = caller.get(&task);
    assert_eq!(there["commits"], json!([HASH, OTHER_HASH]));
    assert_eq!(there["claimed_by"], Value::Null);
    let last = caller.history(&task).pop().unwrap();
    assert_eq!(
        (&last["new"], &last["author"]),
        (&json!("completed"), &json!("somewhere/model-1/talk-1"))
    );
}

#[test]
fn all_that_rests_on_replaced_memories_is_found_in_one_call() {
    let caller = Caller::with_gates();
    caller.project("Beta");
    caller.ok(
        "add",
        json!({ "kind": "project", "title": "Gamma", "memories": ["old-1"] }),
    );
    let epic = |title: &str, place: &str, memory: &str| {
        caller.make_with(
            "epic",
            title,
            place,
            json!({ "purpose": "p", "memories": [memory] }),
        )
    };
    epic("a", "Alpha", "old-1");
    epic("b", "Beta", "old-2");
    let other = epic("other", "Beta", "stays");
    let task = caller.make_whole("task", "task", &other);
    caller.ok(
        "change",
        json!({ "id": task, "memories": ["stays", "old-1"] }),
    );
    let done = caller.make_whole("task", "done", &other);
    caller.ok("change", json!({ "id": done, "memories": ["old-1"] }));
    caller.complete(&done);

    let unfinished = json!(["open", "claimed"]);
    let args = json!({ "memory": ["old-1", "old-2"], "state": unfinished });
    assert_eq!(caller.titles(args.clone()), ["task", "b", "a"]);
    // A project that names one is told first, with the call that puts the new one there.
    let found = caller.ok("find", args);
    let call = found.lines().next().unwrap();
    let call = call
        .strip_prefix("The project Gamma itself rests on old-1, and so does all in it. If another took its place: ")
        .unwrap_or_else(|| panic!("{found}"));
    assert_eq!(
        call,
        "change(id=\"Gamma\", memories=[\"<the new one>\"], remove=[\"old-1\"])"
    );
    let args = json!({ "memory": ["old-1"], "state": unfinished, "project": "Alpha" });
    assert_eq!(caller.titles(args.clone()), ["a"]);
    assert!(!caller.ok("find", args).contains("Gamma"));
    caller.ok(
        "change",
        json!({ "id": "Gamma", "memories": ["new"], "remove": ["old-1"] }),
    );
    let told = caller.ok("find", json!({ "memory": ["old-1"] }));
    assert!(!told.contains("Gamma"), "{told}");
}

#[test]
fn one_who_reads_a_memory_here_is_told_what_it_is() {
    let caller = Caller::new();
    let epic = caller.make_with("epic", "epic", "Alpha", json!({ "memories": ["t-2z25b"] }));
    let told = caller.refused("read", json!({ "id": "t-2z25b" }));
    assert!(told.contains("'t-2z25b' is an id of tabula"), "{told}");
    assert!(told.contains("find(memory=[\"t-2z25b\"])"), "{told}");
    let found = caller.ok("find", json!({ "memory": ["t-2z25b"] }));
    assert!(found.contains(&epic), "{found}");
    let told = caller.refused("read", json!({ "id": "m-2" }));
    assert!(told.contains("There is no item 'm-2'"), "{told}");
}

#[test]
fn an_empty_list_takes_nothing_away_and_says_what_does() {
    let caller = Caller::new();
    let epic = caller.make("epic", "epic", "Alpha");
    let first = caller.make("task", "first", &epic);
    let then = caller.make_with("task", "then", &epic, json!({ "depends_on": [first] }));
    for (id, name) in [(then.as_str(), "depends_on"), ("Alpha", "memories")] {
        let told = caller.refused("change", json!({ "id": id, name: [] }));
        assert!(told.starts_with(name), "{told}");
        assert!(told.contains("remove=[\"...\"] takes away"), "{told}");
    }
    assert_eq!(caller.next(), ["first"]);
    caller.ok("change", json!({ "id": then, "remove": [first] }));
    assert_eq!(caller.next(), ["first", "then"]);
}

#[test]
fn what_is_taken_away_is_never_guessed() {
    let caller = Caller::new();
    let memories = json!({ "memories": ["abcdefgh-1", "abcdefgh-2"] });
    let epic = caller.make_with("epic", "epic", "Alpha", memories);
    for unclear in ["abcdefgh", "abcdefgh-3"] {
        let told = caller.refused("change", json!({ "id": epic, "remove": [unclear] }));
        assert!(told.contains(unclear), "{told}");
    }
    caller.ok("change", json!({ "id": epic, "remove": ["abcdefgh-1"] }));
    let left = caller.ok("read", json!({ "id": epic }));
    let left = left.split("history:").next().unwrap();
    assert!(
        !left.contains("abcdefgh-1") && left.contains("abcdefgh-2"),
        "{left}"
    );
}
