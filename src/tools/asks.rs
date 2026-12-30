//! The tools that only read: next, read and find.

use super::{Caller, get_number, get_string, get_strings, require_string, show};
use crate::db::{Database, ListQuery, ProjectView};
use crate::error::ToolError;
use crate::meaning::Near;
use crate::types::Author;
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
/// How many items of any state add names that are near the new one.
const NEAREST: usize = 3;

fn limit(args: &Value, usual: usize) -> usize {
    get_number(args, "limit").map_or(usual, |limit| limit.max(1) as usize)
}

/// The project that is meant; when none is named, it is told in the words of the program that asks where to set it.
fn meant(db: &Database, caller: &Caller, named: Option<String>) -> Result<String> {
    let runner = match &caller.author {
        Ok(Author::Agent { runner, .. }) => runner.as_str(),
        _ => "",
    };
    let set = match runner {
        "codex" => {
            "Or set it once, in the .codex/config.toml of the project's folder, as Project = \"<its name>\" below \
             [mcp_servers.pensum.http_headers]"
        }
        "antigravity" => {
            "Antigravity has no file to set it in for one folder, so each call names it"
        }
        "claude-code" => {
            "Or set it once, as the header Project of the pensum entry in the .mcp.json of the project's folder"
        }
        _ => {
            "Or set it once, for Claude Code as the header Project of the pensum entry in the .mcp.json of the project's \
             folder"
        }
    };
    db.meant(named, caller.project.as_deref(), set)
}

pub fn next(db: &Database, caller: &Caller, args: &Value) -> Result<String> {
    let named = get_string(args, "project");
    let nobody_named_one = named.is_none() && caller.project.is_none();
    let project = meant(db, caller, named);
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
    // Only the list of work that can start needs a project.
    let project = match project {
        Err(e) if nobody_named_one && e.is::<ToolError>() => {
            answer.push(e.to_string());
            return Ok(answer.join("\n"));
        }
        project => project?,
    };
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
        if let Some(priority) = priority.filter(|priority| level != Some(*priority)) {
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
    if let Some(project) = db.project_named(&id)? {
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
        Some(meant(db, caller, given)?)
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
        answer.push(match found.total {
            0 => "No item fits what was asked for.".to_string(),
            total => format!("{}, the newest first:", show::count(total)),
        });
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

/// Shows the item nearest to one that was just made, and how one of the two is left when they are the same. That no number
/// tells for sure, but who sees the text of the other judges it well. So the nearest is always shown.
pub fn nearest(db: &Database, item: i64, near: &[(f32, i64)]) -> Result<String> {
    let found = db.nearest(item, near, NEAREST)?;
    let mut lines = Vec::new();
    if let Some(first) = found.unfinished {
        let both = db.listed(&[first, item])?;
        let [old, new] = &both[..] else {
            anyhow::bail!("an item is gone");
        };
        let (old_id, new_id) = (&old.item.id, &new.item.id);
        let sure = if found.stands_out {
            "have probably"
        } else {
            "may have"
        };
        lines.push(format!(
            "\nYou {sure} made a duplicate of {old_id}, which says:"
        ));
        lines.push(show::shortly(db, old)?);
        // Only then would closing the new one lose something about the priority.
        let urgent = match (new.item.priority, old.item.priority) {
            (Some(new), Some(old)) if new < old => {
                format!(
                    "; it is P{old} and yours P{new}, so also priority={new} if that is right for both"
                )
            }
            _ => String::new(),
        };
        // What organises others has a purpose and no work or priority of its own, so other words are true of it.
        let config = db.config();
        lines.push(if config.kind(&new.item.kind)?.organises() {
            let place = &config.links.place.name;
            format!(
                "\nIt is one when both are for the same purpose; also when yours is wider or tells it from another side. \
                 One that is for a part of the other's purpose is another: change(id=\"{new_id}\", {place}=\"{old_id}\") \
                 puts it there. If it is one, leave one of the two, now:\n\
                 1. change(id=\"{old_id}\", ...) puts into it what only yours says, and widens its title where it is too \
                 narrow.\n\
                 2. close(id=\"{new_id}\", reason=\"the same as {old_id}\")\n\
                 Two for one purpose split what belongs together, and nobody finds all of it in either."
            )
        } else {
            format!(
            "\nIt is one when one cure, or one piece of work, would settle both; also when yours is wider, more urgent, or \
             tells it from another side. Two different things that go wrong in the same place are two. If it is one, leave \
             one of the two, now:\n\
             1. change(id=\"{old_id}\", ...) puts into it what only yours says, and widens its title where it is too narrow{urgent}.\n\
             2. close(id=\"{new_id}\", reason=\"the same as {old_id}\")\n\
             A comment on each leaves two, and two agents do the work. A cause that nobody knows yet is looked for in the \
             one item. What may remain when it is done becomes an item when somebody finds it.\n\
             Yours stays only if it is known already that it needs a cure of its own; that it might is no reason for two."
        )
        });
    }
    let others = found.all.into_iter();
    let others: Vec<i64> = others.filter(|o| Some(*o) != found.unfinished).collect();
    if !others.is_empty() {
        lines.push("\nAlso near to it:".to_string());
        for listed in db.listed(&others)? {
            lines.push(show::listed(db, &listed)?);
        }
    }
    Ok(lines.iter().map(|line| format!("\n{line}")).collect())
}
