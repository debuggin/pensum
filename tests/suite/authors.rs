//! Who made a change: always known, and kept with it.

use crate::common::{Caller, agent};
use axum::http::HeaderMap;
use pensum::author::from_headers;
use pensum::types::Author;
use serde_json::json;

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
    let caller = from_headers(&headers(&whole));
    assert_eq!(
        caller.author.unwrap(),
        Author::Agent {
            runner: "never seen before/7".into(),
            model: "m".into(),
            conversation: "c".into()
        }
    );
    assert_eq!(caller.project, None);
    let names = ["Pensum-Runner", "Pensum-Model", "Pensum-Conversation"];
    for (left_out, name) in names.iter().enumerate() {
        let mut some = whole.to_vec();
        some.remove(left_out);
        let told = from_headers(&headers(&some)).author.unwrap_err();
        assert!(told.contains(&format!("missing: {}.", name)), "{told}");
    }
    let told = from_headers(&headers(&[("pensum-model", " ")])).author;
    let told = told.unwrap_err();
    assert!(
        told.contains("missing: Pensum-Runner, Pensum-Model, Pensum-Conversation."),
        "{told}"
    );
    let person = from_headers(&headers(&[("pensum-person", "Kim"), ("project", "Alpha")]));
    assert_eq!(
        person.author.unwrap(),
        Author::Person {
            person: "Kim".into()
        }
    );
    assert_eq!(person.project.as_deref(), Some("Alpha"));
    let both = [("pensum-person", "Kim"), ("pensum-model", "m")];
    assert!(from_headers(&headers(&both)).author.is_err());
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
fn every_change_bears_its_author() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let kim = Author::Person {
        person: "Kim".into(),
    };
    for (author, title) in [(&agent("model-2", "talk-9"), "by two"), (&kim, "by kim")] {
        let args = json!({ "id": epic, "title": title });
        caller.call_as(author, "change", args).unwrap();
    }
    let history = caller.history(&epic);
    let authors = history.iter().map(|event| &event["author"]);
    let authors: Vec<&str> = authors.map(|author| author.as_str().unwrap()).collect();
    let me = "somewhere/model-1/talk-1";
    assert_eq!(authors, [me, "somewhere/model-2/talk-9", "Kim"]);
    assert_eq!(history[2]["old"], "by two");
    // Whoever reads it finds the conversation to which an answer goes, and knows its own changes.
    let shown = caller.ok("read", json!({ "id": epic }));
    assert!(
        shown.contains("somewhere/model-2/talk-9: title e ->by two")
            && shown.contains(" you: created")
            && shown.contains(" Kim: title"),
        "{shown}"
    );
}
