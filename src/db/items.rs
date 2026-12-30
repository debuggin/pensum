//! Items: making and changing them, and what follows when one is finished.

use super::graph::Direction;
use super::memories::{Of, named_by};
use super::{Change, Database, ids, json_list, rows, run, search, vectors};
use crate::config::{TITLE, a};
use crate::error::{ErrorCode, ToolError};
use crate::ids::new_ids;
use crate::types::{Author, Item, Urgency, ms_to_text};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};
use std::collections::HashSet;

/// How much of a memory's id or of a hash has to be given for it to be taken away.
const SURE: usize = 7;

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

/// What changes in an item. What is not given stays as it is. Lists and links are added to.
#[derive(Debug, Default)]
pub struct ItemChange {
    pub title: Option<String>,
    pub priority: Option<i64>,
    pub place: Option<String>,
    /// More that it waits for.
    pub needs: Vec<String>,
    /// More that waits for it.
    pub needed_by: Vec<String>,
    pub memories: Vec<String>,
    pub fields: Vec<(String, String)>,
    /// The change tool takes whole texts only for empty fields.
    pub fill_only: bool,
    /// What goes from its links, its memories, its fields that are lists and its comments.
    pub remove: Vec<String>,
    /// A passage of its texts or comments, and what stands there instead.
    pub passage: Option<(String, String)>,
    pub state: Option<String>,
    /// Kept in the history with the change.
    pub reason: Option<String>,
    /// Said about it with the change.
    pub comment: Option<String>,
}

/// A changed item and what followed from it.
#[derive(Debug)]
pub struct Updated {
    pub item: Item,
    /// Who else held it when it was changed.
    pub held_by: Option<Author>,
    /// What was changed in it, by the names in its history.
    pub changed: Vec<String>,
    /// Those it was to make possible that hold it, and so wait for it anyway.
    pub waits_anyway: Vec<String>,
    /// What it stands in and was finished with it, because all it holds is finished now.
    pub finished_with_it: Vec<Item>,
    /// What it stands in and was opened again, because it holds something unfinished now.
    pub opened_with_it: Vec<Item>,
    /// The work that waited for them and can start now.
    pub can_start_now: Vec<(String, String)>,
}

