//! Attachments: what is kept with a task, in the store or as a file beside it.

use super::{Database, now_ms, rows};
use crate::error::ToolError;
use crate::types::Attachment;
use anyhow::Result;
use rusqlite::{Row, params};

fn parse_attachment_row(row: &Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        task_id: row.get("task_id")?,
        attachment_type: row.get("attachment_type")?,
        sequence: row.get("sequence")?,
        name: row.get("name")?,
        mime_type: row.get("mime_type")?,
        content: row.get("content")?,
        file_path: row.get("file_path")?,
        created_at: row.get("created_at")?,
    })
}

impl Database {
    /// Adds an attachment and returns its number among those of its type. With `file_path` the content is in that
    /// file and `content` is empty.
    pub fn add_attachment(
        &self,
        task_id: &str,
        attachment_type: String,
        name: String,
        content: String,
        mime_type: Option<String>,
        file_path: Option<String>,
    ) -> Result<i32> {
        self.with_conn_mut(|conn| {
            let tx = conn.transaction()?;
            if super::tasks::find_task(&tx, task_id)?.is_none() {
                return Err(ToolError::task_not_found(task_id).into());
            }
            let sequence = tx.query_row(
                "INSERT INTO attachments (task_id, attachment_type, sequence, name, mime_type, content, file_path, created_at)
                 VALUES (?1, ?2,
                     (SELECT COALESCE(MAX(sequence) + 1, 0) FROM attachments WHERE task_id = ?1 AND attachment_type = ?2),
                     ?3, ?4, ?5, ?6, ?7)
                 RETURNING sequence",
                params![
                    task_id,
                    attachment_type,
                    name,
                    mime_type.as_deref().unwrap_or("text/plain"),
                    content,
                    file_path,
                    now_ms(),
                ],
                |row| row.get(0),
            )?;
            tx.commit()?;
            Ok(sequence)
        })
    }

    pub fn get_attachments(&self, task_id: &str) -> Result<Vec<Attachment>> {
        self.get_attachments_filtered(task_id, None, None)
    }

    /// The attachments of a task whose type fits a pattern with `*` and `?` and whose MIME type starts as given.
    pub fn get_attachments_filtered(
        &self,
        task_id: &str,
        type_pattern: Option<&str>,
        mime_prefix: Option<&str>,
    ) -> Result<Vec<Attachment>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "SELECT * FROM attachments WHERE task_id = ?1
                 AND (?2 IS NULL OR attachment_type GLOB ?2)
                 AND (?3 IS NULL OR substr(mime_type, 1, length(?3)) = ?3)
                 ORDER BY attachment_type, sequence",
                params![task_id, type_pattern, mime_prefix],
                parse_attachment_row,
            )
        })
    }

    /// Deletes all attachments of a type and returns them.
    pub fn delete_attachments_by_type(
        &self,
        task_id: &str,
        attachment_type: &str,
    ) -> Result<Vec<Attachment>> {
        self.with_conn(|conn| {
            rows(
                conn,
                "DELETE FROM attachments WHERE task_id = ?1 AND attachment_type = ?2 RETURNING *",
                params![task_id, attachment_type],
                parse_attachment_row,
            )
        })
    }
}
