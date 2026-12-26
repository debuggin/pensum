//! The tables themselves: that every question finds what it needs by an index, that wrong data is refused, and that
//! the connections are set as they should be.

use super::{Database, rows, run};
use crate::config::Config;
use crate::store::Store;
use crate::tools;
use crate::types::Author;
use rusqlite::ffi;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::sync::Arc;
use std::time::Duration;

/// Every index of the tables, with one of the questions it is there for. An index that is not here is one too many; one
/// that no question uses is as good as taken away.
const INDEXES: [&str; 21] = [
    "sqlite_autoindex_authors_1", // the number of who makes a change; the authors of a conversation
    "sqlite_autoindex_projects_1", // a project by its name
    "sqlite_autoindex_projects_2", // whether a prefix is taken
    "sqlite_autoindex_items_1",   // an item by its short id
    "sqlite_autoindex_items_2",   // an item by its long id
    "sqlite_autoindex_items_3",   // the newest of a project
    "items_state",                // the unfinished, how many are in each state, a list of one state
    "items_place",                // what an item holds, and whether any of it is unfinished
    "items_holder",               // what somebody holds
    "sqlite_autoindex_fields_1",  // the texts of an item
    "sqlite_autoindex_needs_1",   // what an item waits for
    "needs_back",                 // what waits for an item
    "sqlite_autoindex_memories_1", // the memories of an item
    "sqlite_autoindex_memories_2", // the memories of a project
    "memories_memory",            // what names a memory
    "sqlite_autoindex_comments_1", // the comments of an item
    "comments_author",            // the newest comments of an author
    "comments_answers",           // whether a question is answered
    "history_item",               // the changes of an item; the reason of its state
    "history_project",            // the changes of a project
    "history_author",             // the changes of an author
];

fn agent() -> Author {
    Author::Agent {
        runner: "r".into(),
        model: "m".into(),
        conversation: "c".into(),
    }
}

fn ask(db: &Database, tool: &str, args: Value) -> Value {
    let answer = tools::run(db, Some(&agent()), tool, &args);
    answer.unwrap_or_else(|e| panic!("{tool}({args}) was refused: {e}"))
}

