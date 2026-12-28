//! The way in for many callers at once.

use crate::common::{Caller as Common, agent, id};
use pensum::config::Config;
use pensum::db::Database;
use pensum::embed::Embedder;
use pensum::meaning::Meaning;
use pensum::store::Store;
use pensum::tools::{Access, Caller, ToolHandler};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

struct Server {
    store: Store,
    tools: Arc<ToolHandler>,
    path: PathBuf,
}

/// In place of the model: to it all texts mean the same.
fn no_model() -> Embedder {
    let (embedder, mut queue) = Embedder::new();
    tokio::spawn(async move {
        while let Some(waiting) = queue.recv().await {
            drop(waiting.answer.send(Ok(vec![1.0; 8])));
        }
    });
    embedder
}

/// A server without its HTTP, on a store of its own with the project Alpha.
async fn server(name: &str) -> Server {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}.db", pensum::db::now_ms()));
    let config = Arc::new(Config::default());
    let store = Store::open(&path, &config).unwrap();
    let meaning = Meaning::start(&store, no_model()).await.unwrap();
    let tools = Arc::new(ToolHandler::new(store.clone(), meaning, &config));
    let server = Server { store, tools, path };
    server
        .ok("add", json!({ "kind": "project", "title": "Alpha" }))
        .await;
    server
}

fn somebody() -> Caller {
    Caller {
        author: Ok(agent("m", "c")),
        project: None,
    }
}

async fn call(tools: &ToolHandler, name: &str, args: Value) -> Result<String, String> {
    let answer = tools.call(Access::Write, somebody(), name, args).await;
    answer.map_err(|e| e.to_string())
}

impl Server {
    async fn ok(&self, name: &str, args: Value) -> String {
        call(&self.tools, name, args).await.unwrap()
    }

    /// The store as another program sees it on the disk.
    fn on_disk(&self) -> Common {
        Common {
            db: Database::open(&self.path, Arc::new(Config::default())).unwrap(),
            author: agent("m", "c"),
        }
    }
}

fn epic(title: &str) -> Value {
    json!({ "kind": "epic", "title": title, "belongs_to": "Alpha", "purpose": "p", "memories": ["m"] })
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
                    let made = call(&tools, "add", epic(&format!("{writer}-{number}")))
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
    let there = server.on_disk().ok("find", json!({ "limit": 1000 }));
    let there = there
        .lines()
        .skip(1)
        .map(|line| line.split(' ').next().unwrap());
    let there: HashSet<String> = there.map(String::from).collect();
    assert_eq!(there, ids);
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_written_together_fail_and_succeed_by_themselves() {
    let server = server("together").await;
    let made = |title: &'static str, ends: fn(&Database) -> anyhow::Result<()>| {
        server.store.hand_in(move |db| {
            pensum::tools::run(db, &somebody(), "add", &epic(title))?;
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
async fn a_store_that_is_closed_has_done_all_and_leaves_nothing_beside_it() {
    let server = server("closed").await;
    let beside = || {
        ["-wal", "-shm"]
            .map(|end| PathBuf::from(format!("{}{end}", server.path.display())).exists())
    };
    assert_eq!(beside(), [true, true]);
    let handed_in = server.store.hand_in(|db| {
        pensum::tools::run(db, &somebody(), "add", &epic("last"))?;
        Ok(())
    });
    server.store.close().await.unwrap();
    handed_in.unwrap().get().await.unwrap();
    assert_eq!(beside(), [false, false]);
    let refused = call(&server.tools, "add", epic("late")).await.unwrap_err();
    assert_eq!(refused, "the store is closed");
    assert_eq!(server.on_disk().titles(json!({})), ["last"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_without_an_author_is_refused_and_a_question_is_not() {
    let server = server("nobody").await;
    let nobody = || Caller {
        author: Err("missing: Pensum-Model".to_string()),
        project: None,
    };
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
    assert!(call("find", json!({})).await.is_ok());
    assert!(call("next", json!({})).await.is_ok());
    assert!(call("add", epic("x")).await.is_err());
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
            .call(Access::Read, somebody(), &tool.name, json!({}))
            .await;
        assert!(
            answer.unwrap_err().to_string().contains("may only read"),
            "{}",
            tool.name
        );
    }
}
