use crate::db::Database;

fn temp_db(suffix: &str) -> Database {
    let path = std::env::temp_dir().join(format!(
        "900api-test-{}-{}-{}.db",
        std::process::id(),
        suffix,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&path);
    Database::open(&path).expect("failed to open test db")
}

#[test]
fn test_create_and_list_collections() {
    let db = temp_db("collections");
    let col = db
        .create_collection("Test Collection", Some("A test"))
        .unwrap();
    assert_eq!(col.name, "Test Collection");
    assert_eq!(col.description, Some("A test".to_string()));

    let collections = db.list_collections().unwrap();
    assert_eq!(collections.len(), 1);
    assert_eq!(collections[0].name, "Test Collection");
}

#[test]
fn test_delete_collection() {
    let db = temp_db("delete");
    let col = db.create_collection("To Delete", None).unwrap();
    db.delete_collection(&col.id).unwrap();
    let collections = db.list_collections().unwrap();
    assert_eq!(collections.len(), 0);
}

#[test]
fn test_nested_collection_move_rejects_cycles() {
    let db = temp_db("nested");
    let root = db.create_collection("Root", None).unwrap();
    let child = db
        .create_collection_with_parent("Child", None, Some(&root.id))
        .unwrap();

    let collections = db.list_collections().unwrap();
    let saved_child = collections.iter().find(|c| c.id == child.id).unwrap();
    assert_eq!(saved_child.parent_id, Some(root.id.clone()));

    let cycle = db.move_collection(&root.id, Some(&child.id));
    assert!(cycle.is_err());

    db.move_collection(&child.id, None).unwrap();
    let collections = db.list_collections().unwrap();
    let moved_child = collections.iter().find(|c| c.id == child.id).unwrap();
    assert_eq!(moved_child.parent_id, None);
}

#[test]
fn test_delete_collection_removes_descendants() {
    let db = temp_db("delete_nested");
    let root = db.create_collection("Root", None).unwrap();
    let child = db
        .create_collection_with_parent("Child", None, Some(&root.id))
        .unwrap();
    db.create_request(
        &child.id,
        "Nested Request",
        "GET",
        "https://example.com",
        "[]",
        "[]",
        "none",
        "",
        "none",
        "{}",
        "",
        "",
    )
    .unwrap();

    db.delete_collection(&root.id).unwrap();

    assert_eq!(db.list_collections().unwrap().len(), 0);
    assert_eq!(db.list_requests(&child.id).unwrap().len(), 0);
}

#[test]
fn test_create_and_list_environments() {
    let db = temp_db("envs");
    let env = db.create_environment("Production").unwrap();
    assert_eq!(env.name, "Production");

    let envs = db.list_environments().unwrap();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].name, "Production");
}

#[test]
fn test_history_add_and_list() {
    let db = temp_db("history");
    db.add_history("GET", "https://example.com", 200, 50, 1024)
        .unwrap();
    db.add_history("POST", "https://example.com/api", 201, 120, 512)
        .unwrap();

    let history = db.list_history(100).unwrap();
    assert_eq!(history.len(), 2);
    // Most recent first
    assert_eq!(history[0].method, "POST");
    assert_eq!(history[1].method, "GET");
    assert_eq!(history[0].size_bytes, 512);
    assert_eq!(history[1].request_snapshot, "{}");
}

#[test]
fn test_history_stores_request_snapshot() {
    let db = temp_db("history_snapshot");
    let snapshot = r#"{"method":"POST","url":"{{baseUrl}}/users","headers":[{"key":"Content-Type","value":"application/json","enabled":true}],"params":[],"body_type":"json","body":"{\"name\":\"Ada\"}","auth":{"auth_type":"none"}}"#;

    db.add_history_with_snapshot("POST", "{{baseUrl}}/users", 201, 75, 128, snapshot)
        .unwrap();

    let history = db.list_history(100).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].request_snapshot, snapshot);
    assert_eq!(history[0].size_bytes, 128);
}

#[test]
fn test_clear_history() {
    let db = temp_db("clear");
    db.add_history("GET", "https://example.com", 200, 50, 1024)
        .unwrap();
    db.clear_history().unwrap();
    let history = db.list_history(100).unwrap();
    assert_eq!(history.len(), 0);
}

