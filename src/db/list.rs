//! Lists of items, and what can start.
//!
//! A list is found by numbers only, from the indexes. Only what is shown is then read whole.

use super::items::parse_item;
use super::{Conditions, Database, json_list, memories, rows};
use crate::types::{Item, Urgency};
use anyhow::Result;
use std::collections::HashMap;

/// The limit of a list that is shown whole.
pub const ALL: usize = i64::MAX as usize;

/// What is asked for; all of it holds together.
#[derive(Debug, Default)]
pub struct ListQuery {
    /// None: all projects.
    pub project: Option<String>,
    /// Any of these; empty for all.
    pub kinds: Vec<String>,
    pub states: Vec<String>,
    /// Only what names one of these memories itself; empty for all.
    pub memories: Vec<String>,
}

/// An item in a list.
#[derive(Debug, Clone)]
pub struct Listed {
    pub item: Item,
    pub urgency: Urgency,
    pub blocked_by: Vec<String>,
}

/// The part of a list that is shown, and how long the whole of it is.
#[derive(Debug)]
pub struct Page<T> {
    pub total: usize,
    pub items: Vec<T>,
}

/// Work that can start.
#[derive(Debug, Clone)]
pub struct Start {
    pub listed: Listed,
    /// The nearest stage that it serves.
    pub stage: Option<Item>,
}

impl Database {
    /// The items asked for, the newest first; `limit` cuts what is shown.
    pub fn list(&self, query: &ListQuery, limit: usize) -> Result<Page<Listed>> {
        let wanted = self.wanted(query)?;
        let sql = format!("SELECT COUNT(*) FROM items i WHERE TRUE{}", wanted.sql);
        let mut count = self.conn.prepare_cached(&sql)?;
        let total: i64 = count.query_row(wanted.values(), |row| row.get(0))?;
        let shown = self.numbers(&wanted, &format!("ORDER BY i.number DESC LIMIT {limit}"))?;
        Ok(Page {
            total: total as usize,
            items: self.listed(&shown)?,
        })
    }

    /// The conditions on the table `items i` that what is asked for sets.
    pub(super) fn wanted(&self, query: &ListQuery) -> Result<Conditions> {
        for memory in &query.memories {
            memories::check("memory", memory)?;
        }
        let mut wanted = Conditions::default();
        let project = query.project.as_ref();
        let project = project.map(|name| self.project(name)).transpose()?;
        // Few items name a memory, so that leads to them. Without one the newest are read in the order of an index
        // until there are enough. A plus before a column keeps its index out of the choice.
        let (of_project, state) = if query.memories.is_empty() {
            ("i.project = ?", "i.state")
        } else {
            ("+i.project = ?", "+i.state")
        };
        wanted.add(of_project, project.map(|project| project.number));
        wanted.add_any("i.kind", &query.kinds);
        wanted.add_any(state, &query.states);
        if !query.memories.is_empty() {
            let mut naming = Conditions::default();
            naming.add_any("memory", &query.memories);
            wanted.always(&format!(
                "i.number IN (SELECT item FROM memories WHERE TRUE{})",
                naming.sql
            ));
            wanted.values.append(&mut naming.values);
        }
        Ok(wanted)
    }

    /// The numbers of the items that fit, as `page` orders and cuts them.
    pub(super) fn numbers(&self, wanted: &Conditions, page: &str) -> Result<Vec<i64>> {
        let sql = format!(
            "SELECT i.number FROM items i WHERE TRUE{} {page}",
            wanted.sql
        );
        rows(&self.conn, &sql, wanted.values(), |row| row.get(0))
    }

    /// The items with these numbers, whole.
    pub(super) fn whole(&self, numbers: impl Iterator<Item = i64>) -> Result<HashMap<i64, Item>> {
        let found = rows(
            &self.conn,
            "SELECT * FROM items_shown WHERE number IN (SELECT value FROM json_each(?1))",
            [json_list(numbers)],
            parse_item,
        )?;
        Ok(found.into_iter().map(|item| (item.number, item)).collect())
    }

    /// These items in this order, each with what counts for it.
    pub fn listed(&self, numbers: &[i64]) -> Result<Vec<Listed>> {
        let mut items = self.whole(numbers.iter().copied())?;
        let unfinished: Vec<i64> = items
            .values()
            .filter(|item| !self.config.states.is_finished(&item.state))
            .map(|item| item.number)
            .collect();
        let mut blockers = self.blockers(&unfinished)?;
        let mut urgencies = self.urgencies(&unfinished)?;
        Ok(numbers
            .iter()
            .filter_map(|number| items.remove(number))
            .map(|item| Listed {
                urgency: urgencies.remove(&item.number).unwrap_or(Urgency {
                    priority: item.priority,
                    from: None,
                }),
                blocked_by: blockers.remove(&item.number).unwrap_or_default(),
                item,
            })
            .collect())
    }

    /// The work of a project that nobody has begun and that waits for nothing, the most urgent first; `limit` cuts what
    /// is shown.
    pub fn next(&self, project: &str, limit: usize) -> Result<Page<Start>> {
        let open = self.wanted(&ListQuery {
            project: Some(project.to_string()),
            kinds: self.config.work_kinds(),
            states: vec![self.config.states.new.clone()],
            ..Default::default()
        })?;
        let open = self.numbers(&open, "ORDER BY i.number")?;
        let free = self.unfinished()?.in_order_of_start(&open);
        let shown = &free[..limit.min(free.len())];
        let numbers: Vec<i64> = shown.iter().map(|(number, _)| *number).collect();
        let stages = self.whole(shown.iter().filter_map(|(_, stage)| *stage))?;
        let starts = self.listed(&numbers)?.into_iter().zip(shown);
        let starts = starts.map(|(listed, (_, stage))| Start {
            listed,
            stage: stage.and_then(|stage| stages.get(&stage).cloned()),
        });
        Ok(Page {
            total: free.len(),
            items: starts.collect(),
        })
    }
}
