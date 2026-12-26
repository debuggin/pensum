//! Lists of items, and how many there are in each state.

use super::items::parse_item;
use super::{Conditions, Database, json_list, rows};
use crate::error::Missing;
use crate::types::{Item, Urgency};
use anyhow::Result;
use std::collections::BTreeMap;

/// What is asked for; all of it holds together.
#[derive(Debug, Default)]
pub struct ListQuery {
    /// None: all projects.
    pub project: Option<String>,
    /// Any of these; empty for all.
    pub kinds: Vec<String>,
    pub states: Vec<String>,
    /// Only what stands in this item, or directly in this project.
    pub place: Option<String>,
    /// With `place`: all below it, not only what stands directly in it.
    pub recursive: bool,
    /// Only what waits for this item.
    pub needs: Option<String>,
    /// Only what names one of these memories itself; empty for all.
    pub memories: Vec<String>,
    pub claimed: bool,
    /// Only new work that waits for nothing: the nearest stage first, then the most urgent.
    pub ready: bool,
    /// Only what is not finished and waits for something.
    pub blocked: bool,
    /// Only what lacks something that the gates ask for.
    pub lacking: bool,
}

/// An item in a list.
#[derive(Debug, Clone)]
pub struct Listed {
    pub item: Item,
    pub urgency: Urgency,
    pub blocked_by: Vec<String>,
    /// What it lacks, when that was asked.
    pub missing: Option<Missing>,
}

impl Database {
    /// The items asked for, the newest first unless they are those that can start.
    pub fn list(&self, query: &ListQuery) -> Result<Vec<Listed>> {
        let states = &self.config.states;
        let any = |names: &[String]| (!names.is_empty()).then(|| json_list(names.iter().cloned()));
        let mut wanted = Conditions::default();
        let project = query.project.as_ref();
        let project = project.map(|name| self.project(name)).transpose()?;
        wanted.add("i.project = ?", project.map(|project| project.number));
        wanted.add(
            "i.kind IN (SELECT value FROM json_each(?))",
            any(&query.kinds),
        );
        wanted.add(
            "i.state IN (SELECT value FROM json_each(?))",
            any(&query.states),
        );
        if let Some(place) = &query.place {
            match super::projects::find(&self.conn, place)? {
                Some(project) => {
                    wanted.add("i.project = ?", Some(project.number));
                    if !query.recursive {
                        wanted.always("i.place IS NULL");
                    }
                }
                None if query.recursive => wanted.add(
                    "i.number IN (WITH RECURSIVE below(n) AS (
                         SELECT number FROM items WHERE place = ?
                         UNION ALL SELECT m.number FROM below JOIN items m ON m.place = below.n)
                     SELECT n FROM below)",
                    Some(self.find(place)?.number),
                ),
                None => wanted.add("i.place = ?", Some(self.find(place)?.number)),
            }
        }
        if let Some(needs) = &query.needs {
            let needs = self.find(needs)?.number;
            wanted.add(
                "i.number IN (SELECT item FROM needs WHERE needs = ?)",
                Some(needs),
            );
        }
        wanted.add(
            "i.number IN (SELECT item FROM memories WHERE memory IN (SELECT value FROM json_each(?)))",
            any(&query.memories),
        );
        if query.claimed {
            wanted.always("i.holder IS NOT NULL");
        }
        if query.ready {
            wanted.add("i.state = ?", Some(states.new.clone()));
            let work = json_list(self.config.work_kinds());
            wanted.add("i.kind IN (SELECT value FROM json_each(?))", Some(work));
        }
        let items: Vec<Item> = rows(
            &self.conn,
            &format!(
                "SELECT i.* FROM items_shown i WHERE TRUE{} ORDER BY i.number DESC",
                wanted.sql
            ),
            wanted.values(),
            parse_item,
        )?;

        let unfinished: Vec<i64> = items
            .iter()
            .filter(|item| !states.is_finished(&item.state))
            .map(|item| item.number)
            .collect();
        let mut blockers = self.blockers(&unfinished)?;
        let mut urgencies = self.urgencies(&unfinished)?;
        let mut listed: Vec<Listed> = items
            .into_iter()
            .map(|item| Listed {
                urgency: urgencies.remove(&item.number).unwrap_or(Urgency {
                    priority: item.priority,
                    from: None,
                }),
                blocked_by: blockers.remove(&item.number).unwrap_or_default(),
                item,
                missing: None,
            })
            .filter(|listed| !query.ready || listed.blocked_by.is_empty())
            .filter(|listed| !query.blocked || !listed.blocked_by.is_empty())
            .collect();
        if query.lacking {
            for listed in &mut listed {
                listed.missing = self.missing(&listed.item, false, |_| true)?;
            }
            listed.retain(|listed| listed.missing.is_some());
        }
        if query.ready {
            let stages = self.stages()?;
            listed.sort_by_key(|listed| {
                let number = listed.item.number;
                let stage = stages.get(&number).copied().unwrap_or(i64::MAX);
                (stage, listed.urgency.priority, number)
            });
        }
        Ok(listed)
    }

    /// How many items of a project are in each state.
    pub fn summary(&self, project: &str) -> Result<BTreeMap<String, i64>> {
        let names = self.config.states.names().into_iter();
        let mut counts: BTreeMap<String, i64> = names.map(|state| (state.to_string(), 0)).collect();
        let found: Vec<(String, i64)> = rows(
            &self.conn,
            "SELECT state, COUNT(*) FROM items WHERE project = ?1 GROUP BY state",
            [self.project(project)?.number],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        counts.extend(found);
        Ok(counts)
    }
}