#[test]
fn test_create_and_list_requests() {
    let db = temp_db("requests");
    let col = db.create_collection("Test", None).unwrap();
    db.create_request(
        &col.id,
        "Get Users",
        "GET",
        "https://api.example.com/users",
        "[]",
        "[]",
        "none",
        "",
        "none",
        "{}",
        "",
        "",
    )
    .unwrap();
    db.create_request(
        &col.id,
        "Create User",
        "POST",
        "https://api.example.com/users",
        "[]",
        "[]",
        "json",
        "{}",
        "none",
        "{}",
        "",
        "",
    )
    .unwrap();

    let reqs = db.list_requests(&col.id).unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].name, "Get Users");
    assert_eq!(reqs[1].name, "Create User");
}

#[test]
fn test_request_settings_persist() {
    let db = temp_db("request_settings");
    let col = db.create_collection("Test", None).unwrap();
    let settings = r#"{"timeout_ms":45000,"connect_timeout_ms":10000,"follow_redirects":false,"verify_ssl":false,"proxy_url":"http://127.0.0.1:8080","use_cookie_jar":true}"#;
    let req = db
        .create_request_with_settings(
            &col.id,
            "Runtime Settings",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
            settings,
        )
        .unwrap();

    let reqs = db.list_requests(&col.id).unwrap();
    assert_eq!(reqs[0].settings, settings);

    let updated = r#"{"timeout_ms":120000,"connect_timeout_ms":30000,"follow_redirects":true,"verify_ssl":true,"proxy_url":"","use_cookie_jar":false}"#;
    db.update_request_with_settings(
        &req.id,
        "Runtime Settings",
        "POST",
        "https://example.com",
        "[]",
        "[]",
        "none",
        "",
        "none",
        "{}",
        "",
        "",
        updated,
    )
    .unwrap();

    let reqs = db.list_requests(&col.id).unwrap();
    assert_eq!(reqs[0].settings, updated);
}

#[test]
fn test_update_missing_request_is_not_found() {
    let db = temp_db("missing_request");
    let error = db
        .update_request_with_settings(
            "deleted-request",
            "Unsaved edits",
            "POST",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
            "{}",
        )
        .unwrap_err();
    assert!(matches!(
        error,
        crate::db::DbError::NotFound(ref item) if item == "Request deleted-request"
    ));
}

#[test]
fn test_update_request() {
    let db = temp_db("update_req");
    let col = db.create_collection("Test", None).unwrap();
    let req = db
        .create_request(
            &col.id,
            "Original",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();

    db.update_request(
        &req.id,
        "Updated",
        "POST",
        "https://example.com/updated",
        "[]",
        "[]",
        "json",
        "{}",
        "bearer",
        "{}",
        "console.log('hi')",
        "",
    )
    .unwrap();

    let reqs = db.list_requests(&col.id).unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].name, "Updated");
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].pre_request_script, "console.log('hi')");
}

