//! The life of an item: made, claimed, given back, changed, finished, opened again.

use crate::common::{Caller, HASH, OTHER_HASH, agent};
use serde_json::{Value, json};

#[test]
fn a_new_item_has_what_it_was_given() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with(
        "task",
        "paint the door",
        &epic,
        json!({ "priority": 1, "description": "red", "acceptance": "it is red", "memories": ["m"] }),
    );
    let there = caller.get(&task);
    for (key, value) in [
        ("id", json!(task)),
        ("kind", json!("task")),
        ("title", json!("paint the door")),
        ("state", json!("open")),
        ("priority", json!(1)),
        ("belongs_to", json!(epic)),
        ("description", json!("red")),
        ("acceptance", json!("it is red")),
        ("depends_on", json!([])),
        ("makes_possible", json!([])),
        ("comments", json!([])),
        ("claimed_by", Value::Null),
        ("reason", Value::Null),
    ] {
        assert_eq!(there[key], value, "{key}");
    }
    assert_eq!(caller.get(&epic)["holds"], json!([task]));
    // The answer says what it is linked to.
    let told = caller.ok(
        "add",
        json!({ "kind": "task", "title": "sand it", "priority": 2, "belongs_to": epic, "makes_possible": [task] }),
    );
    let sand = crate::common::id(&told);
    assert_eq!(
        told,
        format!("added {sand} task P2: sand it, in {epic}; waiting for it: {task}")
    );
}

#[test]
fn a_brief_shows_all_there_is_to_know_and_claiming_gives_the_same() {
    let caller = Caller::new();
    let epic = caller.make_with("epic", "house", "Alpha", json!({ "memories": ["m-epic"] }));
    let before = caller.make("task", "buy paint", &epic);
    let task = caller.make_with(
        "task",
        "paint the door",
        &epic,
        json!({ "description": "red", "memories": ["m-own"], "depends_on": [before] }),
    );
    let after = caller.make_with(
        "task",
        "hang the door",
        &epic,
        json!({ "priority": 0, "depends_on": [task] }),
    );
    caller.complete(&before);
    caller.ok("comment", json!({ "id": task, "text": "it rains" }));
    caller.ok(
        "change",
        json!({ "id": task, "old": "red", "new": "blue", "reason": "red is out" }),
    );
    let brief = caller.ok("read", json!({ "id": task }));
    for part in [
        &format!("{task} task P0: paint the door, open"),
        &format!("priority: 3 by itself, 0 because {after} waits for it"),
        &format!("belongs_to: {epic} house < Alpha"),
        &format!("depends_on:\n- {before} task, completed: buy paint"),
        &format!("makes_possible:\n- {after} task, open: hang the door"),
        &format!(
            "memories, to be read before anything is decided:\n- m-own\ninherited: 1 from {epic}; read of each shows them\n"
        ),
        "description:\nblue",
        "you: it rains",
    ] {
        assert!(brief.contains(part), "{part} is not in\n{brief}");
    }
    let with_old = caller.ok("read", json!({ "id": task, "old_texts": true }));
    assert!(
        with_old.contains("you: description was:\nred (red is out)"),
        "{with_old}"
    );
    let claimed = caller.ok("claim", json!({ "id": task }));
    let body = |text: &str| text.split_once("belongs_to").unwrap().1[..200].to_string();
    assert_eq!(body(&claimed), body(&brief));
    assert!(claimed.contains("It is yours."), "{claimed}");
}

#[test]
fn an_item_is_found_by_either_id_and_by_a_part_that_fits_one() {
    let caller = Caller::new();
    let epic = caller.make("epic", "first", "Alpha");
    let long = caller.get(&epic)["long_id"].as_str().unwrap().to_string();
    assert!(epic.starts_with("p-") && epic.len() == 7, "{epic}");
    assert!(long.starts_with("70") && long.len() == 32, "{long}");
    for id in [&long, &epic, &epic[2..]] {
        let shown = caller.ok("read", json!({ "id": id }));
        assert!(shown.starts_with(&epic), "{shown}");
    }
    let other = caller.make("epic", "second", "Alpha");
    let told = caller.refused("read", json!({ "id": "p-" }));
    assert!(
        told.contains("fits 2 items") && told.contains(&epic) && told.contains(&other),
        "{told}"
    );
    for id in ["p-aaaaa", ""] {
        let told = caller.refused("read", json!({ "id": id }));
        assert!(
            told.contains("There is no item") && told.contains("find"),
            "{told}"
        );
    }
}

#[test]
fn nobody_gives_an_item_its_id() {
    let caller = Caller::new();
    let args = json!({ "id": "p-mine", "kind": "epic", "title": "x", "belongs_to": "Alpha" });
    assert!(caller.refused("add", args).contains("no argument 'id'"));
}

