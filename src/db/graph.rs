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

/// The priority that counts for each of these items, with the item it comes from. `own` has the priority of each by
/// itself; what organises others has none. `needs` leads from an item to what it waits for, and `places` to what stands
/// in it.
///
/// Work counts as urgent as the most urgent that waits for it, or for something it stands in, since that cannot go on
/// before all in it is finished. What organises others counts as urgent as the most urgent in it as well, and hands that
/// on to what it waits for, but not to the rest of what it holds.
fn counting(
    own: &[Option<i64>],
    needs: impl Iterator<Item = (usize, usize)>,
    places: impl Iterator<Item = (usize, usize)>,
) -> Vec<Option<(i64, usize)>> {
    // Each item twice: the most urgent that waits for it, and that together with itself and all it holds.
    let (waiting, whole) = (|at: usize| 2 * at, |at: usize| 2 * at + 1);
    let mut pairs: Vec<(usize, usize)> =
        (0..own.len()).map(|at| (waiting(at), whole(at))).collect();
    pairs.extend(needs.map(|(item, needs)| (whole(item), waiting(needs))));
    for (place, item) in places {
        pairs.push((waiting(place), waiting(item)));
        pairs.push((whole(item), whole(place)));
    }
    let edges = Edges::new(2 * own.len(), &pairs);
    let own = own.iter().enumerate();
    let own = own.filter_map(|(at, priority)| Some(((*priority)?, whole(at))));
    let counts = edges.spread(own.collect());
    let counts = counts.into_iter().skip(1).step_by(2);
    counts
        .map(|counts| counts.map(|(priority, from)| (priority, from / 2)))
        .collect()
}

/// An unfinished item, as far as what can start depends on it.
struct Unfinished {
    number: i64,
    priority: Option<i64>,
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

    /// Of these items, which are unfinished, those that wait for nothing, the most urgent first: by the priority that
    /// counts, then by the nearest stage, then by age. Each with the stage it serves.
    pub(super) fn in_order_of_start(&self, numbers: &[i64]) -> Vec<(i64, Option<i64>)> {
        let waiting = self.waiting();
        let own: Vec<Option<i64>> = self.items.iter().map(|item| item.priority).collect();
        let urgency = counting(&own, self.needs.iter().copied(), self.places());
        let stages = self.stages();
        let mut free: Vec<(i64, i64, i64, Option<i64>)> = numbers
            .iter()
            .filter_map(|number| {
                let at = *self.at.get(number).filter(|at| !waiting[**at])?;
                let distance = stages[at].map_or(i64::MAX, |(distance, _)| distance);
                let stage = stages[at].map(|(_, stage)| self.items[stage].number);
                Some((urgency[at]?.0, distance, *number, stage))
            })
            .collect();
        free.sort_unstable();
        free.iter()
            .map(|(.., number, stage)| (*number, *stage))
            .collect()
    }

    /// The stage that each item serves, and how near it is: 0 for the one that is reached now, 1 for the next. A stage is an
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
        /// An item by number, id, priority and place, with one that it waits for.
        type Holding = (i64, String, Option<i64>, Option<i64>, Option<i64>);
        let states = &self.config.states;
        // All that the priority of the items asked for can come from: what each holds (`whole`), and what waits for
        // it or for something it stands in.
        let found: Vec<Holding> = rows(
            &self.conn,
            "WITH RECURSIVE waiting(n, whole) AS (
                 SELECT value, 1 FROM json_each(?1)
                 UNION SELECT n, 0 FROM waiting WHERE whole
                 UNION SELECT i.number, 1 FROM waiting JOIN items i ON i.place = waiting.n
                     WHERE whole AND i.state NOT IN (?2, ?3)
                 UNION SELECT w.number, 1 FROM waiting JOIN needs d ON d.needs = waiting.n
                     JOIN items w ON w.number = d.item WHERE NOT whole AND w.state NOT IN (?2, ?3)
                 UNION SELECT i.place, 0 FROM waiting JOIN items i ON i.number = waiting.n
                     WHERE NOT whole AND i.place IS NOT NULL)
             SELECT i.number, i.id, i.priority, i.place, d.item FROM items i
             LEFT JOIN needs d ON d.needs = i.number WHERE i.number IN (SELECT n FROM waiting)",
            params![
                json_list(items.iter().copied()),
                states.done,
                states.dropped
            ],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
        // Each item once, in the order of the numbers: of equal priorities the oldest item counts.
        let known: BTreeMap<i64, (&str, Option<i64>, Option<i64>)> = found
            .iter()
            .map(|(number, id, priority, place, _)| (*number, (id.as_str(), *priority, *place)))
            .collect();
        let numbers: Vec<i64> = known.keys().copied().collect();
        let at = |number: &i64| numbers.binary_search(number).ok();
        let needs = found
            .iter()
            .filter_map(|(number, .., waiting)| Some((at(waiting.as_ref()?)?, at(number)?)));
        let places = known
            .iter()
            .filter_map(|(number, (.., place))| Some((at(place.as_ref()?)?, at(number)?)));
        let own: Vec<Option<i64>> = known.values().map(|(_, priority, _)| *priority).collect();
        let counting = counting(&own, needs, places);
        let urgency = |item: &i64| {
            let own = known[item].1;
            let counts = counting[at(item)?];
            let from = counts.filter(|(priority, _)| Some(*priority) != own);
            let urgency = Urgency {
                priority: counts.map(|(priority, _)| priority),
                from: from.map(|(_, source)| known[&numbers[source]].0.to_string()),
            };
            Some((*item, urgency))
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

    /// Whether an item stands in another, at any depth.
    pub fn stands_in(&self, id: &str, above: i64) -> Result<bool> {
        let sql = "WITH RECURSIVE above(n) AS (
                 SELECT place FROM items WHERE id = ?1
                 UNION ALL SELECT i.place FROM above JOIN items i ON i.number = above.n)
             SELECT EXISTS(SELECT 1 FROM above WHERE n = ?2)";
        let mut found = self.conn.prepare_cached(sql)?;
        Ok(found.query_row(params![id, above], |row| row.get(0))?)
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

    /// The items reached from this one, the nearest first.
    pub fn walk(&self, item: i64, direction: Direction) -> Result<Vec<Neighbour>> {
        let mut seen = HashSet::from([item]);
        let mut found = Vec::new();
        let mut level = vec![item];
        while !level.is_empty() {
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
