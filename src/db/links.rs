//! The two links: what an item waits for, and the one place it stands in.

use super::graph::{END, START, comes_before};
use super::{Change, Database, ids, projects, run};
use crate::config::a;
use crate::error::{ErrorCode, ToolError};
use crate::types::{Author, Item};
use anyhow::Result;
use rusqlite::params;

/// The pairs a call was about, each the item and what it waits for: those that changed, and those that were so
/// already.
#[derive(Debug, Default)]
pub struct Linked {
    pub changed: Vec<(String, String)>,
    pub unchanged: Vec<(String, String)>,
}

fn circle(message: String) -> anyhow::Error {
    ToolError::new(ErrorCode::Circle, message).into()
}

impl Change<'_> {
    /// Makes `item` wait for `needs`. Returns false when it does already.
    pub(super) fn add_need(&self, item: &Item, needs: &Item) -> Result<bool> {
        if comes_before(self.conn, (item.number, START), (needs.number, END))? {
            return Err(circle(format!(
                "{} cannot wait for {}: that one ends only after {0} has started, by the links there are, so neither could start",
                item.id, needs.id
            )));
        }
        let made = run(
            self.conn,
            "INSERT OR IGNORE INTO needs (item, needs) VALUES (?1, ?2)",
            [item.number, needs.number],
        )? > 0;
        if made {
            self.record(
                item.number,
                &self.config.links.order.name,
                None,
                Some(&needs.id),
            )?;
        }
        Ok(made)
    }

    fn remove_need(&self, item: &Item, needs: &Item) -> Result<bool> {
        let removed = run(
            self.conn,
            "DELETE FROM needs WHERE item = ?1 AND needs = ?2",
            [item.number, needs.number],
        )? > 0;
        if removed {
            self.record(
                item.number,
                &self.config.links.order.name,
                Some(&needs.id),
                None,
            )?;
        }
        Ok(removed)
    }

    /// The project and the item that a new or moved item of a kind would stand in, given the id of the item or the
    /// name of the project.
    pub(super) fn place(&self, kind: &str, place: &str) -> Result<(i64, Option<Item>)> {
        let name = &self.config.links.place.name;
        let holders = || {
            let kinds = self.config.kinds.iter();
            let holding: Vec<&str> = kinds
                .filter(|(_, definition)| definition.holds.iter().any(|held| held == kind))
                .map(|(holder, _)| holder.as_str())
                .collect();
            holding.join(" or ")
        };
        if let Some(project) = projects::find(self.conn, place)? {
            if !self.config.kind(kind)?.organises() {
                return Err(ToolError::invalid_value(
                    name,
                    format!(
                        "What is {} stands in an item of the kind {}, not directly in a project",
                        a(kind),
                        holders()
                    ),
                )
                .into());
            }
            return Ok((project.number, None));
        }
        let holder =
            ids::find(self.conn, place).map_err(|e| match e.downcast_ref::<ToolError>() {
                Some(refused) if refused.code == ErrorCode::NotFound => ToolError::new(
                    ErrorCode::NotFound,
                    format!("'{place}' is neither an item nor a project"),
                )
                .into(),
                _ => e,
            })?;
        if !self
            .config
            .kind(&holder.kind)?
            .holds
            .iter()
            .any(|held| held == kind)
        {
            return Err(ToolError::invalid_value(
                name,
                format!(
                    "{} is {}, which cannot hold {}; that stands in an item of the kind {}",
                    holder.id,
                    a(&holder.kind),
                    a(kind),
                    holders()
                ),
            )
            .into());
        }
        Ok((holder.project, Some(holder)))
    }

    /// Moves an item, with all it holds, to another place in its project.
    pub(super) fn move_to(&self, item: &Item, place: &str) -> Result<()> {
        let (project, holder) = self.place(&item.kind, place)?;
        let link = &self.config.links.place.name;
        if project != item.project {
            return Err(ToolError::invalid_value(
                link,
                format!(
                    "{} cannot go to another project: its id has the prefix of its own",
                    item.id
                ),
            )
            .into());
        }
        let to = holder.as_ref().map(|holder| holder.number);
        if to == item.place {
            return Ok(());
        }
        // Without its old place first: what that one brought with it no longer counts.
        run(
            self.conn,
            "UPDATE items SET place = NULL WHERE number = ?1",
            [item.number],
        )?;
        if let Some(holder) = &holder {
            let (item_starts, item_ends) = ((item.number, START), (item.number, END));
            if comes_before(self.conn, item_starts, (holder.number, START))?
                || comes_before(self.conn, (holder.number, END), item_ends)?
            {
                return Err(circle(format!(
                    "{} cannot stand in {}: that would close a circle, because {1} stands in {0} or one of them waits for the other",
                    item.id, holder.id
                )));
            }
        }
        run(
            self.conn,
            "UPDATE items SET place = ?2 WHERE number = ?1",
            params![item.number, to],
        )?;
        let now = holder.map_or_else(|| place.to_string(), |holder| holder.id);
        self.record(item.number, link, Some(&item.stands_in), Some(&now))
    }
}

impl Database {
    /// Makes each of these items wait for each of the others: all of it, or nothing.
    pub fn link(&self, author: &Author, items: &[String], needs: &[String]) -> Result<Linked> {
        self.each_pair(author, items, needs, None, |change, item, needs| {
            change.add_need(item, needs)
        })
    }

    /// Makes each of these items wait no longer for each of the others: all of it, or nothing.
    pub fn unlink(
        &self,
        author: &Author,
        items: &[String],
        needs: &[String],
        reason: Option<&str>,
    ) -> Result<Linked> {
        self.each_pair(author, items, needs, reason, |change, item, needs| {
            change.remove_need(item, needs)
        })
    }

    fn each_pair(
        &self,
        author: &Author,
        items: &[String],
        needs: &[String],
        reason: Option<&str>,
        act: impl Fn(&Change, &Item, &Item) -> Result<bool>,
    ) -> Result<Linked> {
        self.change(author, reason, |change| {
            let mut linked = Linked::default();
            let mut ends = Vec::new();
            for item in items {
                let item = ids::find(change.conn, item)?;
                for needed in needs {
                    let needed = ids::find(change.conn, needed)?;
                    let list = if act(change, &item, &needed)? {
                        &mut linked.changed
                    } else {
                        &mut linked.unchanged
                    };
                    list.push((item.id.clone(), needed.id.clone()));
                    ends.push(needed);
                }
                ends.push(item);
            }
            ends.sort_by_key(|end| end.number);
            ends.dedup_by_key(|end| end.number);
            self.check_links(&ends)?;
            Ok(linked)
        })
    }
}
