//! What is found by its meaning, and what happens when the model is slow or fails. In place of the model stands one that
//! knows a few words; the last test asks the real one.

use crate::common::{Caller as Common, agent, id, titles};
use pensum::config::Config;
use pensum::db::{Database, ListQuery};
use pensum::embed::{Embedder, Vector, Waiting};
use pensum::meaning::Meaning;
use pensum::store::Store;
use pensum::tools::{Access, Caller, ToolHandler};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};

/// Words that mean the same stand in one line.
const MEANINGS: [&[&str]; 5] = [
    &["boat", "ship", "vessel"],
    &["late", "delayed", "overdue"],
    &["lamp", "lantern"],
    &["price", "cost"],
    &["bench", "seat"],
];

fn vector(text: &str) -> Vector {
    // Every text is a little like every other.
    let mut vector = vec![0.0; 768];
    vector[767] = 0.1;
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if let Some(at) = MEANINGS.iter().position(|same| same.contains(&word)) {
            vector[at] = 1.0;
        }
    }
    let size = vector.iter().map(|n| n * n).sum::<f32>().sqrt();
    vector.iter().map(|n| n / size).collect()
}

/// How the model behaves, and how often it was given a text of an item.
struct Model {
    /// It takes one of these for each text of an item.
    turns: Semaphore,
    fails: AtomicBool,
    read: AtomicUsize,
}

impl Model {
    fn new(turns: usize) -> Arc<Self> {
        Arc::new(Self {
            turns: Semaphore::new(turns),
            fails: AtomicBool::new(false),
            read: AtomicUsize::new(0),
        })
    }

    async fn answer(self: Arc<Self>, mut queue: mpsc::UnboundedReceiver<Waiting>) {
        while let Some(waiting) = queue.recv().await {
            let model = self.clone();
            tokio::spawn(async move {
                if !waiting.is_question {
                    model.turns.acquire().await.unwrap().forget();
                    model.read.fetch_add(1, Ordering::SeqCst);
                }
                let vector = if model.fails.load(Ordering::SeqCst) {
                    Err(anyhow::anyhow!("the model is broken"))
                } else {
                    Ok(vector(&waiting.text))
                };
                drop(waiting.answer.send(vector));
            });
        }
    }
}

const MANY: usize = 1000;

struct Server {
    tools: Arc<ToolHandler>,
    store: Store,
}

/// A server on the store at a path.
async fn server(path: &Path, model: &Arc<Model>) -> Server {
    let config = Arc::new(Config::from_text("gates: []").unwrap());
    let store = Store::open(path, &config).unwrap();
    let (embedder, queue) = Embedder::new();
    tokio::spawn(model.clone().answer(queue));
    let meaning = Meaning::start(&store, embedder).await.unwrap();
    let tools = Arc::new(ToolHandler::new(store.clone(), meaning, &config));
    Server { tools, store }
}

fn path(name: &str) -> PathBuf {
    let file = format!("meaning-{name}-{}.db", pensum::db::now_ms());
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(file)
}

impl Server {
    /// Calls a tool as the agent of a conversation.
    async fn call(&self, who: &str, tool: &str, args: Value) -> Result<String, String> {
        let caller = Caller {
            author: Ok(agent("m", who)),
            project: None,
        };
        let answer = self.tools.call(Access::Write, caller, tool, args).await;
        answer.map_err(|e| format!("{e:#}"))
    }

    async fn alpha(&self) -> String {
        let project = json!({ "kind": "project", "title": "Alpha" });
        self.call("one", "add", project).await.unwrap();
        let epic = json!({ "kind": "epic", "title": "harbour", "belongs_to": "Alpha" });
        id(&self.call("one", "add", epic).await.unwrap())
    }

    async fn task(&self, who: &str, title: &str, place: &str) -> String {
        let task = json!({ "kind": "task", "title": title, "priority": 1, "belongs_to": place });
        self.call(who, "add", task).await.unwrap()
    }

    async fn find(&self, question: &str) -> Vec<String> {
        let found = self.call("one", "find", json!({ "questions": [question] }));
        titles(&found.await.unwrap())
    }

