//! The way in for many callers at once.

use crate::common::{Caller, agent, id, whole};
use pensum::config::Config;
use pensum::db::Database;
use pensum::error::{ErrorCode, ToolError};
use pensum::store::Store;
use pensum::tools::{Access, ToolHandler};
use pensum::types::Author;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

struct Server {
    store: Store,
    tools: Arc<ToolHandler>,
    path: PathBuf,
}

/// A server without its HTTP, on a store of its own with the project Alpha.
async fn server(name: &str) -> Server {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}.db", pensum::db::now_ms()));
    let config = Arc::new(Config::default());
    let store = Store::open(&path, &config).unwrap();
    let tools = Arc::new(ToolHandler::new(store.clone(), &config));
    let server = Server { store, tools, path };
    server
        .ok("create_project", json!({ "name": "Alpha", "prefix": "al" }))
        .await;
    server
}

async fn call(tools: &ToolHandler, name: &str, args: Value) -> Result<Value, String> {
    let answer = tools
        .call(Access::Write, Ok(agent("m", "c")), name, args)
        .await;
    answer
        .map(|text| serde_json::from_str(&text).unwrap())
        .map_err(|e| e.to_string())
}

impl Server {
    async fn ok(&self, name: &str, args: Value) -> Value {
        call(&self.tools, name, args).await.unwrap()
    }

    /// The store as another program sees it on the disk.
    fn on_disk(&self) -> Caller {
        Caller {
            db: Database::open(&self.path, Arc::new(Config::default())).unwrap(),
            author: agent("m", "c"),
        }
    }
}

fn epic(title: &str) -> Value {
    json!({ "kind": "epic", "title": title, "priority": 2, "belongs_to": "Alpha", "purpose": "p", "memories": ["m"] })
}

#[tokio::test(flavor = "multi_thread")]
async fn twenty_writers_at_once_get_different_ids_and_lose_nothing() {
    let server = server("writers").await;
    let writers: Vec<_> = (0..20)
        .map(|writer| {
            let tools = server.tools.clone();
            tokio::spawn(async move {
                let mut ids = Vec::new();
                for number in 0..20 {
                    let made = call(&tools, "create", epic(&format!("{writer}-{number}")))
                        .await
                        .unwrap();
                    ids.push(id(&made));
                }
                ids
            })
        })
        .collect();
    let mut ids = HashSet::new();
    for writer in writers {
        ids.extend(writer.await.unwrap());
    }
    assert_eq!(ids.len(), 400);
    let there = server.on_disk().ok("list", json!({ "limit": 1000 }));
    let there: HashSet<String> = there["items"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(there, ids);
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_written_together_fail_and_succeed_by_themselves() {
    let server = server("together").await;
    let made = |title: &'static str, ends: fn(&Database) -> anyhow::Result<()>| {
        server.store.hand_in(move |db| {
            let author: Author = agent("m", "c");
            pensum::tools::run(db, Some(&author), "create", &epic(title))?;
            ends(db)
        })
    };
    // Handed in without waiting, so that they go to the disk together.
    let answers = [
        made("first", |_| Ok(())).unwrap(),
        made("fails", |_| anyhow::bail!("no")).unwrap(),
        made("panics", |_| panic!("on purpose")).unwrap(),
        made("last", |_| Ok(())).unwrap(),
    ];
    let mut told = Vec::new();
    for answer in answers {
        told.push(answer.get().await.map_err(|e| e.to_string()));
    }
    assert_eq!(told[0], Ok(()));
    assert_eq!(told[1], Err("no".to_string()));
    assert_eq!(told[2], Err("the call broke off".to_string()));
    assert_eq!(told[3], Ok(()));
    assert_eq!(server.on_disk().titles(json!({})), ["last", "first"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bulk_update_changes_what_it_can_and_names_the_rest() {
    let server = server("bulk").await;
    let place = id(&server.ok("create", epic("e")).await);
    let goal = id(&server.ok("create", epic("goal")).await);
    let mut ids = Vec::new();
    for title in ["a", "b", "c"] {
        let mut args =
            json!({ "kind": "task", "title": title, "priority": 1, "belongs_to": place });
        let more = whole("task", &goal);
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ids.push(id(&server.ok("create", args).await));
    }
    let args =
        json!({ "ids": [ids[0], "al-nothing", ids[1]], "state": "closed", "reason": "not needed" });
    let answer = server.ok("bulk_update", args).await;
    assert_eq!(answer["succeeded"].as_array().unwrap().len(), 2);
    assert_eq!(answer["failed"][0]["id"], "al-nothing");
    assert!(
        answer["failed"][0]["error"]
            .as_str()
            .unwrap()
            .contains("no item")
    );
    assert_eq!(
        server.on_disk().titles(json!({ "state": "closed" })),
        ["b", "a"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_without_an_author_is_refused_and_a_question_is_not() {
    let server = server("nobody").await;
    let nobody = || Err(ToolError::new(ErrorCode::NoAuthor, "missing: Pensum-Model"));
    let call = |name: &'static str, args| server.tools.call(Access::Write, nobody(), name, args);
    for tool in server.tools.tools(Access::Write) {
        let reads = tool.annotations.as_ref().unwrap().read_only_hint == Some(true);
        let answer = server
            .tools
            .call(Access::Write, nobody(), &tool.name, json!({}))
            .await;
        let refused = answer.is_err_and(|e| e.to_string() == "missing: Pensum-Model");
        assert_eq!(refused, !reads, "{}", tool.name);
    }
    assert!(call("list", json!({})).await.is_ok());
    assert!(call("create", epic("x")).await.is_err());
    assert_eq!(server.on_disk().titles(json!({})), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn who_may_only_read_changes_nothing() {
    let server = server("reader").await;
    let readers = server.tools.tools(Access::Read);
    assert!(readers.len() < server.tools.tools(Access::Write).len());
    for tool in server.tools.tools(Access::Write) {
        if readers.iter().any(|reader| reader.name == tool.name) {
            continue;
        }
        let answer = server
            .tools
            .call(Access::Read, Ok(agent("m", "c")), &tool.name, json!({}))
            .await;
        assert!(
            answer.unwrap_err().to_string().contains("may only read"),
            "{}",
            tool.name
        );
    }
}
