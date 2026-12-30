//! The tables themselves: that every question finds what it needs by an index, that wrong data is refused, and that
//! the connections are set as they should be.

use super::{Database, rows, run};
use crate::config::Config;
use crate::store::Store;
use crate::tools;
use crate::types::{Author, Item};
use rusqlite::ffi;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::sync::Arc;
use std::time::Duration;

/// Every index of the tables, with one of the questions it is there for. An index that is not here is one too many; one
/// that no question uses is as good as taken away.
const INDEXES: [&str; 18] = [
    "sqlite_autoindex_authors_1", // the number of who makes a change; all of a conversation
    "sqlite_autoindex_projects_1", // a project by its name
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
    "comments_author",            // what somebody spoke in
    "history_item",               // the changes of an item; the reason of its state
    "history_author",             // what an author made
];

fn agent() -> Author {
    Author::Agent {
        runner: "r".into(),
        model: "m".into(),
        conversation: "c".into(),
    }
}

fn ask(db: &Database, tool: &str, args: Value) -> String {
    let caller = tools::Caller {
        author: Ok(agent()),
        project: None,
    };
    let answer = tools::run(db, &caller, tool, &args);
    answer.unwrap_or_else(|e| panic!("{tool}({args}) was refused: {e}"))
}

/// The newest item.
fn newest(db: &Database) -> Item {
    let number = db
        .conn
        .query_row("SELECT MAX(number) FROM items", [], |row| row.get(0));
    db.item(number.unwrap()).unwrap()
}