/// A store with something in it, after every tool was called in every way that asks something else. Three questions
/// are left out, because they have to look at everything: what lacks something, a part of an id that is none, and the
/// changes of one sort or time in the whole store.
fn asked() -> Database {
    let db = Database::open_in_memory(Arc::new(Config::default())).unwrap();
    let id = |made: Value| made["id"].as_str().unwrap().to_string();
    ask(
        &db,
        "create_project",
        json!({ "name": "Alpha", "prefix": "al", "memories": ["m"] }),
    );
    let epic = |title: &str| {
        id(ask(
            &db,
            "create",
            json!({ "kind": "epic", "title": title, "priority": 1, "belongs_to": "Alpha", "purpose": "p",
                "memories": ["m"] }),
        ))
    };
    let (first, second, third) = (epic("first"), epic("second"), epic("third"));
    let task = |title: &str| {
        id(ask(
            &db,
            "create",
            json!({ "kind": "task", "title": title, "priority": 2, "belongs_to": first, "description": "d",
                "design": "d", "acceptance": "a", "makes_possible": second }),
        ))
    };
    let (one, other) = (task("one"), task("other"));
    ask(&db, "link", json!({ "id": other, "depends_on": one }));
    ask(
        &db,
        "comment",
        json!({ "id": one, "text": "why?", "question": true }),
    );
    ask(
        &db,
        "comment",
        json!({ "id": one, "text": "so", "answers": 1 }),
    );
    ask(&db, "claim", json!({ "id": one }));
    ask(
        &db,
        "update",
        json!({ "id": one, "title": "new", "priority": 1, "belongs_to": third, "reason": "why",
        "memories": ["m"] }),
    );
    ask(
        &db,
        "update",
        json!({ "id": one, "belongs_to": first, "state": "completed", "implementation": "i",
        "commits": "c" }),
    );
    ask(&db, "unlink", json!({ "id": other, "depends_on": one }));
    ask(
        &db,
        "update",
        json!({ "id": other, "state": "closed", "reason": "why" }),
    );
    ask(&db, "update", json!({ "id": other, "state": "open" }));
    ask(
        &db,
        "update_project",
        json!({ "project": "Alpha", "name": "Beta", "memories": ["n"] }),
    );
    ask(
        &db,
        "update_project",
        json!({ "project": "Beta", "memories": [] }),
    );
    ask(
        &db,
        "update_project",
        json!({ "project": "Beta", "memories": ["n"] }),
    );
    let long_id = ask(&db, "get", json!({ "id": one }))["long_id"].clone();
    ask(&db, "get", json!({ "id": long_id }));
    for more in [
        json!({}),
        json!({ "state": "open" }),
        json!({ "state": ["open", "claimed"], "kind": "task" }),
        json!({ "state": "open", "kind": ["task", "bug"] }),
        json!({ "ready": true }),
        json!({ "ready": true, "belongs_to": first, "recursive": true }),
        json!({ "blocked": true }),
        json!({ "claimed": true }),
        json!({ "belongs_to": first }),
        json!({ "belongs_to": first, "recursive": true, "state": "open" }),
        json!({ "belongs_to": "Beta" }),
        json!({ "belongs_to": "Beta", "recursive": true }),
        json!({ "depends_on": one }),
        json!({ "memory": "m" }),
        json!({ "memory": ["m", "n"], "project": "Beta" }),
    ] {
        ask(&db, "list", more);
    }
    for more in [
        json!({ "id": one }),
        json!({ "id": one, "what": "state" }),
        json!({ "project": "Beta" }),
        json!({ "conversation": "c" }),
        json!({ "model": "m" }),
    ] {
        ask(&db, "history", more);
    }
    ask(
        &db,
        "scan",
        json!({ "id": one, "before": -1, "after": -1, "above": -1, "below": -1 }),
    );
    ask(&db, "summary", json!({}));
    ask(&db, "projects", json!({}));
    ask(&db, "activity", json!({}));
    ask(
        &db,
        "search",
        json!({ "query": "why", "state": "completed" }),
    );
    db
}

/// All statements the connection keeps prepared.
fn kept(db: &Database) -> Vec<String> {
    let mut kept = Vec::new();
    // SAFETY: the connection is open and used by this thread only, and a prepared statement has its text for as long
    // as it lives.
    unsafe {
        let connection = db.conn.handle();
        let mut statement = ffi::sqlite3_next_stmt(connection, std::ptr::null_mut());
        while !statement.is_null() {
            let sql = CStr::from_ptr(ffi::sqlite3_sql(statement));
            kept.push(sql.to_str().unwrap().to_string());
            statement = ffi::sqlite3_next_stmt(connection, statement);
        }
    }
    kept
}

#[test]
fn every_question_finds_its_rows_by_an_index() {
    // What is asked once, when a store is opened, reads all of it.
    let opening = kept(&Database::open_in_memory(Arc::new(Config::default())).unwrap());
    let db = asked();
    let mut statements = kept(&db);
    assert!(
        statements.len() < super::KEPT,
        "{} statements",
        statements.len()
    );
    statements.retain(|sql| !opening.contains(sql));
    let mut used = BTreeSet::new();
    let mut whole = Vec::new();
    for sql in statements {
        let steps: Vec<String> = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .raw_query()
            .mapped(|row| row.get(3))
            .collect::<Result<_, _>>()
            .unwrap_or_else(|e| panic!("{e}: {sql}"));
        if std::env::var_os("SHOW_PLANS").is_some() {
            println!("{sql}");
            steps.iter().for_each(|step| println!("    > {step}"));
        }
        for step in steps {
            let words: Vec<&str> = step.split(' ').collect();
            if let Some(at) = words.iter().position(|word| *word == "INDEX") {
                used.insert(words[at + 1].to_string());
            }
            // The names that stand for lists the statement makes itself, and the two tables that stay small.
            let small = [
                "above", "below", "later", "waited", "waiting", "authors", "projects",
            ];
            let of_list = step.contains("VIRTUAL TABLE") || step == "SCAN CONSTANT ROW";
            let reads_whole = words[0] == "SCAN" && !small.contains(&words[1]) && !of_list;
            if reads_whole || step.contains("AUTOMATIC") {
                whole.push(format!("{step}: {sql}"));
            }
        }
    }
    assert_eq!(whole, Vec::<String>::new());
    let there: Vec<String> = rows(
        &db.conn,
        "SELECT name FROM sqlite_schema WHERE type = 'index' AND tbl_name NOT LIKE 'items_fts%'",
        [],
        |row| row.get(0),
    )
    .unwrap();
    let there = BTreeSet::from_iter(there);
    let wanted: BTreeSet<String> = INDEXES.map(String::from).into();
    assert_eq!(there, wanted);
    used.retain(|index| there.contains(index));
    assert_eq!(used, wanted);
}

