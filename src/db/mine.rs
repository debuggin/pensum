//! What of the caller's own lies: what it holds, and where somebody else had the last word.

use super::{Database, json_list, rows};
use crate::types::{Author, Item, ms_to_text};
use anyhow::Result;
use rusqlite::params;

/// Something of the caller's that lies, with what is to be known about it in a few words.
#[derive(Debug)]
pub struct Lying {
    pub item: Item,
    pub why: String,
}

/// How much of a comment is shown.
const SHOWN: usize = 160;

impl Database {
    /// The unfinished items this caller holds, and those it holds, made, changed or spoke in, in which somebody else said
    /// something, or let go of the work, after the caller's own last word there. So an answer comes back to who asked,
    /// also in an item that another one made. The newest of each first; what is said comes before what is only held.
    pub fn mine(&self, me: &Author) -> Result<Vec<Lying>> {
        let states = &self.config.states;
        // An agent is the same whatever model it runs on.
        let (person, conversation) = match me {
            Author::Person { person } => (person.as_str(), ""),
            Author::Agent { conversation, .. } => ("", conversation.as_str()),
        };
        let numbers: Vec<i64> = rows(
            &self.conn,
            "SELECT number FROM authors WHERE conversation = ?1 AND person = ?2",
            [conversation, person],
            |row| row.get(0),
        )?;
        let mine = json_list(numbers);
        // For each item of the caller's when others spoke last, when they let go of it last, and when it was held.
        let found: Vec<(i64, Option<i64>, Option<i64>, bool)> = rows(
            &self.conn,
            "WITH own(n) AS (
                 SELECT item FROM history WHERE author IN (SELECT value FROM json_each(?1)) AND item IS NOT NULL
                 UNION SELECT item FROM comments WHERE author IN (SELECT value FROM json_each(?1))
                 UNION SELECT number FROM items WHERE holder IN (SELECT value FROM json_each(?1))),
             last AS (
                 SELECT i.number, i.holder IN (SELECT value FROM json_each(?1)) AS held,
                     MAX(COALESCE((SELECT MAX(at) FROM comments WHERE item = i.number AND author IN (SELECT value FROM json_each(?1))), 0),
                         COALESCE((SELECT MAX(at) FROM history WHERE item = i.number AND author IN (SELECT value FROM json_each(?1))), 0)) AS mine,
                     (SELECT MAX(at) FROM comments WHERE item = i.number AND author NOT IN (SELECT value FROM json_each(?1))) AS said,
                     CASE WHEN i.state = ?2 THEN
                         (SELECT MAX(at) FROM history WHERE item = i.number AND author NOT IN (SELECT value FROM json_each(?1))
                             AND what = 'state' AND new = ?2) END AS freed
                 FROM own JOIN items i ON i.number = own.n WHERE i.state NOT IN (?3, ?4))
             SELECT number, CASE WHEN said > mine THEN said END, CASE WHEN freed > mine THEN freed END, COALESCE(held, 0)
             FROM last WHERE said > mine OR freed > mine OR held
             ORDER BY COALESCE(said > mine OR freed > mine, 0) DESC, MAX(COALESCE(said, 0), COALESCE(freed, 0)) DESC, number DESC",
            params![mine, states.new, states.done, states.dropped],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        let mut lying = Vec::new();
        for (number, said, freed, held) in found {
            let item = self.item(number)?;
            let mut why = Vec::new();
            if held {
                let since = self
                    .in_state_since(number)?
                    .map(ms_to_text)
                    .unwrap_or_default();
                why.push(format!("{} by you since {since}", states.held));
            }
            if let Some(at) = freed {
                let events = self.history(number)?;
                let event = events
                    .iter()
                    .rev()
                    .find(|e| e.at == at && e.what == "state");
                if let Some(event) = event {
                    why.push(format!("given back by {}", event.author));
                }
            }
            if said.is_some() {
                let comments = self.comments(number)?;
                let last = comments.iter().rev().find(|c| !c.author.is_same(me));
                if let Some(comment) = last {
                    let text: String = comment
                        .text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let mut short: String = text.chars().take(SHOWN).collect();
                    if short.len() < text.len() {
                        short.push_str("...");
                    }
                    why.push(format!("{} says: {short}", comment.author));
                }
            }
            lying.push(Lying {
                item,
                why: why.join("; "),
            });
        }
        Ok(lying)
    }
}
