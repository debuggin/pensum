//! The tools that only read: next, read and find.

use super::{Caller, get_number, get_string, get_strings, require_string, show};
use crate::db::{Database, ListQuery, ProjectView};
use crate::meaning::Near;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

/// How much work next shows unless more is asked for.
const WORK: usize = 10;
/// How much of the caller's own it shows.
const OWN: usize = 5;
/// How many answers find gives to each question, and how many items without one.
const ANSWERS: usize = 5;
const LISTED: usize = 20;
/// How many items add names that are near the new one.
const NEAREST: usize = 3;

fn limit(args: &Value, usual: usize) -> usize {
    get_number(args, "limit").map_or(usual, |limit| limit.max(1) as usize)
}

pub fn next(db: &Database, caller: &Caller, args: &Value) -> Result<String> {
    let project = db.meant(get_string(args, "project"), caller.project.as_deref())?;
    let mut answer = Vec::new();
    if let Ok(author) = &caller.author {
        let mine = db.mine(author)?;
        if !mine.is_empty() {
            answer.push("Yours:".to_string());
            for lying in mine.iter().take(OWN) {
                let head = show::head(&lying.item, db.urgency(&lying.item)?.priority);
                answer.push(format!("{head} | {}", lying.why));
            }
            if mine.len() > OWN {
                answer.push(format!("and {} more", mine.len() - OWN));
            }
            answer.push(String::new());
        }
    }
    let starts = db.next(&project, limit(args, WORK))?;
    if starts.total == 0 {
        answer.push(format!("Nothing in {project} can start now."));
        let query = ListQuery {
            project: Some(project),
            states: db.config().states.unfinished(),
            kinds: db.config().work_kinds(),
            ..Default::default()
        };
        let waiting = db.list(&query, 0)?.total;
        if waiting > 0 {
            answer.push(format!(
                "Claimed, or waiting for something: {}; find shows them.",
                show::count(waiting)
            ));
        }
        return Ok(answer.join("\n"));
    }
    answer.push(format!(
        "What can start in {project}, the most urgent first:"
    ));
    let mut level = None;
    for start in &starts.items {
        let priority = start.listed.urgency.priority;
        if level != Some(priority) {
            let why = db.config().priorities.get(&priority);
            let why = why.map(String::as_str).unwrap_or_default();
            answer.push(format!("P{priority}. {why}:"));
            level = Some(priority);
        }
        answer.push(show::start(db, start)?);
    }
    if starts.total > starts.items.len() {
        answer.push(format!("and {} more", starts.total - starts.items.len()));
    }
    answer.push("claim takes one and shows all there is to know about it.".to_string());
    Ok(answer.join("\n"))
}

pub fn read(db: &Database, caller: &Caller, args: &Value) -> Result<String> {
    let id = require_string(args, "id")?;
    if let Some(project) = db
        .projects()?
        .into_iter()
        .find(|project| project.name == id)
    {
        return show::project(db, &project);
    }
    let old_texts = args["old_texts"] == true;
    show::brief(db, &db.find(&id)?, caller.author.as_ref().ok(), old_texts)
}

/// `near` has for each question how near the items lie to it.
pub fn find(db: &Database, caller: &Caller, args: &Value, near: &[Near]) -> Result<String> {
    let given = get_string(args, "project");
    let memories = get_strings(args, "memory");
    // What rests on a memory is asked for when that one was replaced, wherever it is.
    let everywhere = !memories.is_empty() && given.is_none();
    let project = if everywhere {
        None
    } else {
        Some(db.meant(given, caller.project.as_deref())?)
    };
    let query = ListQuery {
        project: project.clone(),
        kinds: get_strings(args, "kind"),
        states: get_strings(args, "state"),
        memories: memories.clone(),
    };
    let questions = get_strings(args, "questions");
    let mut answer = Vec::new();
    // What a project names holds for all in it, so that is told before the items that name it themselves.
    if !memories.is_empty() {
        let within = |one: &ProjectView| project.as_ref().is_none_or(|name| *name == one.name);
        for one in db.projects()?.into_iter().filter(within) {
            let named = memories
                .iter()
                .filter(|memory| one.memories.contains(memory));
            answer.extend(named.map(|memory| {
                format!(
                    "The project {0} itself rests on {memory}, and so does all in it. If another took its place: \
                     change(id=\"{0}\", memories=[\"<the new one>\"], remove=[\"{memory}\"])",
                    one.name
                )
            }));
        }
    }
    if questions.is_empty() {
        let found = db.list(&query, limit(args, LISTED))?;
        answer.push(format!("{}, the newest first:", show::count(found.total)));
        for listed in &found.items {
            answer.push(show::listed(db, listed)?);
        }
        if found.total > found.items.len() {
            answer.push(format!("and {} more", found.total - found.items.len()));
        }
    }
    let mut told: HashMap<i64, usize> = HashMap::new();
    for (at, question) in questions.iter().enumerate() {
        let number = at + 1;
        answer.push(format!("## {number}. {question}"));
        let (items, texts): (Vec<i64>, Vec<_>) = db
            .search(
                question,
                near.get(at).map_or(&[], Vec::as_slice),
                &query,
                limit(args, ANSWERS),
            )?
            .into_iter()
            .map(|found| (found.item.number, found.text))
            .unzip();
        if items.is_empty() {
            answer.push(
                "nothing is like this among what was asked for; ask in other words before you take it for missing"
                    .to_string(),
            );
        }
        for (listed, text) in db.listed(&items)?.iter().zip(texts) {
            let line = show::listed(db, listed)?;
            let first = *told.entry(listed.item.number).or_insert(number);
            if first < number {
                answer.push(format!("{} | see {first}", listed.item.id));
            } else {
                let text: Vec<&str> = text.split_whitespace().collect();
                let text = text.join(" ");
                // The title is there already.
                answer.push(if listed.item.title.contains(text.trim_matches('.')) {
                    line
                } else {
                    format!("{line} | {text}")
                });
            }
        }
    }
    Ok(answer.join("\n"))
}

/// The items nearest to one that was just made, without what the same caller made, which it knows. Whether one of them is
/// the same no number tells, so they are always named.
pub fn nearest(db: &Database, caller: &Caller, item: i64, near: &[(f32, i64)]) -> Result<String> {
    let nearest = db.nearest(item, near, caller.author.as_ref().ok(), NEAREST)?;
    if nearest.is_empty() {
        return Ok(String::new());
    }
    let mut lines = vec![
        "\nNearest to it of what others made; if one of them is the same, put into that what it lacks and close yours:"
            .to_string(),
    ];
    for listed in db.listed(&nearest)? {
        lines.push(show::listed(db, &listed)?);
    }
    Ok(lines.join("\n"))
}