/// A store with something in it, after every tool was called in every way that asks something else. One question is
/// left out, because it has to look at everything: a part of an id that is none.
pub(super) fn asked() -> Database {
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let db = Database::open_in_memory(Arc::new(Config::default())).unwrap();
    ask(
        &db,
        "add",
        json!({ "kind": "project", "title": "Alpha", "memories": ["m"] }),
    );
    let add = |args: Value| {
        ask(&db, "add", args);
        newest(&db).id
    };
    let epic = |title: &str| {
        add(
            json!({ "kind": "epic", "title": title, "belongs_to": "Alpha", "purpose": "p",
            "memories": ["m"] }),
        )
    };
    let (first, second, third) = (epic("first"), epic("second"), epic("third"));
    let task = |title: &str| {
        add(
            json!({ "kind": "task", "title": title, "priority": 2, "belongs_to": first, "description": "d",
            "acceptance": "a", "makes_possible": [second] }),
        )
    };
    let (one, other) = (task("one"), task("other"));
    let change = |args: Value| ask(&db, "change", args);
    change(json!({ "id": other, "depends_on": [one] }));
    ask(&db, "next", json!({}));
    ask(&db, "comment", json!({ "id": one, "text": "why?" }));
    ask(&db, "claim", json!({ "id": one }));
    ask(&db, "next", json!({}));
    ask(&db, "claim", json!({ "id": one, "give_back": "not yet" }));
    ask(&db, "comment", json!({ "id": one, "text": "green" }));
    change(json!({ "id": one, "old": "green", "new": "blue" }));
    change(json!({ "id": one, "remove": ["c-3"] }));
    change(
        json!({ "id": one, "old": "one", "new": "new", "priority": 1, "belongs_to": third, "reason": "why", "memories": ["n"] }),
    );
    change(json!({ "id": one, "old": "a", "new": "b", "remove": ["n"], "belongs_to": first }));
    ask(
        &db,
        "complete",
        json!({ "id": one, "implementation": "i", "commits": [hash] }),
    );
    change(json!({ "id": other, "remove": [one] }));
    ask(&db, "close", json!({ "id": other, "reason": "why" }));
    change(json!({ "id": other, "state": "open" }));
    change(json!({ "id": "Alpha", "title": "Beta", "memories": ["n"] }));
    change(json!({ "id": "Beta", "remove": ["m", "n"] }));
    change(json!({ "id": "Beta", "memories": ["n"] }));
    ask(&db, "read", json!({ "id": "Beta" }));
    ask(&db, "read", json!({ "id": one, "old_texts": true }));
    ask(&db, "read", json!({ "id": db.find(&one).unwrap().long_id }));
    for more in [
        json!({}),
        json!({ "state": ["open"] }),
        json!({ "state": ["open", "claimed"], "kind": ["task"] }),
        json!({ "state": ["open"], "kind": ["task", "bug"] }),
        json!({ "memory": ["m"] }),
        json!({ "memory": ["m", "n"], "project": "Beta", "state": ["open"] }),
        json!({ "questions": ["why", "new"], "state": ["completed"] }),
    ] {
        ask(&db, "find", more);
    }
    // What the server asks beside the tools, for the vectors.
    let newest = db.newest().unwrap();
    for item in db.unread(2).unwrap() {
        db.keep_vector(&item, &vec![1.0; 8]).unwrap();
    }
    db.nearest(newest, &[(0.5, 1), (0.4, 2)], 1).unwrap();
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
            // The names that stand for lists the statement makes itself, and the tables that stay small.
            let small = [
                "above", "below", "later", "own", "waited", "waiting", "authors", "projects",
                "unread",
            ];
            // An author may have made any number of changes, an item has few.
            let by_author = step.contains("history_author");
            assert!(!(by_author && sql.contains("h.item = ")), "{step}: {sql}");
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

/// How many steps SQLite took for all statements the connection keeps prepared, since this was last asked.
fn steps(db: &Database) -> i64 {
    let mut steps = 0;
    // SAFETY: as in `kept`.
    unsafe {
        let connection = db.conn.handle();
        let mut statement = ffi::sqlite3_next_stmt(connection, std::ptr::null_mut());
        while !statement.is_null() {
            let taken = ffi::sqlite3_stmt_status(statement, ffi::SQLITE_STMTSTATUS_VM_STEP, 1);
            steps += i64::from(taken);
            statement = ffi::sqlite3_next_stmt(connection, statement);
        }
    }
    steps
}

/// What is done with one item costs the same however many others there are.
#[test]
fn one_item_does_not_cost_more_among_many() {
    let taken = |others: i64| -> Vec<(&str, i64)> {
        let db = asked();
        let sql = "WITH RECURSIVE numbers(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM numbers WHERE n < ?1)
            INSERT INTO items (id, long_id, project, kind, title, state)
            SELECT 'other-' || n, 'long-' || n, 1, 'epic', 'other', 'open' FROM numbers";
        run(&db.conn, sql, [others]).unwrap();
        let id = db.item(4).unwrap().id;
        ask(&db, "change", json!({ "id": id, "state": "open" }));
        let calls = [
            ("read", json!({ "id": id })),
            ("change", json!({ "id": id, "old": "new", "new": "newer" })),
            ("comment", json!({ "id": id, "text": "so" })),
            ("change", json!({ "id": id, "old": "so", "new": "thus" })),
            ("change", json!({ "id": id, "remove": ["c-4"] })),
            ("claim", json!({ "id": id })),
            (
                "complete",
                json!({ "id": id, "implementation": "i", "commits": ["0123456789abcdef0123456789abcdef01234567"] }),
            ),
        ];
        steps(&db);
        let calls = calls.into_iter().map(|(tool, args)| {
            ask(&db, tool, args);
            (tool, steps(&db))
        });
        calls.collect()
    };
    let more: Vec<String> = taken(10)
        .into_iter()
        .zip(taken(5000))
        .filter(|((_, few), (_, many))| *many >= few + 500)
        .map(|((tool, few), (_, many))| format!("{tool}: {few} steps among 10, {many} among 5000"))
        .collect();
    assert_eq!(more, Vec::<String>::new());
}

#[test]
fn the_tables_refuse_what_cannot_be() {
    let db = asked();
    run(
        &db.conn,
        "INSERT INTO projects (number, name) VALUES (2, 'Other')",
        [],
    )
    .unwrap();
    let before = db.export().unwrap().tables;
    let item = "INSERT INTO items (id, long_id, kind, state, priority, title, project, place, holder) VALUES";
    let author = "INSERT INTO authors (person, runner, model, conversation) VALUES";
    let comment = "INSERT INTO comments (at, author, item, text) VALUES";
    let history = "INSERT INTO history (at, what, author, project, item) VALUES";
    for (what, sql) in [
        ("an author without a name", format!("{author} ('', '', '', '')")),
        ("an agent without a conversation", format!("{author} ('', 'r', 'm', '')")),
        ("a person that is an agent", format!("{author} ('Kim', 'r', 'm', 'c')")),
        ("an author twice", format!("{author} ('', 'r', 'm', 'c')")),
        ("a project without a name", "INSERT INTO projects (name) VALUES ('')".into()),
        ("a name twice", "INSERT INTO projects (name) VALUES ('Beta')".into()),
        ("a short id twice", "UPDATE items SET id = (SELECT id FROM items WHERE number = 1) WHERE number = 2".into()),
        ("a long id twice", "UPDATE items SET long_id = (SELECT long_id FROM items WHERE number = 1) WHERE number = 2".into()),
        ("an item without a title", format!("{item} ('a', 'a', 'task', 'open', 1, '', 1, 1, NULL)")),
        ("a priority that is no number", format!("{item} ('a', 'a', 'task', 'open', 'high', 't', 1, 1, NULL)")),
        ("an item in no project", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 9, NULL, NULL)")),
        ("an item in one that is not there", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 1, 99, NULL)")),
        ("an item in one of another project", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 2, 1, NULL)")),
        ("an item in itself", "UPDATE items SET place = number WHERE number = 1".into()),
        ("an item held by nobody known", format!("{item} ('a', 'a', 'task', 'open', 1, 't', 1, 1, 9)")),
        ("a text of nothing", "INSERT INTO fields VALUES (99, 'purpose', 'd')".into()),
        ("an empty text", "INSERT INTO fields VALUES (1, 'description', '')".into()),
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
        ("a comment on nothing", format!("{comment} (1, 1, 99, 't')")),
        ("a comment by nobody", format!("{comment} (1, 99, 3, 't')")),
        ("an empty comment", format!("{comment} (1, 1, 3, '')")),
        ("a change of nothing", format!("{history} (1, 'title', 1, NULL, NULL)")),
        ("a change in no project", format!("{history} (1, 'title', 1, 9, NULL)")),
        ("a change of an item of another project", format!("{history} (1, 'title', 1, 2, 1)")),
        ("a change by nobody", format!("{history} (1, 'title', 99, 1, 1)")),
        ("the end of an author", "DELETE FROM authors WHERE number = 1".into()),
        ("the end of a project", "DELETE FROM projects WHERE number = 1".into()),
        ("the end of an item", "DELETE FROM items WHERE number = 1".into()),
    ] {
        let told = run(&db.conn, &sql, []).err().map(|e| e.to_string());
        let told = told.unwrap_or_else(|| panic!("{what} was let in: {sql}"));
        let by_the_tables = told.contains("constraint failed") || told.contains("cannot store");
        assert!(by_the_tables, "{what}: {told}");
    }
    assert_eq!(db.export().unwrap().tables, before);
}

/// A path for a store of its own.
pub(super) fn path(name: &str) -> std::path::PathBuf {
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

#[test]
fn a_store_from_before_the_first_use_and_an_export_of_another_version_are_refused() {
    let config = Arc::new(Config::default());
    let path = path("version");
    let store = Database::open(&path, config.clone()).unwrap();
    store.create_project(&agent(), "Alpha", &[]).unwrap();
    let mut export = store.export().unwrap();
    let older = super::moves::NOW.first - 1;
    run(&store.conn, &format!("PRAGMA user_version = {older}"), []).unwrap();
    drop(store);
    let told = Database::open(&path, config.clone()).err().unwrap();
    assert!(
        told.to_string()
            .contains(&format!("tables of version {older}")),
        "{told}"
    );
    let conn = rusqlite::Connection::open(&path).unwrap();
    let left: (i64, i64) = conn
        .query_row(
            "SELECT (SELECT user_version FROM pragma_user_version), (SELECT COUNT(*) FROM projects)",
            [],
            super::pair,
        )
        .unwrap();
    assert_eq!(left, (older, 1));

    export.schema_version = older;
    let empty = Database::open_in_memory(config).unwrap();
    assert!(empty.import(&export).is_err());
    assert!(empty.projects().unwrap().is_empty());
}