#[test]
fn the_tables_refuse_what_cannot_be() {
    let db = asked();
    run(
        &db.conn,
        "INSERT INTO projects (number, name, prefix) VALUES (2, 'Other', 'ot')",
        [],
    )
    .unwrap();
    let before = db.export().unwrap().tables;
    let item = "INSERT INTO items (id, long_id, kind, state, priority, title, project, place, holder) VALUES";
    let author = "INSERT INTO authors (person, runner, model, conversation) VALUES";
    let comment = "INSERT INTO comments (at, author, item, text, question, answers) VALUES";
    let history = "INSERT INTO history (at, what, author, project, item) VALUES";
    for (what, sql) in [
        ("an author without a name", format!("{author} ('', '', '', '')")),
        ("an agent without a model", format!("{author} ('', 'r', '', 'c')")),
        ("a person that is an agent", format!("{author} ('Kim', 'r', 'm', 'c')")),
        ("an author twice", format!("{author} ('', 'r', 'm', 'c')")),
        ("a project without a name", "INSERT INTO projects (name, prefix) VALUES ('', 'x')".into()),
        ("a project without a prefix", "INSERT INTO projects (name, prefix) VALUES ('x', '')".into()),
        ("a name twice", "INSERT INTO projects (name, prefix) VALUES ('Beta', 'x')".into()),
        ("a prefix twice", "INSERT INTO projects (name, prefix) VALUES ('x', 'al')".into()),
        ("a short id twice", "UPDATE items SET id = (SELECT id FROM items WHERE number = 1) WHERE number = 2".into()),
        ("a long id twice", "UPDATE items SET long_id = (SELECT long_id FROM items WHERE number = 1) WHERE number = 2".into()),
        ("an item without a title", format!("{item} ('a', 'a', 'task', 'open', 1, '', 1, 1, NULL)")),
        ("a priority that is no number", format!("{item} ('a', 'a', 'task', 'open', 'high', 't', 1, 1, NULL)")),
        ("an item in no project", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 9, NULL, NULL)")),
        ("an item in one that is not there", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 1, 99, NULL)")),
        ("an item in one of another project", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 2, 1, NULL)")),
        ("an item in itself", "UPDATE items SET place = number WHERE number = 1".into()),
        ("an item held by nobody known", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 1, 1, 9)")),
        ("a text of nothing", "INSERT INTO fields VALUES (99, 'design', 'd')".into()),
        ("an empty text", "INSERT INTO fields VALUES (1, 'design', '')".into()),
        ("a text twice", "INSERT INTO fields VALUES (1, 'purpose', 'p')".into()),
        ("a need of nothing", "INSERT INTO needs VALUES (99, 1)".into()),
        ("a need for nothing", "INSERT INTO needs VALUES (1, 99)".into()),
        ("a need for itself", "INSERT INTO needs VALUES (1, 1)".into()),
        ("a need twice", "INSERT INTO needs VALUES (2, 4)".into()),
        ("a memory of nothing", "INSERT INTO memories (memory) VALUES ('x')".into()),
        ("a memory of two", "INSERT INTO memories (item, project, memory) VALUES (1, 1, 'x')".into()),
        ("a memory of no item", "INSERT INTO memories (item, memory) VALUES (99, 'x')".into()),
        ("a memory of no project", "INSERT INTO memories (project, memory) VALUES (99, 'x')".into()),
        ("a memory without an id", "INSERT INTO memories (item, memory) VALUES (1, '')".into()),
        ("a memory of an item twice", "INSERT INTO memories (item, memory) VALUES (1, 'm')".into()),
        ("a memory of a project twice", "INSERT INTO memories (project, memory) VALUES (1, 'n')".into()),
        ("a comment on nothing", format!("{comment} (1, 1, 99, 't', 0, NULL)")),
        ("a comment by nobody", format!("{comment} (1, 99, 3, 't', 0, NULL)")),
        ("an empty comment", format!("{comment} (1, 1, 3, '', 0, NULL)")),
        ("half a question", format!("{comment} (1, 1, 3, 't', 2, NULL)")),
        ("an answer to nothing", format!("{comment} (1, 1, 3, 't', 0, 99)")),
        ("an answer to a question about another item", format!("{comment} (1, 1, 3, 't', 0, 1)")),
        ("an answer to itself", "UPDATE comments SET answers = number WHERE number = 1".into()),
        ("a change of nothing", format!("{history} (1, 'title', 1, NULL, NULL)")),
        ("a change in no project", format!("{history} (1, 'title', 1, 9, NULL)")),
        ("a change of an item of another project", format!("{history} (1, 'title', 1, 2, 1)")),
        ("a change by nobody", format!("{history} (1, 'title', 99, 1, 1)")),
        ("the end of an author", "DELETE FROM authors WHERE number = 1".into()),
        ("the end of a project", "DELETE FROM projects WHERE number = 1".into()),
        ("the end of an item", "DELETE FROM items WHERE number = 1".into()),
        ("the end of a question", "DELETE FROM comments WHERE number = 1".into()),
    ] {
        let told = run(&db.conn, &sql, []).err().map(|e| e.to_string());
        let told = told.unwrap_or_else(|| panic!("{what} was let in: {sql}"));
        let by_the_tables = told.contains("constraint failed") || told.contains("cannot store");
        assert!(by_the_tables, "{what}: {told}");
    }
    assert_eq!(db.export().unwrap().tables, before);
}