#[test]
fn test_delete_request() {
    let db = temp_db("delete_req");
    let col = db.create_collection("Test", None).unwrap();
    let req = db
        .create_request(
            &col.id,
            "To Delete",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();

    db.delete_request(&req.id).unwrap();
    let reqs = db.list_requests(&col.id).unwrap();
    assert_eq!(reqs.len(), 0);
}

#[test]
fn test_response_examples_lifecycle() {
    let db = temp_db("response_examples");
    let col = db.create_collection("Test", None).unwrap();
    let req = db
        .create_request(
            &col.id,
            "Get User",
            "GET",
            "https://example.com/user",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();

    let example = db
        .create_response_example(
            &req.id,
            "200 OK",
            200,
            "OK",
            r#"{"content-type":"application/json"}"#,
            r#"{"id":1}"#,
            42,
            8,
        )
        .unwrap();

    let examples = db.list_response_examples(&req.id).unwrap();
    assert_eq!(examples.len(), 1);
    assert_eq!(examples[0].name, "200 OK");
    assert_eq!(examples[0].status, 200);
    assert_eq!(examples[0].body, r#"{"id":1}"#);

    db.delete_response_example(&example.id).unwrap();
    assert_eq!(db.list_response_examples(&req.id).unwrap().len(), 0);
}

#[test]
fn test_delete_request_removes_response_examples() {
    let db = temp_db("response_examples_cascade");
    let col = db.create_collection("Test", None).unwrap();
    let req = db
        .create_request(
            &col.id,
            "Get User",
            "GET",
            "https://example.com/user",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();

    db.create_response_example(&req.id, "200 OK", 200, "OK", "{}", "ok", 25, 2)
        .unwrap();

    db.delete_request(&req.id).unwrap();

    assert_eq!(db.list_requests(&col.id).unwrap().len(), 0);
    assert_eq!(db.list_response_examples(&req.id).unwrap().len(), 0);
}

#[test]
fn test_move_request_between_collections() {
    let db = temp_db("move_req");
    let first = db.create_collection("First", None).unwrap();
    let second = db.create_collection("Second", None).unwrap();
    let req = db
        .create_request(
            &first.id,
            "Move Me",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();

    db.move_request(&req.id, &second.id).unwrap();

    assert_eq!(db.list_requests(&first.id).unwrap().len(), 0);
    let moved = db.list_requests(&second.id).unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].id, req.id);
}

#[test]
fn test_update_environment() {
    let db = temp_db("update_env");
    let env = db.create_environment("Test").unwrap();
    db.update_environment(
        &env.id,
        r#"[{"key":"url","value":"https://api.example.com","enabled":true}]"#,
    )
    .unwrap();

    let envs = db.list_environments().unwrap();
    assert_eq!(envs.len(), 1);
    assert!(envs[0].variables.contains("api.example.com"));
}

#[test]
fn test_portable_collection_import_round_trip_replaces_existing_data() {
    let db = temp_db("portable_import");
    let collection = api900_core::format::CollectionFile {
        schema: api900_core::format::COLLECTION_SCHEMA.to_string(),
        id: Some("portable-collection".to_string()),
        name: "Portable API".to_string(),
        description: Some("Git round trip".to_string()),
        parent_id: None,
        sort_order: 3,
        exported_at: Some("2026-07-11T00:00:00Z".to_string()),
        requests: vec![api900_core::format::RequestItem {
            id: Some("portable-request".to_string()),
            name: "Create item".to_string(),
            method: "POST".to_string(),
            url: "https://example.test/items".to_string(),
            headers: vec![api900_core::format::KeyValue {
                key: "Content-Type".to_string(),
                value: "application/json".to_string(),
                enabled: true,
            }],
            params: vec![api900_core::format::KeyValue {
                key: "trace".to_string(),
                value: "1".to_string(),
                enabled: true,
            }],
            body_type: "json".to_string(),
            body: r#"{"name":"item"}"#.to_string(),
            auth_type: "bearer".to_string(),
            auth_config: serde_json::json!({"token":"{{token}}"}),
            pre_request_script: "var ready = true;".to_string(),
            test_script: "if (api900.response.status !== 201) { throw new Error('expected 201'); }"
                .to_string(),
            settings: serde_json::json!({"timeout_ms":5000}),
            sort_order: 4,
            response_examples: vec![api900_core::format::ResponseExample {
                name: "Created".to_string(),
                status: 201,
                status_text: "Created".to_string(),
                headers: serde_json::json!({"content-type":"application/json"}),
                body: r#"{"id":1}"#.to_string(),
                time_ms: 12,
                size_bytes: 8,
            }],
        }],
    };

    db.import_collection_file(&collection).unwrap();
    db.import_collection_file(&collection).unwrap();

    assert_eq!(db.list_collections().unwrap().len(), 1);
    let requests = db.list_requests("portable-collection").unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers,
        serde_json::to_string(&collection.requests[0].headers).unwrap()
    );
    assert_eq!(
        requests[0].params,
        serde_json::to_string(&collection.requests[0].params).unwrap()
    );
    assert_eq!(requests[0].pre_request_script, "var ready = true;");
    assert!(requests[0].test_script.contains("expected 201"));
    assert_eq!(requests[0].settings, r#"{"timeout_ms":5000}"#);
    let examples = db.list_response_examples("portable-request").unwrap();
    assert_eq!(examples.len(), 1);
    assert_eq!(examples[0].name, "Created");
}

#[test]
fn test_portable_nested_collection_without_parent_imports_at_root() {
    let db = temp_db("portable_missing_parent");
    let collection = api900_core::format::CollectionFile {
        schema: api900_core::format::COLLECTION_SCHEMA.to_string(),
        id: Some("nested-collection".to_string()),
        name: "Nested API".to_string(),
        description: None,
        parent_id: Some("missing-parent".to_string()),
        sort_order: 2,
        exported_at: None,
        requests: Vec::new(),
    };

    let imported = db.import_collection_file(&collection).unwrap();

    assert_eq!(imported.parent_id, None);
    assert_eq!(
        db.get_collection("nested-collection").unwrap().parent_id,
        None
    );
    assert_eq!(db.list_collections().unwrap().len(), 1);
}

#[test]
fn test_portable_reimport_cannot_create_parent_cycle() {
    let db = temp_db("portable_parent_cycle");
    let root = db.create_collection("A", None).unwrap();
    let child = db
        .create_collection_with_parent("B", None, Some(&root.id))
        .unwrap();
    let reimported_root = api900_core::format::CollectionFile {
        schema: api900_core::format::COLLECTION_SCHEMA.to_string(),
        id: Some(root.id.clone()),
        name: "A".to_string(),
        description: None,
        parent_id: Some(child.id.clone()),
        sort_order: root.sort_order,
        exported_at: None,
        requests: Vec::new(),
    };

    let imported = db.import_collection_file(&reimported_root).unwrap();

    assert_eq!(imported.parent_id, None);
    assert_eq!(db.get_collection(&root.id).unwrap().parent_id, None);
    assert_eq!(
        db.get_collection(&child.id).unwrap().parent_id,
        Some(root.id.clone())
    );
    let collections = db.list_collections().unwrap();
    assert_eq!(collections.len(), 2);
    assert!(collections
        .iter()
        .any(|collection| collection.id == root.id));
    assert!(collections
        .iter()
        .any(|collection| collection.id == child.id));

    db.delete_collection(&root.id).unwrap();
    assert!(db.list_collections().unwrap().is_empty());
}

#[test]
fn postman_environment_and_requests_are_atomic_and_auth_is_persisted() {
    let db = temp_db("postman-atomic");
    let request = crate::import::ImportedRequest {
        name: "request".into(),
        method: "GET".into(),
        url: "{{host}}".into(),
        headers: "[]".into(),
        params: "[]".into(),
        body_type: "none".into(),
        body: "".into(),
        auth_type: "bearer".into(),
        auth_config: r#"{"auth_type":"bearer","token":"{{token}}"}"#.into(),
    };
    db.conn.execute_batch("CREATE TRIGGER reject_environment BEFORE INSERT ON environments BEGIN SELECT RAISE(FAIL, 'reject'); END;").unwrap();
    assert!(db
        .import_requests_with_environment(
            "import",
            None,
            std::slice::from_ref(&request),
            Some("[]")
        )
        .is_err());
    assert!(db.list_collections().unwrap().is_empty());
    db.conn
        .execute_batch("DROP TRIGGER reject_environment;")
        .unwrap();
    let existing = db.create_environment("import (Postman)").unwrap();
    let (collection, environment) = db
        .import_requests_with_environment(
            "import",
            None,
            &[request],
            Some(r#"[{"key":"host","value":"example","enabled":true}]"#),
        )
        .unwrap();
    let env = environment.unwrap();
    assert_ne!(env.id, existing.id);
    assert_eq!(env.name, "import (Postman 2)");
    let stored = db.list_requests(&collection.id).unwrap();
    assert_eq!(stored[0].auth_type, "bearer");
    assert!(stored[0].auth_config.contains("{{token}}"));
    assert_eq!(db.list_environments().unwrap().len(), 2);
}

#[test]
fn test_request_summary_and_saved_request_reads() {
    let db = temp_db("summary_reads");
    let a = db.create_collection("A", None).unwrap();
    let b = db.create_collection("B", None).unwrap();
    let first = db
        .create_request(
            &a.id,
            "First",
            "POST",
            "https://example.test/a",
            "secret-header",
            "params",
            "json",
            "secret-body",
            "bearer",
            "secret-auth",
            "pre",
            "test",
        )
        .unwrap();
    let second = db
        .create_request(
            &b.id,
            "Second",
            "GET",
            "https://example.test/b",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();
    let summaries = db.list_request_summaries().unwrap();
    assert_eq!(summaries.len(), 2);
    let summary = summaries.iter().find(|r| r.id == first.id).unwrap();
    assert_eq!(
        (
            &summary.collection_id,
            &summary.name,
            &summary.method,
            &summary.url
        ),
        (&a.id, &first.name, &first.method, &first.url)
    );
    let json = serde_json::to_value(summary).unwrap();
    assert_eq!(json.as_object().unwrap().len(), 5);
    assert!(json.get("body").is_none());
    assert!(json.get("auth_config").is_none());
    let loaded = db.get_saved_request(&first.id).unwrap();
    assert_eq!(
        serde_json::to_value(&loaded).unwrap(),
        serde_json::to_value(&first).unwrap()
    );
    db.update_request_with_settings(
        &first.id,
        "Changed",
        "PUT",
        "https://example.test/new",
        "new-header",
        "[]",
        "text",
        "new-body",
        "basic",
        "new-auth",
        "",
        "",
        "{}",
    )
    .unwrap();
    assert_eq!(db.get_saved_request(&first.id).unwrap().body, "new-body");
    assert_eq!(
        db.list_request_summaries()
            .unwrap()
            .iter()
            .find(|r| r.id == first.id)
            .unwrap()
            .name,
        "Changed"
    );
    db.delete_request(&first.id).unwrap();
    assert!(matches!(
        db.get_saved_request(&first.id),
        Err(crate::db::DbError::NotFound(_))
    ));
    let remaining = db.list_request_summaries().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, second.id);
}

#[test]
fn history_credential_removal_scrubs_database_and_wal() {
    let path = std::env::temp_dir().join(format!("900api-history-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let database = path.join("history.db");
    let wal = path.join("history.db-wal");
    let db = Database::open(&database).unwrap();
    let marker = "HISTORY_TEST_SYNTHETIC_2a62944a";
    let contains_marker = |path| {
        std::fs::read(path)
            .unwrap_or_default()
            .windows(marker.len())
            .any(|bytes| bytes == marker.as_bytes())
    };
    db.add_history_with_snapshot("GET", marker, 200, 1, 0, marker)
        .unwrap();

    // Put the history record in the main database and also leave an old copy in the WAL.
    db.conn
        .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    assert!(contains_marker(&database));
    assert!(contains_marker(&wal));

    db.clear_history().unwrap();
    assert!(db.list_history(10).unwrap().is_empty());
    assert!(!contains_marker(&database));
    assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0);
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn history_credential_removal_reports_busy_wal_after_committing_deletion() {
    let path = std::env::temp_dir().join(format!("900api-history-busy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    let database = path.join("history.db");
    let db = Database::open(&database).unwrap();
    db.conn.busy_timeout(std::time::Duration::ZERO).unwrap();
    db.add_history("GET", "synthetic", 200, 1, 0).unwrap();
    let reader = rusqlite::Connection::open(&database).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    assert_eq!(
        reader
            .query_row("SELECT count(*) FROM history", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );

    let error = db.clear_history().unwrap_err().to_string();
    assert!(error.contains("History was deleted, but SQLite WAL cleanup is busy"));
    assert!(db.list_history(10).unwrap().is_empty());
    reader.execute_batch("ROLLBACK").unwrap();
    db.clear_history().unwrap();
    drop(reader);
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn extreme_sort_positions_are_normalized_for_create_move_and_restore() {
    let source = Database::open(std::path::Path::new(":memory:")).unwrap();
    let first = source.create_collection("First", None).unwrap();
    let second = source.create_collection("Second", None).unwrap();
    let request = source
        .create_request(
            &first.id,
            "First request",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();
    let mut backup = serde_json::to_value(source.workspace_backup().unwrap()).unwrap();
    for row in backup["collections"].as_array_mut().unwrap() {
        row["sort_order"] = serde_json::json!(i32::MAX);
    }
    backup["requests"][0]["sort_order"] = serde_json::json!(i32::MAX);
    let backup = serde_json::from_value(backup).unwrap();
    let destination = Database::open(std::path::Path::new(":memory:")).unwrap();
    destination.restore_workspace_copies(&backup).unwrap();
    let restored = destination.list_collections().unwrap();
    assert_eq!(
        restored.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["First", "Second"]
    );
    let restored_first = &restored[0];
    destination.create_collection("Third", None).unwrap();
    destination
        .create_request(
            &restored_first.id,
            "Second request",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();
    assert_eq!(
        destination.list_requests(&restored_first.id).unwrap().len(),
        2
    );

    // Existing SQLite databases can contain positions outside the model's i32 range.
    source
        .conn
        .execute(
            "UPDATE collections SET sort_order = ?1 WHERE id = ?2",
            rusqlite::params![i64::MAX, first.id],
        )
        .unwrap();
    source.move_collection(&second.id, None).unwrap();
    source
        .conn
        .execute(
            "UPDATE requests SET sort_order = ?1 WHERE id = ?2",
            rusqlite::params![i64::MAX, request.id],
        )
        .unwrap();
    source
        .create_request(
            &first.id,
            "After legacy",
            "GET",
            "https://example.com",
            "[]",
            "[]",
            "none",
            "",
            "none",
            "{}",
            "",
            "",
        )
        .unwrap();
    assert_eq!(source.list_requests(&first.id).unwrap().len(), 2);
    source
        .conn
        .execute(
            "UPDATE requests SET sort_order = ?1 WHERE id = ?2",
            rusqlite::params![i64::MAX, request.id],
        )
        .unwrap();
    source.move_request(&request.id, &first.id).unwrap();
    assert_eq!(
        source.list_requests(&first.id).unwrap().last().unwrap().id,
        request.id
    );
}
