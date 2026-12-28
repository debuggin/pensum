//! What a call without an answer sends back: a refusal is told from a fault.

use crate::common::{Caller, whole};
use pensum::error::no_answer;
use pensum::tools;
use serde_json::{Value, json};

/// Each refusal as the server sends it.
fn sent(caller: &Caller, name: &str, args: Value) -> Value {
    let who = tools::Caller {
        author: Ok(caller.author.clone()),
        project: None,
    };
    let all = tools::all(caller.db.config());
    let tool = all.iter().find(|tool| tool.name == name).unwrap();
    let answer = tools::checked(caller.db.config(), tool, args)
        .and_then(|args| tools::run(&caller.db, &who, name, &args));
    serde_json::to_value(no_answer(&answer.unwrap_err()).unwrap()).unwrap()
}

#[test]
fn a_refusal_says_so_beside_the_text_the_agent_reads() {
    let caller = Caller::with_gates();
    let task = caller.make_whole("epic", "An epic", "Alpha");
    let mut lacks = whole("task");
    lacks.as_object_mut().unwrap().remove("acceptance");
    lacks["title"] = json!("Paint");
    lacks["kind"] = json!("task");
    lacks["belongs_to"] = json!(task);
    lacks["priority"] = json!(2);
    for (name, args) in [
        ("read", json!({ "id": "p-zzzzz" })),
        ("read", json!({})),
        ("comment", json!({ "id": task, "txt": "x" })),
        ("add", lacks),
    ] {
        let text = caller.refused(name, args.clone());
        let sent = sent(&caller, name, args);
        let content = json!([{ "type": "text", "text": text }]);
        assert_eq!(
            (&sent["content"], &sent["isError"]),
            (&content, &json!(true))
        );
        assert_eq!(sent["_meta"], json!({ "outcome": "refused" }));
    }
}

#[test]
fn what_broke_in_pensum_is_an_error_of_the_protocol() {
    let broken = anyhow::anyhow!("disk I/O error").context("the change could not be written");
    let error = no_answer(&broken).unwrap_err();
    assert_eq!(error.code, rmcp::model::ErrorCode::INTERNAL_ERROR);
    assert_eq!(
        error.message,
        "the change could not be written: disk I/O error"
    );
}
