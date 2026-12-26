//! Integration tests for the database layer.
//!
//! These tests verify the core database operations using an in-memory SQLite database.
//! Tests are organized by module and functionality.

use anyhow::Result;
use pensum::config::{Config, DependenciesConfig, StatesConfig};
use pensum::db::Database;
use pensum::db::deps::Direction;
use pensum::db::tasks::{ListTasksQuery, NewTask, TaskChange};
use pensum::types::{PRIORITY_DEFAULT, Task};

fn setup_db() -> Database {
    Database::open_in_memory().expect("Failed to create in-memory database")
}

fn default_states_config() -> StatesConfig {
    Config::default().states
}

fn default_deps_config() -> DependenciesConfig {
    Config::default().dependencies
}

/// The steps in the life of a task by name; each is one update.
trait Steps {
    fn step(
        &self,
        id: &str,
        worker: &str,
        to: &str,
        force: bool,
        states: &StatesConfig,
    ) -> Result<Task>;
    fn set(&self, id: &str, change: TaskChange, states: &StatesConfig) -> Result<Task>;
    fn time_working(&self, id: &str) -> i64;

    fn claim_task(&self, id: &str, worker: &str, states: &StatesConfig) -> Result<Task> {
        self.step(id, worker, "working", false, states)
    }
    fn force_claim_task(&self, id: &str, worker: &str, states: &StatesConfig) -> Result<Task> {
        self.step(id, worker, "working", true, states)
    }
    fn release_task(&self, id: &str, worker: &str, states: &StatesConfig) -> Result<Task> {
        self.step(id, worker, "pending", false, states)
    }
    fn release_task_with_state(
        &self,
        id: &str,
        worker: &str,
        to: &str,
        states: &StatesConfig,
    ) -> Result<Task> {
        self.step(id, worker, to, false, states)
    }
    fn force_release(&self, id: &str, states: &StatesConfig) -> Result<Task> {
        self.step(id, "somebody", "pending", true, states)
    }
    fn complete_task(&self, id: &str, worker: &str, states: &StatesConfig) -> Result<Task> {
        self.step(id, worker, "completed", false, states)
    }
}

impl Steps for Database {
    fn step(
        &self,
        id: &str,
        worker: &str,
        to: &str,
        force: bool,
        states: &StatesConfig,
    ) -> Result<Task> {
        let change = TaskChange {
            status: Some(to.to_string()),
            force,
            ..Default::default()
        };
        Ok(self
            .update_task(id, worker, change, states, &default_deps_config())?
            .0)
    }

    /// A change by a worker of its own that goes over every claim.
    fn set(&self, id: &str, change: TaskChange, states: &StatesConfig) -> Result<Task> {
        if self.get_worker("changer")?.is_none() {
            self.register_worker(Some("changer".to_string()), false, Some(0), states)?;
        }
        let change = TaskChange {
            force: true,
            ..change
        };
        Ok(self
            .update_task(id, "changer", change, states, &default_deps_config())?
            .0)
    }

    /// The milliseconds a task has spent in the state working, as its history says.
    fn time_working(&self, id: &str) -> i64 {
        let history = self.get_task_state_history(id).unwrap();
        history
            .iter()
            .filter(|e| e.status == "working")
            .map(|e| e.end_timestamp.unwrap() - e.timestamp)
            .sum()
    }
}

mod agent_tests {
    use super::*;

    #[test]
    fn register_worker_creates_agent_with_defaults() {
        let db = setup_db();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .expect("Failed to register agent");

        assert_eq!(agent.max_claims, i32::MAX); // unlimited by default
        assert!(agent.registered_at > 0);
    }

    #[test]
    fn register_worker_with_custom_id() {
        let db = setup_db();

        let agent = db
            .register_worker(
                Some("my-custom-agent".to_string()),
                false,
                Some(0),
                &default_states_config(),
            )
            .expect("Failed to register agent with custom ID");

        assert_eq!(agent.id, "my-custom-agent");
    }

    #[test]
    fn register_worker_rejects_id_over_64_chars() {
        let db = setup_db();
        // 65 characters - exceeds MAX_WORKER_ID_LEN of 64
        let result = db.register_worker(
            Some(
                "this-worker-id-is-definitely-way-too-long-and-should-be-rejected-by-system"
                    .to_string(),
            ),
            false,
            Some(0),
            &default_states_config(),
        );

        assert!(result.is_err());
    }

    #[test]
    fn register_worker_rejects_empty_id() {
        let db = setup_db();

        let result = db.register_worker(
            Some("".to_string()),
            false,
            Some(0),
            &default_states_config(),
        );

        assert!(result.is_err());
    }

    #[test]
    fn register_worker_rejects_duplicate_id() {
        let db = setup_db();

        // First registration should succeed
        let result = db.register_worker(
            Some("duplicate-agent".to_string()),
            false,
            Some(0),
            &default_states_config(),
        );
        assert!(result.is_ok());

        // Second registration with same ID should fail
        let result = db.register_worker(
            Some("duplicate-agent".to_string()),
            false,
            Some(0),
            &default_states_config(),
        );
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("already registered")
        );
    }

    #[test]
    fn register_worker_with_force_allows_reconnection() {
        let db = setup_db();

        // First registration
        let agent1 = db
            .register_worker(
                Some("force-agent".to_string()),
                false,
                Some(0),
                &default_states_config(),
            )
            .unwrap();
        assert_eq!(agent1.id, "force-agent");

        // Second registration without force should fail
        let result = db.register_worker(
            Some("force-agent".to_string()),
            false,
            Some(0),
            &default_states_config(),
        );
        assert!(result.is_err());

        // Third registration with force=true should succeed
        let agent2 = db
            .register_worker(
                Some("force-agent".to_string()),
                true,
                Some(0),
                &default_states_config(),
            )
            .unwrap();
        assert_eq!(agent2.id, agent1.id);
    }

    #[test]
    fn get_worker_returns_registered_agent() {
        let db = setup_db();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let found = db.get_worker(&agent.id).unwrap();

        assert!(found.is_some());
        assert_eq!(found.unwrap().id, agent.id);
    }

    #[test]
    fn get_worker_returns_none_for_unknown_id() {
        let db = setup_db();

        let result = db.get_worker("unknown-agent-id").unwrap();

        assert!(result.is_none());
    }

    #[test]
    fn unregister_worker_removes_agent() {
        let db = setup_db();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        db.unregister_worker(&agent.id, "pending").unwrap();

        let found = db.get_worker(&agent.id).unwrap();
        assert!(found.is_none());
    }

    #[test]
    fn list_workers_returns_all_registered_agents() {
        let db = setup_db();
        db.register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        db.register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let agents = db.list_workers(&default_states_config()).unwrap();

        assert_eq!(agents.len(), 2);
    }

    #[test]
    fn auto_generated_worker_ids_are_unique_petnames() {
        let db = setup_db();

        // Register multiple workers without specifying IDs
        let agent1 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent2 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent3 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // All IDs should be unique
        assert_ne!(agent1.id, agent2.id);
        assert_ne!(agent2.id, agent3.id);
        assert_ne!(agent1.id, agent3.id);

        // IDs should be human-readable petnames
        assert!(
            agent1.id.contains('-'),
            "Expected two words, got: {}",
            agent1.id
        );
        assert!(
            !agent1.id.contains("0000"),
            "ID looks like UUID, expected petname: {}",
            agent1.id
        );

        // IDs should be within the max limit (64 chars for petnames)
        assert!(
            agent1.id.len() <= 64,
            "ID too long, expected petname under 64 chars: {}",
            agent1.id
        );
    }

    // --- Overlay DB persistence tests ---
}

mod task_tests {
    use super::*;

