//! Who made a change: always known, and kept with it.

use crate::common::{Caller, agent};
use axum::http::HeaderMap;
use pensum::author::{Notes, caller};
use pensum::tools;
use pensum::types::Author;
use serde_json::{Map, Value, json};

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    pairs
        .iter()
        .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
        .collect()
}

/// Who calls when only the headers say it.
fn from_headers(headers: &HeaderMap) -> tools::Caller {
    caller(headers, &Map::new(), None)
}

fn author(runner: &str, model: &str, conversation: &str) -> Author {
    Author::Agent {
        runner: runner.into(),
        model: model.into(),
        conversation: conversation.into(),
    }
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

/// As the three makes send it, cut down to what is read.
#[tokio::test]
async fn each_make_says_by_itself_who_calls() {
    let notes = Notes::new();
    for note in [
        json!({ "tool_use_id": "t1", "session_id": "s", "model": "big", "tool_input": { "id": "x" } }),
        json!({ "tool_use_id": "t2", "session_id": "s", "model": "small", "agent_id": "a" }),
        json!({ "tool_use_id": "t3", "session_id": "s", "model": "small", "agent_id": "b" }),
    ] {
        notes.keep(note.to_string().as_bytes()).unwrap();
    }
    assert!(notes.keep(b"{\"session_id\": \"s\"}").is_err());
    let claude = |call: &str| json!({ "claudecode/toolUseId": call });
    let codex = |thread: &str| json!({ "x-codex-turn-metadata": { "session_id": "one", "thread_id": thread, "model": "g" } });
    let anti = |talk: &str| json!({ "antigravity.google/conversation_id": talk });
    let ask = async |headers: &HeaderMap, meta: Value| {
        let caller = notes.caller(headers, meta.as_object().unwrap()).await;
        caller.author
    };
    let none = HeaderMap::new();
    for (meta, wanted) in [
        (claude("t1"), author("claude-code", "big", "s")),
        (claude("t2"), author("claude-code", "small", "s/a")),
        (claude("t3"), author("claude-code", "small", "s/b")),
        (claude("t2"), author("claude-code", "small", "s/a")), // sent once more
        (codex("one"), author("codex", "g", "one")),
        (codex("two"), author("codex", "g", "two")),
        (anti("c"), author("antigravity", "", "c")),
    ] {
        assert_eq!(ask(&none, meta).await, Ok(wanted));
    }
    // The settings may name the runner. The rest they cannot know: an agent has them from the one that started it.
    let named = headers(&[
        ("pensum-runner", "host-7"),
        ("pensum-model", "m"),
        ("pensum-conversation", "c"),
    ]);
    let wanted = author("host-7", "small", "s/a");
    assert_eq!(ask(&named, claude("t2")).await, Ok(wanted));
    let kim = headers(&[("pensum-person", "Kim")]);
    assert!(ask(&kim, codex("one")).await.is_err());
    // No hook told of the call, so nobody knows whose it is, whatever the headers say.
    for headers in [&none, &named] {
        let told = ask(headers, claude("t9")).await.unwrap_err();
        assert!(told.contains("hooks, PreToolUse"), "{told}");
    }
}

#[test]
fn a_model_that_was_not_told_is_called_so() {
    let caller = Caller::new();
    let epic = caller.make("epic", "e", "Alpha");
    let me = author("antigravity", "", "c");
    let task = caller.make("task", "t", &epic);
    caller.call_as(&me, "claim", json!({ "id": task })).unwrap();
    let shown = "antigravity/model not told/c";
    assert_eq!(caller.get(&task)["claimed_by"], shown);
    // Another agent of the same session is another caller.
    let other = author("antigravity", "", "d");
    let refused = caller.call_as(&other, "claim", json!({ "id": task }));
    assert!(refused.unwrap_err().contains(shown));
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
    for (author, old, new) in [
        (&agent("model-2", "talk-9"), "e", "by two"),
        (&kim, "by two", "by kim"),
    ] {
        let args = json!({ "id": epic, "old": old, "new": new });
        caller.call_as(author, "change", args).unwrap();
    }
    let history = caller.history(&epic);
    let authors = history.iter().map(|event| &event["author"]);
    let authors: Vec<&str> = authors.map(|author| author.as_str().unwrap()).collect();
    let me = "somewhere/model-1/talk-1";
    assert_eq!(authors, [me, "somewhere/model-2/talk-9", "Kim"]);
    assert_eq!(history[2]["old"], "by two");
    // Whoever reads it finds the conversation to which an answer goes, and knows its own changes.
    let shown = caller.ok("read", json!({ "id": epic, "old_texts": true }));
    assert!(
        shown.contains("somewhere/model-2/talk-9: title e ->by two")
            && shown.contains(" you: created")
            && shown.contains(" Kim: title"),
        "{shown}"
    );
}
