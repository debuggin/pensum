//! The gates: what an item must have to be in its state. They are asked after every change of an item, wherever it
//! comes from, and before the change is kept; so what is refused is refused whole.

use super::graph::Direction;
use super::items::NewItem;
use super::memories::{Of, named_by};
use super::{Database, projects, rows};
use crate::config::{MEMORIES, Need, PRIORITY, REASON, TITLE};
use crate::error::{ErrorCode, Lack, Missing, ToolError};
use crate::types::Item;
use anyhow::Result;

/// How many items a refusal names at the most; it may be about a whole store.
const NAMED: usize = 10;

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// The refusal of a change that would leave these items without what they need.
pub(super) fn refusal(mut missing: Vec<Missing>, to_be: &str) -> anyhow::Error {
    let count = missing.len();
    missing.truncate(NAMED);
    let mut told: Vec<String> = missing
        .iter()
        .map(|item| {
            let id = item.id.as_deref().unwrap_or("The new item");
            format!("{id} cannot be {to_be}. {item}")
        })
        .collect();
    if count > NAMED {
        told.push(format!("So it is with {count} items; these are the first."));
    }
    ToolError {
        missing,
        ..ToolError::new(ErrorCode::GateNotMet, told.join(" "))
    }
    .into()
}

impl Database {
    /// Refuses a change of an item if the gates ask for something that it does not have now. With `entered` the change
    /// brought it into its state.
    pub(super) fn check_gates(&self, item: &Item, entered: bool) -> Result<()> {
        let to_be = if entered { &item.state } else { "left so" };
        match self.missing(item, entered, |_| true)? {
            Some(missing) => Err(refusal(vec![missing], to_be)),
            None => Ok(()),
        }
    }

    /// Refuses a change of links if one of these items is left without a link that the gates ask for.
    pub(super) fn check_links(&self, items: &[Item]) -> Result<()> {
        let order = &self.config.links.order;
        let is_link = |need: &Need| [&order.name, &order.back].contains(&need.subject());
        let mut missing = Vec::new();
        for item in items {
            missing.extend(self.missing(item, false, is_link)?);
        }
        if missing.is_empty() {
            return Ok(());
        }
        Err(refusal(missing, "left so"))
    }

    /// Refuses the content of the store if any item in it lacks something.
    pub(super) fn check_all_gates(&self) -> Result<()> {
        let items = rows(
            &self.conn,
            "SELECT * FROM items_shown ORDER BY number",
            [],
            super::items::parse_item,
        )?;
        self.check_many(&items, |_| true, "taken in")
    }