    #[test]
    fn create_task_with_minimal_fields() {
        let db = setup_db();
        let states_config = default_states_config();

        let task = db
            .create_task(
                NewTask {
                    title: "Test Task".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        assert_eq!(task.title, "Test Task");
        assert_eq!(task.description, None);
        assert_eq!(task.status, "pending");
        assert_eq!(task.priority, PRIORITY_DEFAULT);
        assert!(task.worker_id.is_none());
    }

    #[test]
    fn create_task_with_all_fields() {
        let db = setup_db();
        let states_config = default_states_config();

        let task = db
            .create_task(
                NewTask {
                    title: "Full Task - Description".to_string(),
                    priority: Some(8),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        assert_eq!(task.title, "Full Task - Description");
        assert_eq!(task.description, None);
        assert_eq!(task.priority, 8);
    }

    #[test]
    fn create_task_with_parent_creates_contains_dependency() {
        let db = setup_db();
        let states_config = default_states_config();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let child1 = db
            .create_task(
                NewTask {
                    title: "Child 1".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child2 = db
            .create_task(
                NewTask {
                    title: "Child 2".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Verify parent-child relationships via contains dependency
        let children = db
            .walk(&parent.id, Direction::Below, 1, &default_deps_config())
            .unwrap();
        assert_eq!(children.len(), 2);
        assert!(children.iter().any(|c| c.id == child1.id));
        assert!(children.iter().any(|c| c.id == child2.id));
    }

    #[test]
    fn get_task_returns_existing_task() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Find Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let found = db.get_task(&task.id).unwrap();

        assert!(found.is_some());
        assert_eq!(found.unwrap().title, "Find Me");
    }

    #[test]
    fn get_task_returns_none_for_unknown_id() {
        let db = setup_db();
        let unknown_id = "non-existent-task-id";

        let result = db.get_task(unknown_id).unwrap();

        assert!(result.is_none());
    }

    #[test]
    fn update_task_modifies_properties() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Original".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let updated = db
            .set(
                &task.id,
                TaskChange {
                    title: Some("Updated".to_string()),
                    description: Some(Some("New Description".to_string())),
                    status: Some("working".to_string()),
                    priority: Some(8),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        assert_eq!(updated.title, "Updated");
        assert_eq!(updated.description, Some("New Description".to_string()));
        assert_eq!(updated.status, "working");
        assert_eq!(updated.priority, 8);
    }

    #[test]
    fn update_task_to_completed_sets_completed_at() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Complete Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        assert!(task.completed_at.is_none());

        // Need to transition through working first (pending -> working -> completed)
        db.set(
            &task.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();
        let updated = db
            .set(
                &task.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        assert!(updated.completed_at.is_some());
    }

    #[test]
    fn delete_task_removes_task() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Delete Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Hard delete with obliterate=true
        db.delete_task(&task.id, "test-worker", false, None, true, false)
            .unwrap();

        let found = db.get_task(&task.id).unwrap();
        assert!(found.is_none());
    }

    #[test]
    fn delete_task_without_cascade_fails_if_has_children() {
        let db = setup_db();
        let states_config = default_states_config();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.create_task(
            NewTask {
                title: "Child".to_string(),
                parent: Some(parent.id.clone()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();

        // Try to delete parent without cascade - should fail
        let result = db.delete_task(&parent.id, "test-worker", false, None, true, false);

        assert!(result.is_err());
    }

    #[test]
    fn delete_task_with_cascade_removes_children() {
        let db = setup_db();
        let states_config = default_states_config();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Delete parent with cascade - should delete both parent and child
        db.delete_task(&parent.id, "test-worker", true, None, true, false)
            .unwrap();

        assert!(db.get_task(&parent.id).unwrap().is_none());
        assert!(db.get_task(&child.id).unwrap().is_none());
    }

    #[test]
    fn delete_task_obliterate_cascade() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(
                Some("test-worker".to_string()),
                false,
                Some(0),
                &default_states_config(),
            )
            .unwrap();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Obliterate cascade should succeed despite file_locks FK
        db.delete_task(&parent.id, &agent.id, true, None, true, false)
            .unwrap();

        assert!(db.get_task(&parent.id).unwrap().is_none());
        assert!(db.get_task(&child.id).unwrap().is_none());
    }

    #[test]
    fn get_children_returns_direct_children_in_order() {
        let db = setup_db();
        let states_config = default_states_config();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.create_task(
            NewTask {
                title: "Child 1".to_string(),
                parent: Some(parent.id.clone()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();
        db.create_task(
            NewTask {
                title: "Child 2".to_string(),
                parent: Some(parent.id.clone()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();

        let mut children = db
            .walk(&parent.id, Direction::Below, 1, &default_deps_config())
            .unwrap();
        children.sort_by(|a, b| a.title.cmp(&b.title));

        assert_eq!(children.len(), 2);
        assert_eq!(children[0].title, "Child 1");
        assert_eq!(children[1].title, "Child 2");
    }

    #[test]
    fn list_tasks_filters_by_status() {
        let db = setup_db();
        let states_config = default_states_config();
        db.create_task(
            NewTask {
                title: "Pending".to_string(),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Completed".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        // Transition through working to completed
        db.set(
            &task2.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();
        db.set(
            &task2.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();

        let pending = db
            .list_tasks(ListTasksQuery {
                status: Some("pending"),
                ..Default::default()
            })
            .unwrap();
        let completed = db
            .list_tasks(ListTasksQuery {
                status: Some("completed"),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].title, "Pending");
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].title, "Completed");
    }

    // =========================================================================
    // Offset pagination tests for list_tasks
    // =========================================================================

    /// Helper: create N tasks with deterministic IDs for pagination tests.
    /// Returns the IDs in creation order (oldest first).
    fn create_n_tasks(db: &Database, n: usize) -> Vec<String> {
        let states_config = default_states_config();
        let mut ids = Vec::with_capacity(n);
        for i in 0..n {
            let id = format!("page-task-{}", i);
            db.create_task(
                NewTask {
                    id: Some(id.clone()),
                    title: format!("Task {}", i),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
            ids.push(id);
        }
        ids
    }

    #[test]
    fn list_tasks_offset_zero_returns_from_beginning() {
        let db = setup_db();
        let ids = create_n_tasks(&db, 5);

        // Default sort is created_at DESC, so use asc for deterministic order
        let tasks = db
            .list_tasks(ListTasksQuery {
                offset: 0,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(tasks.len(), 5);
        // With asc order, the first created task should be first
        assert_eq!(tasks[0].id, ids[0]);
        assert_eq!(tasks[4].id, ids[4]);
    }

    #[test]
    fn list_tasks_offset_skips_first_n_results() {
        let db = setup_db();
        let ids = create_n_tasks(&db, 5);

        // Skip the first 2 results (ascending order so skip task-0 and task-1)
        // Note: SQLite requires LIMIT before OFFSET, so we pass a large limit
        let tasks = db
            .list_tasks(ListTasksQuery {
                limit: Some(i32::MAX),
                offset: 2,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].id, ids[2]);
        assert_eq!(tasks[1].id, ids[3]);
        assert_eq!(tasks[2].id, ids[4]);
    }

    #[test]
    fn list_tasks_offset_exceeding_total_returns_empty() {
        let db = setup_db();
        let _ids = create_n_tasks(&db, 5);

        // Offset past all results
        // Note: SQLite requires LIMIT before OFFSET, so we pass a large limit
        let tasks = db
            .list_tasks(ListTasksQuery {
                limit: Some(i32::MAX),
                offset: 100,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        assert!(tasks.is_empty());
    }

    #[test]
    fn list_tasks_offset_equal_to_count_returns_empty() {
        let db = setup_db();
        let _ids = create_n_tasks(&db, 5);

        // Offset exactly equal to total count
        // Note: SQLite requires LIMIT before OFFSET, so we pass a large limit
        let tasks = db
            .list_tasks(ListTasksQuery {
                limit: Some(i32::MAX),
                offset: 5,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        assert!(tasks.is_empty());
    }

    #[test]
    fn list_tasks_limit_and_offset_pages_through_results() {
        let db = setup_db();
        let ids = create_n_tasks(&db, 7);

        // Page 1: offset=0, limit=3
        let page1 = db
            .list_tasks(ListTasksQuery {
                limit: Some(3),
                offset: 0,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page1.len(), 3);
        assert_eq!(page1[0].id, ids[0]);
        assert_eq!(page1[1].id, ids[1]);
        assert_eq!(page1[2].id, ids[2]);

        // Page 2: offset=3, limit=3
        let page2 = db
            .list_tasks(ListTasksQuery {
                limit: Some(3),
                offset: 3,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page2.len(), 3);
        assert_eq!(page2[0].id, ids[3]);
        assert_eq!(page2[1].id, ids[4]);
        assert_eq!(page2[2].id, ids[5]);

        // Page 3: offset=6, limit=3 (only 1 remaining)
        let page3 = db
            .list_tasks(ListTasksQuery {
                limit: Some(3),
                offset: 6,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page3.len(), 1);
        assert_eq!(page3[0].id, ids[6]);

        // Page 4: offset=9, limit=3 (nothing left)
        let page4 = db
            .list_tasks(ListTasksQuery {
                limit: Some(3),
                offset: 9,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();
        assert!(page4.is_empty());
    }

    #[test]
    fn list_tasks_limit_without_offset_returns_first_n() {
        let db = setup_db();
        let ids = create_n_tasks(&db, 5);

        let tasks = db
            .list_tasks(ListTasksQuery {
                limit: Some(2),
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].id, ids[0]);
        assert_eq!(tasks[1].id, ids[1]);
    }

    #[test]
    fn list_tasks_offset_with_status_filter() {
        let db = setup_db();
        let states_config = default_states_config();
        let ids = create_n_tasks(&db, 5);

        // Move two tasks to working state
        for id in &ids[0..2] {
            db.set(
                id,
                TaskChange {
                    status: Some("working".to_string()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        }

        // Query pending tasks (3 remaining) with offset=1
        // Note: SQLite requires LIMIT before OFFSET, so we pass a large limit
        let tasks = db
            .list_tasks(ListTasksQuery {
                status: Some("pending"),
                limit: Some(i32::MAX),
                offset: 1,
                sort_by: Some("created_at"),
                sort_order: Some("asc"),
                ..Default::default()
            })
            .unwrap();

        // 3 pending tasks (ids[2..5]), skip 1 => 2 left
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].id, ids[3]);
        assert_eq!(tasks[1].id, ids[4]);
    }

    /// Test the N+1 fetch pattern and has_more flag at the tool level.
    /// The tool-level list_tasks fetches limit+1 rows, checks if len > limit
    /// to determine has_more, then truncates to limit.
    #[test]
    fn list_tasks_tool_has_more_true_when_more_results_exist() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Request limit=3 from 5 total tasks => has_more should be true
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 0,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 3);
        assert_eq!(result["has_more"], json!(true));
        assert_eq!(result["offset"], json!(0));
        assert_eq!(result["limit"], json!(3));
    }

    #[test]
    fn list_tasks_tool_has_more_false_at_end() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Request offset=3, limit=3: only 2 remaining => has_more should be false
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 3,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(result["has_more"], json!(false));
        assert_eq!(result["offset"], json!(3));
        assert_eq!(result["limit"], json!(3));
    }

    #[test]
    fn list_tasks_tool_has_more_false_exact_fit() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 6);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Request limit=3, offset=3 with exactly 6 tasks: 3 remaining fits exactly
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 3,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 3);
        // Exactly 3 remaining and we asked for 3 => no more
        assert_eq!(result["has_more"], json!(false));
    }

    #[test]
    fn list_tasks_tool_paging_covers_all_results() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Collect all task IDs across pages (limit=2)
        let mut all_ids: Vec<String> = Vec::new();
        let mut current_offset = 0;

        loop {
            let result = list_tasks(
                &db,
                &states_config,
                &deps_config,
                json!({
                    "limit": 2,
                    "offset": current_offset,
                    "sort_by": "created_at",
                    "sort_order": "asc"
                }),
            )
            .unwrap();

            let tasks = result["tasks"].as_array().unwrap();
            for t in tasks {
                all_ids.push(t["id"].as_str().unwrap().to_string());
            }

            let has_more = result["has_more"].as_bool().unwrap();
            if !has_more {
                break;
            }
            current_offset += 2;
        }

        // Should have collected all 5 tasks in order
        assert_eq!(all_ids.len(), 5);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(&all_ids[i], id);
        }
    }

    #[test]
    fn list_tasks_tool_no_limit_returns_all_with_has_more_false() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // No limit => all tasks returned, has_more is false
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 5);
        assert_eq!(result["has_more"], json!(false));
        assert_eq!(result["limit"], json!(null));
    }

    #[test]
    fn list_tasks_tool_has_more_with_offset_in_middle() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let ids = create_n_tasks(&db, 10);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // offset=3, limit=4 with 10 tasks => 7 remaining, return 4, has_more=true
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 4,
                "offset": 3,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 4);
        assert_eq!(tasks[0]["id"].as_str().unwrap(), ids[3]);
        assert_eq!(tasks[3]["id"].as_str().unwrap(), ids[6]);
        assert_eq!(result["has_more"], json!(true));
    }

    // =========================================================================
    // Offset pagination tests for ready/blocked/claimed paths (in-memory split_off)
    // =========================================================================

    /// Test that offset works correctly with the ready=true path.
    /// The ready path fetches all matching tasks then applies offset in-memory via split_off.
    #[test]
    fn list_tasks_tool_offset_with_ready_path() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        // Create 5 tasks - all are ready (pending, no deps, unclaimed)
        let ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Request ready=true with offset=2, limit=2
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "ready": true,
                "limit": 2,
                "offset": 2,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        // After offset=2, we should get the 3rd and 4th tasks (ascending order)
        assert_eq!(tasks[0]["id"].as_str().unwrap(), ids[2]);
        assert_eq!(tasks[1]["id"].as_str().unwrap(), ids[3]);
        assert_eq!(result["has_more"], json!(true));
        assert_eq!(result["offset"], json!(2));
    }

    /// Test that offset with ready=true returns empty when offset exceeds total.
    #[test]
    fn list_tasks_tool_offset_exceeding_ready_results_returns_empty() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 3);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Offset exceeds total ready tasks
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "ready": true,
                "limit": 10,
                "offset": 100,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert!(tasks.is_empty());
        assert_eq!(result["has_more"], json!(false));
    }

    /// Test that has_more is correct when using offset with ready=true path.
    /// With 5 ready tasks, offset=1, limit=2 => 4 remaining, return 2, has_more=true.
    #[test]
    fn list_tasks_tool_has_more_with_ready_offset() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let ids = create_n_tasks(&db, 5);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // offset=1, limit=2 with 5 ready tasks => 4 remaining, return 2, has_more=true
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "ready": true,
                "limit": 2,
                "offset": 1,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0]["id"].as_str().unwrap(), ids[1]);
        assert_eq!(tasks[1]["id"].as_str().unwrap(), ids[2]);
        assert_eq!(result["has_more"], json!(true));

        // Now offset=3, limit=2 => 2 remaining, return 2, has_more=false
        let result2 = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "ready": true,
                "limit": 2,
                "offset": 3,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks2 = result2["tasks"].as_array().unwrap();
        assert_eq!(tasks2.len(), 2);
        assert_eq!(tasks2[0]["id"].as_str().unwrap(), ids[3]);
        assert_eq!(tasks2[1]["id"].as_str().unwrap(), ids[4]);
        assert_eq!(result2["has_more"], json!(false));
    }

    /// Test that offset works correctly with the blocked=true path.
    /// Create tasks with unsatisfied blocking dependencies so they appear as blocked.
    #[test]
    fn list_tasks_tool_offset_with_blocked_path() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Create a blocker task that stays in "pending" (a blocking state)
        let blocker = db
            .create_task(
                NewTask {
                    id: Some("blocker".to_string()),
                    title: "Blocker Task".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Create 4 tasks that are blocked by the blocker
        let mut blocked_ids = Vec::new();
        for i in 0..4 {
            let id = format!("blocked-{}", i);
            db.create_task(
                NewTask {
                    id: Some(id.clone()),
                    title: format!("Blocked Task {}", i),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
            // Add "blocks" dependency: blocker blocks blocked-N
            db.add_dependency(&blocker.id, &id, "blocks", &deps_config)
                .unwrap();
            blocked_ids.push(id);
        }

        // Query blocked=true with offset=1, limit=2
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "blocked": true,
                "limit": 2,
                "offset": 1,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 2);
        // After offset=1 from 4 blocked tasks, should get blocked-1 and blocked-2
        assert_eq!(tasks[0]["id"].as_str().unwrap(), blocked_ids[1]);
        assert_eq!(tasks[1]["id"].as_str().unwrap(), blocked_ids[2]);
        assert_eq!(result["has_more"], json!(true));
    }

    /// Test that list_tasks only shows unsatisfied blockers (blockers still in blocking states).
    /// When a blocker task is completed, it should no longer appear in blocked_by.
    #[test]
    fn list_tasks_filters_satisfied_blockers() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Create two blocker tasks
        let blocker_a = db
            .create_task(
                NewTask {
                    id: Some("blocker-a".to_string()),
                    title: "Blocker A".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let blocker_b = db
            .create_task(
                NewTask {
                    id: Some("blocker-b".to_string()),
                    title: "Blocker B".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Create a task that is blocked by both
        let blocked_task = db
            .create_task(
                NewTask {
                    id: Some("blocked-task".to_string()),
                    title: "Blocked Task".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Add blocking dependencies
        db.add_dependency(&blocker_a.id, &blocked_task.id, "blocks", &deps_config)
            .unwrap();
        db.add_dependency(&blocker_b.id, &blocked_task.id, "blocks", &deps_config)
            .unwrap();

        // Both blockers are pending (blocking state) - list_tasks should show both
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "status": "pending"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        let blocked = tasks
            .iter()
            .find(|t| t["id"].as_str().unwrap() == "blocked-task")
            .unwrap();
        let blocked_by = blocked["blocked_by"].as_array().unwrap();
        assert_eq!(blocked_by.len(), 2, "Should show 2 unsatisfied blockers");
        assert_eq!(blocked["blocked"].as_bool().unwrap(), true);

        // Now complete blocker-a by transitioning through working -> completed
        // Register a worker to claim and complete the blocker
        let worker = db
            .register_worker(
                Some("test-worker".to_string()),
                false,
                None,
                &default_states_config(),
            )
            .unwrap();
        db.claim_task(&blocker_a.id, &worker.id, &states_config)
            .unwrap();
        db.update_task(
            &blocker_a.id,
            &worker.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Now list_tasks should only show blocker-b as unsatisfied
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "status": "pending"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        let blocked = tasks
            .iter()
            .find(|t| t["id"].as_str().unwrap() == "blocked-task")
            .unwrap();
        let blocked_by = blocked["blocked_by"].as_array().unwrap();
        assert_eq!(
            blocked_by.len(),
            1,
            "Should only show 1 unsatisfied blocker after completing blocker-a"
        );
        assert_eq!(blocked_by[0].as_str().unwrap(), "blocker-b");
        assert_eq!(blocked["blocked"].as_bool().unwrap(), true);

        // Now complete blocker-b too
        db.claim_task(&blocker_b.id, &worker.id, &states_config)
            .unwrap();
        db.update_task(
            &blocker_b.id,
            &worker.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Now list_tasks should show no blockers and blocked=false
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "status": "pending"
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        let blocked = tasks
            .iter()
            .find(|t| t["id"].as_str().unwrap() == "blocked-task")
            .unwrap();
        let blocked_by = blocked["blocked_by"].as_array().unwrap();
        assert_eq!(
            blocked_by.len(),
            0,
            "Should show no blockers after all blockers are completed"
        );
        assert_eq!(blocked["blocked"].as_bool().unwrap(), false);
    }

    /// Test that offset works correctly with the claimed=true path.
    /// Claim tasks so they appear in the claimed path, then paginate with offset.
    #[test]
    fn list_tasks_tool_offset_with_claimed_path() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Register an agent
        let agent = db
            .register_worker(
                Some("claimer".to_string()),
                false,
                Some(0),
                &default_states_config(),
            )
            .unwrap();

        // Create and claim 4 tasks
        let mut claimed_ids = Vec::new();
        for i in 0..4 {
            let id = format!("claim-task-{}", i);
            db.create_task(
                NewTask {
                    id: Some(id.clone()),
                    title: format!("Claimed Task {}", i),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
            db.claim_task(&id, &agent.id, &states_config).unwrap();
            claimed_ids.push(id);
        }

        // Query claimed=true with offset=2, limit=10
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "claimed": true,
                "limit": 10,
                "offset": 2
            }),
        )
        .unwrap();

        let tasks = result["tasks"].as_array().unwrap();
        // 4 claimed tasks, offset=2 => 2 remaining
        assert_eq!(tasks.len(), 2);
        assert_eq!(result["has_more"], json!(false));
    }

    /// Test that the JSON output includes correct next_offset information.
    /// The JSON response should contain offset and limit fields that clients
    /// can use to compute the next_offset = offset + limit.
    #[test]
    fn list_tasks_tool_json_next_offset_fields() {
        use pensum::tools::tasks::list_tasks;
        use serde_json::json;

        let db = setup_db();
        let _ids = create_n_tasks(&db, 8);
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Page 1: offset=0, limit=3
        let result = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 0,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        assert_eq!(result["offset"], json!(0));
        assert_eq!(result["limit"], json!(3));
        assert_eq!(result["has_more"], json!(true));
        // Client computes next_offset = offset + limit = 0 + 3 = 3
        let next_offset = result["offset"].as_i64().unwrap() + result["limit"].as_i64().unwrap();
        assert_eq!(next_offset, 3);

        // Page 2: offset=3, limit=3
        let result2 = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 3,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        assert_eq!(result2["offset"], json!(3));
        assert_eq!(result2["limit"], json!(3));
        assert_eq!(result2["has_more"], json!(true));
        let next_offset2 = result2["offset"].as_i64().unwrap() + result2["limit"].as_i64().unwrap();
        assert_eq!(next_offset2, 6);

        // Page 3: offset=6, limit=3 (only 2 remaining)
        let result3 = list_tasks(
            &db,
            &states_config,
            &deps_config,
            json!({
                "limit": 3,
                "offset": 6,
                "sort_by": "created_at",
                "sort_order": "asc"
            }),
        )
        .unwrap();

        assert_eq!(result3["offset"], json!(6));
        assert_eq!(result3["limit"], json!(3));
        assert_eq!(result3["has_more"], json!(false));
        let tasks3 = result3["tasks"].as_array().unwrap();
        assert_eq!(tasks3.len(), 2);
    }
}

mod task_claiming_tests {
    use super::*;

    #[test]
    fn claim_task_assigns_owner_and_updates_status() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Claim Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let claimed = db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        assert_eq!(claimed.worker_id, Some(agent.id.clone()));
        assert_eq!(claimed.status, "working");
        assert!(claimed.claimed_at.is_some());
        assert!(claimed.started_at.is_some());
    }

    #[test]
    fn claim_task_fails_if_already_claimed() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent1 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent2 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Claimed".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.claim_task(&task.id, &agent1.id, &states_config).unwrap();
        let result = db.claim_task(&task.id, &agent2.id, &states_config);

        assert!(result.is_err());
    }

    #[test]
    fn release_task_clears_owner_and_resets_status() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Release Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        db.release_task(&task.id, &agent.id, &states_config)
            .unwrap();

        let updated = db.get_task(&task.id).unwrap().unwrap();
        assert!(updated.worker_id.is_none());
        assert_eq!(updated.status, "pending");
    }

    #[test]
    fn release_task_fails_if_not_owner() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent1 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent2 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Owned".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.claim_task(&task.id, &agent1.id, &states_config).unwrap();

        let result = db.release_task(&task.id, &agent2.id, &states_config);

        assert!(result.is_err());
    }

    #[test]
    fn force_release_clears_owner_regardless() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Force".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        db.force_release(&task.id, &states_config).unwrap();

        let updated = db.get_task(&task.id).unwrap().unwrap();
        assert!(updated.worker_id.is_none());
    }

    // Tests for unified update with claim/release behavior
    #[test]
    fn update_to_timed_state_claims_task() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Update Claim".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Update to working (timed state) should claim the task
        let (updated, _unblocked, _auto_completed) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("working".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "working");
        assert_eq!(updated.worker_id, Some(agent.id.clone()));
        assert!(updated.claimed_at.is_some());
    }

    #[test]
    fn update_from_timed_to_non_timed_releases_task() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Update Release".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // First claim via update
        db.update_task(
            &task.id,
            &agent.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Update back to pending (non-timed) should release
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("pending".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "pending");
        assert!(updated.worker_id.is_none());
        assert!(updated.claimed_at.is_none());
    }

    #[test]
    fn update_with_force_claims_from_another_agent() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent1 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent2 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Force Update".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Agent1 claims the task
        db.claim_task(&task.id, &agent1.id, &states_config).unwrap();

        // Agent2 force claims via update
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent2.id,
                TaskChange {
                    status: Some("working".to_string()),
                    force: true,
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.worker_id, Some(agent2.id.clone()));
    }

    #[test]
    fn update_without_force_fails_if_claimed_by_another() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent1 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let agent2 = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "No Force".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Agent1 claims the task
        db.claim_task(&task.id, &agent1.id, &states_config).unwrap();

        // Agent2 tries to claim without force - should fail
        let result = db.update_task(
            &task.id,
            &agent2.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        );

        assert!(result.is_err());
    }

    #[test]
    fn update_to_completed_clears_ownership() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Complete Me".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Claim the task
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        // Complete via update
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "completed");
        assert!(updated.worker_id.is_none());
        assert!(updated.completed_at.is_some());
    }

    #[test]
    fn update_between_two_timed_states_preserves_ownership() {
        use pensum::config::StateDefinition;
        use std::collections::BTreeMap;

        let db = setup_db();
        let deps_config = default_deps_config();

        // Create a custom StatesConfig with two timed states
        let mut definitions = BTreeMap::new();
        definitions.insert(
            "pending".to_string(),
            StateDefinition {
                exits: vec!["working".to_string(), "cancelled".to_string()],
                timed: false,
            },
        );
        definitions.insert(
            "working".to_string(),
            StateDefinition {
                exits: vec![
                    "reviewing".to_string(),
                    "completed".to_string(),
                    "failed".to_string(),
                    "pending".to_string(),
                ],
                timed: true,
            },
        );
        definitions.insert(
            "reviewing".to_string(),
            StateDefinition {
                exits: vec![
                    "working".to_string(),
                    "completed".to_string(),
                    "failed".to_string(),
                ],
                timed: true, // Second timed state
            },
        );
        definitions.insert(
            "completed".to_string(),
            StateDefinition {
                exits: vec![],
                timed: false,
            },
        );
        definitions.insert(
            "failed".to_string(),
            StateDefinition {
                exits: vec!["pending".to_string()],
                timed: false,
            },
        );
        definitions.insert(
            "cancelled".to_string(),
            StateDefinition {
                exits: vec![],
                timed: false,
            },
        );

        let states_config = pensum::config::StatesConfig {
            initial: "pending".to_string(),
            disconnect_state: "pending".to_string(),
            blocking_states: vec![
                "pending".to_string(),
                "working".to_string(),
                "reviewing".to_string(),
            ],
            definitions,
        };

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Timed to Timed".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Claim via transition to first timed state
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("working".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "working");
        assert_eq!(updated.worker_id, Some(agent.id.clone()));

        // Transition to second timed state - should preserve ownership
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("reviewing".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "reviewing");
        assert_eq!(updated.worker_id, Some(agent.id.clone())); // Still owned
        assert!(updated.claimed_at.is_some()); // Still has claimed_at

        // Verify state history was recorded for both transitions
        let history = db.get_task_state_history(&task.id).unwrap();
        // Should have: pending (initial), working, reviewing
        assert!(
            history.len() >= 3,
            "Expected at least 3 history entries, got {}",
            history.len()
        );

        let states: Vec<&str> = history.iter().map(|e| e.status.as_str()).collect();
        assert!(
            states.contains(&"pending"),
            "History should contain 'pending'"
        );
        assert!(
            states.contains(&"working"),
            "History should contain 'working'"
        );
        assert!(
            states.contains(&"reviewing"),
            "History should contain 'reviewing'"
        );
    }

    #[test]
    fn update_to_same_state_succeeds() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Same State".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Claim the task first
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        let claimed = db.get_task(&task.id).unwrap().unwrap();
        assert_eq!(claimed.status, "working");

        // Update to the same state (working -> working)
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("working".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "working");
        assert_eq!(updated.worker_id, Some(agent.id.clone()));

        // Verify no additional history was recorded (status didn't change)
        let history = db.get_task_state_history(&task.id).unwrap();
        // Should have: pending (initial), working (from claim) - but NOT another working
        let working_count = history.iter().filter(|e| e.status == "working").count();
        assert_eq!(
            working_count, 1,
            "Should only have one working entry, not duplicates"
        );
    }

    #[test]
    fn update_between_two_untimed_states() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Untimed to Untimed".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Claim and then fail the task to get to 'failed' state
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        let (failed_task, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("failed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(failed_task.status, "failed");
        assert!(failed_task.worker_id.is_none()); // Released on transition to terminal-ish state

        // Now transition from failed (untimed) to pending (untimed)
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("pending".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "pending");
        assert!(updated.worker_id.is_none()); // Still no owner
        assert!(updated.claimed_at.is_none());

        // Verify state history was recorded for all transitions
        let history = db.get_task_state_history(&task.id).unwrap();
        // Should have: pending (initial), working (claim), failed, pending
        assert!(
            history.len() >= 4,
            "Expected at least 4 history entries, got {}",
            history.len()
        );

        let states: Vec<&str> = history.iter().map(|e| e.status.as_str()).collect();
        assert!(
            states.contains(&"failed"),
            "History should contain 'failed'"
        );
        // Check we have pending twice (initial and after failed)
        let pending_count = states.iter().filter(|&&s| s == "pending").count();
        assert!(
            pending_count >= 2,
            "Should have at least 2 pending entries (initial + after failed)"
        );
    }

    #[test]
    fn claim_fails_if_blocked_by_single_task() {
        // BUG-002 regression: Claim should fail if task has unsatisfied blocking dependencies
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create two tasks: A blocks B
        let task_a = db
            .create_task(
                NewTask {
                    title: "Task A".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task_b = db
            .create_task(
                NewTask {
                    title: "Task B".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task_a.id, &task_b.id, "blocks", &deps_config)
            .unwrap();

        // Attempt to claim B (which is blocked by A)
        let result = db.update_task(
            &task_b.id,
            &agent.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        );

        assert!(
            result.is_err(),
            "Claim should fail when task has unsatisfied dependencies"
        );
        let err_msg = result.unwrap_err().to_string();
        assert!(
            err_msg.contains("unsatisfied dependencies") && err_msg.contains(&task_a.id),
            "Error should mention unsatisfied dependencies and the blocking task ID. Got: {}",
            err_msg
        );
    }

    #[test]
    fn claim_fails_if_blocked_by_chain() {
        // BUG-002 regression: A blocks B, B blocks C - claim on C should fail
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create chain: A blocks B, B blocks C
        let task_a = db
            .create_task(
                NewTask {
                    title: "Task A".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task_b = db
            .create_task(
                NewTask {
                    title: "Task B".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task_c = db
            .create_task(
                NewTask {
                    title: "Task C".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task_a.id, &task_b.id, "blocks", &deps_config)
            .unwrap();
        db.add_dependency(&task_b.id, &task_c.id, "blocks", &deps_config)
            .unwrap();

        // Attempt to claim C (which is blocked by B which is blocked by A)
        let result = db.update_task(
            &task_c.id,
            &agent.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        );

        assert!(
            result.is_err(),
            "Claim on C should fail when B is still in blocking state"
        );
        let err_msg = result.unwrap_err().to_string();
        assert!(
            err_msg.contains("unsatisfied dependencies") && err_msg.contains(&task_b.id),
            "Error should mention unsatisfied dependencies and the blocking task B ID. Got: {}",
            err_msg
        );
    }

    #[test]
    fn claim_succeeds_after_blocker_completes() {
        // BUG-002 regression: Claim should succeed once blocking task is completed
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create two tasks: A blocks B
        let task_a = db
            .create_task(
                NewTask {
                    title: "Task A".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task_b = db
            .create_task(
                NewTask {
                    title: "Task B".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task_a.id, &task_b.id, "blocks", &deps_config)
            .unwrap();

        // Complete task A
        db.claim_task(&task_a.id, &agent.id, &states_config)
            .unwrap();
        db.update_task(
            &task_a.id,
            &agent.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Now claim B should succeed
        let result = db.update_task(
            &task_b.id,
            &agent.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        );

        assert!(
            result.is_ok(),
            "Claim should succeed after blocking task is completed"
        );
        let (task, _, _) = result.unwrap();
        assert_eq!(task.status, "working");
        assert_eq!(task.worker_id.as_deref(), Some(agent.id.as_str()));
    }

    #[test]
    fn claim_with_force_bypasses_dependency_check() {
        // BUG-002 regression: force=true should bypass the dependency check
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create two tasks: A blocks B
        let task_a = db
            .create_task(
                NewTask {
                    title: "Task A".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task_b = db
            .create_task(
                NewTask {
                    title: "Task B".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task_a.id, &task_b.id, "blocks", &deps_config)
            .unwrap();

        // Claim B with force=true should succeed despite being blocked
        let result = db.update_task(
            &task_b.id,
            &agent.id,
            TaskChange {
                status: Some("working".to_string()),
                force: true,
                ..Default::default()
            },
            &states_config,
            &deps_config,
        );

        assert!(
            result.is_ok(),
            "Claim with force=true should succeed even when task has unsatisfied dependencies"
        );
        let (task, _, _) = result.unwrap();
        assert_eq!(task.status, "working");
    }
}

mod dependency_tests {
    use super::*;

    #[test]
    fn add_dependency_creates_relationship() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Task 1".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Task 2".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap();

        let blockers = db.get_blockers(&task2.id, &default_deps_config()).unwrap();
        assert_eq!(blockers.len(), 1);
        assert_eq!(blockers[0], task1.id);
    }

    #[test]
    fn add_dependency_fails_if_would_create_cycle() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Task 1".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Task 2".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap(); // task1 blocks task2

        let result = db.add_dependency(&task2.id, &task1.id, "blocks", &deps_config); // task2 blocks task1 - cycle!

        assert!(result.is_err());
    }

    #[test]
    fn add_dependency_fails_for_longer_cycles() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Task 1".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Task 2".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task3 = db
            .create_task(
                NewTask {
                    title: "Task 3".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap(); // 1 -> 2
        db.add_dependency(&task2.id, &task3.id, "blocks", &deps_config)
            .unwrap(); // 2 -> 3

        let result = db.add_dependency(&task3.id, &task1.id, "blocks", &deps_config); // 3 -> 1 - cycle!

        assert!(result.is_err());
    }

    #[test]
    fn remove_dependency_removes_relationship() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Task 1".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Task 2".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap();

        db.remove_dependencies(Some(&task1.id), Some(&task2.id), "blocks")
            .unwrap();

        let blockers = db.get_blockers(&task2.id, &default_deps_config()).unwrap();
        assert!(blockers.is_empty());
    }

    #[test]
    fn get_ready_tasks_excludes_blocked_tasks() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Blocker".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Blocked".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap();

        let ready = db
            .get_ready_tasks(&states_config, &deps_config, None, None)
            .unwrap();

        // task1 is ready, task2 is blocked
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].id, task1.id);
    }

    #[test]
    fn get_ready_tasks_includes_unblocked_after_completion() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let task1 = db
            .create_task(
                NewTask {
                    title: "Blocker".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Blocked".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap();

        // Complete blocker (need to transition through working first)
        db.set(
            &task1.id,
            TaskChange {
                status: Some("working".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();
        db.set(
            &task1.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();

        let ready = db
            .get_ready_tasks(&states_config, &deps_config, None, None)
            .unwrap();

        // Now task2 is ready
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].id, task2.id);
    }

    #[test]
    fn get_ready_tasks_excludes_container_tasks() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Create a container/category task (will have children)
        let container = db
            .create_task(
                NewTask {
                    title: "Stream A: Core Features".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Create child tasks under the container (creates 'contains' dependency)
        let child1 = db
            .create_task(
                NewTask {
                    title: "Implement feature X".to_string(),
                    parent: Some(container.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let child2 = db
            .create_task(
                NewTask {
                    title: "Implement feature Y".to_string(),
                    parent: Some(container.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Create a standalone leaf task (no children)
        let leaf = db
            .create_task(
                NewTask {
                    title: "Fix bug Z".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let ready = db
            .get_ready_tasks(&states_config, &deps_config, None, None)
            .unwrap();

        // Container task should NOT appear in ready results (it has children)
        // Child tasks and standalone leaf task should appear
        let ready_ids: Vec<&str> = ready.iter().map(|t| t.id.as_str()).collect();
        assert!(
            !ready_ids.contains(&container.id.as_str()),
            "Container task should be excluded from ready results, got: {:?}",
            ready_ids
        );
        assert!(
            ready_ids.contains(&child1.id.as_str()),
            "Child task 1 should be in ready results"
        );
        assert!(
            ready_ids.contains(&child2.id.as_str()),
            "Child task 2 should be in ready results"
        );
        assert!(
            ready_ids.contains(&leaf.id.as_str()),
            "Standalone leaf task should be in ready results"
        );
    }

    #[test]
    fn get_ready_tasks_includes_task_after_children_removed() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        // Create a task that initially has a child
        let parent = db
            .create_task(
                NewTask {
                    title: "Was a container".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let child = db
            .create_task(
                NewTask {
                    title: "Child task".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Parent should NOT be ready (it's a container)
        let ready = db
            .get_ready_tasks(&states_config, &deps_config, None, None)
            .unwrap();
        let ready_ids: Vec<&str> = ready.iter().map(|t| t.id.as_str()).collect();
        assert!(
            !ready_ids.contains(&parent.id.as_str()),
            "Parent with child should not be ready"
        );
        assert!(
            ready_ids.contains(&child.id.as_str()),
            "Child should be ready"
        );

        // Remove the contains dependency (soft-delete)
        db.remove_dependencies(Some(&parent.id), Some(&child.id), "contains")
            .unwrap();

        // Now parent should be ready (no longer a container)
        let ready = db
            .get_ready_tasks(&states_config, &deps_config, None, None)
            .unwrap();
        let ready_ids: Vec<&str> = ready.iter().map(|t| t.id.as_str()).collect();
        assert!(
            ready_ids.contains(&parent.id.as_str()),
            "Parent without children should now be ready"
        );
    }
}

mod state_transition_tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn create_task_records_initial_pending_state() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let history = db.get_task_state_history(&task.id).unwrap();

        assert_eq!(history.len(), 1);
        assert_eq!(history[0].status, "pending");
        assert!(history[0].end_timestamp.is_none()); // Still open
    }

    #[test]
    fn claim_task_records_working_transition() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.claim_task(&task.id, &agent.id, &states_config).unwrap();

        let history = db.get_task_state_history(&task.id).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].status, "pending");
        assert!(history[0].end_timestamp.is_some()); // Closed by claim
        assert_eq!(history[1].status, "working");
        assert!(history[1].worker_id.is_some());
    }

    #[test]
    fn complete_task_accumulates_time_from_working() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        sleep(Duration::from_millis(100));
        db.complete_task(&task.id, &agent.id, &states_config)
            .unwrap();

        assert!(db.time_working(&task.id) >= 100);

        let history = db.get_task_state_history(&task.id).unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[2].status, "completed");
    }

    #[test]
    fn multiple_claim_cycles_accumulate_time() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // First claim cycle
        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        sleep(Duration::from_millis(50));
        db.release_task_with_state(&task.id, &agent.id, "pending", &states_config)
            .unwrap();

        // Second claim cycle
        db.force_claim_task(&task.id, &agent.id, &states_config)
            .unwrap();
        sleep(Duration::from_millis(50));
        db.complete_task(&task.id, &agent.id, &states_config)
            .unwrap();

        // Should have accumulated time from both working periods
        assert!(db.time_working(&task.id) >= 100);

        let history = db.get_task_state_history(&task.id).unwrap();
        // pending -> working -> pending -> working -> completed
        assert_eq!(history.len(), 5);
    }

    #[test]
    fn release_to_non_working_state_accumulates_time() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        sleep(Duration::from_millis(100));
        db.release_task_with_state(&task.id, &agent.id, "failed", &states_config)
            .unwrap();

        assert!(db.time_working(&task.id) >= 100);
    }

    #[test]
    fn current_state_duration_returns_elapsed_time_for_working_state() {
        let db = setup_db();
        let states_config = default_states_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Before claim, should be None (pending is not a working state)
        let duration = db
            .get_current_state_duration(&task.id, &states_config)
            .unwrap();
        assert!(duration.is_none());

        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        sleep(Duration::from_millis(50));

        // After claim, should return elapsed time
        let duration = db
            .get_current_state_duration(&task.id, &states_config)
            .unwrap();
        assert!(duration.is_some());
        assert!(duration.unwrap() >= 50);
    }

    #[test]
    fn update_task_status_records_transition() {
        let db = setup_db();
        let states_config = default_states_config();
        let task = db
            .create_task(
                NewTask {
                    title: "Test".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.set(
            &task.id,
            TaskChange {
                status: Some("cancelled".to_string()),
                ..Default::default()
            },
            &states_config,
        )
        .unwrap();

        let history = db.get_task_state_history(&task.id).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].status, "pending");
        assert_eq!(history[1].status, "cancelled");
    }

    #[test]
    fn reopen_completed_task_to_pending() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create and complete a task
        let task = db
            .create_task(
                NewTask {
                    title: "Test reopen".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.claim_task(&task.id, &agent.id, &states_config).unwrap();
        db.complete_task(&task.id, &agent.id, &states_config)
            .unwrap();

        // Verify it's completed
        let completed_task = db.get_task(&task.id).unwrap().unwrap();
        assert_eq!(completed_task.status, "completed");

        // Now reopen it to pending
        let (updated, _, _) = db
            .update_task(
                &task.id,
                &agent.id,
                TaskChange {
                    status: Some("pending".to_string()),
                    reason: Some("Task needs rework".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        assert_eq!(updated.status, "pending");
        assert!(updated.worker_id.is_none()); // Released when going to pending

        // Verify state history includes the reopen transition
        let history = db.get_task_state_history(&task.id).unwrap();
        let states: Vec<&str> = history.iter().map(|e| e.status.as_str()).collect();
        assert!(
            states.contains(&"pending")
                && states.contains(&"working")
                && states.contains(&"completed"),
            "Expected pending, working, and completed in history, got {:?}",
            states
        );

        // The last transition should be back to pending
        let last_event = history.last().unwrap();
        assert_eq!(last_event.status, "pending");
        assert_eq!(last_event.reason.as_deref(), Some("Task needs rework"));
    }
}

mod unblocking_tests {
    use super::*;

    #[test]
    fn unblocked_tasks_are_reported() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();
        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create two tasks where task1 blocks task2
        let task1 = db
            .create_task(
                NewTask {
                    title: "Blocker".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let task2 = db
            .create_task(
                NewTask {
                    title: "Blocked".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        db.add_dependency(&task1.id, &task2.id, "blocks", &deps_config)
            .unwrap();

        // Claim and complete task1
        db.claim_task(&task1.id, &agent.id, &states_config).unwrap();
        let (_, unblocked, _) = db
            .update_task(
                &task1.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // unblocked should contain task2 (now ready to claim)
        assert_eq!(unblocked.len(), 1);
        assert_eq!(unblocked[0], task2.id);

        // task2 should still be in pending state (not transitioned)
        let task2_updated = db.get_task(&task2.id).unwrap().unwrap();
        assert_eq!(task2_updated.status, "pending");
    }
}

mod auto_rollup_tests {
    use super::*;

    #[test]
    fn parent_auto_completes_when_all_children_finish() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let parent = db
            .create_task(
                NewTask {
                    title: "Parent Task".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        let child1 = db
            .create_task(
                NewTask {
                    title: "Child 1".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child2 = db
            .create_task(
                NewTask {
                    title: "Child 2".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Complete child1: claim then complete
        db.claim_task(&child1.id, &agent.id, &states_config)
            .unwrap();
        let (_, _, auto_completed_1) = db
            .update_task(
                &child1.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent should NOT auto-complete yet (child2 still pending)
        assert!(auto_completed_1.is_empty());
        let parent_check = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_check.status, "pending");

        // Complete child2
        db.claim_task(&child2.id, &agent.id, &states_config)
            .unwrap();
        let (_, _, auto_completed_2) = db
            .update_task(
                &child2.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent should now be auto-completed
        assert_eq!(auto_completed_2.len(), 1);
        assert_eq!(auto_completed_2[0].0, parent.id);
        assert_eq!(auto_completed_2[0].1, "Parent Task");

        let parent_final = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_final.status, "completed");
        assert!(parent_final.completed_at.is_some());
    }

    #[test]
    fn rollup_enabled_by_default() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Complete the only child
        db.claim_task(&child.id, &agent.id, &states_config).unwrap();
        let (_, _, auto_completed) = db
            .update_task(
                &child.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Should auto-complete since rollup is enabled by default
        assert_eq!(auto_completed.len(), 1);
        let parent_check = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_check.status, "completed");
    }

    #[test]
    fn recursive_rollup_grandparent() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create grandparent -> parent -> child
        let grandparent = db
            .create_task(
                NewTask {
                    title: "Grandparent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    parent: Some(grandparent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Complete the child -- should cascade through parent to grandparent
        db.claim_task(&child.id, &agent.id, &states_config).unwrap();
        let (_, _, auto_completed) = db
            .update_task(
                &child.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Both parent and grandparent should be auto-completed
        assert_eq!(auto_completed.len(), 2);
        assert_eq!(auto_completed[0].0, parent.id);
        assert_eq!(auto_completed[1].0, grandparent.id);

        let parent_final = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_final.status, "completed");

        let gp_final = db.get_task(&grandparent.id).unwrap().unwrap();
        assert_eq!(gp_final.status, "completed");
    }

    #[test]
    fn cancelled_children_count_as_terminal() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child1 = db
            .create_task(
                NewTask {
                    title: "Child 1".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child2 = db
            .create_task(
                NewTask {
                    title: "Child 2".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Complete child1
        db.claim_task(&child1.id, &agent.id, &states_config)
            .unwrap();
        db.update_task(
            &child1.id,
            &agent.id,
            TaskChange {
                status: Some("completed".to_string()),
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Cancel child2 (pending -> cancelled is valid)
        let (_, _, auto_completed) = db
            .update_task(
                &child2.id,
                &agent.id,
                TaskChange {
                    status: Some("cancelled".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent should auto-complete (both children are terminal: completed + cancelled)
        assert_eq!(auto_completed.len(), 1);
        let parent_final = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_final.status, "completed");
    }

    #[test]
    fn parent_already_terminal_no_rollup() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Manually complete the parent first
        db.claim_task(&parent.id, &agent.id, &states_config)
            .unwrap();
        db.update_task(
            &parent.id,
            &agent.id,
            TaskChange {
                status: Some("completed".to_string()),
                force: true,
                ..Default::default()
            },
            &states_config,
            &deps_config,
        )
        .unwrap();

        // Now complete the child
        db.claim_task(&child.id, &agent.id, &states_config).unwrap();
        let (_, _, auto_completed) = db
            .update_task(
                &child.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent already terminal, should not be re-completed
        assert!(auto_completed.is_empty());
    }

    #[test]
    fn parent_in_working_state_completes_directly() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        let parent = db
            .create_task(
                NewTask {
                    title: "Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child = db
            .create_task(
                NewTask {
                    title: "Child".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Put parent into working state
        db.claim_task(&parent.id, &agent.id, &states_config)
            .unwrap();

        let parent_check = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_check.status, "working");

        // Complete the child
        db.claim_task(&child.id, &agent.id, &states_config).unwrap();
        let (_, _, auto_completed) = db
            .update_task(
                &child.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent should transition directly from working -> completed
        assert_eq!(auto_completed.len(), 1);
        let parent_final = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_final.status, "completed");
    }

    /// Verifies the full auto-rollup lifecycle with auto_rollup enabled:
    /// parent (pending) with two children, both children completed sequentially.
    /// The parent should auto-transition pending→working→completed when the last
    /// child completes. This covers the path that was missed in v0.5.0 user testing
    /// where testers used auto_rollup=false (the default) and concluded the feature
    /// was broken.
    #[test]
    fn pending_parent_auto_transitions_through_working_to_completed() {
        let db = setup_db();
        let states_config = default_states_config();
        let deps_config = default_deps_config();

        let agent = db
            .register_worker(None, false, Some(0), &default_states_config())
            .unwrap();

        // Create parent with two children (mimicking create_tree)
        let parent = db
            .create_task(
                NewTask {
                    title: "Rollup Parent".to_string(),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child1 = db
            .create_task(
                NewTask {
                    title: "Rollup Child 1".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();
        let child2 = db
            .create_task(
                NewTask {
                    title: "Rollup Child 2".to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                },
                &states_config,
            )
            .unwrap();

        // Parent starts as pending (never claimed by any worker)
        assert_eq!(db.get_task(&parent.id).unwrap().unwrap().status, "pending");

        // Complete child1
        db.claim_task(&child1.id, &agent.id, &states_config)
            .unwrap();
        let (_, _, auto_completed_1) = db
            .update_task(
                &child1.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // After first child: parent should still be pending
        assert!(auto_completed_1.is_empty());
        assert_eq!(db.get_task(&parent.id).unwrap().unwrap().status, "pending");

        // Complete child2
        db.claim_task(&child2.id, &agent.id, &states_config)
            .unwrap();
        let (_, _, auto_completed_2) = db
            .update_task(
                &child2.id,
                &agent.id,
                TaskChange {
                    status: Some("completed".to_string()),
                    ..Default::default()
                },
                &states_config,
                &deps_config,
            )
            .unwrap();

        // Parent should have auto-completed via pending→working→completed
        assert_eq!(auto_completed_2.len(), 1);
        assert_eq!(auto_completed_2[0].0, parent.id);

        let parent_final = db.get_task(&parent.id).unwrap().unwrap();
        assert_eq!(parent_final.status, "completed");
        assert!(parent_final.completed_at.is_some());
        // started_at should also be set (from the working transition)
        assert!(parent_final.started_at.is_some());

        // Verify the history shows both transitions
        let history = db.get_task_state_history(&parent.id).unwrap();
        let statuses: Vec<String> = history.iter().map(|h| h.status.clone()).collect();
        assert!(
            statuses.iter().any(|s| s == "working"),
            "should have working transition"
        );
        assert!(
            statuses.iter().any(|s| s == "completed"),
            "should have completed transition"
        );
    }
}

mod attachment_tests {
    use super::*;

    /// Helper to create a task for attachment tests.
    fn create_test_task(db: &Database) -> pensum::types::Task {
        db.create_task(
            NewTask {
                title: "Attachment Test".to_string(),
                ..Default::default()
            },
            &default_states_config(),
        )
        .unwrap()
    }

    #[test]
    fn get_attachments_filtered_by_mime_prefix() {
        let db = setup_db();
        let task = create_test_task(&db);

        // Add attachments with different MIME types
        db.add_attachment(
            &task.id,
            "data-json".to_string(),
            String::new(),
            r#"{"key": "value"}"#.to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "readme-txt".to_string(),
            String::new(),
            "This is a text file".to_string(),
            Some("text/plain".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "notes-md".to_string(),
            String::new(),
            "# Notes\nSome markdown".to_string(),
            Some("text/markdown".to_string()),
            None,
        )
        .unwrap();

        // Test filtering by exact MIME type prefix
        let json_attachments = db
            .get_attachments_filtered(&task.id, None, Some("application/json"))
            .unwrap();
        assert_eq!(json_attachments.len(), 1);
        assert_eq!(json_attachments[0].attachment_type, "data-json");

        // Test filtering by MIME type prefix (text/)
        let text_attachments = db
            .get_attachments_filtered(&task.id, None, Some("text/"))
            .unwrap();
        assert_eq!(text_attachments.len(), 2);
        let types: Vec<&str> = text_attachments
            .iter()
            .map(|a| a.attachment_type.as_str())
            .collect();
        assert!(types.contains(&"readme-txt"));
        assert!(types.contains(&"notes-md"));
    }

    #[test]
    fn get_attachments_filtered_by_type_pattern() {
        let db = setup_db();
        let task = create_test_task(&db);

        db.add_attachment(
            &task.id,
            "data-json".to_string(),
            String::new(),
            r#"{"key": "value"}"#.to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "config-json".to_string(),
            String::new(),
            r#"{"setting": true}"#.to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "readme-txt".to_string(),
            String::new(),
            "Text content".to_string(),
            Some("text/plain".to_string()),
            None,
        )
        .unwrap();

        // Filter by glob pattern
        let json_types = db
            .get_attachments_filtered(&task.id, Some("*-json"), None)
            .unwrap();
        assert_eq!(json_types.len(), 2);

        // Filter by specific type
        let data_type = db
            .get_attachments_filtered(&task.id, Some("data-json"), None)
            .unwrap();
        assert_eq!(data_type.len(), 1);
        assert_eq!(data_type[0].attachment_type, "data-json");
    }

    #[test]
    fn get_attachments_filtered_by_both_type_and_mime() {
        let db = setup_db();
        let task = create_test_task(&db);

        db.add_attachment(
            &task.id,
            "data-json".to_string(),
            String::new(),
            r#"{"key": "value"}"#.to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "schema-json".to_string(),
            String::new(),
            r#"{"type": "object"}"#.to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "data-txt".to_string(),
            String::new(),
            "Plain text".to_string(),
            Some("text/plain".to_string()),
            None,
        )
        .unwrap();

        // Filter by both type pattern and MIME type
        let result = db
            .get_attachments_filtered(&task.id, Some("data-*"), Some("application/json"))
            .unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].attachment_type, "data-json");
    }

    #[test]
    fn get_attachments_no_filter_returns_all() {
        let db = setup_db();
        let task = create_test_task(&db);

        db.add_attachment(
            &task.id,
            "file1".to_string(),
            String::new(),
            "Content 1".to_string(),
            Some("text/plain".to_string()),
            None,
        )
        .unwrap();
        db.add_attachment(
            &task.id,
            "file2".to_string(),
            String::new(),
            "{}".to_string(),
            Some("application/json".to_string()),
            None,
        )
        .unwrap();

        let all = db.get_attachments_filtered(&task.id, None, None).unwrap();
        assert_eq!(all.len(), 2);
    }
}
