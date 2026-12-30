//! Comments that are changed and taken away.

use crate::common::{Caller, HASH, agent};
use pensum::types::Author;
use serde_json::{Value, json};
use std::time::Duration;

fn other() -> Author {
    agent("model-1", "talk-2")
}

/// So that what is said next is later than all before it.
fn later() {
    std::thread::sleep(Duration::from_millis(2));
}

/// A task in the project Alpha.
fn task(caller: &Caller) -> String {
    let epic = caller.make("epic", "e", "Alpha");
    let texts = json!({ "description": "Paint the door.", "acceptance": "It shines." });
    caller.make_with("task", "door", &epic, texts)
}

/// Says something about an item and returns the name of the comment.
fn say(caller: &Caller, author: &Author, id: &str, text: &str) -> String {
    let args = json!({ "id": id, "text": text });
    caller.call_as(author, "comment", args).unwrap();
    let brief = caller.ok("read", json!({ "id": id }));
    let line = brief.lines().find(|line| line.ends_with(text)).unwrap();
    let name = line.split(' ').nth(3).unwrap();
    assert!(name.starts_with("c-"), "{line}");
    name.to_string()
}

/// What next shows an author of its own.
fn news(caller: &Caller, author: &Author) -> String {
    let shown = caller.call_as(author, "next", json!({})).unwrap();
    let own = shown.split_once("\n\n").map(|(own, _)| own);
    own.unwrap_or_default().to_string()
}

fn part<'a>(brief: &'a str, name: &str) -> &'a str {
    let (_, rest) = brief.split_once(&format!("\n{name}:\n")).unwrap();
    rest.split("\n\n").next().unwrap()
}

#[test]
fn a_passage_of_a_comment_is_changed_and_the_history_keeps_the_old_text() {
    let caller = Caller::new();
    let task = task(&caller);
    let name = say(&caller, &other(), &task, "At most 3 coats, in green.");
    let before = caller.get(&task);
    later();
    let args = json!({ "id": task, "old": "At most 3 coats", "new": "Any number of coats", "reason": "no limit" });
    let told = caller.ok("change", args);
    assert!(told.ends_with(&format!(": {name}")), "{told}");
    // Its author stays, and nothing else has changed.
    let mut wanted = before;
    wanted["comments"][0][1] = json!("Any number of coats, in green.");
    assert_eq!(caller.get(&task), wanted);
    let event = caller.history(&task).pop().unwrap();
    let wanted = json!({ "what": name, "old": "At most 3 coats, in green.", "new": "Any number of coats, in green.",
        "author": caller.author.to_string(), "reason": "no limit" });
    assert_eq!(event, wanted);
    let brief = caller.ok("read", json!({ "id": task, "old_texts": true }));
    let end = format!("you: {name} changed was:\nAt most 3 coats, in green. (no limit)");
    assert!(brief.ends_with(&end), "{brief}");
    // The same once more is no change.
    let same = json!({ "id": task, "old": "green", "new": "green" });
    assert!(caller.ok("change", same).contains("nothing changed"));
}

#[test]
fn a_comment_is_taken_away_and_the_history_keeps_it_with_who_wrote_it() {
    let caller = Caller::new();
    let task = task(&caller);
    let first = say(&caller, &other(), &task, "In green.");
    let second = say(&caller, &other(), &task, "In blue.");
    later();
    let args = json!({ "id": task, "remove": [first], "reason": "it is blue" });
    let told = caller.ok("change", args);
    assert!(told.ends_with(&format!(": {first}")), "{told}");
    let who = other().to_string();
    assert_eq!(caller.get(&task)["comments"], json!([[who, "In blue."]]));
    let events = caller.history(&task);
    let wanted = [
        json!({ "what": first, "old": null, "new": null, "author": who, "reason": null }),
        json!({ "what": first, "old": "In green.", "new": null, "author": caller.author.to_string(), "reason": "it is blue" }),
    ];
    assert_eq!(events[events.len() - 2..], wanted);
    let brief = caller.ok("read", json!({ "id": task, "old_texts": true }));
    assert!(
        brief.contains(&format!("{who}: {first} written\n")),
        "{brief}"
    );
    assert!(
        brief.contains(&format!("{first} removed was:\nIn green.")),
        "{brief}"
    );
    // Together with a change of the texts, and the last one too.
    let args = json!({ "id": task, "old": "the door", "new": "the door blue", "remove": [second] });
    caller.ok("change", args);
    assert_eq!(caller.get(&task)["comments"], json!([]));
    assert_eq!(caller.get(&task)["description"], "Paint the door blue.");
}

