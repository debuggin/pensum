//! The settings file: what is wrong in it stops the start, with the line and the reason.

use crate::common::Caller;
use pensum::config::Config;
use pensum::db::Database;
use serde_json::json;
use std::sync::Arc;

fn refused(text: &str) -> String {
    match Config::from_text(text) {
        Ok(_) => panic!("these settings were taken:\n{text}"),
        Err(e) => format!("{e:#}"),
    }
}

/// The built-in file with one text in place of another, and the line on which that stands.
fn changed(old: &str, new: &str) -> (String, String) {
    let built_in = include_str!("../../config/pensum.yaml");
    let at = built_in
        .find(old)
        .unwrap_or_else(|| panic!("the settings have no '{old}'"));
    let line = built_in[..at].lines().count() + usize::from(built_in[..at].ends_with('\n'));
    (built_in.replacen(old, new, 1), format!("line {line}"))
}

#[test]
fn the_built_in_settings_are_valid_as_a_file_of_ones_own() {
    Config::from_text(include_str!("../../config/pensum.yaml")).unwrap();
    Config::from_text("").unwrap();
    Config::from_text("# nothing but words\n").unwrap();
}

#[test]
fn what_is_wrong_is_refused_with_its_line_and_the_reason() {
    for (old, new, why) in [
        (
            "holds: [epic, task, bug, research]",
            "holds: [epic, chore]",
            "'chore', which is no kind",
        ),
        (
            "      acceptance: {",
            "      Acceptance: {",
            "'Acceptance' is no name",
        ),
        (
            "      acceptance: {",
            "      title: {",
            "every item has that already",
        ),
        ("      acceptance: {", "      commits: {", "duplicate"),
        (
            "instead_of: [design]",
            "instead_of: [defect]",
            "'defect', which is a field itself",
        ),
        (
            "order: { name: depends_on",
            "order: { name: acceptance",
            "something else already",
        ),
        (
            "name: belongs_to",
            "name: depends_on",
            "something else already",
        ),
        (
            "  held: claimed",
            "  held: taken",
            "'taken' is not in 'ways'",
        ),
        (
            "  dropped: closed",
            "  dropped: completed",
            "plays two parts",
        ),
        (
            "    closed: [open]",
            "    closed: [opened]",
            "'opened', which is no state",
        ),
        (
            "    claimed: [open, completed, closed]",
            "    claimed: [open, closed]",
            "no way leads from 'claimed' to 'completed'",
        ),
        (
            "needs: [defect,",
            "needs: [acceptance,",
            "asks a bug for 'acceptance'",
        ),
        (
            "    completed: [open]",
            "    completed: [closed]",
            "no way leads from 'completed' to 'open'",
        ),
        (
            "{ kinds: [epic], needs: [belongs_to]",
            "{ kinds: [epic], needs: [priority, belongs_to]",
            "asks an epic for 'priority'",
        ),
        (
            "needs: [symptom]",
            "needs: [holds]",
            "asks a bug for 'holds'",
        ),
        (
            "needs: [{ every: holds, in: [completed, closed] }, { some",
            "needs: [{ every: purpose, in: [completed, closed] }, { some",
            "asks an epic for the link 'purpose'",
        ),
        (
            "{ some: holds, in: [completed] }",
            "{ some: holds, in: [finished] }",
            "'finished' is no state",
        ),
        (
            "list: true, rule: commit_hash",
            "list: true, rule: short_hash",
            "short_hash",
        ),
        (
            "  epic:\n    help",
            "  project: { help: h, fields: {} }\n  epic:\n    help",
            "it is what holds all",
        ),
        (
            "- { state: closed, kinds: [epic",
            "- { state: closed, kinds: [chore",
            "'chore' is no kind",
        ),
        (
            "state: closed, kinds",
            "state: shut, kinds",
            "'shut' is no state",
        ),
    ] {
        let (text, line) = changed(old, new);
        let told = refused(&text);
        assert!(told.contains(why), "for '{new}': {told}");
        // The parser gives the line of a key it cannot take as the start of the section it stands in.
        if !["duplicate", "short_hash"].contains(&why) {
            assert!(
                told.contains(&format!("{line},")),
                "for '{new}' on {line}: {told}"
            );
        } else {
            assert!(told.contains("line "), "{told}");
        }
    }
}

#[test]
fn what_cannot_be_read_is_refused_with_its_line() {
    assert!(refused("listen: 127.0.0.1:8770\nkind: {}\n").contains("unknown field `kind`"));
    assert!(refused("listen: 127.0.0.1:8770\nkind: {}\n").contains("line 2"));
    assert!(refused("db_path: x\nlisten: here\n").contains("line 2"));
    assert!(refused("links:\n  order: { name: a, back: b }\n  place: { name: c, back: d }\n  other: { name: e, back: f }\n").contains("line 4"));
    assert!(refused("priorities:\n  0: a\n  high: b\n").contains("line "));
}

