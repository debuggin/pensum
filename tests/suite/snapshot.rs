//! The whole store out into an export and into a new store.

use crate::common::{Caller, agent};
use pensum::db::Snapshot;
use pensum::types::Author;
use serde_json::{Value, json};

/// A store with something of everything.
fn full() -> Caller {
    let caller = Caller::new();
    caller.ok(
        "update_project",
        json!({ "project": "Alpha", "memories": ["m-project"] }),
    );
    let epic = caller.make_with(
        "epic",
        "e",
        "Alpha",
        json!({ "purpose": "p", "memories": ["m-epic"] }),
    );
    let kinds = caller.db.config().kinds.clone();
    for kind in ["task", "bug"] {
        let fields: serde_json::Map<String, Value> = kinds[kind]
            .fields
            .keys()
            .map(|field| (field.clone(), json!(format!("{field}-text"))))
            .collect();
        caller.make_with(kind, kind, &epic, Value::Object(fields));
    }
    let ids: Vec<Value> = caller.ok("list", json!({ "ready": true }))["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].clone())
        .collect();
    caller.ok("link", json!({ "id": ids[0], "depends_on": ids[1] }));
    caller.ok("claim", json!({ "id": ids[1] }));
    caller.ok(
        "comment",
        json!({ "id": ids[0], "text": "why?", "question": true }),
    );
    let kim = Author::Person {
        person: "Kim".into(),
    };
    caller
        .call_as(
            &kim,
            "comment",
            json!({ "id": ids[0], "text": "so", "answers": 1 }),
        )
        .unwrap();
    // An epic made later that holds an earlier one.
    let later = caller.make("epic", "later", "Alpha");
    caller.ok("update", json!({ "id": epic, "belongs_to": later }));
    caller
}

fn text(snapshot: &Snapshot) -> Value {
    json!(snapshot.tables)
}

fn empty() -> Caller {
    Caller::with("gates: []")
}

#[test]
fn an_export_fills_a_new_store_with_the_same() {
    let old = full();
    let snapshot = old.db.export().unwrap();
    let new = empty();
    new.db.import(&snapshot).unwrap();
    assert_eq!(text(&new.db.export().unwrap()), text(&snapshot));
    for item in old.ok("list", json!({}))["items"].as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        assert_eq!(new.get(id), old.get(id));
    }
    for query in ["purpose:p", "\"design-text\"", "why"] {
        let query = json!({ "query": query });
        assert_eq!(new.ok("search", query.clone()), old.ok("search", query));
    }
    // And work goes on in it.
    new.make("epic", "more", "Alpha");
}

#[test]
fn a_store_with_something_in_it_is_not_filled() {
    let snapshot = full().db.export().unwrap();
    let told = Caller::new().db.import(&snapshot).unwrap_err().to_string();
    assert!(told.contains("not empty"), "{told}");
}

/// Changes one value in the first row of a table for which `wanted` holds.
fn broken(table: &str, column: &str, value: Value, wanted: impl Fn(&Value) -> bool) -> String {
    let mut snapshot = full().db.export().unwrap();
    let rows = snapshot.tables.get_mut(table).unwrap();
    let row = rows.iter_mut().find(|row| wanted(&json!(row))).unwrap();
    row.insert(column.to_string(), value);
    let new = empty();
    let told = format!("{:#}", new.db.import(&snapshot).unwrap_err());
    assert!(
        new.db
            .export()
            .unwrap()
            .counts()
            .values()
            .all(|rows| *rows == 0),
        "something came in"
    );
    told
}

#[test]
fn an_export_that_breaks_a_rule_is_refused_whole() {
    let any = |_: &Value| true;
    let is_task = |row: &Value| row["kind"] == "task";
    let is_epic = |row: &Value| row["title"] == "later";
    for (told, why) in [
        (
            broken("items", "kind", json!("chore"), any),
            "'chore' is no kind",
        ),
        (
            broken("items", "state", json!("lost"), any),
            "the state 'lost'",
        ),
        (broken("items", "priority", json!(9), any), "priority 9"),
        (
            broken("items", "place", json!(999), is_task),
            "the place in row 2 of table 'items': FOREIGN KEY",
        ),
        (
            broken("needs", "needs", json!(999), any),
            "row 1 of table 'needs': FOREIGN KEY",
        ),
        (
            broken("items", "place", Value::Null, is_task),
            "cannot hold it",
        ),
        (
            broken("items", "place", json!(1), is_epic),
            "close a circle",
        ),
        (broken("fields", "field", json!("colour"), any), "'colour'"),
        (
            broken("needs", "colour", json!("red"), any),
            "no column 'colour'",
        ),
        (
            broken("authors", "model", json!(""), any),
            "CHECK constraint",
        ),
    ] {
        assert!(told.contains(why), "{told}");
    }
}

#[test]
fn an_export_goes_through_a_file() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("exports-{}", std::process::id()));
    let settings = format!("gates: []\nexport_dir: '{}'\n", folder.display());
    let old = Caller::with(&settings);
    old.ok("create_project", json!({ "name": "Alpha", "prefix": "al" }));
    old.make("epic", "e", "Alpha");
    let name = format!("n{}", pensum::db::now_ms());
    let rows = old.ok("export", json!({ "name": name }))["rows"].clone();
    assert_eq!(rows["items"], 1);
    assert!(
        old.refused("export", json!({ "name": name }))
            .contains("there already")
    );
    assert!(
        old.refused("export", json!({ "name": "../x" }))
            .contains("only letters")
    );
    let new = Caller::with(&settings);
    assert_eq!(new.ok("import", json!({ "name": name }))["rows"], rows);
    assert_eq!(new.titles(json!({})), ["e"]);
    assert!(
        new.refused("import", json!({ "name": "none" }))
            .contains("There is no")
    );
    let author = agent("m", "c");
    assert!(
        new.call_as(&author, "import", json!({ "name": name }))
            .unwrap_err()
            .contains("not empty")
    );
}