#[test]
fn what_is_unclear_in_comments_is_refused_and_nothing_is_changed() {
    let caller = Caller::new();
    let task = task(&caller);
    let first = say(&caller, &other(), &task, "Paint it twice, twice.");
    let second = say(&caller, &other(), &task, "Paint the frame.");
    let elsewhere = caller.make("epic", "elsewhere", "Alpha");
    let foreign = say(&caller, &other(), &elsewhere, "Not here.");
    let all = || {
        (
            caller.get(&task),
            caller.get(&elsewhere),
            caller.history(&task),
        )
    };
    let before = all();
    let refused = |more: Value| {
        // What would be right in the same call is not done either.
        let mut args = json!({ "id": task, "priority": 1, "remove": [second] });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let told = caller.refused("change", args);
        assert_eq!(all(), before, "{more}");
        told
    };
    let told = refused(json!({ "old": "Paint", "new": "Oil" }));
    let places = format!("more than once in {task}, in description, {first}.");
    assert!(told.contains(&places), "{told}");
    let told = refused(json!({ "old": "twice", "new": "once" }));
    assert!(told.contains(&format!("in {first}.")), "{told}");
    let told = refused(json!({ "old": "Paint it thrice", "new": "x" }));
    assert!(
        told.contains(&format!("no text of {task} and no comment on it")),
        "{told}"
    );
    let told = refused(json!({ "old": "Paint it twice, twice.", "new": " " }));
    assert!(told.contains(&format!("remove=[\"{first}\"]")), "{told}");
    for name in ["c-999", foreign.as_str(), "c-", "c-0", "c", "twice"] {
        let told = refused(json!({ "remove": [second, name] }));
        assert!(told.contains(&format!("'{name}' is none of")), "{told}");
    }
}

#[test]
fn the_name_of_a_removed_comment_never_means_another() {
    let caller = Caller::new();
    let task = task(&caller);
    let mut given = Vec::new();
    for text in ["one", "two", "three"] {
        let name = say(&caller, &other(), &task, text);
        assert!(!given.contains(&name), "{name} once more");
        caller.ok("change", json!({ "id": task, "remove": [name] }));
        let told = caller.refused("change", json!({ "id": task, "remove": [name] }));
        assert!(told.contains(&name), "{told}");
        given.push(name);
    }
}

#[test]
fn a_comment_is_found_by_its_words_of_now_only() {
    let caller = Caller::new();
    let task = task(&caller);
    say(&caller, &other(), &task, "A lantern hangs there.");
    let found = |word: &str| caller.titles(json!({ "questions": [word] }));
    assert_eq!(found("lantern"), ["door"]);
    caller.ok(
        "change",
        json!({ "id": task, "old": "lantern", "new": "bell" }),
    );
    assert_eq!(
        (found("lantern"), found("bell")),
        (vec![], vec!["door".into()])
    );
    let name = say(&caller, &other(), &task, "And an anchor.");
    assert_eq!(found("anchor"), ["door"]);
    caller.ok("change", json!({ "id": task, "remove": [name] }));
    assert_eq!(
        (found("anchor"), found("bell")),
        (vec![], vec!["door".into()])
    );
}

#[test]
fn a_removed_comment_is_no_news_and_the_others_are_as_before() {
    let caller = Caller::new();
    let me = &caller.author;
    let task = task(&caller);
    later();
    let gone = say(&caller, &other(), &task, "stop everything");
    assert!(news(&caller, me).contains("says: stop everything"));
    caller
        .call_as(&other(), "change", json!({ "id": task, "remove": [gone] }))
        .unwrap();
    assert_eq!(news(&caller, me), "");
    // One that was changed is told as it is now.
    later();
    say(&caller, &other(), &task, "by noon");
    caller
        .call_as(
            &other(),
            "change",
            json!({ "id": task, "old": "noon", "new": "night" }),
        )
        .unwrap();
    assert!(news(&caller, me).ends_with("says: by night"));
}