/// Which call an item is looked at for, so that a refusal can name the one that is right.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// It is being made.
    Add,
    /// It is what the call is about, and came into its state with it.
    Entering,
    /// It is what the call is about.
    Change,
    /// It follows from a change of another.
    Other,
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

    fn set_title(&self, item: &Item, title: &str) -> Result<()> {
        if item.title == title {
            return Ok(());
        }
        self.check_title(title)?;
        run(
            self.conn,
            "UPDATE items SET title = ?2 WHERE number = ?1",
            params![item.number, title],
        )?;
        self.record(item.number, "title", Some(&item.title), Some(title))
    }

    /// Refuses texts that the fields of a kind cannot hold.
    fn check_texts(&self, kind: &str, fields: &[(String, String)]) -> Result<()> {
        let definitions = &self.config.kind(kind)?.fields;
        for (field, text) in fields {
            if let Some(definition) = definitions.get(field) {
                definition.check(field, text)?;
            }
        }
        Ok(())
    }

    /// Makes these wait for an item. One that holds it waits for it anyway and gets no link; returned are the ids of
    /// those.
    fn make_possible(&self, db: &Database, item: &Item, waiting: &[String]) -> Result<Vec<String>> {
        let mut anyway = Vec::new();
        let above = db.walk(item.number, Direction::Above)?;
        for waiting in waiting {
            let waiting = ids::find(self.conn, waiting)?;
            if above.iter().any(|holder| holder.id == waiting.id) {
                anyway.push(waiting.id);
            } else {
                self.add_need(&waiting, item)?;
            }
        }
        Ok(anyway)
    }

    /// Takes links, memories and comments away and adds the new memories. Returned are the fields as they are to be: a text as it
    /// was given, a list with what was added and without what goes. `ends` gets the items whose links went.
    fn take_away(
        &self,
        db: &Database,
        item: &Item,
        wanted: &ItemChange,
        ends: &mut Vec<Item>,
    ) -> Result<Vec<(String, String)>> {
        let mut memories = named_by(self.conn, Of::Item(item.number))?;
        for memory in &wanted.memories {
            if !memories.contains(memory) {
                memories.push(memory.clone());
            }
        }
        let mut fields = wanted.fields.clone();
        let mut lists: Vec<(&String, Vec<String>)> = Vec::new();
        for (name, _) in self
            .config
            .kind(&item.kind)?
            .fields
            .iter()
            .filter(|(_, f)| f.list)
        {
            let given = fields.iter().position(|(field, _)| field == name);
            let given = given.map(|at| fields.remove(at).1);
            let there = db.field(item.number, name)?;
            let both = [there, given].into_iter().flatten();
            let mut words: Vec<String> = Vec::new();
            for word in both.flat_map(|text| text.lines().map(String::from).collect::<Vec<_>>()) {
                if !word.is_empty() && !words.contains(&word) {
                    words.push(word);
                }
            }
            lists.push((name, words));
        }
        let mut unknown = Vec::new();
        for gone in &wanted.remove {
            // The beginning of a word does, as long as it is the beginning of one only.
            let begins = |word: &&String| {
                *word == gone || (gone.len() >= SURE && word.starts_with(gone.as_str()))
            };
            let all = || {
                memories
                    .iter()
                    .chain(lists.iter().flat_map(|(_, words)| words))
            };
            if all().filter(begins).count() == 1 {
                memories.retain(|word| !begins(&word));
                for (_, words) in &mut lists {
                    words.retain(|word| !begins(&word));
                }
                continue;
            }
            let comments = db.comments(item.number)?;
            if let Some(comment) = comments.iter().find(|comment| comment.name() == *gone) {
                self.remove_comment(item.number, comment)?;
                continue;
            }
            let linked = match ids::find(self.conn, gone) {
                Ok(other) => {
                    let went = self.remove_need(item, &other)? | self.remove_need(&other, item)?;
                    ends.push(other);
                    went
                }
                Err(e) if e.is::<ToolError>() => false,
                Err(e) => return Err(e),
            };
            if !linked {
                unknown.push(format!("'{gone}'"));
            }
        }
        if !unknown.is_empty() {
            let inherited = db.memories(item)?;
            let from = inherited.iter().find(|memory| {
                memory.from != item.id && unknown.contains(&format!("'{}'", memory.memory))
            });
            let why = match from {
                Some(memory) => format!(
                    ". The memory {} is named by {}; take it away there",
                    memory.memory, memory.from
                ),
                None => String::new(),
            };
            return Err(ToolError::invalid_value(
                "remove",
                format!(
                    "{} is none of the links, memories, commits and comments of {}{why}. To take a text away, give it as old and leave new empty",
                    unknown.join(", "),
                    item.id
                ),
            )
            .into());
        }
        self.set_memories(Of::Item(item.number), &memories)?;
        fields.extend(
            lists
                .into_iter()
                .map(|(name, words)| (name.clone(), words.join("\n"))),
        );
        Ok(fields)
    }

    /// Puts one passage in the place of another, which must stand once in the texts and comments of the item.
    fn change_passage(&self, db: &Database, item: &Item, old: &str, new: &str) -> Result<()> {
        let title = db.item(item.number)?.title;
        let mut texts = vec![(TITLE.to_string(), title)];
        texts.extend(db.fields(item)?);
        let comments = db.comments(item.number)?;
        texts.extend(comments.iter().map(|c| (c.name(), c.text.clone())));
        let count = |text: &str| {
            if old.is_empty() {
                0
            } else {
                text.matches(old).count()
            }
        };
        let found: Vec<&(String, String)> = texts.iter().filter(|(_, t)| count(t) > 0).collect();
        let refuse = |why: String| Err(ToolError::invalid_value("old", why).into());
        match found.as_slice() {
            [] => refuse(format!(
                "no text of {0} and no comment on it has this passage. It must be given exactly as it stands there; read(id=\"{0}\") shows it",
                item.id
            )),
            [(field, text)] if count(text) == 1 => {
                let text = text.replacen(old, new, 1);
                if field == TITLE {
                    return self.set_title(item, &text);
                }
                if let Some(comment) = comments.iter().find(|comment| comment.name() == *field) {
                    return self.set_comment(item.number, comment, &text);
                }
                let changed = [(field.clone(), text)];
                self.check_texts(&item.kind, &changed)?;
                self.set_fields(db, item, &changed)
            }
            several => {
                let names: Vec<&str> = several.iter().map(|(field, _)| field.as_str()).collect();
                refuse(format!(
                    "the passage stands more than once in {}, in {}. Give more of it, so that it stands there once",
                    item.id,
                    names.join(", ")
                ))
            }
        }
    }

    /// The refusal of a priority for what organises others, with the call that puts it right.
    fn takes_none(kind: &str, put_right: &str) -> ToolError {
        ToolError::invalid_value(
            "priority",
            format!(
                "{} takes none, because it always counts as urgent as the most urgent item in it. {put_right}",
                a(kind)
            ),
        )
    }

    fn check_priority(&self, priority: i64) -> Result<()> {
        if self.config.priorities.contains_key(&priority) {
            return Ok(());
        }
        Err(ToolError::invalid_value(
            "priority",
            format!("there is no {priority}. {}", self.config.levels()),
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

    /// Brings an item into a state, if a way leads there and nobody else is at work on it. Whether it has what the
    /// gates ask for there is looked at when all of the change is made.
    fn set_state(&self, db: &Database, item: &Item, to: &str) -> Result<()> {
        let states = &self.config.states;
        let refuse = |code, why: String| Err(ToolError::new(code, why).into());
        let id = &item.id;
        if to == states.held {
            if self.config.kind(&item.kind)?.organises() {
                return refuse(
                    ErrorCode::Invalid,
                    format!(
                        "{id} is {}: it has no work of its own, so nobody claims it. Claim something that it holds; read shows what",
                        a(&item.kind)
                    ),
                );
            }
            if let Some(holder) = item.holder {
                if db.same(holder, self.author)? {
                    return Ok(());
                }
                return refuse(
                    ErrorCode::Held,
                    format!(
                        "{id} is claimed by {} since {}. next shows what else there is. If they are gone, claim(id=\"{id}\", give_back=\"<how you know>\") frees it; then claim it",
                        db.author(holder)?,
                        db.in_state_since(item.number)?
                            .map(ms_to_text)
                            .unwrap_or_default()
                    ),
                );
            }
        }
        if item.state == to {
            return Ok(());
        }
        if !states.ways_from(&item.state).iter().any(|way| way == to) {
            return refuse(
                ErrorCode::Invalid,
                format!(
                    "{id} is {}. To go on with it: change(id=\"{id}\", state=\"{}\", reason=\"...\") first",
                    item.state, states.new
                ),
            );
        }
        if to == states.held {
            let blockers = db.blockers_of(item)?;
            if !blockers.is_empty() {
                return refuse(
                    ErrorCode::Waits,
                    format!(
                        "{id} waits for {}, which must be finished first. next shows what can start",
                        blockers.join(", ")
                    ),
                );
            }
        }
        let holder = (to == states.held).then_some(self.author);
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
                change.set_state(db, &holder, &states.new)?;
            }
            change.set_state(db, &db.item(number)?, to)?;
            let holder = db.item(number)?;
            db.check_gates(&holder, By::Other)?;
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
            held_by: None,
            changed: Vec::new(),
            waits_anyway: Vec::new(),
            finished_with_it,
            opened_with_it,
            can_start_now,
        })
    }

    /// The new work that waited for one of these, or stands in something that did, and waits for nothing now.
    fn freed_by(&self, db: &Database, finished: &[i64]) -> Result<Vec<(String, String)>> {
        let waited: Vec<(i64, (String, String))> = rows(
            self.conn,
            "WITH RECURSIVE waited(n) AS (
                 SELECT d.item FROM json_each(?1) f JOIN needs d ON d.needs = f.value
                 UNION SELECT i.number FROM waited JOIN items i ON i.place = waited.n)
             SELECT i.number, i.id, i.title FROM items i
             WHERE i.number IN (SELECT n FROM waited) AND i.state = ?2
                 AND i.kind IN (SELECT value FROM json_each(?3)) ORDER BY i.number",
            params![
                json_list(finished.iter().copied()),
                self.config.states.new,
                json_list(self.config.work_kinds())
            ],
            |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))),
        )?;
        let numbers: Vec<i64> = waited.iter().map(|(number, _)| *number).collect();
        let blockers = db.blockers(&numbers)?;
        let free = waited
            .into_iter()
            .filter(|(number, _)| !blockers.contains_key(number));
        Ok(free.map(|(_, item)| item).collect())
    }
}