#[test]
fn a_claimed_item_is_claimed_by_nobody_else_until_it_is_given_back() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller.ok("claim", json!({ "id": task }));
    assert_eq!(caller.get(&task)["claimed_by"], "somewhere/model-1/talk-1");
    // Claiming it again is no mistake, also when another model goes on in the conversation.
    caller.ok("claim", json!({ "id": task }));
    caller
        .call_as(&agent("model-2", "talk-1"), "claim", json!({ "id": task }))
        .unwrap();

    let other = agent("model-1", "talk-2");
    let told = caller
        .call_as(&other, "claim", json!({ "id": task }))
        .unwrap_err();
    assert!(
        told.contains("claimed by somewhere/model-1/talk-1 since")
            && told.contains(&format!("claim(id=\"{task}\", give_back=")),
        "{told}"
    );
    // Whoever knows that the holder is gone frees it, with the call the refusal names.
    let free = json!({ "id": task, "give_back": "its conversation ended" });
    let told = caller.call_as(&other, "claim", free.clone()).unwrap();
    assert!(
        told.contains("was claimed by somewhere/model-1/talk-1"),
        "{told}"
    );
    let there = caller.get(&task);
    assert_eq!(
        (&there["state"], &there["claimed_by"]),
        (&json!("open"), &Value::Null)
    );
    assert_eq!(there["comments"][0][1], "its conversation ended");
    caller
        .call_as(&other, "claim", json!({ "id": task }))
        .unwrap();
    // What nobody holds cannot be given back, and nobody lets go without a word.
    caller.call_as(&other, "claim", free.clone()).unwrap();
    assert!(caller.refused("claim", free).contains("nobody holds it"));
    caller.ok("claim", json!({ "id": task }));
    let told = caller.refused("claim", json!({ "id": task, "give_back": " " }));
    assert!(told.contains("empty"), "{told}");
    assert_eq!(caller.get(&task)["state"], "claimed");
}

#[test]
fn everybody_puts_right_what_another_holds_and_is_told_who_that_is() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller.ok("claim", json!({ "id": task }));
    let other = agent("model-1", "talk-2");
    let holder = "somewhere/model-1/talk-1";
    let told = caller
        .call_as(
            &other,
            "change",
            json!({ "id": task, "old": "t", "new": "v" }),
        )
        .unwrap();
    assert!(told.contains(&format!("{holder} has claimed it")), "{told}");
    let told = caller
        .call_as(
            &other,
            "comment",
            json!({ "id": task, "text": "still at it?" }),
        )
        .unwrap();
    assert!(told.contains(holder), "{told}");
    assert_eq!(caller.get(&task)["claimed_by"], holder);
    let done = json!({ "id": task, "implementation": "i", "commits": [HASH] });
    let told = caller.call_as(&other, "complete", done).unwrap();
    assert!(
        told.contains(&format!("It was claimed by {holder}")),
        "{told}"
    );
    // The holder itself is not told so.
    let own = caller.make("task", "own", &epic);
    caller.ok("claim", json!({ "id": own }));
    assert!(!caller.close(&own).contains("claimed by"));
}

#[test]
fn what_waits_is_not_claimed() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let first = caller.make("task", "first", &epic);
    let then = caller.make_with("task", "then", &epic, json!({ "depends_on": [first] }));
    let told = caller.refused("claim", json!({ "id": then }));
    assert!(told.contains(&format!("waits for {first}")), "{told}");
    // Where the link is wrong it is taken away, and that is all.
    caller.ok("change", json!({ "id": then, "remove": [first] }));
    caller.ok("claim", json!({ "id": then }));
}

#[test]
fn an_epic_is_not_claimed() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let told = caller.refused("claim", json!({ "id": epic }));
    assert!(told.contains("no work of its own"), "{told}");
    assert_eq!(caller.next(), Vec::<String>::new());
}

#[test]
fn what_is_finished_is_opened_before_it_goes_on() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    caller.close(&task);
    let done = json!({ "id": task, "implementation": "i", "commits": [HASH] });
    for (tool, args) in [("claim", json!({ "id": task })), ("complete", done.clone())] {
        let told = caller.refused(tool, args);
        assert!(
            told.contains("is closed")
                && told.contains(&format!("change(id=\"{task}\", state=\"open\"")),
            "{told}"
        );
    }
    caller.ok(
        "change",
        json!({ "id": task, "state": "open", "reason": "needed after all" }),
    );
    assert_eq!(caller.get(&task)["state"], "open");
    caller.ok("complete", done);
    // The other states have tools of their own.
    let told = caller.refused("change", json!({ "id": task, "state": "closed" }));
    assert!(told.contains("complete and close are tools"), "{told}");
}

#[test]
fn an_epic_finishes_itself_with_the_last_thing_in_it_and_so_on_upwards() {
    let caller = Caller::new();
    let top = caller.make("epic", "top", "Alpha");
    let low = caller.make("epic", "low", &top);
    let a = caller.make("task", "a", &low);
    let b = caller.make("task", "b", &low);
    assert!(!caller.close(&a).contains("Finished with it"));
    assert_eq!(caller.get(&low)["state"], "open");
    let done = caller.complete(&b);
    let told = format!("Finished with it: {low} low (completed); {top} top (completed)");
    assert!(done.contains(&told), "{done}");
    assert_eq!(caller.get(&top)["reason"], "all that it holds is finished");

    // Where nothing was done, nothing was needed.
    let empty = caller.make("epic", "empty", "Alpha");
    let c = caller.make("task", "c", &empty);
    caller.close(&c);
    assert_eq!(caller.get(&empty)["state"], "closed");
}

