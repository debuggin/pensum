//! The way of a store to newer tables, with changes of tables made up for it.

use super::{NOW, Step, Tables};
use crate::config::Config;
use crate::db::tests::{asked, path};
use crate::db::{Database, Snapshot, rows};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Names the store on which a process of its own ends in the middle of the way, and after how many looks it ends.
const CUT_OFF_VAR: &str = "PENSUM_TEST_CUT_OFF";

/// How the process ends that is cut off.
const CUT_OFF: i32 = 9;

/// Two versions on: the items get a size, which is 3 only when the steps come in their order, and the runners of the
/// authors another name.
const STEPS: [Step; 2] = [
    Step {
        sql: "ALTER TABLE moved.items ADD COLUMN size INTEGER; UPDATE moved.items SET size = 1;",
        changes: &[],
    },
    Step {
        sql: "UPDATE moved.items SET size = size * 3; UPDATE moved.authors SET runner = 'at ' || runner WHERE runner <> '';",
        changes: &["authors.runner"],
    },
];

fn schema() -> String {
    let old = "    state TEXT NOT NULL,\n";
    assert!(NOW.schema.contains(old));
    let new = format!("{old}    size INTEGER NOT NULL CHECK (size > 0),\n");
    NOW.schema.replace(old, &new)
}

fn later<'a>(schema: &'a str, steps: &'a [Step]) -> Tables<'a> {
    Tables {
        schema,
        first: NOW.version(),
        steps,
    }
}

/// A store in a file, with something of everything in it.
fn store(name: &str) -> std::path::PathBuf {
    let path = path(name);
    let sql = "VACUUM INTO ?1";
    asked().conn.execute(sql, [path.to_str().unwrap()]).unwrap();
    path
}

fn open(path: &Path, tables: &Tables) -> Result<Database> {
    let conn = Connection::open(path)?;
    Database::open_with(conn, Arc::new(Config::default()), tables)
}

fn content(db: &Database) -> Snapshot {
    db.export().unwrap()
}

/// What a store with these rows holds after the two steps.
fn moved(before: &Snapshot) -> Value {
    let mut tables = before.tables.clone();
    for item in tables.get_mut("items").unwrap() {
        item.insert("size".into(), json!(3));
    }
    for author in tables.get_mut("authors").unwrap() {
        let runner = format!("at {}", author["runner"].as_str().unwrap());
        author.insert("runner".into(), json!(runner));
    }
    json!(tables)
}

/// The version and the tables as they were made.
fn made(db: &Database) -> (i64, Vec<String>) {
    let version = db
        .conn
        .query_row("PRAGMA user_version", [], |row| row.get(0));
    let sql =
        "SELECT type || ' ' || name || ' ' || COALESCE(sql, '') FROM sqlite_schema ORDER BY 1";
    let made = rows(&db.conn, sql, [], |row| row.get(0));
    (version.unwrap(), made.unwrap())
}

#[test]
fn a_store_in_use_comes_to_newer_tables_with_all_that_is_in_it() {
    let path = store("moves");
    let old = open(&path, &NOW).unwrap();
    let before = content(&old);
    assert!(before.counts().values().all(|rows| *rows > 0));
    drop(old);

    let schema = schema();
    let tables = later(&schema, &STEPS);
    let new = open(&path, &tables).unwrap();
    assert_eq!(json!(content(&new).tables), moved(&before));
    let fresh = Connection::open_in_memory().unwrap();
    let fresh = Database::open_with(fresh, Arc::new(Config::default()), &tables).unwrap();
    assert_eq!(made(&new), made(&fresh));
    // The words are found again, and wrong links are refused again.
    let found = new.search("why", &[], &Default::default(), 10).unwrap();
    assert!(!found.is_empty());
    let check = "INSERT INTO items_fts (items_fts, rank) VALUES ('integrity-check', 1)";
    new.conn.execute(check, []).unwrap();
    assert!(new.conn.execute("DELETE FROM projects", []).is_err());
    drop(new);

    // The next time it is simply opened, and what it was is beside it.
    let again = open(&path, &tables).unwrap();
    assert_eq!(json!(content(&again).tables), moved(&before));
    let copy = path.with_extension(format!("tables-{}.db", NOW.version()));
    let copy = open(&copy, &NOW).unwrap();
    assert_eq!(content(&copy).tables, before.tables);
    drop(again);

    // To the program before it, it is a newer one.
    let told = open(&path, &NOW).err().unwrap().to_string();
    assert!(told.contains("made by a newer program"), "{told}");
    let left = open(&path, &tables).unwrap();
    assert_eq!(json!(content(&left).tables), moved(&before));
}

#[test]
fn what_organises_others_loses_the_priority_it_was_given() {
    let path = path("own-priority");
    let now = "    priority INTEGER, --";
    assert!(NOW.schema.contains(now));
    let schema = NOW.schema.replace(now, "    priority INTEGER NOT NULL, --");
    let before = Tables {
        schema: &schema,
        first: NOW.first,
        steps: &NOW.steps[..1],
    };
    let old = open(&path, &before).unwrap();
    old.conn
        .execute_batch(
            "INSERT INTO projects VALUES (1, 'Alpha');
             INSERT INTO items VALUES (1, 'p-a', 'a', 1, NULL, 'epic', 'e', 'open', 0, NULL);
             INSERT INTO items VALUES (2, 'p-b', 'b', 1, 1, 'task', 't', 'open', 2, NULL);",
        )
        .unwrap();
    drop(old);
    let new = open(&path, &NOW).unwrap();
    let sql = "SELECT priority FROM items ORDER BY number";
    let left: Vec<Option<i64>> = rows(&new.conn, sql, [], |row| row.get(0)).unwrap();
    assert_eq!(left, [None, Some(2)]);
}

