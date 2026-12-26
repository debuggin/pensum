//! Lists of items, and how many there are in each state.
//!
//! A list is found by numbers only, from the indexes. Only what is shown is then read whole.

use super::items::parse_item;
use super::{Conditions, Database, json_list, rows};
use crate::error::Missing;
use crate::types::{Item, Urgency};
use anyhow::Result;
use std::collections::{BTreeMap, HashMap};

/// The condition that an item stands in this one, or in one that does.
pub(super) const BELOW: &str = "i.number IN (WITH RECURSIVE below(n) AS (
         SELECT number FROM items WHERE place = ?
         UNION ALL SELECT m.number FROM below JOIN items m ON m.place = below.n)
     SELECT n FROM below)";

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
    /// How many to show, after passing over the first `offset`.
    pub limit: usize,
    pub offset: usize,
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

/// The part of a list that is shown, and how long the whole of it is.
#[derive(Debug)]
pub struct Page {
    pub total: usize,
    pub items: Vec<Listed>,
}

impl Database {
    /// The items asked for, the newest first unless they are those that can start.
    pub fn list(&self, query: &ListQuery) -> Result<Page> {
        let (wanted, newest) = self.wanted(query)?;
        // Where every item has to be looked at one by one, that is done once, and not again for the count.
        let (total, shown) = if query.ready || query.blocked || query.lacking {
            let mut numbers = self.numbers(&wanted, &format!("ORDER BY {newest} DESC"))?;
            if query.ready || query.blocked {
                let graph = self.unfinished()?;
                if query.blocked {
                    graph.keep_waiting(&mut numbers);
                }
                if query.ready {
                    graph.in_order_of_start(&mut numbers);
                }
            }
            let shown = numbers.iter().skip(query.offset).take(query.limit);
            (numbers.len(), shown.copied().collect())
        } else {
            let sql = format!("SELECT COUNT(*) FROM items i WHERE TRUE{}", wanted.sql);
            let mut count = self.conn.prepare_cached(&sql)?;
            let total: i64 = count.query_row(wanted.values(), |row| row.get(0))?;
            let page = format!(
                "ORDER BY {newest} DESC LIMIT {} OFFSET {}",
                query.limit, query.offset
            );
            (total as usize, self.numbers(&wanted, &page)?)
        };
        let mut items = self.listed(&shown)?;
        if query.lacking {
            for listed in &mut items {
                listed.missing = self.missing(&listed.item, false, |_| true)?;
            }
        }
        Ok(Page { total, items })
    }

    /// The conditions on the table `items i` that what is asked for sets, and what to order by for the newest.
    fn wanted(&self, query: &ListQuery) -> Result<(Conditions, &'static str)> {
        let states = &self.config.states;
        let mut wanted = Conditions::default();
        let project = query.project.as_ref();
        let project = project.map(|name| self.project(name)).transpose()?;
        let place = query.place.as_deref();
        let place_project = place.map(|name| super::projects::find(&self.conn, name));
        let place_project = place_project.transpose()?.flatten();
        // A condition that few items fit leads to them, and they are sorted. Without one the newest are read in the
        // order of an index until there are enough. A plus before a column keeps its index out of the choice.
        let few = (place.is_some() && !(place_project.is_some() && query.recursive))
            || query.needs.is_some()
            || !query.memories.is_empty()
            || query.claimed;
        let (of_project, state, newest) = if few {
            ("+i.project = ?", "+i.state", "+i.number")
        } else {
            ("i.project = ?", "i.state", "i.number")
        };
        wanted.add(of_project, project.map(|project| project.number));
        wanted.add_any("i.kind", &query.kinds);
        wanted.add_any(state, &query.states);
        if let Some(place) = place {
            match place_project {
                Some(place) => {
                    wanted.add("+i.project = ?", Some(place.number));
                    if !query.recursive {
                        wanted.always("i.place IS NULL");
                    }
                }
                None if query.recursive => wanted.add(BELOW, Some(self.find(place)?.number)),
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
        if !query.memories.is_empty() {
            let mut naming = Conditions::default();
            naming.add_any("memory", &query.memories);
            wanted.always(&format!(
                "i.number IN (SELECT item FROM memories WHERE TRUE{})",
                naming.sql
            ));
            wanted.values.append(&mut naming.values);
        }
        if query.claimed {
            wanted.always("i.holder IS NOT NULL");
        }
        if query.ready {
            wanted.add_any(state, std::slice::from_ref(&states.new));
            wanted.add_any("i.kind", &self.config.work_kinds());
        }
        if query.lacking {
            self.only_lacking(&mut wanted, |_| true);
        }
        Ok((wanted, newest))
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
    pub(super) fn listed(&self, numbers: &[i64]) -> Result<Vec<Listed>> {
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
                missing: None,
            })
            .collect())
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
