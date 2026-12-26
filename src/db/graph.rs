//! The questions about the whole graph: what waits, what is urgent, which stage is near, and whether a link would
//! close a circle.

use super::{Database, json_list, pair, rows};
use crate::types::{Item, Neighbour, Urgency};
use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Which way a walk through the graph goes.
#[derive(Debug, Clone, Copy)]
pub enum Direction {
    /// To what this item waits for.
    Before,
    /// To what waits for this item.
    After,
    /// To the item it stands in, and on.
    Above,
    /// To the items it holds, and on.
    Below,
}

/// A moment in the life of an item: its start, or its end.
type Moment = (i64, bool);

pub(super) const START: bool = false;
pub(super) const END: bool = true;

/// Whether one moment comes before another by the links there are: an item starts before it ends, ends before what
/// waits for it starts, starts after the item it stands in and ends before that one. So a circle of any links, of
/// one sort or both, is an item that would have to end before it starts.
pub(super) fn comes_before(conn: &Connection, first: Moment, then: Moment) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "WITH RECURSIVE later(n, ended) AS (
                 SELECT ?1, ?2
                 UNION SELECT n, 1 FROM later WHERE NOT ended
                 UNION SELECT i.number, 0 FROM later JOIN items i ON i.place = later.n WHERE NOT ended
                 UNION SELECT d.item, 0 FROM later JOIN needs d ON d.needs = later.n WHERE ended
                 UNION SELECT i.place, 1 FROM later JOIN items i ON i.number = later.n
                     WHERE ended AND i.place IS NOT NULL)
             SELECT EXISTS(SELECT 1 FROM later WHERE n = ?3 AND ended = ?4)",
        )?
        .query_row(params![first.0, first.1, then.0, then.1], |row| row.get(0))?)
}

/// The links of one sort between nodes, which are numbered from 0.
struct Edges {
    /// Where the links of each node begin in `to`; those of the next one follow.
    first: Vec<usize>,
    to: Vec<usize>,
}

impl Edges {
    fn new(nodes: usize, pairs: &[(usize, usize)]) -> Self {
        let mut first = vec![0; nodes + 1];
        for (from, _) in pairs {
            first[from + 1] += 1;
        }
        for node in 0..nodes {
            first[node + 1] += first[node];
        }
        let mut next = first.clone();
        let mut to = vec![0; pairs.len()];
        for (from, target) in pairs {
            to[next[*from]] = *target;
            next[*from] += 1;
        }
        Self { first, to }
    }

    fn of(&self, node: usize) -> &[usize] {
        &self.to[self.first[node]..self.first[node + 1]]
    }

    /// Gives every node the smallest value among itself and all that lead to it, with the node it comes from. Of
    /// equal values the first in `from` counts.
    fn spread(&self, mut from: Vec<(i64, usize)>) -> Vec<Option<(i64, usize)>> {
        from.sort_by_key(|(value, _)| *value);
        let mut reached = vec![None; self.first.len() - 1];
        let mut open = Vec::new();
        for (value, source) in from {
            open.push(source);
            while let Some(node) = open.pop() {
                if reached[node].is_none() {
                    reached[node] = Some((value, source));
                    open.extend(self.of(node));
                }
            }
        }
        reached
    }
}

/// An unfinished item, as far as what can start depends on it.
struct Unfinished {
    number: i64,
    priority: i64,
    place: Option<i64>,
    organises: bool,
}

/// All unfinished items of the store and what they wait for, in numbers only.
pub(super) struct Graph {
    items: Vec<Unfinished>,
    /// Where each stands in `items`.
    at: HashMap<i64, usize>,
    /// The needs between them: an item and what it waits for.
    needs: Vec<(usize, usize)>,
    /// The items that wait because of a finished item they stand in.
    held_up_above: Vec<usize>,
}

impl Graph {
    /// From an item to those that stand in it.
    fn places(&self) -> impl Iterator<Item = (usize, usize)> {
        let items = self.items.iter().enumerate();
        items.filter_map(|(at, item)| Some((*self.at.get(&item.place?)?, at)))
    }

