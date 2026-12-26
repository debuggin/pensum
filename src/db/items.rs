//! Items: making and changing them, and what follows when one is finished.

use super::memories::Of;
use super::{Change, Database, ids, json_list, projects, rows, run, search};
use crate::config::a;
use crate::error::{ErrorCode, ToolError};
use crate::types::{Author, Item};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};
use std::collections::HashSet;

/// What a new item is made from.
#[derive(Debug, Default)]
pub struct NewItem {
    pub kind: String,
    pub title: String,
    pub priority: Option<i64>,
    /// The id of the item it stands in, or the name of the project.
    pub place: Option<String>,
    /// What it waits for.
    pub needs: Vec<String>,
    /// What waits for it.
    pub needed_by: Vec<String>,
    pub memories: Vec<String>,
    pub fields: Vec<(String, String)>,
}

/// What changes in an item. What is not given stays as it is; an empty text takes a field away.
#[derive(Debug, Default)]
pub struct ItemChange {
    pub title: Option<String>,
    pub priority: Option<i64>,
    pub place: Option<String>,
    pub memories: Option<Vec<String>>,
    pub fields: Vec<(String, String)>,
    pub state: Option<String>,
    /// Kept in the history with the change.
    pub reason: Option<String>,
    /// Go over the claim of another, and claim what still waits.
    pub force: bool,
}

/// A changed item and what followed from it.
#[derive(Debug)]
pub struct Updated {
    pub item: Item,
    /// What it stands in and was finished with it, because all it holds is finished now.
    pub finished_with_it: Vec<Item>,
    /// What it stands in and was opened again, because it holds something unfinished now.
    pub opened_with_it: Vec<Item>,
    /// The work that waited for them and can start now.
    pub can_start_now: Vec<String>,
}

pub(super) fn parse_item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        number: row.get("number")?,
        id: row.get("id")?,
        long_id: row.get("long_id")?,
        project: row.get("project")?,
        place: row.get("place")?,
        stands_in: row.get("stands_in")?,
        kind: row.get("kind")?,
        title: row.get("title")?,
        state: row.get("state")?,
        priority: row.get("priority")?,
        holder: row.get("holder")?,
    })
}