#[test]
fn who_wrote_a_removed_comment_hears_the_answer_and_nothing_twice() {
    let caller = Caller::new();
    let task = task(&caller);
    later();
    let question = say(&caller, &other(), &task, "which colour?");
    later();
    caller.ok("comment", json!({ "id": task, "text": "green" }));
    caller.ok("change", json!({ "id": task, "remove": [question] }));
    assert!(news(&caller, &other()).ends_with("says: green"));
    // It answers, and the answer is taken over into the item.
    later();
    let answer = say(&caller, &other(), &task, "then I buy it");
    caller.ok("change", json!({ "id": task, "remove": [answer] }));
    assert_eq!(news(&caller, &other()), "");
}

#[test]
fn a_store_goes_out_and_in_again_with_what_was_done_to_its_comments() {
    let caller = Caller::new();
    let task = task(&caller);
    let gone = say(&caller, &other(), &task, "one");
    say(&caller, &other(), &task, "two");
    caller.ok(
        "change",
        json!({ "id": task, "old": "two", "new": "three", "remove": [gone] }),
    );
    let out = caller.db.export().unwrap();
    let new = Caller::with("gates: []");
    new.db.import(&out).unwrap();
    assert_eq!(new.db.export().unwrap().tables, out.tables);
    let read = json!({ "id": task, "old_texts": true });
    assert_eq!(new.ok("read", read.clone()), caller.ok("read", read));
}

#[test]
fn an_item_is_read_and_claimed_as_it_is_now_and_its_changes_come_when_asked_for() {
    let caller = Caller::new();
    let task = task(&caller);
    let gone = say(&caller, &other(), &task, "In green.");
    let kept = say(&caller, &other(), &task, "At noon.");
    let args = json!({ "id": task, "old": "noon", "new": "night", "remove": [gone] });
    caller.ok("change", args);
    caller.ok(
        "change",
        json!({ "id": task, "old": "Paint the door.", "new": "Paint the gate." }),
    );
    let read = caller.ok("read", json!({ "id": task }));
    let claimed = caller.ok("claim", json!({ "id": task }));
    for brief in [&read, &claimed] {
        for old in [
            "history",
            "changed",
            "removed",
            "In green.",
            "noon",
            "door.",
            gone.as_str(),
        ] {
            assert!(!brief.contains(old), "{old} is in {brief}");
        }
        let line = format!(" {kept} {}: At night.", other());
        assert!(part(brief, "comments").ends_with(&line), "{brief}");
    }
    let asked = caller.ok("read", json!({ "id": task, "old_texts": true }));
    for old in [
        "In green.",
        "At noon.",
        "Paint the door.",
        "state open ->claimed",
    ] {
        assert!(
            part(&asked, "history").contains(old),
            "{old} is not in {asked}"
        );
    }
}

/// One who only reads cannot use the names, and Praetorium takes apart the lines as they are without them.
#[test]
fn who_does_not_say_who_it_is_sees_the_history_and_comments_without_names() {
    let caller = Caller::new();
    let task = task(&caller);
    caller.ok("comment", json!({ "id": task, "text": "So far:\n- half" }));
    let nobody = pensum::tools::Caller {
        author: Err("nobody".into()),
        project: None,
    };
    let brief = pensum::tools::run(&caller.db, &nobody, "read", &json!({ "id": task })).unwrap();
    assert!(part(&brief, "history").contains(": created ->task"));
    let comments = part(&brief, "comments");
    let (at, rest) = comments.split_at("- 2026-01-02 10:00Z ".len());
    assert!(at.starts_with("- 2") && at.ends_with("Z "), "{at}");
    assert_eq!(rest, format!("{}: So far:\n- half", caller.author));
    // Finished work keeps its comments open to change.
    caller.ok(
        "complete",
        json!({ "id": task, "implementation": "i", "commits": [HASH] }),
    );
    caller.ok(
        "change",
        json!({ "id": task, "old": "- half", "new": "- all" }),
    );
    assert_eq!(caller.get(&task)["comments"][0][1], "So far:\n- all");
}