    /// Refuses a change that takes the last memory from what stands in this and inherited it. While one holds here, it
    /// holds for all below as well.
    pub(super) fn check_heirs(&self, of: Of) -> Result<()> {
        let (left, number, heirs) = match of {
            Of::Item(number) => (
                self.memories(&self.item(number)?)?.is_empty(),
                number,
                "WITH RECURSIVE below(n) AS (
                     SELECT number FROM items WHERE place = ?1
                     UNION SELECT i.number FROM below JOIN items i ON i.place = below.n)
                 SELECT * FROM items_shown WHERE number IN (SELECT n FROM below) ORDER BY number",
            ),
            Of::Project(number) => (
                named_by(&self.conn, of)?.is_empty(),
                number,
                "SELECT * FROM items_shown WHERE project = ?1 ORDER BY number",
            ),
        };
        if !left {
            return Ok(());
        }
        let heirs = rows(&self.conn, heirs, [number], super::items::parse_item)?;
        self.check_many(&heirs, |need| need.subject() == MEMORIES, "left so")
    }

    fn check_many(&self, items: &[Item], asked: impl Fn(&Need) -> bool, to_be: &str) -> Result<()> {
        let mut missing = Vec::new();
        for item in items {
            missing.extend(self.missing(item, false, &asked)?);
        }
        if missing.is_empty() {
            return Ok(());
        }
        Err(refusal(missing, to_be))
    }

    /// What the gates ask of an item as it is now, and it does not have.
    pub(super) fn missing(
        &self,
        item: &Item,
        entered: bool,
        asked: impl Fn(&Need) -> bool,
    ) -> Result<Option<Missing>> {
        let mut lacks = Vec::new();
        let mut unmet = Vec::new();
        for gate in self.config.gates_of(&item.kind, &item.state) {
            let mut needs = Vec::new();
            for need in gate.needs.iter().filter(|need| asked(need)) {
                if let Some(lack) = self.lack(item, need)? {
                    needs.push(lack);
                    unmet.push(need);
                }
            }
            if !needs.is_empty() {
                lacks.push(Lack {
                    needs,
                    why: gate.why.clone(),
                });
            }
        }
        if lacks.is_empty() {
            return Ok(None);
        }
        Ok(Some(Missing {
            id: Some(item.id.clone()),
            lacks,
            put_right: self.put_right(item, entered, &unmet)?,
        }))
    }

    /// What is missing of one need, or nothing when it is met.
    fn lack(&self, item: &Item, need: &Need) -> Result<Option<String>> {
        let has = |name: &str| -> Result<bool> {
            if let Some(direction) = self.direction(name) {
                // Every item has its place; that of the topmost is the project.
                return Ok(matches!(direction, Direction::Above)
                    || !self.neighbours(item.number, direction)?.is_empty());
            }
            Ok(match name {
                TITLE | PRIORITY => true,
                MEMORIES => !self.memories(item)?.is_empty(),
                REASON => self
                    .reason_of_state(item.number)?
                    .is_some_and(|reason| !is_blank(&reason)),
                field => self.field(item.number, field)?.is_some(),
            })
        };
        Ok(match need {
            Need::Name(name) => (!has(name)?).then(|| name.clone()),
            Need::Every { every, states } => {
                let others = self.outside(item, every, states)?;
                (!others.is_empty()).then(|| {
                    let states = states.join(" or ");
                    format!(
                        "{every} only what is {states}, unlike {}",
                        others.join(", ")
                    )
                })
            }
            Need::Some { some, states } => {
                let direction = self.direction(some);
                let linked =
                    direction.map_or(Ok(Vec::new()), |d| self.neighbours(item.number, d))?;
                let met = linked.iter().any(|other| states.contains(&other.state));
                (!met).then(|| format!("{some} something that is {}", states.join(" or ")))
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

    /// The calls that give an item what it lacks.
    fn put_right(&self, item: &Item, entered: bool, unmet: &[&Need]) -> Result<Vec<String>> {
        let id = &item.id;
        let (order, place) = (&self.config.links.order, &self.config.links.place);
        let mut calls = Vec::new();
        let mut args = Vec::new();
        for need in unmet {
            match need {
                Need::Name(name) if *name == order.back => calls.push(format!(
                    "link(id=\"<what waits for it>\", {}=\"{id}\")",
                    order.name
                )),
                Need::Name(name) if *name == order.name => {
                    calls.push(format!("link(id=\"{id}\", {name}=\"<what it waits for>\")"));
                }
                Need::Name(name) if *name == place.back => {
                    calls.push(format!("create({}=\"{id}\", ...)", place.name));
                }
                Need::Name(name) => args.push(self.argument(name)),
                Need::Every { every, states } => {
                    for other in self.outside(item, every, states)? {
                        calls.push(format!(
                            "update(id=\"{other}\", state=\"{}\")",
                            states.join("|")
                        ));
                    }
                }
                Need::Some { some, states } => calls.push(format!(
                    "update(id=\"<one that it {some}>\", state=\"{}\")",
                    states.join("|")
                )),
            }
        }
        if !args.is_empty() {
            // The reason belongs to the change into the state, so that one has to be made again to give it.
            let again = !entered && unmet.iter().any(|need| need.subject() == REASON);
            if again {
                calls.push(format!(
                    "update(id=\"{id}\", state=\"{}\")",
                    self.config.states.new
                ));
            }
            if entered || again {
                args.insert(0, format!("state=\"{}\"", item.state));
            }
            calls.push(format!("update(id=\"{id}\", {})", args.join(", ")));
        }
        Ok(calls)
    }

    /// An argument with a place to fill in, as it stands in a call.
    fn argument(&self, name: &str) -> String {
        let list = name == MEMORIES || self.config.owners(name).any(|(_, field)| field.list);
        let value = if list { "[\"...\"]" } else { "\"...\"" };
        format!("{name}={value}")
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

    /// The priority and the place given for a new item. Refused with all that is missing for it, so that the next call
    /// can give everything.
    pub(super) fn check_given<'a>(&self, new: &'a NewItem) -> Result<(i64, &'a str)> {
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
        // These an item always has, whatever the gates say.
        let told: Vec<&str> = lacks
            .iter()
            .flat_map(|(names, _): &(Vec<_>, _)| names.clone())
            .collect();
        let always = [TITLE, PRIORITY, place.name.as_str()];
        let untold = always
            .into_iter()
            .filter(|name| !has(name) && !told.contains(name));
        lacks.push((untold.collect(), "Every item has that"));
        lacks.retain(|(names, _)| !names.is_empty());
        if let (Some(priority), Some(place), []) = (new.priority, &new.place, lacks.as_slice()) {
            return Ok((priority, place));
        }
        let args: Vec<String> = lacks
            .iter()
            .flat_map(|(names, _)| names)
            .map(|name| match *name {
                PRIORITY => format!("{name}=<number>"),
                name if name == place.name => format!("{name}=\"<what it stands in>\""),
                name if name == order.back => format!("{name}=\"<what waits for it>\""),
                name if name == order.name => format!("{name}=\"<what it waits for>\""),
                name => self.argument(name),
            })
            .collect();
        let missing = Missing {
            id: None,
            put_right: vec![format!("create(<what you gave>, {})", args.join(", "))],
            lacks: lacks
                .into_iter()
                .map(|(names, why)| Lack {
                    needs: names.into_iter().map(String::from).collect(),
                    why: why.to_string(),
                })
                .collect(),
        };
        Err(refusal(vec![missing], "made"))
    }
}