    /// Waits until every item has its vector.
    async fn all_read(&self) {
        let read = async {
            while !self.store.ask(|db| db.unread(1)).await.unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let read = tokio::time::timeout(Duration::from_secs(20), read);
        read.await.expect("every item gets its vector");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_is_found_in_quite_other_words() {
    let server = server(&path("other"), &Model::new(MANY)).await;
    let epic = server.alpha().await;
    for title in ["the boat is late", "a lantern for the pier", "what it cost"] {
        server.task("one", title, &epic).await;
    }
    assert_eq!(server.find("overdue vessel").await[0], "the boat is late");
    assert_eq!(server.find("lamp").await[0], "a lantern for the pier");
    // Only among what is asked for beside it.
    let found = json!({ "questions": ["overdue vessel"], "kind": ["bug"] });
    let found = server.call("one", "find", found).await.unwrap();
    assert!(found.contains("nothing is like this"), "{found}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_epic_for_one_purpose_is_told_nothing_of_work_or_priority() {
    let server = server(&path("second-epic"), &Model::new(MANY)).await;
    let first = server.alpha().await;
    let again = json!({ "kind": "epic", "title": "port", "belongs_to": "Alpha" });
    let told = server.call("one", "add", again).await.unwrap();
    let new = id(&told);
    assert!(
        told.contains(&format!("made a duplicate of {first}"))
            && told.contains("both are for the same purpose")
            && !told.contains("priority"),
        "{told}"
    );
    // The calls it names are taken.
    let inside = json!({ "id": new, "belongs_to": first });
    server.call("one", "change", inside).await.unwrap();
    let close = json!({ "id": new, "reason": format!("the same as {first}") });
    server.call("one", "close", close).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn add_shows_a_probable_duplicate_and_how_one_is_left() {
    let server = server(&path("second"), &Model::new(MANY)).await;
    let epic = server.alpha().await;
    let late = json!({ "kind": "task", "title": "the boat is late", "priority": 1, "belongs_to": epic,
        "description": "Nobody at the pier hears of it. ".repeat(100) });
    let first = server.call("one", "add", late).await.unwrap();
    // Nothing else is there but what it stands in.
    assert_eq!(first.lines().count(), 1, "{first}");
    let first = id(&first);
    let lamp = server.task("one", "a lantern", &epic).await;
    assert!(
        !lamp.contains("probably"),
        "one alone does not stand out: {lamp}"
    );

    // Its own earlier ones count too.
    for who in ["one", "two"] {
        let second = server.task(who, "an overdue ship", &epic).await;
        let new = id(&second);
        for part in [
            &format!(
                "You have probably made a duplicate of {first}, which says:\n{first} task, open, P1"
            ),
            "Nobody at the pier hears of it.",
            "(read shows the rest)",
            &format!("change(id=\"{first}\", ...)"),
            &format!("close(id=\"{new}\", reason=\"the same as {first}\")"),
        ] {
            assert!(second.contains(part), "{part} is not in {second}");
        }
        assert!(second.len() < 3000, "{second}");
        assert!(!second.contains("yours P"), "it is as urgent: {second}");
        let close = json!({ "id": new, "reason": format!("the same as {first}") });
        server.call(who, "close", close).await.unwrap();
    }

    // Only of a more urgent one is the priority taken over.
    let urgent =
        json!({ "kind": "task", "title": "an overdue ship", "priority": 0, "belongs_to": epic });
    let urgent = server.call("one", "add", urgent).await.unwrap();
    assert!(
        urgent.contains("it is P1 and yours P0, so also priority=0 if that is right for both"),
        "{urgent}"
    );
    let close = json!({ "id": id(&urgent), "reason": "the same" });
    server.call("one", "close", close).await.unwrap();

    // With two that are as near, neither stands out. The closed ones are only named.
    server.task("one", "a delayed vessel", &epic).await;
    let third = server.task("two", "late ship", &epic).await;
    assert!(
        third.contains("You may have made a duplicate of "),
        "{third}"
    );
    let (_, others) = third.split_once("Also near to it:").unwrap();
    assert!(others.contains("closed"), "{third}");
    assert!(
        !third.contains(&format!("{epic} epic")),
        "it stands in that: {third}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_model_holds_up_no_change_and_no_search_by_words() {
    let model = Model::new(1);
    let server = Arc::new(server(&path("slow"), &model).await);
    let epic = server.alpha().await;
    let waiting = {
        let (server, epic) = (server.clone(), epic.clone());
        tokio::spawn(async move { server.task("one", "the boat is late", &epic).await })
    };
    let saved = async {
        while server.find("boat").await[0] != "the boat is late" {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let saved = tokio::time::timeout(Duration::from_secs(20), saved);
    saved.await.expect("it is saved while the model reads it");
    let comment = json!({ "id": epic, "text": "x" });
    server.call("one", "comment", comment).await.unwrap();
    assert!(!waiting.is_finished());
    model.turns.add_permits(MANY);
    waiting.await.unwrap();
    assert_eq!(server.find("overdue").await[0], "the boat is late");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_fails_is_told_and_loses_nothing() {
    let model = Model::new(MANY);
    let server = server(&path("fails"), &model).await;
    let epic = server.alpha().await;
    model.fails.store(true, Ordering::SeqCst);
    let made = server.task("one", "the boat is late", &epic).await;
    assert!(made.starts_with("added"), "{made}");
    assert!(made.contains("could not be looked up"), "{made}");
    let told = server.call("one", "find", json!({ "questions": ["boat"] }));
    assert_eq!(told.await.unwrap_err(), "the model is broken");
    model.fails.store(false, Ordering::SeqCst);
    server.task("one", "something else", &epic).await;
    assert_eq!(server.find("overdue ship").await[0], "the boat is late");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vector_is_made_when_the_texts_change_and_only_then() {
    let model = Model::new(MANY);
    let path = path("change");
    let first = server(&path, &model).await;
    let epic = first.alpha().await;
    let task = id(&first.task("one", "the boat is late", &epic).await);
    first.all_read().await;
    let read = || model.read.load(Ordering::SeqCst);
    assert_eq!(read(), 2);
    for (tool, args) in [
        ("comment", json!({ "id": task, "text": "a lantern" })),
        ("claim", json!({ "id": task })),
        (
            "change",
            json!({ "id": task, "priority": 2, "memories": ["m"] }),
        ),
        // A comment is found by its words only, so the vector stays when it is changed or goes.
        (
            "change",
            json!({ "id": task, "old": "a lantern", "new": "a bench" }),
        ),
        ("change", json!({ "id": task, "remove": ["c-1"] })),
    ] {
        first.call("one", tool, args).await.unwrap();
    }
    first.all_read().await;
    assert_eq!(read(), 2);
    let change = json!({ "id": task, "description": "a new lantern" });
    first.call("one", "change", change).await.unwrap();
    first.all_read().await;
    assert_eq!(read(), 3);

    // Another server on the same store reads what is there, and makes what is missing.
    let second = server(&path, &model).await;
    assert_eq!(second.find("overdue ship").await[0], "the boat is late");
    assert_eq!(read(), 3);
    drop(second);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE vectors SET way = way - 1 WHERE item = 1", [])
        .unwrap();
    let third = server(&path, &model).await;
    third.all_read().await;
    assert_eq!(read(), 4);
}

/// The titles found when the items lie so near to the question, the nearest first.
fn found(caller: &Common, question: &str, nearest: &[&str]) -> Vec<String> {
    let near = nearest.iter().enumerate();
    let near = near.map(|(at, id)| (0.9 - at as f32 / 100.0, caller.db.find(id).unwrap().number));
    let near: Vec<(f32, i64)> = near.collect();
    let query = ListQuery::default();
    let found = caller.db.search(question, &near, &query, 10).unwrap();
    found.into_iter().map(|found| found.item.title).collect()
}

#[test]
fn what_a_question_names_comes_before_what_is_near() {
    let caller = Common::new();
    let epic = caller.make("epic", "harbour", "Alpha");
    let hash = "7c1e09a4d2b35f6890e1c7a2b4d6f8091a3c5e7f";
    let near = ["one", "two", "three"].map(|title| caller.make("task", title, &epic));
    let near: Vec<&str> = near.iter().map(String::as_str).collect();
    let text = |text: &str| json!({ "description": text });
    let named = caller.make_with("task", "named", &epic, text("the file pump_loop.h stalls"));
    let done = caller.make_with("task", "done", &epic, text(hash));
    let first = |question: &str| found(&caller, question, &near)[0].clone();
    assert_eq!(first(&named), "named");
    assert_eq!(first(&format!("what became of {named}?")), "named");
    assert_eq!(first(&caller.db.find(&named).unwrap().long_id), "named");
    assert_eq!(first(hash), "done");
    assert_eq!(first(&format!("one two three {}", &hash[..9])), "done");
    assert_eq!(first("pump_loop.h"), "named");
    assert_eq!(first("stalls"), "named");
    assert_eq!(found(&caller, "?!", &near), ["one", "two", "three"]);
    assert_eq!(first(&caller.db.find(&done).unwrap().id), "done");
}

#[test]
fn what_is_found_both_ways_comes_before_what_is_found_in_one() {
    let caller = Common::new();
    let epic = caller.make("epic", "harbour", "Alpha");
    let [words, meaning, both] =
        ["red boat here", "vessel", "boat"].map(|title| caller.make("task", title, &epic));
    let order = found(&caller, "red boat", &[&meaning, &both]);
    assert_eq!(order, ["boat", "red boat here", "vessel"]);
    assert_eq!(found(&caller, "red boat", &[])[0], "red boat here");
    assert_eq!(found(&caller, "crimson", &[&words])[0], "red boat here");
}

/// The model itself, one for all tests of this program.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the model that the settings name; deploy/Dockerfile brings it and runs this"]
async fn the_model_knows_what_a_question_means() {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    let config = CONFIG.get_or_init(|| Config::load().unwrap());
    let embedder = Embedder::load(&config.model).await.unwrap();
    let long = "The crane at pier four squeaks. ".repeat(400);
    let texts = [
        (
            "Passengers get told when their boat is late",
            "From ten minutes on.",
        ),
        ("Print the paper timetable", "Every pier gets a new sheet."),
        ("A list of the lost property at each pier", ""),
        ("Grease the crane", long.as_str()),
    ];
    let items = embedder.items(&texts).await.unwrap();
    let questions = [
        "a message on the phone about the ferry's delay",
        "schedule poster",
        "somebody left an umbrella",
        "the hoist makes a noise",
    ];
    let questions = questions.map(String::from);
    let together = embedder.questions(&questions).await.unwrap();
    for (n, question) in together.iter().enumerate() {
        let like = |item: &Vector| -> f32 { item.iter().zip(question).map(|(a, b)| a * b).sum() };
        let best = (0..items.len()).max_by(|a, b| like(&items[*a]).total_cmp(&like(&items[*b])));
        assert_eq!(best, Some(n), "{}", questions[n]);
        assert_eq!(question.len(), 768);
        // Which others it was asked with changes nothing to speak of.
        let alone = embedder.questions(&questions[n..=n]).await.unwrap();
        let same: f32 = alone[0].iter().zip(question).map(|(a, b)| a * b).sum();
        assert!(same > 0.99, "{same}");
    }
}

/// So that a store without a server can be asked too.
#[test]
fn an_import_notes_every_item_for_the_model() {
    let caller = Common::new();
    let epic = caller.make("epic", "harbour", "Alpha");
    caller.make("task", "crane", &epic);
    let export = caller.db.export().unwrap();
    assert!(!export.tables.contains_key("vectors"));
    let config = Arc::new(Config::from_text("gates: []").unwrap());
    let copy = Database::open_in_memory(config).unwrap();
    copy.import(&export).unwrap();
    let unread = copy.unread(10).unwrap();
    let unread: Vec<&str> = unread.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(unread, ["crane", "harbour"]);
}
