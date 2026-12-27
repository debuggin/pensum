//! The gates: what an item must have to be in its state. They are asked after every change of an item, wherever it
//! comes from, and before the change is kept; so what is refused is refused whole.
//!
//! What a gate asks for is a condition in SQL, one for a single item and for all that lack something.

use super::graph::Direction;
use super::items::{By, NewItem};
use super::memories::{Of, named_by};
use super::{Conditions, Database, json_list, projects, rows};
use crate::config::{Gate, MEMORIES, MEMORIES_HELP, Need, PRIORITY, REASON, TITLE, a};
use crate::error::{ErrorCode, Lack, Missing, ToolError};
use crate::types::Item;
use anyhow::Result;
use rusqlite::{ToSql, params};

/// How many items a refusal names at the most; it may be about a whole store.
const NAMED: usize = 10;

/// How many of those that a new item could stand in are named.
const PLACES: usize = 15;

/// The condition that an item stands in this one, or in one that does.
const BELOW: &str = "i.number IN (WITH RECURSIVE below(n) AS (
         SELECT number FROM items WHERE place = ?
         UNION ALL SELECT m.number FROM below JOIN items m ON m.place = below.n)
     SELECT n FROM below)";

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// The refusal of a change that would leave so many items without what they need; the first of them are given.
fn refusal(mut missing: Vec<Missing>, count: usize) -> anyhow::Error {
    missing.truncate(NAMED);
    let mut told: Vec<String> = missing.iter().map(Missing::to_string).collect();
    if count > NAMED {
        told.push(format!("So it is with {count} items; these are the first."));
    }
    ToolError::new(ErrorCode::GateNotMet, told.join("\n")).into()
}

impl Database {
    /// Refuses a change of an item if the gates ask for something that it does not have now.
    pub(super) fn check_gates(&self, item: &Item, by: By) -> Result<()> {
        match self.missing(item, by, |_| true)? {
            Some(missing) => Err(refusal(vec![missing], 1)),
            None => Ok(()),
        }
    }

    /// Refuses a change of links if one of these items is left without a link that the gates ask for.
    pub(super) fn check_links(&self, items: &[Item]) -> Result<()> {
        let order = &self.config.links.order;
        let is_link = |need: &Need| [&order.name, &order.back].contains(&need.subject());
        let mut missing = Vec::new();
        for item in items {
            missing.extend(self.missing(item, By::Other, is_link)?);
        }
        if missing.is_empty() {
            return Ok(());
        }
        let count = missing.len();
        Err(refusal(missing, count))
    }

    /// Refuses the content of the store if any item in it lacks something.
    pub(super) fn check_all_gates(&self) -> Result<()> {
        self.check_where(Conditions::default(), |_| true)
    }

    /// Refuses a change that takes the last memory from what stands in this and inherited it. While one holds here, it
    /// holds for all below as well.
    pub(super) fn check_heirs(&self, of: Of) -> Result<()> {
        let mut heirs = Conditions::default();
        let holds = match of {
            Of::Item(number) => {
                heirs.add(BELOW, Some(number));
                !self.memories(&self.item(number)?)?.is_empty()
            }
            Of::Project(number) => {
                heirs.add("i.project = ?", Some(number));
                !named_by(&self.conn, of)?.is_empty()
            }
        };
        if holds {
            return Ok(());
        }
        self.check_where(heirs, |need| need.subject() == MEMORIES)
    }

    /// Refuses a change if one of the items that fit lacks something of what is asked.
    fn check_where(&self, mut wanted: Conditions, asked: impl Fn(&Need) -> bool) -> Result<()> {
        self.only_lacking(&mut wanted, &asked);
        let numbers = self.numbers(&wanted, "ORDER BY i.number")?;
        let mut missing = Vec::new();
        for number in numbers.iter().take(NAMED) {
            missing.extend(self.missing(&self.item(*number)?, By::Other, &asked)?);
        }
        if missing.is_empty() {
            return Ok(());
        }
        Err(refusal(missing, numbers.len()))
    }