impl Database {
    /// Makes an item with everything it is given: all of it, or nothing.
    pub fn create(&self, author: &Author, new: NewItem) -> Result<Updated> {
        self.change(author, None, |change| {
            let names = new.fields.iter().map(|(field, _)| field.as_str());
            change.config.check_fields(&new.kind, names)?;
            let given = self.check_given(&new);
            if let Some(priority) = new.priority {
                if change.config.kind(&new.kind)?.organises() {
                    let mut told = Change::takes_none(
                        &new.kind,
                        "Nothing was added. To put it right: add again with all you gave but priority, and give one \
                         to each item you put in it",
                    );
                    // What else is wrong is told with it, so that the next call can be right.
                    if let Err(lacks) = &given {
                        told.message.push_str(&format!("\n{lacks:#}"));
                    }
                    return Err(told.into());
                }
                change.check_priority(priority)?;
            }
            let place = given?;
            change.check_title(&new.title)?;
            let (project, holder) = change.place(self, &new.kind, place)?;
            let (id, long_id) = new_ids(change.conn, ids::LETTER, "items")?;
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
                    new.priority
                ],
            )?;
            let item = self.item(change.conn.last_insert_rowid())?;
            change.record(item.number, "created", None, Some(&new.kind))?;
            change.check_texts(&new.kind, &new.fields)?;
            for (field, text) in &new.fields {
                change.put_field(item.number, field, text)?;
            }
            change.set_memories(Of::Item(item.number), &new.memories)?;
            for needed in &new.needs {
                change.add_need(&item, &ids::find(change.conn, needed)?)?;
            }
            let waits_anyway = change.make_possible(self, &item, &new.needed_by)?;
            search::index(change.conn, change.config, item.number)?;
            vectors::changed(change.conn, item.number)?;
            self.check_gates(&item, By::Add)?;
            Ok(Updated {
                waits_anyway,
                ..change.follow(self, None, item)?
            })
        })
    }

    /// Changes an item: all of it, or nothing.
    pub fn update(&self, author: &Author, id: &str, wanted: ItemChange) -> Result<Updated> {
        self.change(author, wanted.reason.as_deref(), |change| {
            let item = ids::find(change.conn, id)?;
            let entries = self.entries(item.number)?;
            let names = wanted.fields.iter().map(|(field, _)| field.as_str());
            change.config.check_fields(&item.kind, names)?;
            if wanted.fill_only {
                let occupied = |field: &str| {
                    ToolError::invalid_value(
                        field,
                        "this field already holds text. Give old and new to replace one passage",
                    )
                };
                if wanted.title.is_some() && !item.title.is_empty() {
                    return Err(occupied(TITLE).into());
                }
                let fields = &self.config.kind(&item.kind)?.fields;
                for (field, _) in &wanted.fields {
                    if !fields[field].list && self.field(item.number, field)?.is_some() {
                        return Err(occupied(field).into());
                    }
                }
            }
            change.check_texts(&item.kind, &wanted.fields)?;
            if let Some(title) = &wanted.title {
                change.set_title(&item, title)?;
            }
            if let Some(priority) = wanted.priority.filter(|p| Some(*p) != item.priority) {
                if self.config.kind(&item.kind)?.organises() {
                    let level = match self.config.priorities.contains_key(&priority) {
                        true => priority.to_string(),
                        false => "<number>".to_string(),
                    };
                    let place = &self.config.links.place.name;
                    let id = &item.id;
                    // Only a call that would be taken is named.
                    let more = match self.urgency(&item)? {
                        Urgency {
                            priority: Some(now),
                            from: Some(from),
                        } => format!(
                            "It is P{now} now, from {from}. To make it more urgent: change(id=\"<an item in it>\", \
                             priority={level}); read(id=\"{id}\") shows them"
                        ),
                        _ => format!(
                            "Nothing unfinished is in it now; it is as urgent as what you add({place}=\"{id}\", \
                             priority={level}, ...)"
                        ),
                    };
                    let put_right = format!(
                        "Nothing was changed. To put it right: change again without priority. {more}"
                    );
                    return Err(Change::takes_none(&item.kind, &put_right).into());
                }
                change.check_priority(priority)?;
                run(
                    change.conn,
                    "UPDATE items SET priority = ?2 WHERE number = ?1",
                    [item.number, priority],
                )?;
                let old = item.priority.map(|old| old.to_string());
                change.record(
                    item.number,
                    "priority",
                    old.as_deref(),
                    Some(&priority.to_string()),
                )?;
            }
            if let Some(place) = &wanted.place {
                change.move_to(self, &item, place)?;
            }
            let mut ends = Vec::new();
            for needed in &wanted.needs {
                let needed = ids::find(change.conn, needed)?;
                change.add_need(&item, &needed)?;
                ends.push(needed);
            }
            let waits_anyway = change.make_possible(self, &item, &wanted.needed_by)?;
            let lists = change.take_away(self, &item, &wanted, &mut ends)?;
            change.set_fields(self, &item, &lists)?;
            if let Some((old, new)) = &wanted.passage {
                change.change_passage(self, &item, old, new)?;
            }
            let changed = self.changed_since(item.number, entries)?;
            let fields = &self.config.kind(&item.kind)?.fields;
            if changed
                .iter()
                .any(|what| what == TITLE || fields.contains_key(what))
            {
                search::index(change.conn, change.config, item.number)?;
                vectors::changed(change.conn, item.number)?;
            }
            if let Some(state) = &wanted.state {
                change.set_state(self, &item, state)?;
            }
            if let Some(text) = &wanted.comment {
                change.comment(item.number, text)?;
            }
            let before = item;
            let item = self.item(before.number)?;
            let entered = item.state != before.state;
            self.check_gates(&item, if entered { By::Entering } else { By::Change })?;
            self.check_links(&ends)?;
            if !wanted.remove.is_empty() || wanted.place.is_some() {
                self.check_heirs(Of::Item(item.number))?;
            }
            let held_by = match before.holder {
                Some(holder) if !self.same(holder, change.author)? => Some(self.author(holder)?),
                _ => None,
            };
            Ok(Updated {
                held_by,
                changed: self.changed_since(item.number, entries)?,
                waits_anyway,
                ..change.follow(self, Some(&before), item)?
            })
        })
    }

    /// The number of the newest item.
    pub fn newest(&self) -> Result<i64> {
        let newest = "SELECT MAX(number) FROM items";
        Ok(self
            .conn
            .prepare_cached(newest)?
            .query_row([], |row| row.get(0))?)
    }

    pub(super) fn item(&self, number: i64) -> Result<Item> {
        Ok(self
            .conn
            .prepare_cached("SELECT * FROM items_shown WHERE number = ?1")?
            .query_row([number], parse_item)?)
    }

    /// Whether two authors are the same caller: one conversation, or one person.
    fn same(&self, one: i64, other: i64) -> Result<bool> {
        Ok(one == other || self.author(one)?.is_same(&self.author(other)?))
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
