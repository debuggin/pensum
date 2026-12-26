//! The questions about the whole graph: what waits, what is urgent, which stage is near, and whether a link would
//! close a circle.

use super::{Database, json_list, rows};
use crate::types::{Item, Neighbour, Urgency};
use anyhow::Result;
use rusqlite::{Connection, Row, params};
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

/// Gives every node the smallest value among itself and all that lead to it, with the node it comes from.
fn spread(mut from: Vec<(i64, i64)>, edges: &HashMap<i64, Vec<i64>>) -> HashMap<i64, (i64, i64)> {
    from.sort_unstable();
    let mut reached = HashMap::new();
    for (value, source) in from {
        let mut open = vec![source];
        while let Some(node) = open.pop() {
            if let std::collections::hash_map::Entry::Vacant(free) = reached.entry(node) {
                free.insert((value, source));
                open.extend(edges.get(&node).into_iter().flatten());
            }
        }
    }
    reached
}

fn pair(row: &Row) -> rusqlite::Result<(i64, i64)> {
    Ok((row.get(0)?, row.get(1)?))
}

fn grouped(pairs: Vec<(i64, i64)>) -> HashMap<i64, Vec<i64>> {
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for (from, to) in pairs {
        groups.entry(from).or_default().push(to);
    }
    groups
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
        let known: HashMap<i64, (&str, i64)> = found
            .iter()
            .map(|(number, id, priority, _)| (*number, (id.as_str(), *priority)))
            .collect();
        let edges = found
            .iter()
            .filter_map(|(number, _, _, waiting)| Some(((*waiting)?, *number)))
            .filter(|(waiting, _)| known.contains_key(waiting));
        let own = known.iter().map(|(number, (_, p))| (*p, *number)).collect();
        let counting = spread(own, &grouped(edges.collect()));
        Ok(items
            .iter()
            .map(|item| {
                let (priority, source) = counting[item];
                let from = (priority != known[item].1).then(|| known[&source].0.to_string());
                (*item, Urgency { priority, from })
            })
            .collect())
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

    /// How near the stage is that each unfinished item serves: 0 for the one that is reached now, 1 for the next. A
    /// stage is an item that organises others and is linked in order with another such; an item serves it by standing
    /// in it, or because the stage waits for it, directly or through others. What serves no stage is not in the
    /// answer.
    pub(super) fn stages(&self) -> Result<HashMap<i64, i64>> {
        let states = &self.config.states;
        let finished = params![states.done, states.dropped];
        let organising: HashSet<i64> = rows(
            &self.conn,
            "SELECT number FROM items WHERE kind IN (SELECT value FROM json_each(?1))",
            [json_list(self.config.organising_kinds())],
            |row| row.get(0),
        )?
        .into_iter()
        .collect();
        let mut edges = rows(
            &self.conn,
            "SELECT d.item, d.needs FROM needs d JOIN items w ON w.number = d.item
             JOIN items n ON n.number = d.needs WHERE w.state NOT IN (?1, ?2) AND n.state NOT IN (?1, ?2)",
            finished,
            pair,
        )?;
        let order: Vec<(i64, i64)> = edges
            .iter()
            .copied()
            .filter(|(item, needs)| organising.contains(item) && organising.contains(needs))
            .collect();
        let mut far: BTreeMap<i64, i64> =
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
        edges.extend(rows(
            &self.conn,
            "SELECT place, number FROM items WHERE place IS NOT NULL AND state NOT IN (?1, ?2)",
            finished,
            pair,
        )?);
        let from = far
            .iter()
            .map(|(stage, distance)| (*distance, *stage))
            .collect();
        let nearest = spread(from, &grouped(edges));
        Ok(nearest
            .into_iter()
            .map(|(item, (distance, _))| (item, distance))
            .collect())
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