impl Change<'_> {
    fn check_title(&self, title: &str) -> Result<()> {
        if title.trim().is_empty() || title.contains('\n') {
            return Err(ToolError::invalid_value("title", "a title is one line, not empty").into());
        }
        Ok(())
    }

    fn check_priority(&self, priority: i64) -> Result<()> {
        if self.config.priorities.contains_key(&priority) {
            return Ok(());
        }
        let levels: Vec<String> = self
            .config
            .priorities
            .iter()
            .map(|(level, why)| format!("{level}: {why}"))
            .collect();
        Err(ToolError::invalid_value(
            "priority",
            format!("There is no priority {priority}. {}", levels.join("; ")),
        )
        .into())
    }

    fn put_field(&self, item: i64, field: &str, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            run(
                self.conn,
                "DELETE FROM fields WHERE item = ?1 AND field = ?2",
                params![item, field],
            )?;
        } else {
            run(
                self.conn,
                "INSERT OR REPLACE INTO fields (item, field, text) VALUES (?1, ?2, ?3)",
                params![item, field, text],
            )?;
        }
        Ok(())
    }

    fn set_fields(&self, db: &Database, item: &Item, fields: &[(String, String)]) -> Result<()> {
        for (field, text) in fields {
            let old = db.field(item.number, field)?;
            let new = (!text.trim().is_empty()).then_some(text.as_str());
            if old.as_deref() != new {
                self.put_field(item.number, field, text)?;
                self.record(item.number, field, old.as_deref(), new)?;
            }
        }
        Ok(())
    }

    /// Only who holds an item may change it, unless the change is forced.
    fn check_holder(&self, db: &Database, item: &Item, force: bool) -> Result<()> {
        match item.holder {
            Some(holder) if holder != self.author && !force => {
                let holder = serde_json::to_string(&db.author(holder)?)?;
                Err(ToolError::new(
                    ErrorCode::Held,
                    format!("{} is claimed by {holder}; only they change it, unless you pass force=true", item.id),
                )
                .into())
            }
            _ => Ok(()),
        }
    }

    /// Brings an item into a state, if a way leads there. Whether it has what the gates ask for there is looked at when
    /// all of the change is made.
    fn set_state(&self, db: &Database, item: &Item, to: &str, force: bool) -> Result<()> {
        let states = &self.config.states;
        let refuse = |why: String| Err(ToolError::invalid_value("state", why).into());
        let takes_over = to == states.held && item.holder.is_some_and(|h| h != self.author);
        if item.state == to && !takes_over {
            return Ok(());
        }
        if !states.ways.contains_key(to) {
            return refuse(format!(
                "'{to}' is no state; the states are {:?}",
                states.names()
            ));
        }
        let ways = states.ways_from(&item.state);
        if item.state != to && !ways.iter().any(|way| way == to) {
            return refuse(format!(
                "No way leads from '{}' to '{to}'; from there it goes to {ways:?}",
                item.state
            ));
        }
        let holder = if to == states.held {
            if self.config.kind(&item.kind)?.organises() {
                return refuse(format!(
                    "{} is {}: it has no work of its own, so nobody claims it. Claim something that it holds",
                    item.id,
                    a(&item.kind)
                ));
            }
            let blockers = db.blockers_of(item)?;
            if !blockers.is_empty() && !force {
                return Err(ToolError::new(
                    ErrorCode::Waits,
                    format!(
                        "{} waits for {}, which must be finished first",
                        item.id,
                        blockers.join(", ")
                    ),
                )
                .into());
            }
            Some(self.author)
        } else {
            None
        };
        run(
            self.conn,
            "UPDATE items SET state = ?2, holder = ?3 WHERE number = ?1",
            params![item.number, to, holder],
        )?;
        self.record(item.number, "state", Some(&item.state), Some(to))
    }

    /// Brings what an item stands in, and on upwards, into the state that follows from what it holds: open while
    /// anything in it is, else done if anything in it was done, else not needed. What holds nothing is not done; it
    /// can be closed by hand. Returns what changed.
    fn settle(&self, db: &Database, mut place: Option<i64>) -> Result<Vec<Item>> {
        let states = &self.config.states;
        let mut settled = Vec::new();
        while let Some(number) = place {
            let holder = db.item(number)?;
            // Of what it holds: whether anything is unfinished, whether anything was done, and whether there is any.
            let (open, done, any): (bool, bool, bool) = self
                .conn
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM items WHERE place = ?1 AND state IN (SELECT value FROM json_each(?2))),
                         EXISTS(SELECT 1 FROM items WHERE place = ?1 AND state = ?3),
                         EXISTS(SELECT 1 FROM items WHERE place = ?1)",
                )?
                .query_row(params![number, db.unfinished_states(), states.done], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
            let (to, why) = if open {
                (&states.new, "something that it holds is not finished")
            } else if done {
                (&states.done, "all that it holds is finished")
            } else if any {
                (&states.dropped, "all that it holds is finished")
            } else {
                (&states.new, "it holds nothing")
            };
            let finished = states.is_finished(&holder.state);
            let stays = holder.state == *to
                || (*to == states.new && !finished)
                || (!any && holder.state == states.dropped);
            if stays {
                break;
            }
            let change = Change {
                reason: Some(why),
                ..*self
            };
            if finished && *to != states.new {
                // From one finished state to the other it goes by way of the first.
                change.set_state(db, &holder, &states.new, false)?;
            }
            change.set_state(db, &db.item(number)?, to, false)?;
            let holder = db.item(number)?;
            db.check_gates(&holder, true)?;
            place = holder.place;
            settled.push(holder);
        }
        Ok(settled)
    }

    /// What follows for others when an item was made, moved, or came into another state: `before` is how it was.
    fn follow(&self, db: &Database, before: Option<&Item>, item: Item) -> Result<Updated> {
        let states = &self.config.states;
        let mut settled = Vec::new();
        let old_place = before.and_then(|before| before.place);
        if old_place != item.place {
            settled = self.settle(db, old_place)?;
        }
        if before.is_none_or(|before| before.state != item.state || before.place != item.place) {
            settled.extend(self.settle(db, item.place)?);
        }
        // One that changed twice stands there once, as it is now.
        let mut seen = HashSet::new();
        settled.retain(|item| seen.insert(item.number));
        for item in &mut settled {
            *item = db.item(item.number)?;
        }
        let (finished_with_it, opened_with_it): (Vec<Item>, Vec<Item>) = settled
            .into_iter()
            .partition(|item| states.is_finished(&item.state));
        let mut finished: Vec<i64> = finished_with_it.iter().map(|item| item.number).collect();
        if states.is_finished(&item.state)
            && before.is_some_and(|before| !states.is_finished(&before.state))
        {
            finished.push(item.number);
        }
        let can_start_now = if finished.is_empty() {
            Vec::new()
        } else {
            self.freed_by(db, &finished)?
        };
        Ok(Updated {
            item,
            finished_with_it,
            opened_with_it,
            can_start_now,
        })
    }

    /// The new work that waited for one of these, or stands in something that did, and waits for nothing now.
    fn freed_by(&self, db: &Database, finished: &[i64]) -> Result<Vec<String>> {
        let waited: Vec<(i64, String)> = rows(
            self.conn,
            "WITH RECURSIVE waited(n) AS (
                 SELECT d.item FROM json_each(?1) f JOIN needs d ON d.needs = f.value
                 UNION SELECT i.number FROM waited JOIN items i ON i.place = waited.n)
             SELECT i.number, i.id FROM items i
             WHERE i.number IN (SELECT n FROM waited) AND i.state = ?2
                 AND i.kind IN (SELECT value FROM json_each(?3)) ORDER BY i.number",
            params![
                json_list(finished.iter().copied()),
                self.config.states.new,
                json_list(self.config.work_kinds())
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let numbers: Vec<i64> = waited.iter().map(|(number, _)| *number).collect();
        let blockers = db.blockers(&numbers)?;
        let free = waited
            .into_iter()
            .filter(|(number, _)| !blockers.contains_key(number));
        Ok(free.map(|(_, id)| id).collect())
    }
}