#[test]
fn a_section_that_does_not_go_with_a_built_in_one_is_refused() {
    let told = refused(
        "kinds:\n  epic: { help: h, holds: [job], fields: {} }\n  job: { help: h, fields: {} }\n",
    );
    assert!(
        told.contains("gates, built in and not in this file"),
        "{told}"
    );
}

const WITH_A_RISK: &str = "
gates: []
kinds:
  epic:
    help: Organises
    holds: [epic, task, bug]
    fields:
      purpose: { about: what, help: What it is for }
  task:
    help: Work
    fields:
      description: { about: what, help: What is to be done }
      implementation: { about: outcome, help: What was built }
      commits: { about: commits, list: true, help: The commits }
      risk: { about: risk, help: What can go wrong }
  bug:
    help: A fault
    fields:
      symptom: { about: what, help: What was seen }
      defect: { about: how, help: The cause }
      failing_before: { about: before, help: The failure }
      passing_after: { about: proof, help: The proof }
      commits: { about: commits, list: true, help: The commits }
";

#[test]
fn a_field_added_to_one_kind_in_the_file_is_there_for_that_kind_only() {
    let caller = Caller::with(WITH_A_RISK);
    caller.project("Alpha");
    let epic = caller.make("epic", "e", "Alpha");
    let task = caller.make_with("task", "t", &epic, json!({ "risk": "it may be late" }));
    assert_eq!(caller.get(&task)["risk"], "it may be late");
    assert_eq!(caller.titles(json!({ "questions": ["late"] })), ["t"]);
    let bug = caller.make("bug", "b", &epic);
    assert!(
        caller
            .refused("change", json!({ "id": bug, "risk": "x" }))
            .contains("There is no 'risk' in a bug")
    );
    assert!(caller.get(&bug).get("risk").is_none());
}

fn file(name: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{name}-{}.db", std::process::id()));
    for end in ["", "-wal", "-shm"] {
        let old = format!("{}{end}", path.display());
        if std::path::Path::new(&old).exists() {
            std::fs::remove_file(old).unwrap();
        }
    }
    path
}

fn opened(path: &std::path::Path, settings: &str) -> anyhow::Result<Caller> {
    Ok(Caller {
        db: Database::open(path, Arc::new(Config::from_text(settings).unwrap()))?,
        author: crate::common::agent("m", "c"),
    })
}

#[test]
fn a_store_goes_on_with_a_field_more_and_not_with_one_less_that_has_texts() {
    let path = file("fields");
    let task = {
        let caller = opened(&path, "gates: []").unwrap();
        caller.project("Alpha");
        let epic = caller.make("epic", "e", "Alpha");
        caller.make_with("task", "t", &epic, json!({ "description": "a kettle" }))
    };
    {
        let caller = opened(&path, WITH_A_RISK).unwrap();
        // The search table was made anew, with the old texts in it.
        assert_eq!(caller.titles(json!({ "questions": ["kettle"] })), ["t"]);
        caller.ok("change", json!({ "id": task, "risk": "steam" }));
    }
    let Err(e) = opened(&path, "gates: []") else {
        panic!("the store was opened without a field it has texts in");
    };
    assert!(
        format!("{e:#}").contains("texts in 'risk' of a task"),
        "{e:#}"
    );
}

#[test]
fn a_store_with_a_state_or_priority_the_settings_lack_is_refused() {
    let path = file("levels");
    {
        let caller = opened(&path, "gates: []").unwrap();
        caller.project("Alpha");
        let epic = caller.make("epic", "e", "Alpha");
        caller.make("task", "t", &epic);
    }
    let Err(e) = opened(&path, "priorities:\n  0: now\n  1: later\n") else {
        panic!("the store was opened without the priority 3");
    };
    assert!(format!("{e:#}").contains("priority 3"), "{e:#}");
}

#[test]
fn the_store_has_no_column_or_table_for_what_is_not_in_the_settings() {
    let schema = include_str!("../../src/db/schema.sql").to_lowercase();
    let code: String = schema
        .lines()
        .map(|l| l.split("--").next().unwrap_or_default())
        .collect();
    for gone in [
        "tag",
        "attachment",
        "worker",
        "claim",
        "deleted",
        "dep_type",
        "sequence",
        "mime",
        "estimate",
        "due",
        "assignee",
        "description",
        "created_at",
        "updated_at",
    ] {
        assert!(!code.contains(gone), "the tables still have '{gone}'");
    }
    let snapshot = Caller::new().db.export().unwrap();
    let tables: Vec<&String> = snapshot.tables.keys().collect();
    assert_eq!(
        tables,
        [
            "authors", "comments", "fields", "history", "items", "memories", "needs", "projects"
        ]
    );
}