    /// Whether each item waits: for what it needs itself, or what something it stands in needs.
    fn waiting(&self) -> Vec<bool> {
        let places: Vec<_> = self.places().collect();
        let own = self.needs.iter().map(|(item, _)| (0, *item));
        let above = self.held_up_above.iter().map(|item| (0, *item));
        let held_up = Edges::new(self.items.len(), &places).spread(own.chain(above).collect());
        held_up.iter().map(Option::is_some).collect()
    }

    /// Keeps of these items those that wait for something.
    pub(super) fn keep_waiting(&self, numbers: &mut Vec<i64>) {
        let waiting = self.waiting();
        numbers.retain(|number| self.at.get(number).is_some_and(|at| waiting[*at]));
    }

    /// Keeps of these items, which are unfinished, those that wait for nothing: the nearest stage first, then the
    /// most urgent.
    pub(super) fn in_order_of_start(&self, numbers: &mut Vec<i64>) {
        let waiting = self.waiting();
        let own = self.items.iter().enumerate();
        let own = own.map(|(at, item)| (item.priority, at)).collect();
        let urgency = Edges::new(self.items.len(), &self.needs).spread(own);
        let stages = self.stages();
        let mut free: Vec<(i64, i64, i64)> = numbers
            .iter()
            .filter_map(|number| {
                let at = *self.at.get(number).filter(|at| !waiting[**at])?;
                let stage = stages[at].map_or(i64::MAX, |(distance, _)| distance);
                Some((stage, urgency[at]?.0, *number))
            })
            .collect();
        free.sort_unstable();
        numbers.clear();
        numbers.extend(free.iter().map(|(_, _, number)| number));
    }