impl Database {
    /// Makes an item with everything it is given: all of it, or nothing.
    pub fn create(&self, author: &Author, new: NewItem) -> Result<Updated> {
        self.change(author, None, |change| {
            let names = new.fields.iter().map(|(field, _)| field.as_str());
            change.config.check_fields(&new.kind, names)?;
            let (priority, place) = self.check_given(&new)?;
            change.check_title(&new.title)?;
            change.check_priority(priority)?;
            let (project, holder) = change.place(&new.kind, place)?;
            let prefix = projects::by_number(change.conn, project)?.prefix;
            let (id, long_id) = ids::new_ids(change.conn, &prefix)?;
            run(
                change.conn,
                "INSERT INTO items (id, long_id, project, place, kind, title, state, priority)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    long_id,
                    project,
                    holder.map(|holder| holder.number),
                    new.kind,
                    new.title,
                    change.config.states.new,
                    priority
                ],
            )?;
            let item = self.item(change.conn.last_insert_rowid())?;
            change.record(item.number, "created", None, Some(&new.kind))?;
            for (field, text) in &new.fields {
                change.put_field(item.number, field, text)?;
            }
            change.set_memories(Of::Item(item.number), &new.memories)?;
            for needed in &new.needs {
                change.add_need(&item, &ids::find(change.conn, needed)?)?;
            }
            for waiting in &new.needed_by {
                change.add_need(&ids::find(change.conn, waiting)?, &item)?;
            }
            search::index(change.conn, change.config, item.number)?;
            self.check_gates(&item, true)?;
            change.follow(self, None, item)
        })
    }

    /// Changes an item: all of it, or nothing.
    pub fn update(&self, author: &Author, id: &str, wanted: ItemChange) -> Result<Updated> {
        self.change(author, wanted.reason.as_deref(), |change| {
            let item = ids::find(change.conn, id)?;
            change.check_holder(self, &item, wanted.force)?;
            let names = wanted.fields.iter().map(|(field, _)| field.as_str());
            change.config.check_fields(&item.kind, names)?;
            if let Some(title) = wanted.title.as_ref().filter(|title| **title != item.title) {
                change.check_title(title)?;
                run(
                    change.conn,
                    "UPDATE items SET title = ?2 WHERE number = ?1",
                    params![item.number, title],
                )?;
                change.record(item.number, "title", Some(&item.title), Some(title))?;
            }
            if let Some(priority) = wanted.priority.filter(|p| *p != item.priority) {
                change.check_priority(priority)?;
                run(
                    change.conn,
                    "UPDATE items SET priority = ?2 WHERE number = ?1",
                    [item.number, priority],
                )?;
                let (old, new) = (item.priority.to_string(), priority.to_string());
                change.record(item.number, "priority", Some(&old), Some(&new))?;
            }
            change.set_fields(self, &item, &wanted.fields)?;
            if wanted.title.is_some() || !wanted.fields.is_empty() {
                search::index(change.conn, change.config, item.number)?;
            }
            if let Some(memories) = &wanted.memories {
                change.set_memories(Of::Item(item.number), memories)?;
            }
            if let Some(place) = &wanted.place {
                change.move_to(&item, place)?;
            }
            if let Some(state) = &wanted.state {
                change.set_state(self, &item, state, wanted.force)?;
            }
            let before = item;
            let item = self.item(before.number)?;
            self.check_gates(&item, item.state != before.state)?;
            if wanted.memories.is_some() || wanted.place.is_some() {
                self.check_heirs(Of::Item(item.number))?;
            }
            change.follow(self, Some(&before), item)
        })
    }

    pub(super) fn item(&self, number: i64) -> Result<Item> {
        Ok(self
            .conn
            .prepare_cached("SELECT * FROM items_shown WHERE number = ?1")?
            .query_row([number], parse_item)?)
    }

    /// One text of an item.
    pub(super) fn field(&self, item: i64, field: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT text FROM fields WHERE item = ?1 AND field = ?2")?
            .query_row(params![item, field], |row| row.get(0))
            .optional()?)
    }

    /// The texts of an item, in the order of the settings.
    pub fn fields(&self, item: &Item) -> Result<Vec<(String, String)>> {
        let mut texts: Vec<(String, String)> = rows(
            &self.conn,
            "SELECT field, text FROM fields WHERE item = ?1",
            [item.number],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let order = &self.config.kind(&item.kind)?.fields;
        texts.sort_by_key(|(field, _)| order.get_index_of(field));
        Ok(texts)
    }
}