/// A path for a store of its own.
fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("pensum-{name}-{}.db", super::now_ms()))
}

#[test]
fn the_connections_are_set_as_they_should_be() {
    let config = Arc::new(Config::default());
    let path = path("settings");
    let writer = Database::open(&path, config.clone()).unwrap();
    let reader = Database::open_to_read(&path, config).unwrap();
    let text = |db: &Database, setting: &str| -> String {
        let sql = format!("SELECT CAST({setting} AS TEXT) FROM pragma_{setting}");
        db.conn.query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!(text(&writer, "journal_mode"), "wal");
    assert_eq!(text(&writer, "synchronous"), "2");
    assert_eq!(text(&writer, "foreign_keys"), "1");
    assert_eq!(text(&reader, "journal_mode"), "wal");
    let told = run(&reader.conn, "DELETE FROM needs", []).unwrap_err();
    assert!(told.to_string().contains("readonly"), "{told}");
    let built: Vec<String> =
        rows(&writer.conn, "PRAGMA compile_options", [], |row| row.get(0)).unwrap();
    assert!(
        !built
            .iter()
            .any(|option| option == "ENABLE_MEMORY_MANAGEMENT"),
        "{built:?}"
    );
}

/// Counts for far longer than any test runs.
fn count_long(db: &Database) -> anyhow::Result<i64> {
    let sql = "WITH RECURSIVE numbers(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM numbers WHERE n < 1000000000)
        SELECT COUNT(*) FROM numbers";
    Ok(db.conn.query_row(sql, [], |row| row.get(0))?)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_ends_when_nobody_waits_for_it() {
    let store = Store::open(&path("gone"), &Arc::new(Config::default())).unwrap();
    // More than there are connections, so that some have not begun when their askers go.
    let connections = std::thread::available_parallelism().unwrap().get();
    let mut asked = tokio::task::JoinSet::new();
    for _ in 0..connections + 4 {
        let store = store.clone();
        asked.spawn(async move { store.ask(count_long).await });
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    asked.shutdown().await;
    let answer = tokio::time::timeout(Duration::from_secs(5), store.ask(|db| db.projects())).await;
    assert!(
        answer
            .expect("the connections are free again")
            .unwrap()
            .is_empty()
    );
}