    /// How near the stage is that each item serves: 0 for the one that is reached now, 1 for the next. A stage is an
    /// item that organises others and is linked in order with another such; an item serves it by standing in it, or
    /// because the stage waits for it, directly or through others. What serves no stage has none.
    fn stages(&self) -> Vec<Option<(i64, usize)>> {
        let organises = |at: usize| self.items[at].organises;
        let order: Vec<(usize, usize)> = self
            .needs
            .iter()
            .copied()
            .filter(|(item, needs)| organises(*item) && organises(*needs))
            .collect();
        let mut far: BTreeMap<usize, i64> =
            order.iter().flat_map(|(a, b)| [(*a, 0), (*b, 0)]).collect();
        // Each stage is one further than the furthest it waits for. There are no circles, so this comes to an end.
        loop {
            let mut moved = false;
            for (stage, needs) in &order {
                let next = far[needs] + 1;
                if far[stage] < next {
                    far.insert(*stage, next);
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let serving: Vec<_> = self.needs.iter().copied().chain(self.places()).collect();
        let from = far.iter().map(|(stage, distance)| (*distance, *stage));
        Edges::new(self.items.len(), &serving).spread(from.collect())
    }
}

impl Database {
    /// What each of these items waits for: the unfinished ones that it needs, or that something it stands in needs.
    pub(super) fn blockers(&self, items: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
        let states = &self.config.states;
        let found: Vec<(i64, String)> = rows(
            &self.conn,
            "WITH RECURSIVE above(item, n) AS (
                 SELECT value, value FROM json_each(?1)
                 UNION ALL SELECT above.item, i.place FROM above JOIN items i ON i.number = above.n
                     WHERE i.place IS NOT NULL)
             SELECT DISTINCT above.item, b.id FROM above
             JOIN needs d ON d.item = above.n JOIN items b ON b.number = d.needs
             WHERE b.state NOT IN (?2, ?3) ORDER BY above.item, b.number",
            params![
                json_list(items.iter().copied()),
                states.done,
                states.dropped
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut blockers: HashMap<i64, Vec<String>> = HashMap::new();
        for (item, blocker) in found {
            blockers.entry(item).or_default().push(blocker);
        }
        Ok(blockers)
    }

    /// The priority that counts for each of these items, which are not finished.
    pub(super) fn urgencies(&self, items: &[i64]) -> Result<HashMap<i64, Urgency>> {
        let states = &self.config.states;
        // The items asked for and all that wait for them, through the whole chain, each with those that need it.
        let found: Vec<(i64, String, i64, Option<i64>)> = rows(
            &self.conn,
            "WITH RECURSIVE waiting(n) AS (
                 SELECT value FROM json_each(?1)
                 UNION SELECT w.number FROM waiting JOIN needs d ON d.needs = waiting.n
                     JOIN items w ON w.number = d.item WHERE w.state NOT IN (?2, ?3))
             SELECT i.number, i.id, i.priority, d.item FROM waiting JOIN items i ON i.number = waiting.n
             LEFT JOIN needs d ON d.needs = i.number",
            params![json_list(items.iter().copied()), states.done, states.dropped],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        // Each item once, in the order of the numbers: of equal priorities the oldest item counts.
        let known: BTreeMap<i64, (&str, i64)> = found
            .iter()
            .map(|(number, id, priority, _)| (*number, (id.as_str(), *priority)))
            .collect();
        let numbers: Vec<i64> = known.keys().copied().collect();
        let at = |number: &i64| numbers.binary_search(number).ok();
        let needs: Vec<(usize, usize)> = found
            .iter()
            .filter_map(|(number, _, _, waiting)| Some((at(waiting.as_ref()?)?, at(number)?)))
            .collect();
        let own = known.values().enumerate();
        let own = own.map(|(at, (_, priority))| (*priority, at)).collect();
        let counting = Edges::new(numbers.len(), &needs).spread(own);
        let urgency = |item: &i64| {
            let (priority, source) = counting[at(item)?]?;
            let from = (priority != known[item].1).then(|| known[&numbers[source]].0.to_string());
            Some((*item, Urgency { priority, from }))
        };
        Ok(items.iter().filter_map(urgency).collect())
    }

    /// The priority that counts for one item. For a finished one it is its own.
    pub fn urgency(&self, item: &Item) -> Result<Urgency> {
        let own = Urgency {
            priority: item.priority,
            from: None,
        };
        if self.config.states.is_finished(&item.state) {
            return Ok(own);
        }
        Ok(self
            .urgencies(&[item.number])?
            .remove(&item.number)
            .unwrap_or(own))
    }

    /// What an unfinished item waits for.
    pub fn blockers_of(&self, item: &Item) -> Result<Vec<String>> {
        if self.config.states.is_finished(&item.state) {
            return Ok(Vec::new());
        }
        Ok(self
            .blockers(&[item.number])?
            .remove(&item.number)
            .unwrap_or_default())
    }

    /// All that is unfinished in the store. Links lead from one project to another, so it is that of all projects.
    pub(super) fn unfinished(&self) -> Result<Graph> {
        let organising = self.config.organising_kinds();
        let states = self.unfinished_states();
        let mut items: Vec<Unfinished> = rows(
            &self.conn,
            "SELECT number, kind, priority, place FROM items
             WHERE project IN (SELECT number FROM projects) AND state IN (SELECT value FROM json_each(?1))",
            [&states],
            |row| {
                let kind = row.get_ref(1)?.as_str()?;
                Ok(Unfinished {
                    number: row.get(0)?,
                    organises: organising.iter().any(|organises| organises == kind),
                    priority: row.get(2)?,
                    place: row.get(3)?,
                })
            },
        )?;
        items.sort_unstable_by_key(|item| item.number);
        let numbered = items.iter().enumerate();
        let at: HashMap<i64, usize> = numbered.map(|(at, item)| (item.number, at)).collect();
        let needs = rows(
            &self.conn,
            "SELECT d.item, d.needs FROM items i JOIN needs d ON d.item = i.number
             WHERE i.project IN (SELECT number FROM projects) AND i.state IN (SELECT value FROM json_each(?1))",
            [&states],
            pair,
        )?;
        let needs = needs
            .iter()
            .filter_map(|(item, needs)| Some((*at.get(item)?, *at.get(needs)?)))
            .collect();
        // What is finished is not among these, but what it needs still holds up all that stands in it.
        let outside = |item: &Unfinished| item.place.filter(|place| !at.contains_key(place));
        let above: HashSet<i64> = items.iter().filter_map(outside).collect();
        let above: Vec<i64> = above.into_iter().collect();
        let held_up = self.blockers(&above)?;
        let held_up_above = items.iter().enumerate();
        let held_up_above = held_up_above
            .filter(|(_, item)| outside(item).is_some_and(|place| held_up.contains_key(&place)))
            .map(|(at, _)| at)
            .collect();
        Ok(Graph {
            items,
            at,
            needs,
            held_up_above,
        })
    }

    /// The items one link away.
    pub fn neighbours(&self, item: i64, direction: Direction) -> Result<Vec<Neighbour>> {
        Ok(self
            .next_to(item, direction)?
            .into_iter()
            .map(|(_, neighbour)| neighbour)
            .collect())
    }

    fn next_to(&self, item: i64, direction: Direction) -> Result<Vec<(i64, Neighbour)>> {
        let sql = match direction {
            Direction::Before => {
                "SELECT i.number, i.id, i.kind, i.title, i.state FROM needs d JOIN items i ON i.number = d.needs
                 WHERE d.item = ?1 ORDER BY i.number"
            }
            Direction::After => {
                "SELECT i.number, i.id, i.kind, i.title, i.state FROM needs d JOIN items i ON i.number = d.item
                 WHERE d.needs = ?1 ORDER BY i.number"
            }
            Direction::Above => {
                "SELECT i.number, i.id, i.kind, i.title, i.state FROM items m JOIN items i ON i.number = m.place
                 WHERE m.number = ?1"
            }
            Direction::Below => {
                "SELECT i.number, i.id, i.kind, i.title, i.state FROM items i WHERE i.place = ?1 ORDER BY i.number"
            }
        };
        rows(&self.conn, sql, [item], |row| {
            let neighbour = Neighbour {
                id: row.get(1)?,
                kind: row.get(2)?,
                title: row.get(3)?,
                state: row.get(4)?,
            };
            Ok((row.get(0)?, neighbour))
        })
    }

    /// The items reached from this one, the nearest first. `depth` is the number of steps, -1 for all of them.
    pub fn walk(&self, item: i64, direction: Direction, depth: i64) -> Result<Vec<Neighbour>> {
        let mut seen = HashSet::from([item]);
        let mut found = Vec::new();
        let mut level = vec![item];
        let mut left = depth;
        while left != 0 && !level.is_empty() {
            let mut next = Vec::new();
            for item in level {
                for (number, neighbour) in self.next_to(item, direction)? {
                    if seen.insert(number) {
                        next.push(number);
                        found.push(neighbour);
                    }
                }
            }
            level = next;
            left -= 1;
        }
        Ok(found)
    }
}

/// An item that would have to end before it starts, if the links of the whole store close a circle.
pub(super) fn circle(conn: &Connection) -> Result<Option<String>> {
    let items: Vec<(i64, Option<i64>)> = rows(
        conn,
        "SELECT number, place FROM items ORDER BY number",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut later: HashMap<Moment, Vec<Moment>> = HashMap::new();
    let mut before: BTreeMap<Moment, usize> = BTreeMap::new();
    let mut add = |first: Moment, then: Moment| {
        later.entry(first).or_default().push(then);
        *before.entry(then).or_default() += 1;
        before.entry(first).or_default();
    };
    for (item, place) in &items {
        add((*item, START), (*item, END));
        if let Some(place) = place {
            add((*place, START), (*item, START));
            add((*item, END), (*place, END));
        }
    }
    for (item, needs) in rows(conn, "SELECT item, needs FROM needs", [], pair)? {
        add((needs, END), (item, START));
    }
    // Take away what nothing comes before, again and again. What is left stands in a circle or behind one.
    let mut free: Vec<Moment> = before
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(m, _)| *m)
        .collect();
    while let Some(moment) = free.pop() {
        before.remove(&moment);
        for then in later.get(&moment).into_iter().flatten() {
            if let Some(left) = before.get_mut(then) {
                *left -= 1;
                if *left == 0 {
                    free.push(*then);
                }
            }
        }
    }
    let Some(((item, _), _)) = before.first_key_value() else {
        return Ok(None);
    };
    Ok(Some(conn.query_row(
        "SELECT id FROM items WHERE number = ?1",
        [item],
        |row| row.get(0),
    )?))
}