    /// Adds that the item lacks something of what a gate asks for and is asked here.
    fn only_lacking(&self, wanted: &mut Conditions, asked: impl Fn(&Need) -> bool) {
        let mut lacking = Vec::new();
        for kind in self.config.kinds.keys() {
            for state in self.config.states.names() {
                let gates = self.config.gates_of(kind, state);
                let needs: Vec<&Need> = gates
                    .flat_map(|gate| &gate.needs)
                    .filter(|need| asked(need))
                    .collect();
                if needs.is_empty() {
                    continue;
                }
                wanted.values.push(Box::new(kind.clone()));
                wanted.values.push(Box::new(state.to_string()));
                let met = needs.iter().map(|need| self.met(need, &mut wanted.values));
                let met: Vec<String> = met.collect();
                lacking.push(format!(
                    "(i.kind = ? AND i.state = ? AND NOT ({}))",
                    met.join(" AND ")
                ));
            }
        }
        lacking.push("FALSE".to_string());
        wanted.always(&format!("({})", lacking.join(" OR ")));
    }

    /// The condition that an item `i` has what is needed. Its values are added to these.
    fn met(&self, need: &Need, values: &mut Vec<Box<dyn ToSql>>) -> String {
        match need {
            Need::Name(name) => match (self.direction(name), name.as_str()) {
                // Every item has its place; that of the topmost is the project.
                (Some(Direction::Above), _) | (_, TITLE | PRIORITY) => "TRUE".to_string(),
                (Some(Direction::Before), _) => {
                    "EXISTS(SELECT 1 FROM needs WHERE item = i.number)".to_string()
                }
                (Some(Direction::After), _) => {
                    "EXISTS(SELECT 1 FROM needs WHERE needs = i.number)".to_string()
                }
                (Some(Direction::Below), _) => {
                    "EXISTS(SELECT 1 FROM items WHERE place = i.number)".to_string()
                }
                // Its own, those of its project and those of all it stands in hold for it.
                (_, MEMORIES) => "(EXISTS(SELECT 1 FROM memories WHERE item = i.number)
                     OR EXISTS(SELECT 1 FROM memories WHERE project = i.project)
                     OR EXISTS(WITH RECURSIVE above(n) AS (
                             SELECT i.place
                             UNION ALL SELECT p.place FROM above JOIN items p ON p.number = above.n)
                         SELECT 1 FROM above JOIN memories m ON m.item = above.n))"
                    .to_string(),
                // The reason of the change into the state it is in, if that is more than blanks.
                (_, REASON) => "COALESCE((SELECT TRIM(reason, char(9, 10, 13, 32)) FROM history
                     WHERE item = i.number AND what = 'state' ORDER BY number DESC LIMIT 1), '') <> ''"
                    .to_string(),
                (_, field) => {
                    values.push(Box::new(field.to_string()));
                    "EXISTS(SELECT 1 FROM fields WHERE item = i.number AND field = ?)".to_string()
                }
            },
            Need::Every { every, states } => {
                let names = self.config.states.names().into_iter();
                let others = names.filter(|name| !states.iter().any(|state| state == name));
                values.push(Box::new(json_list(others)));
                format!("NOT {}", self.linked_in_states(every))
            }
            Need::Some { some, states } => {
                values.push(Box::new(json_list(states.iter().cloned())));
                self.linked_in_states(some)
            }
        }
    }

    /// The condition that a link of the item `i` leads to one that is in one of the states in a list.
    fn linked_in_states(&self, link: &str) -> String {
        let linked = match self.direction(link) {
            Some(Direction::Before) => {
                "needs d JOIN items o ON o.number = d.needs WHERE d.item = i.number"
            }
            Some(Direction::After) => {
                "needs d JOIN items o ON o.number = d.item WHERE d.needs = i.number"
            }
            Some(Direction::Above) => "items o WHERE o.number = i.place",
            Some(Direction::Below) => "items o WHERE o.place = i.number",
            None => "items o WHERE FALSE",
        };
        format!("EXISTS(SELECT 1 FROM {linked} AND o.state IN (SELECT value FROM json_each(?)))")
    }

    /// What the gates ask of an item as it is now, and it does not have.
    pub(super) fn missing(
        &self,
        item: &Item,
        by: By,
        asked: impl Fn(&Need) -> bool,
    ) -> Result<Option<Missing>> {
        let gates: Vec<(&Gate, Vec<&Need>)> = self
            .config
            .gates_of(&item.kind, &item.state)
            .map(|gate| (gate, gate.needs.iter().filter(|need| asked(need)).collect()))
            .collect();
        let needs: Vec<&Need> = gates.iter().flat_map(|(_, needs)| needs).copied().collect();
        if needs.is_empty() {
            return Ok(None);
        }
        let mut values = Vec::new();
        let conditions: Vec<String> = needs
            .iter()
            .map(|need| self.met(need, &mut values))
            .collect();
        values.push(Box::new(item.number));
        let sql = format!(
            "SELECT {} FROM items i WHERE i.number = ?",
            conditions.join(", ")
        );
        let met: Vec<bool> = self
            .conn
            .prepare_cached(&sql)?
            .query_row(rusqlite::params_from_iter(values.iter()), |row| {
                (0..needs.len()).map(|column| row.get(column)).collect()
            })?;
        let mut met = met.into_iter();
        let mut lacks = Vec::new();
        let mut unmet = Vec::new();
        for (gate, needs) in gates {
            let mut told = Vec::new();
            for need in needs {
                if met.next() == Some(false) {
                    told.push(self.lack(item, need)?);
                    unmet.push(need);
                }
            }
            if !told.is_empty() {
                lacks.push(Lack {
                    needs: told,
                    why: gate.why.clone(),
                });
            }
        }
        if lacks.is_empty() {
            return Ok(None);
        }
        let what = match by {
            By::Add => "Nothing was added".to_string(),
            By::Entering => format!("{} cannot be {}", item.id, item.state),
            By::Change | By::Other => format!("{} cannot be left so", item.id),
        };
        Ok(Some(Missing {
            what,
            lacks,
            put_right: self.put_right(item, by, &unmet)?,
        }))
    }

    /// A need that is not met, as the refusal names it.
    fn lack(&self, item: &Item, need: &Need) -> Result<String> {
        Ok(match need {
            Need::Name(name) => self.told(&item.kind, name),
            Need::Every { every, states } => format!(
                "{every} only what is {}, unlike {}",
                states.join(" or "),
                self.outside(item, every, states)?.join(", ")
            ),
            Need::Some { some, states } => {
                format!("{some} something that is {}", states.join(" or "))
            }
        })
    }

    /// What a link leads to that is in none of these states.
    fn outside(&self, item: &Item, link: &str, states: &[String]) -> Result<Vec<String>> {
        let Some(direction) = self.direction(link) else {
            return Ok(Vec::new());
        };
        let linked = self.neighbours(item.number, direction)?.into_iter();
        Ok(linked
            .filter(|other| !states.contains(&other.state))
            .map(|other| other.id)
            .collect())
    }

    fn direction(&self, link: &str) -> Option<Direction> {
        let links = &self.config.links;
        [
            (&links.order.name, Direction::Before),
            (&links.order.back, Direction::After),
            (&links.place.name, Direction::Above),
            (&links.place.back, Direction::Below),
        ]
        .into_iter()
        .find_map(|(name, direction)| (name == link).then_some(direction))
    }

    /// What is needed, with what it is.
    fn told(&self, kind: &str, name: &str) -> String {
        let config = &self.config;
        let field = config
            .kinds
            .get(kind)
            .and_then(|kind| kind.fields.get(name));
        let help = match (field, name) {
            (Some(field), _) => field.help.clone(),
            (_, PRIORITY) => config.levels(),
            (_, MEMORIES) => MEMORIES_HELP.to_string(),
            (_, name) if name == config.links.place.name => self.places(kind).unwrap_or_default(),
            _ => return name.to_string(),
        };
        format!("{name} ({help})")
    }

    /// What an item of a kind can stand in, for one who does not know the ids: the unfinished ones, the newest first.
    pub(super) fn places(&self, kind: &str) -> Result<String> {
        let config = &self.config;
        let holding = config.kinds.iter();
        let holding = holding.filter(|(_, holder)| holder.holds.iter().any(|held| held == kind));
        let holding: Vec<&str> = holding.map(|(name, _)| name.as_str()).collect();
        let found: Vec<(String, String)> = rows(
            &self.conn,
            "SELECT id, title FROM items WHERE project IN (SELECT number FROM projects)
                 AND state IN (SELECT value FROM json_each(?1)) AND kind IN (SELECT value FROM json_each(?2))
             ORDER BY number DESC",
            params![self.unfinished_states(), json_list(holding.iter().copied())],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let named = found.iter().take(PLACES);
        let mut told: Vec<String> = named.map(|(id, title)| format!("{id} {title}")).collect();
        if found.len() > PLACES {
            told.push(format!(
                "and {} more, which find shows",
                found.len() - PLACES
            ));
        }
        let mut answer = if told.is_empty() {
            format!(
                "it stands in {}, and there is none yet: add one first",
                a(&holding.join(" or "))
            )
        } else {
            format!("it stands in one of these: {}", told.join("; "))
        };
        if config.kind(kind)?.organises() {
            let projects = self.projects()?.into_iter().map(|project| project.name);
            let projects: Vec<String> = projects.collect();
            if projects.is_empty() {
                return Ok(projects::NONE_YET.to_string());
            }
            answer.push_str(&format!(
                "; or directly in the project {}",
                projects.join(" or ")
            ));
        }
        Ok(answer)
    }

    /// The call that gives an item what it lacks.
    fn put_right(&self, item: &Item, by: By, unmet: &[&Need]) -> Result<String> {
        let id = &item.id;
        let states = &self.config.states;
        let mut calls = Vec::new();
        let mut args = Vec::new();
        for need in unmet {
            match need {
                Need::Name(name) if *name == self.config.links.place.back => {
                    calls.push(format!(
                        "add({}=\"{id}\", ...)",
                        self.config.links.place.name
                    ));
                }
                Need::Name(name) => args.push(self.argument(name)),
                Need::Every { every, states } => {
                    for other in self.outside(item, every, states)?.iter().take(NAMED) {
                        calls.push(self.calls_into(other, states));
                    }
                }
                Need::Some { some, states } => {
                    calls.push(self.calls_into(&format!("<one that it {some}>"), states));
                }
            }
        }
        if !args.is_empty() {
            // The reason belongs to the change into the state, so that one has to be made again to give it.
            let again = by != By::Entering && unmet.iter().any(|need| need.subject() == REASON);
            let tool = if by == By::Add {
                "add"
            } else if by == By::Entering || again {
                self.call_into(&item.state)
            } else {
                "change"
            };
            if again {
                calls.push(format!("change(id=\"{id}\", state=\"{}\")", states.new));
            }
            calls.push(if by == By::Other || again {
                format!("{tool}(id=\"{id}\", {})", args.join(", "))
            } else {
                format!("{tool} again with all you gave and {}", args.join(", "))
            });
        }
        Ok(format!("To put it right: {}", calls.join(", then ")))
    }

    /// The tool that brings an item into a state.
    fn call_into(&self, state: &str) -> &'static str {
        let states = &self.config.states;
        match state {
            state if state == states.done => "complete",
            state if state == states.dropped => "close",
            state if state == states.held => "claim",
            _ => "change",
        }
    }

    fn calls_into(&self, id: &str, states: &[String]) -> String {
        let calls = states.iter().map(|state| match self.call_into(state) {
            "change" => format!("change(id=\"{id}\", state=\"{state}\")"),
            tool => format!("{tool}(id=\"{id}\", ...)"),
        });
        calls.collect::<Vec<_>>().join(" or ")
    }

    /// An argument with a place to fill in, as it stands in a call.
    fn argument(&self, name: &str) -> String {
        let config = &self.config;
        let (order, place) = (&config.links.order, &config.links.place);
        let list = config.owners(name).any(|(_, field)| field.list);
        match name {
            PRIORITY => format!("{name}=<number>"),
            name if name == place.name => format!("{name}=\"<id>\""),
            name if list || name == MEMORIES || name == order.name || name == order.back => {
                format!("{name}=[\"...\"]")
            }
            name => format!("{name}=\"...\""),
        }
    }

    /// Whether what stands in this place, an item or a project, inherits a memory.
    fn has_memories(&self, place: &str) -> Result<bool> {
        Ok(match projects::find(&self.conn, place)? {
            Some(project) => !named_by(&self.conn, Of::Project(project.number))?.is_empty(),
            // A place that is not there is refused as such, when the rest is given.
            None => match self.find(place) {
                Ok(item) => !self.memories(&item)?.is_empty(),
                Err(e) if e.is::<ToolError>() => true,
                Err(e) => return Err(e),
            },
        })
    }

    /// The place given for a new item. Refused with all that is missing for it, so that the next call can give
    /// everything.
    pub(super) fn check_given<'a>(&self, new: &'a NewItem) -> Result<&'a str> {
        let config = &self.config;
        let (order, place) = (&config.links.order, &config.links.place);
        let inherits = match &new.place {
            Some(place) => self.has_memories(place)?,
            None => false,
        };
        let has = |name: &str| match name {
            TITLE => !is_blank(&new.title),
            PRIORITY => new.priority.is_some(),
            MEMORIES => inherits || !new.memories.is_empty(),
            name if name == place.name => new.place.is_some(),
            name if name == order.name => !new.needs.is_empty(),
            name if name == order.back => !new.needed_by.is_empty(),
            name => new
                .fields
                .iter()
                .any(|(field, text)| field == name && !is_blank(text)),
        };
        let mut lacks = Vec::new();
        for gate in config.gates_of(&new.kind, &config.states.new) {
            // What is asked of the items it is linked to is looked at when it is made.
            let names = gate.needs.iter().filter_map(|need| match need {
                Need::Name(name) => Some(name.as_str()),
                _ => None,
            });
            lacks.push((names.filter(|name| !has(name)).collect(), gate.why.as_str()));
        }
        // These an item always has, whatever the gates say; what organises others has no priority of its own.
        let told: Vec<&str> = lacks
            .iter()
            .flat_map(|(names, _): &(Vec<_>, _)| names.clone())
            .collect();
        let work = !config.kind(&new.kind)?.organises();
        let always = [Some(TITLE), work.then_some(PRIORITY), Some(&place.name)];
        let untold = always
            .into_iter()
            .flatten()
            .filter(|name| !has(name) && !told.contains(name));
        lacks.push((untold.collect(), "Every item has that"));
        lacks.retain(|(names, _)| !names.is_empty());
        if let (Some(place), []) = (&new.place, lacks.as_slice()) {
            return Ok(place);
        }
        let names = lacks.iter().flat_map(|(names, _)| names);
        let args: Vec<String> = names.map(|name| self.argument(name)).collect();
        let missing = Missing {
            what: "Nothing was added".to_string(),
            put_right: format!(
                "To put it right: add again with all you gave and {}",
                args.join(", ")
            ),
            lacks: lacks
                .into_iter()
                .map(|(names, why)| Lack {
                    needs: names
                        .iter()
                        .map(|name| self.told(&new.kind, name))
                        .collect(),
                    why: why.to_string(),
                })
                .collect(),
        };
        Err(refusal(vec![missing], 1))
    }
}
