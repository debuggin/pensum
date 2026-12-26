//! Who made a change: always known, kept with it, and found by each part.

use crate::common::{Caller, agent};
use axum::http::HeaderMap;
use pensum::author::from_headers;
use pensum::types::Author;
use serde_json::{Value, json};

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    pairs
        .iter()
        .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
        .collect()
}

#[test]
fn an_author_is_whole_or_the_refusal_says_what_is_missing() {
    let whole = [
        ("pensum-runner", "never seen before/7"),
        ("pensum-model", "m"),
        ("pensum-conversation", "c"),
    ];
    let author = from_headers(&headers(&whole)).unwrap();
    assert_eq!(
        author,
        Author::Agent {
            runner: "never seen before/7".into(),
            model: "m".into(),
            conversation: "c".into()
        }
    );
    let names = ["Pensum-Runner", "Pensum-Model", "Pensum-Conversation"];
    for (left_out, name) in names.iter().enumerate() {
        let mut some = whole.to_vec();
        some.remove(left_out);
        let told = from_headers(&headers(&some)).unwrap_err().message;
        assert!(told.contains(&format!("missing: {}.", name)), "{told}");
    }
    let told = from_headers(&headers(&[("pensum-model", " ")]))
        .unwrap_err()
        .message;
    assert!(
        told.contains("missing: Pensum-Runner, Pensum-Model, Pensum-Conversation."),
        "{told}"
    );
    let person = from_headers(&headers(&[("pensum-person", "Kim")])).unwrap();
    assert_eq!(
        person,
        Author::Person {
            person: "Kim".into()
        }
    );
    assert!(from_headers(&headers(&[("pensum-person", "Kim"), ("pensum-model", "m")])).is_err());
}

#[test]
fn a_call_does_not_take_an_author() {
    let caller = Caller::new();
    for key in ["author", "runner", "model", "conversation"] {
        let args = json!({ "id": "x", "text": "y", key: "z" });
        assert!(caller.refused("comment", args).contains("no argument"));
    }
}

#[test]
fn every_change_bears_its_author_and_is_found_by_each_part() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let (one, two) = (agent("model-1", "talk-9"), agent("model-2", "talk-9"));
    let kim = Author::Person {
        person: "Kim".into(),
    };
    for (author, title) in [(&one, "by one"), (&two, "by two"), (&kim, "by kim")] {
        caller
            .call_as(author, "update", json!({ "id": epic, "title": title }))
            .unwrap();
    }
    let titles = |args: Value| -> Vec<Value> {
        let changes = caller.ok("history", args)["changes"].clone();
        changes
            .as_array()
            .unwrap()
            .iter()
            .map(|change| change["new"].clone())
            .collect()
    };
    // Two models in one conversation are told apart.
    assert_eq!(
        titles(json!({ "conversation": "talk-9" })),
        ["by two", "by one"]
    );
    assert_eq!(
        titles(json!({ "conversation": "talk-9", "model": "model-2" })),
        ["by two"]
    );
    assert_eq!(titles(json!({ "model": "model-2" })), ["by two"]);
    assert_eq!(
        titles(json!({ "runner": "somewhere", "what": "title" })),
        ["by two", "by one"]
    );
    assert_eq!(titles(json!({ "person": "Kim" })), ["by kim"]);
    assert_eq!(
        titles(json!({ "runner": "elsewhere" })),
        Vec::<Value>::new()
    );
    let last = caller.ok("history", json!({ "id": epic, "limit": 1 }))["changes"][0].clone();
    assert_eq!(last["author"], json!({ "person": "Kim" }));
    assert_eq!(
        (&last["what"], &last["old"]),
        (&json!("title"), &json!("by two"))
    );
}

#[test]
fn the_history_is_asked_for_a_span_of_time() {
    let caller = Caller::new();
    caller.make("epic", "e", "Alpha");
    let count = |args| {
        caller.ok("history", args)["changes"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count(json!({ "from": "2020-01-01" })), 2);
    assert_eq!(count(json!({ "to": "2020-01-01T10:00:00Z" })), 0);
    assert!(
        caller
            .refused("history", json!({ "from": "yesterday" }))
            .contains("is no time")
    );
}

#[test]
fn one_question_shows_the_claims_comments_and_open_questions_of_a_conversation() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make("task", "t", &epic);
    let me = agent("model-1", "talk-5");
    let say = |author: &Author, args: Value| {
        caller.call_as(author, "comment", args).unwrap()["number"]
            .as_i64()
            .unwrap()
    };
    caller.call_as(&me, "claim", json!({ "id": task })).unwrap();
    say(&me, json!({ "id": task, "text": "begun" }));
    let first = say(&me, json!({ "id": task, "text": "red?", "question": true }));
    let second = say(
        &me,
        json!({ "id": task, "text": "large?", "question": true }),
    );
    say(
        &caller.author,
        json!({ "id": task, "text": "yes, red", "answers": first }),
    );

    let shown = caller.ok("activity", json!({ "conversation": "talk-5" }));
    assert_eq!(shown["claims"][0]["id"], json!(task));
    assert_eq!(shown["comments"].as_array().unwrap().len(), 3);
    assert_eq!(shown["comments"][0]["text"], "large?");
    let open: Vec<i64> = shown["unanswered_questions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["number"].as_i64().unwrap())
        .collect();
    assert_eq!(open, [second]);
    // Without a name it is one's own.
    assert_eq!(caller.call_as(&me, "activity", json!({})).unwrap(), shown);
    assert_eq!(caller.ok("activity", json!({}))["claims"], json!([]));

    let comments = caller.get(&task)["comments"].clone();
    assert_eq!(comments[3]["answers"], json!(first));
    assert_eq!(comments[1]["question"], json!(true));
    assert_eq!(comments[0]["author"]["conversation"], "talk-5");
    // An answer goes to a question of the same item.
    for wrong in [first - 1, 999] {
        let args = json!({ "id": task, "text": "x", "answers": wrong });
        assert!(caller.refused("comment", args).contains("has no question"));
    }
    assert!(
        caller
            .refused(
                "comment",
                json!({ "id": epic, "text": "x", "answers": first })
            )
            .contains("has no question")
    );
}
