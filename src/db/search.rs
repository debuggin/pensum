//! Search in the text of tasks and attachments.

use super::{Database, rows};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;

/// A task that was found, with the places marked where the words stand.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub task_id: String,
    pub title: String,
    pub description: Option<String>,
    pub status: String,
    /// The lower, the better the match.
    pub score: f64,
    pub title_snippet: String,
    pub description_snippet: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachment_matches: Vec<AttachmentMatch>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentMatch {
    #[serde(rename = "type")]
    pub attachment_type: String,
    pub sequence: i32,
    pub name: String,
    pub content_snippet: String,
}

/// The score of a task that was found only by an attachment: after all that were found by their own text.
const ATTACHMENT_ONLY: f64 = 999.0;

fn parse_result_row(row: &Row) -> rusqlite::Result<SearchResult> {
    Ok(SearchResult {
        task_id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        status: row.get(3)?,
        score: row.get(4)?,
        title_snippet: row.get(5)?,
        description_snippet: row.get(6)?,
        attachment_matches: Vec::new(),
    })
}

impl Database {
    /// Finds tasks by the words in them, the best match first. The query is one of SQLite's FTS5: words, "phrases",
    /// prefix*, AND, OR, NOT, and title: or description: before a word.
    pub fn search_tasks(
        &self,
        query: &str,
        limit: Option<i32>,
        offset: i32,
        include_attachments: bool,
        status: Option<&str>,
    ) -> Result<Vec<SearchResult>> {
        let limit = limit.unwrap_or(20);
        self.with_conn(|conn| {
            let mut results = rows(
                conn,
                "SELECT t.id, t.title, t.description, t.status, bm25(tasks_fts),
                     snippet(tasks_fts, 1, '<mark>', '</mark>', '...', 32),
                     snippet(tasks_fts, 2, '<mark>', '</mark>', '...', 64)
                 FROM tasks_fts JOIN live_tasks t ON tasks_fts.task_id = t.id
                 WHERE tasks_fts MATCH ?1 AND (?2 IS NULL OR t.status = ?2)
                 ORDER BY bm25(tasks_fts) LIMIT ?3 OFFSET ?4",
                params![query, status, limit, offset],
                parse_result_row,
            )?;
            if !include_attachments {
                return Ok(results);
            }
            let matches: Vec<(String, AttachmentMatch)> = rows(
                conn,
                "SELECT task_id, attachment_type, sequence, name,
                     snippet(attachments_fts, 4, '<mark>', '</mark>', '...', 64)
                 FROM attachments_fts WHERE attachments_fts MATCH ?1
                 ORDER BY bm25(attachments_fts) LIMIT ?2",
                params![query, limit.saturating_mul(3)],
                |row| {
                    Ok((
                        row.get(0)?,
                        AttachmentMatch {
                            attachment_type: row.get(1)?,
                            sequence: row.get(2)?,
                            name: row.get(3)?,
                            content_snippet: row.get(4)?,
                        },
                    ))
                },
            )?;
            for (task_id, found) in matches {
                if let Some(result) = results.iter_mut().find(|r| r.task_id == task_id) {
                    result.attachment_matches.push(found);
                    continue;
                }
                let task = conn
                    .query_row(
                        "SELECT id, title, description, status, ?3, title, description FROM live_tasks
                         WHERE id = ?1 AND (?2 IS NULL OR status = ?2)",
                        params![task_id, status, ATTACHMENT_ONLY],
                        parse_result_row,
                    )
                    .optional()?;
                if let Some(mut result) = task {
                    result.attachment_matches.push(found);
                    results.push(result);
                }
            }
            results.truncate(limit as usize);
            Ok(results)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, StatesConfig};
    use crate::db::tasks::{NewTask, TaskChange};

    fn states() -> StatesConfig {
        Config::default().states
    }

    #[test]
    fn test_search_empty_db() {
        let db = Database::open_in_memory().unwrap();
        let results = db.search_tasks("test", None, 0, false, None).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn test_fts_insert_trigger_indexes_new_tasks() {
        let db = Database::open_in_memory().unwrap();

        // Create a task - trigger should automatically add to FTS
        let task = db
            .create_task(
                NewTask {
                    title: "Test FTS indexing with keywords".to_string(),
                    ..Default::default()
                },
                &states(),
            )
            .unwrap();

        // Search should find it immediately
        let results = db.search_tasks("indexing", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].task_id, task.id);
    }

    #[test]
    fn test_fts_update_trigger_reindexes_modified_tasks() {
        let db = Database::open_in_memory().unwrap();

        // Create a task with initial content
        let task = db
            .create_task(
                NewTask {
                    title: "Original title original".to_string(),
                    ..Default::default()
                },
                &states(),
            )
            .unwrap();

        // Verify initial content is indexed
        let results = db.search_tasks("Original", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 1);

        // Update the task - trigger should reindex
        db.register_worker(Some("w".to_string()), false, None, &states())
            .unwrap();
        db.update_task(
            &task.id,
            "w",
            TaskChange {
                title: Some("Updated title with newkeyword".to_string()),
                description: Some(Some("Updated description".to_string())),
                ..Default::default()
            },
            &states(),
            &Config::default().dependencies,
        )
        .unwrap();

        // Search should find new content
        let results = db.search_tasks("newkeyword", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].task_id, task.id);

        // Verify updated title is searchable
        let results = db.search_tasks("Updated", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn test_fts_delete_trigger_removes_from_index() {
        let db = Database::open_in_memory().unwrap();

        // Create a task
        let task = db
            .create_task(
                NewTask {
                    title: "Deletable task content".to_string(),
                    ..Default::default()
                },
                &states(),
            )
            .unwrap();

        // Verify it's indexed
        let results = db.search_tasks("Deletable", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 1);

        // Delete the task
        db.delete_task(&task.id, "test-worker", false, None, true, true)
            .unwrap();

        // Search should find nothing
        let results = db.search_tasks("Deletable", None, 0, false, None).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn test_fts_search_with_bm25_ranking() {
        let db = Database::open_in_memory().unwrap();

        // Create tasks with varying relevance
        db.create_task(
            NewTask {
                title: "Bug fix for minor bug".to_string(),
                ..Default::default()
            },
            &states(),
        )
        .unwrap();
        db.create_task(
            NewTask {
                title: "Bug bug bug multiple bugs".to_string(),
                ..Default::default()
            },
            &states(),
        )
        .unwrap();
        db.create_task(
            NewTask {
                title: "Feature implementation".to_string(),
                ..Default::default()
            },
            &states(),
        )
        .unwrap();

        // Search for "bug" - higher frequency should rank better
        let results = db.search_tasks("bug", None, 0, false, None).unwrap();
        assert_eq!(results.len(), 2);
        // The task with more "bug" occurrences should have a better (lower) score
        assert!(results[0].score <= results[1].score);
    }

    #[test]
    fn test_fts_attachment_trigger_indexes_text_content() {
        let db = Database::open_in_memory().unwrap();

        // Create a task
        let task = db
            .create_task(
                NewTask {
                    title: "Task with attachment".to_string(),
                    ..Default::default()
                },
                &states(),
            )
            .unwrap();

        // Add a text attachment
        db.add_attachment(
            &task.id,
            "notes".to_string(),
            String::new(),
            "Important searchable content here".to_string(),
            Some("text/plain".to_string()),
            None,
        )
        .unwrap();

        // Search with include_attachments should find it
        let results = db.search_tasks("searchable", None, 0, true, None).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].task_id, task.id);
        assert_eq!(results[0].attachment_matches.len(), 1);
        assert_eq!(results[0].attachment_matches[0].attachment_type, "notes");
    }
}
