//! What the tools answer, as text that is short to read.

use crate::db::{ALL, Database, Direction, ListQuery, Listed, ProjectView, Start, Updated};
use crate::types::{Author, Item, Neighbour, ms_to_text};
use anyhow::Result;

/// How many items an answer names of what follows from a change.
const NAMED: usize = 10;

/// How many there are: "1 item", "2 items".
pub fn count(items: usize) -> String {
    format!("{items} item{}", if items == 1 { "" } else { "s" })
}

/// An item in one line: "p-2z25b task P1: Title".
pub fn head(item: &Item, priority: i64) -> String {
    format!("{} {} P{priority}: {}", item.id, item.kind, item.title)
}

fn neighbour(item: &Neighbour) -> String {
    format!("{} {}, {}: {}", item.id, item.kind, item.state, item.title)
}

/// An item in a list, whatever state it is in.
pub fn listed(db: &Database, listed: &Listed) -> Result<String> {
    let item = &listed.item;
    let mut line = format!(
        "{} {}, {}, P{}: {}",
        item.id, item.kind, item.state, listed.urgency.priority, item.title
    );
    if let Some(holder) = item.holder {
        line.push_str(&format!(
            " | {} by {}",
            item.state,
            holder_since(db, item, holder)?
        ));
    }
    if !listed.blocked_by.is_empty() {
        line.push_str(&format!(" | waits for {}", listed.blocked_by.join(", ")));
    }
    Ok(line)
}

/// So many characters of an item's texts tell whether another is the same.
const SHORTLY: usize = 1000;

/// An item in a list, with the beginning of its texts.
pub fn shortly(db: &Database, one: &Listed) -> Result<String> {
    let mut lines = vec![listed(db, one)?];
    for (field, text) in db.fields(&one.item)? {
        lines.push(format!("{field}: {text}"));
    }
    let text = lines.join("\n");
    Ok(match text.char_indices().nth(SHORTLY) {
        Some((end, _)) => format!("{} ... (read shows the rest)", &text[..end]),
        None => text,
    })
}

fn holder_since(db: &Database, item: &Item, holder: i64) -> Result<String> {
    let since = db
        .in_state_since(item.number)?
        .map(ms_to_text)
        .unwrap_or_default();
    Ok(format!("{} since {since}", db.author(holder)?))
}

/// An item in the list of what can start, below its priority, with what else puts it where it stands.
pub fn start(db: &Database, start: &Start) -> Result<String> {
    let item = &start.listed.item;
    let from = &start.listed.urgency.from;
    let mut why = Vec::new();
    if let Some(from) = from {
        why.push(format!("{from} waits for it: {}", db.find(from)?.title));
    }
    if let Some(stage) = &start.stage
        && from.as_ref() != Some(&stage.id)
    {
        why.push(format!("for {}: {}", stage.id, stage.title));
    }
    let mut line = format!("{} {}: {}", item.id, item.kind, item.title);
    if !why.is_empty() {
        line.push_str(&format!(" | {}", why.join("; ")));
    }
    Ok(line)
}

/// An item with everything that belongs to it.
pub fn brief(db: &Database, item: &Item, me: Option<&Author>, old_texts: bool) -> Result<String> {
    let config = db.config();
    let (order, place) = (&config.links.order, &config.links.place);
    let name = |author: &Author| match me {
        Some(me) if me.is_same(author) => "you".to_string(),
        _ => author.to_string(),
    };
    let urgency = db.urgency(item)?;
    let mut lines = vec![format!("{}, {}", head(item, urgency.priority), item.state)];
    if let Some(from) = &urgency.from {
        lines.push(format!(
            "priority: {} by itself, {} because {from} waits for it",
            item.priority, urgency.priority
        ));
    }
    if let Some(holder) = item.holder {
        let since = db
            .in_state_since(item.number)?
            .map(ms_to_text)
            .unwrap_or_default();
        lines.push(format!(
            "{} by {} since {since}",
            item.state,
            name(&db.author(holder)?)
        ));
    }
    if config.states.is_finished(&item.state)
        && let Some(reason) = db.reason_of_state(item.number)?
    {
        lines.push(format!("reason: {reason}"));
    }
    let above = db.walk(item.number, Direction::Above)?;
    let mut places: Vec<String> = above
        .iter()
        .map(|a| format!("{} {}", a.id, a.title))
        .collect();
    places.push(db.project_of(item.project)?.name);
    lines.push(format!("{}: {}", place.name, places.join(" < ")));
    for (name, direction) in [
        (&order.name, Direction::Before),
        (&order.back, Direction::After),
    ] {
        let linked = db.neighbours(item.number, direction)?;
        if !linked.is_empty() {
            lines.push(format!("{name}:"));
            lines.extend(linked.iter().map(|other| format!("- {}", neighbour(other))));
        }
    }
    let direct = db.neighbours(item.number, Direction::Before)?;
    let blockers = db.blockers_of(item)?.into_iter();
    let blockers: Vec<String> = blockers
        .filter(|id| direct.iter().all(|d| d.id != *id))
        .collect();
    if !blockers.is_empty() {
        lines.push(format!("what holds it waits for: {}", blockers.join(", ")));
    }
    let memories = db.memories(item)?;
    if !memories.is_empty() {
        lines.push("memories, to be read before anything is decided:".to_string());
        lines.extend(memories.iter().map(|memory| {
            if memory.from == item.id {
                format!("- {}", memory.memory)
            } else {
                format!("- {} (from {})", memory.memory, memory.from)
            }
        }));
    }
    for (field, text) in db.fields(item)? {
        lines.push(format!("\n{field}:\n{text}"));
    }
    if config.kind(&item.kind)?.organises() {
        lines.push(format!("\n{}:", place.back));
        let held = db.neighbours(item.number, Direction::Below)?;
        let (done, open): (Vec<_>, Vec<_>) = held
            .iter()
            .partition(|other| config.states.is_finished(&other.state));
        lines.extend(
            open.iter()
                .chain(&done)
                .map(|other| format!("- {}", neighbour(other))),
        );
        if held.is_empty() {
            lines.push("nothing yet".to_string());
        }
    }
    let comments = db.comments(item.number)?;
    if !comments.is_empty() {
        lines.push("\ncomments:".to_string());
        lines.extend(comments.iter().map(|comment| {
            format!(
                "- {} {}: {}",
                ms_to_text(comment.at),
                name(&comment.author),
                comment.text
            )
        }));
    }
    lines.push("\nhistory:".to_string());
    for event in db.history(item.number)? {
        let mut line = format!(
            "- {} {}: {}",
            ms_to_text(event.at),
            name(&event.author),
            event.what
        );
        let is_text = config.owners(&event.what).next().is_some();
        let parts = [("", &event.old), ("->", &event.new)];
        if is_text && old_texts {
            if let Some(old) = &event.old {
                line.push_str(&format!(" was:\n{old}"));
            }
        } else if !is_text {
            for (sign, part) in parts {
                line.extend(part.as_ref().map(|part| format!(" {sign}{part}")));
            }
        }
        line.extend(event.reason.map(|reason| format!(" ({reason})")));
        lines.push(line);
    }
    Ok(lines.join("\n"))
}