#[test]
fn a_change_to_what_it_is_already_leaves_no_trace() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with(
        "task",
        "t",
        &epic,
        json!({ "acceptance": "d", "memories": ["m"] }),
    );
    let args = json!({ "id": task, "state": "open", "old": "d", "new": "d", "memories": ["m"], "belongs_to": epic });
    let before = caller.history(&task);
    let same = caller.ok("change", args);
    assert!(same.contains("nothing changed"), "{same}");
    assert_eq!(caller.history(&task), before);
}

#[test]
fn lists_and_links_are_added_to_and_one_argument_takes_away() {
    let caller = Caller::new();
    let epic = caller.make_with(
        "epic",
        "e",
        "Alpha",
        json!({ "memories": ["m-of-the-epic"] }),
    );
    let task = caller.make_with("task", "t", &epic, json!({ "memories": ["m-one"] }));
    let [a, b, c] = ["a", "b", "c"].map(|title| caller.make("task", title, &epic));
    caller.ok(
        "complete",
        json!({ "id": task, "implementation": "i", "commits": [HASH] }),
    );
    // A second list goes to the first, by either tool, and nothing stands there twice.
    caller.ok(
        "complete",
        json!({ "id": task, "commits": [HASH, OTHER_HASH] }),
    );
    assert_eq!(caller.get(&task)["commits"], json!([HASH, OTHER_HASH]));
    caller.open(&task);
    let told = caller.ok(
        "change",
        json!({ "id": task, "memories": ["m-two"], "depends_on": [a, b], "makes_possible": [c], "remove": [HASH] }),
    );
    assert!(told.contains("depends_on, memories, commits"), "{told}");
    let there = caller.get(&task);
    assert_eq!(there["commits"], json!([OTHER_HASH]));
    assert_eq!(there["memories"][0][0], "m-one");
    assert_eq!(there["memories"][1][0], "m-two");
    assert_eq!(there["depends_on"], json!([a, b]));
    assert_eq!(there["makes_possible"], json!([c]));
    // Each kind of thing goes by its name, the beginning of a long one does.
    caller.ok(
        "change",
        json!({ "id": task, "remove": [a, c, "m-one", &OTHER_HASH[..8]] }),
    );
    let there = caller.get(&task);
    assert!(there.get("commits").is_none());
    assert_eq!(
        there["memories"],
        json!([["m-two", task], ["m-of-the-epic", epic]])
    );
    assert_eq!(there["depends_on"], json!([b]));
    assert_eq!(there["makes_possible"], json!([]));
    // What is not there is told, and nothing else of the call is done.
    let told = caller.refused(
        "change",
        json!({ "id": task, "old": "t", "new": "x", "remove": ["m-two", "m-three", a] }),
    );
    assert!(
        told.contains("'m-three'") && told.contains(&format!("'{a}'")),
        "{told}"
    );
    assert_eq!(caller.get(&task)["title"], "t");
    let told = caller.refused("change", json!({ "id": task, "remove": ["m-of-the-epic"] }));
    assert!(told.contains(&format!("is named by {epic}")), "{told}");
}

#[test]
fn one_passage_is_changed_alone() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with(
        "task",
        "the red door",
        &epic,
        json!({ "description": "Paint it.\nTwo coats.", "acceptance": "Two coats of oil." }),
    );
    let change = |old: &str, new: &str| json!({ "id": task, "old": old, "new": new });
    let told = caller.ok("change", change("Paint it.\n", "Sand it.\n"));
    assert!(told.contains(": description"), "{told}");
    caller.ok("change", change("red", "blue"));
    caller.ok("change", change(" of oil", ""));
    let there = caller.get(&task);
    assert_eq!(there["title"], "the blue door");
    assert_eq!(there["description"], "Sand it.\nTwo coats.");
    assert_eq!(there["acceptance"], "Two coats.");
    let told = caller.refused("change", change("Two coats", "One coat"));
    assert!(
        told.contains("more than once") && told.contains("description, acceptance"),
        "{told}"
    );
    // Twice in one text is no clearer.
    let told = caller.refused("change", change("e", "x"));
    assert!(
        told.contains("more than once") && told.contains("in title."),
        "{told}"
    );
    let told = caller.refused("change", change("three coats", "x"));
    assert!(
        told.contains("no text of") && told.contains("exactly"),
        "{told}"
    );
    assert!(
        caller
            .refused("change", change("", "x"))
            .contains("no text of")
    );
    let told = caller.refused("change", json!({ "id": task, "old": "Sand" }));
    assert!(told.contains("go together"), "{told}");
    assert_eq!(caller.get(&task)["description"], "Sand it.\nTwo coats.");
}
