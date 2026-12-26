//! The vectors by which items are found by what they mean. They are made from the texts, by the model, after a change;
//! here it is kept which are still to be made.

use super::{Database, rows, run};
use crate::embed::{Vector, WAY};
use anyhow::Result;
use rusqlite::{Connection, params};

/// An item whose vector is to be made, with the texts it is made from.
#[derive(Debug, PartialEq, Eq)]
pub struct Unread {
    pub number: i64,
    pub title: String,
    pub text: String,
}

/// Notes every item that has no vector, or one that was made in another way.
pub(super) fn prepare(conn: &Connection) -> Result<()> {
    run(
        conn,
        "INSERT OR IGNORE INTO unread
         SELECT number FROM items WHERE number NOT IN (SELECT item FROM vectors WHERE way = ?1)",
        [WAY],
    )?;
    Ok(())
}

/// Notes that an item has other texts than its vector was made from.
pub(super) fn changed(conn: &Connection, item: i64) -> Result<()> {
    run(conn, "INSERT OR IGNORE INTO unread VALUES (?1)", [item])?;
    Ok(())
}

impl Database {
    /// The items whose vector is to be made, the newest first.
    pub fn unread(&self, limit: usize) -> Result<Vec<Unread>> {
        let numbers: Vec<i64> = rows(
            &self.conn,
            "SELECT item FROM unread ORDER BY item DESC LIMIT ?1",
            [limit as i64],
            |row| row.get(0),
        )?;
        numbers.into_iter().map(|item| self.texts(item)).collect()
    }

    /// The title and the texts of an item. What stands in its lists has no meaning to be found by.
    fn texts(&self, number: i64) -> Result<Unread> {
        let item = self.item(number)?;
        let known = &self.config.kind(&item.kind)?.fields;
        let texts = self.fields(&item)?.into_iter();
        let texts = texts.filter(|(name, _)| known.get(name).is_some_and(|field| !field.list));
        let texts: Vec<String> = texts.map(|(_, text)| text).collect();
        Ok(Unread {
            number,
            title: item.title,
            text: texts.join("\n"),
        })
    }

    /// Keeps the vector made from these texts. If the item has others by now, it stays noted.
    pub fn keep_vector(&self, made_from: &Unread, vector: &Vector) -> Result<()> {
        let vector: Vec<u8> = vector.iter().flat_map(|n| n.to_le_bytes()).collect();
        run(
            &self.conn,
            "INSERT OR REPLACE INTO vectors (item, way, vector) VALUES (?1, ?2, ?3)",
            params![made_from.number, WAY, vector],
        )?;
        if self.texts(made_from.number)? == *made_from {
            run(
                &self.conn,
                "DELETE FROM unread WHERE item = ?1",
                [made_from.number],
            )?;
        }
        Ok(())
    }

    /// The vectors of all items that have one made in the way of now.
    pub fn vectors(&self) -> Result<Vec<(i64, Vector)>> {
        rows(
            &self.conn,
            "SELECT item, vector FROM vectors WHERE way = ?1",
            [WAY],
            |row| {
                let numbers = row.get_ref(1)?.as_blob()?.as_chunks::<4>().0.iter();
                let vector = numbers.map(|bytes| f32::from_le_bytes(*bytes)).collect();
                Ok((row.get(0)?, vector))
            },
        )
    }
}
