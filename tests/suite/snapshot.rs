//! The whole store out into an export and into a new store.

use crate::common::{Caller, HASH};
use pensum::db::Snapshot;
use pensum::types::Author;
use serde_json::{Value, json};

/// A store with something of everything.
fn full() -> Caller {
    let caller = Caller::new();
    caller.ok(
        "change",
        json!({ "id": "Alpha", "memories": ["m-project"] }),
    );
    let epic = caller.make_with(
        "epic",
        "e",
        "Alpha",
        json!({ "purpose": "p", "memories": ["m-epic"] }),
    );
    let kinds = caller.db.config().kinds.clone();
    let ids = ["task", "bug", "research"].map(|kind| {
        let id = caller.make(kind, kind, &epic);
        for (field, definition) in &kinds[kind].fields {
            let text = if definition.list {
                json!([HASH])
            } else {
                json!(format!("{field}-text"))
            };
            caller.ok("change", json!({ "id": id, field.as_str(): text }));
        }
        id
    });
    caller.ok("change", json!({ "id": ids[0], "depends_on": [ids[1]] }));
    caller.ok("claim", json!({ "id": ids[1] }));
    let kim = Author::Person {
        person: "Kim".into(),
    };
    caller
        .call_as(&kim, "comment", json!({ "id": ids[0], "text": "why?" }))
        .unwrap();
    // An epic made later that holds an earlier one.
    let later = caller.make("epic", "later", "Alpha");
    caller.ok("change", json!({ "id": epic, "belongs_to": later }));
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
    for title in old.titles(json!({})) {
        let args = json!({ "questions": [title] });
        assert_eq!(new.ok("find", args.clone()), old.ok("find", args));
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
        (broken("items", "priority", json!(9), is_task), "priority 9"),
        (
            broken("items", "priority", Value::Null, is_task),
            "a task without a priority",
        ),
        (
            broken("items", "priority", json!(1), is_epic),
            "an epic of priority 1",
        ),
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
            broken("fields", "text", json!("abc1234"), |row| {
                row["field"] == "commits"
            }),
            "'abc1234' is not the full hash",
        ),
        (
            broken("needs", "colour", json!("red"), any),
            "no column 'colour'",
        ),
        (
            broken("authors", "conversation", json!(""), any),
            "CHECK constraint",
        ),
    ] {
        assert!(told.contains(why), "{told}");
    }
}