#[test]
fn a_step_that_would_lose_something_leaves_the_store_as_it_is() {
    let path = store("loses");
    let old = open(&path, &NOW).unwrap();
    let (before, tables) = (content(&old), made(&old));
    drop(old);
    let without = |column: &str| NOW.schema.replacen(column, "", 1);
    let with_size = schema();
    let same = NOW.schema.to_string();
    for (sql, schema, why) in [
        (
            "DELETE FROM moved.comments",
            &same,
            "'comments' has 0 rows and had 2",
        ),
        (
            "UPDATE moved.fields SET text = 'x' WHERE field = 'acceptance'",
            &same,
            "2 rows of 'fields' are not as they were",
        ),
        (
            "ALTER TABLE moved.history DROP COLUMN reason",
            &without("    reason TEXT,\n"),
            "the column 'reason' of 'history' would be lost",
        ),
        (
            "ALTER TABLE moved.comments RENAME TO remarks",
            &same,
            "no place for 'remarks'",
        ),
        ("", &without("    reason TEXT,\n"), "no column named reason"),
        ("", &with_size, "NOT NULL constraint failed: items.size"),
        ("no SQL", &same, "syntax error"),
    ] {
        let steps = [Step { sql, changes: &[] }];
        let told = open(&path, &later(schema, &steps)).err();
        let told = format!("{:#}", told.unwrap_or_else(|| panic!("{sql} went through")));
        assert!(told.contains(why), "{sql}: {told}");
        assert!(told.contains("the store stays with its tables"), "{told}");
        let left = open(&path, &NOW).unwrap();
        assert_eq!(content(&left).tables, before.tables, "{sql}");
        assert_eq!(made(&left), tables, "{sql}");
    }
    // A change that the settings do not go with is none either.
    let step = Step {
        sql: "UPDATE moved.items SET state = 'lost'",
        changes: &["items.state"],
    };
    let told = open(&path, &later(&same, &[step])).err().unwrap();
    assert!(format!("{told:#}").contains("the state 'lost'"), "{told:#}");
    let left = open(&path, &NOW).unwrap();
    assert_eq!(content(&left).tables, before.tables);
}

/// Opens the store with the later tables and calls `at` with the number of each look SQLite takes on the way.
fn open_and_look(path: &Path, mut at: impl FnMut(usize) + Send + 'static) {
    let conn = Connection::open(path).unwrap();
    let mut look = 0;
    let looks = move || {
        look += 1;
        at(look);
        false
    };
    conn.progress_handler(100, Some(looks));
    let schema = schema();
    let config = Arc::new(Config::default());
    Database::open_with(conn, config, &later(&schema, &STEPS)).unwrap();
}

#[test]
fn a_way_that_is_cut_off_leaves_the_old_store_or_the_new_one() {
    if let Ok(what) = std::env::var(CUT_OFF_VAR) {
        let (end, path) = what.split_once(' ').unwrap();
        let end: usize = end.parse().unwrap();
        open_and_look(Path::new(path), move |look| {
            if look == end {
                std::process::exit(CUT_OFF); // nothing is taken back or closed
            }
        });
        return;
    }

    let old = store("looks");
    let looks = Arc::new(AtomicUsize::new(0));
    let seen = looks.clone();
    open_and_look(&old, move |look| seen.store(look, Ordering::Relaxed));
    let looks = looks.load(Ordering::Relaxed);
    assert!(looks > 100, "{looks}");

    let whole = store("before");
    let before = content(&open(&whole, &NOW).unwrap());
    let schema = schema();
    let this = std::thread::current().name().unwrap().to_string();
    for part in 1..=20 {
        let path = path(&format!("cut-off-{part}"));
        std::fs::copy(&whole, &path).unwrap();
        let end = looks * part / 21;
        let ended = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &this])
            .env(CUT_OFF_VAR, format!("{end} {}", path.display()))
            .output()
            .unwrap();
        assert_eq!(ended.status.code(), Some(CUT_OFF), "{part}: {ended:?}");

        // The version says which of the two it is, and all of that one is there.
        let left = Connection::open(&path).unwrap();
        let (version, damage): (i64, String) = left
            .query_row("SELECT user_version, integrity_check FROM pragma_user_version, pragma_integrity_check", [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        drop(left);
        assert_eq!(damage, "ok", "{part}");
        if version == NOW.version() {
            let old = open(&path, &NOW).unwrap();
            assert_eq!(content(&old).tables, before.tables, "{part}");
        }
        // The next start ends what was cut off.
        let new = open(&path, &later(&schema, &STEPS)).unwrap();
        assert_eq!(json!(content(&new).tables), moved(&before), "{part}");
        assert!(
            !new.search("why", &[], &Default::default(), 10)
                .unwrap()
                .is_empty(),
            "{part}"
        );
    }
}
