//! Connecting through the tool.

use pensum::config::Config;
use pensum::db::Database;
use pensum::tools::agents;
use serde_json::json;

fn setup_db() -> Database {
    Database::open_in_memory().expect("Failed to create in-memory database")
}

#[test]
fn connect_without_force_fails_for_existing_worker() {
    let (db, config) = (setup_db(), Config::default());
    let args = json!({ "worker_id": "duplicate-worker" });
    agents::connect(&db, &config, args.clone()).expect("first connect should succeed");

    let err = agents::connect(&db, &config, args).unwrap_err();

    assert!(err.to_string().contains("already registered"));
}

#[test]
fn connect_response_includes_all_expected_fields() {
    let args = json!({ "worker_id": "full-response-worker" });
    let result = agents::connect(&setup_db(), &Config::default(), args).unwrap();

    assert_eq!(result["worker_id"], "full-response-worker");
    assert!(result["version"].is_string());
    assert!(
        result["registered_at"].is_string(),
        "registered_at should be ISO 8601 string"
    );
    assert!(result["max_claims"].is_number());
    assert!(result["config"].is_object());
}