/// What is in a project: its unfinished items that hold others, each below the one it stands in.
pub fn project(db: &Database, project: &ProjectView) -> Result<String> {
    let mut lines = vec![format!(
        "{}, a project; not finished in it: {}",
        project.name,
        db.unfinished_in(&project.name)?
    )];
    if !project.memories.is_empty() {
        lines.push(format!(
            "memories that hold for all in it: {}",
            project.memories.join(", ")
        ));
    }
    let config = db.config();
    let query = ListQuery {
        project: Some(project.name.clone()),
        kinds: config.organising_kinds(),
        states: config.states.unfinished(),
        ..Default::default()
    };
    let holders = db.list(&query, ALL)?.items;
    let mut left: Vec<(usize, &Item)> = Vec::new();
    let known: Vec<i64> = holders.iter().map(|holder| holder.item.number).collect();
    let below = |place: Option<i64>| {
        let items = holders.iter().map(|holder| &holder.item);
        items.filter(move |item| item.place == place)
    };
    // One whose place is finished stands at the top here.
    let top = holders.iter().map(|holder| &holder.item);
    left.extend(
        top.filter(|i| i.place.is_none_or(|p| !known.contains(&p)))
            .map(|item| (0, item)),
    );
    if left.is_empty() {
        let all = ListQuery {
            project: Some(project.name.clone()),
            ..Default::default()
        };
        lines.push(match db.list(&all, 0)?.total {
            0 => "Nothing stands in it yet.".to_string(),
            total => format!(
                "What it holds is finished: {}; find shows them.",
                count(total)
            ),
        });
    }
    while let Some((depth, item)) = left.pop() {
        lines.push(format!(
            "{}- {}",
            "  ".repeat(depth),
            head(item, item.priority)
        ));
        left.extend(below(Some(item.number)).map(|item| (depth + 1, item)));
    }
    Ok(lines.join("\n"))
}

/// What followed from a change, for the answer to it.
pub fn followed(updated: &Updated) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(holder) = &updated.held_by {
        lines.push(if updated.item.holder.is_some() {
            format!("{holder} has claimed it and may be at work on it; a comment tells them why.")
        } else {
            format!("It was claimed by {holder}.")
        });
    }
    if !updated.waits_anyway.is_empty() {
        lines.push(format!(
            "{} holds it and so waits for it anyway; no link is needed.",
            updated.waits_anyway.join(", ")
        ));
    }
    let named = |what: &str, all: Vec<String>| {
        let more = all.len().saturating_sub(NAMED);
        let mut line = format!("{what}: {}", all[..all.len() - more].join("; "));
        if more > 0 {
            line.push_str(&format!("; and {more} more"));
        }
        line
    };
    for (what, items) in [
        ("Finished with it", &updated.finished_with_it),
        ("Open again with it", &updated.opened_with_it),
    ] {
        if !items.is_empty() {
            let items = items
                .iter()
                .map(|i| format!("{} {} ({})", i.id, i.title, i.state));
            lines.push(named(what, items.collect()));
        }
    }
    if !updated.can_start_now.is_empty() {
        let items = updated
            .can_start_now
            .iter()
            .map(|(id, title)| format!("{id} {title}"));
        lines.push(named("Can start now", items.collect()));
    }
    lines
}
