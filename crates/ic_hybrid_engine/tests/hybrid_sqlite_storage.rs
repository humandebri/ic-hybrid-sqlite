use ic_hybrid_engine::{
    ConsistencyIssue, HybridEngine, HybridError, HybridQueryRequest, IndexedDocument,
};
use tempfile::NamedTempFile;

fn doc(title: &str, embedding: &[f32]) -> IndexedDocument {
    IndexedDocument {
        title: title.to_string(),
        snippet: "body".to_string(),
        citation: "https://example.com/storage".to_string(),
        content: "body".to_string(),
        version: Some("15".to_string()),
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string()],
        embedding: embedding.to_vec(),
    }
}

fn file_engine() -> (NamedTempFile, HybridEngine) {
    let file = NamedTempFile::new().expect("temp db file should exist");
    let mut engine = HybridEngine::open(file.path()).expect("db file should open");
    engine.migrate().expect("migrations should apply");
    (file, engine)
}

#[test]
fn persisted_embeddings_are_stored_in_vec_table_and_round_trip() {
    let (file, engine) = file_engine();
    let embedding = [1.0_f32, 0.25_f32, -3.5_f32];
    engine
        .insert_document(&doc("vec doc", &embedding))
        .expect("document should insert");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    let stored_document_id = conn
        .query_row(
            "SELECT document_id
             FROM vec_documents
             WHERE embedding MATCH ?1
               AND k = 1",
            [format!(
                "[{},{},{}]",
                embedding[0], embedding[1], embedding[2]
            )],
            |row| row.get::<_, i64>(0),
        )
        .expect("vec_documents should return the inserted row");
    assert_eq!(stored_document_id, 1);

    let results = engine
        .search(&embedding, 1, Some(1))
        .expect("search should succeed");
    assert_eq!(results.len(), 1);
    assert!(results[0].score > 0.99);
    assert_eq!(results[0].document.title, "vec doc");
}

#[test]
fn normalized_tags_round_trip_through_search_results() {
    let (_file, engine) = file_engine();
    engine
        .insert_document(&IndexedDocument {
            title: "tag doc".to_string(),
            snippet: "body".to_string(),
            citation: "https://example.com/tags".to_string(),
            content: "body".to_string(),
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec![
                "Routing".to_string(),
                " auth ".to_string(),
                "routing".to_string(),
            ],
            embedding: vec![1.0, 0.0],
        })
        .expect("document should insert");

    let results = engine
        .search(&[1.0, 0.0], 1, Some(1))
        .expect("search should succeed");
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].document.tags,
        vec!["auth".to_string(), "routing".to_string()]
    );
}

#[test]
fn schema_uses_tags_text_column_name() {
    let (file, _) = file_engine();
    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    let columns = conn
        .prepare("PRAGMA table_info(documents)")
        .expect("pragma should prepare")
        .query_map([], |row| row.get::<_, String>(1))
        .expect("pragma should run")
        .collect::<std::result::Result<Vec<_>, _>>()
        .expect("columns should load");

    assert!(columns.iter().any(|column| column == "tags_text"));
    assert!(!columns.iter().any(|column| column == "tags_json"));

    let indexes = conn
        .prepare("PRAGMA index_list(documents)")
        .expect("index pragma should prepare")
        .query_map([], |row| row.get::<_, String>(1))
        .expect("index pragma should run")
        .collect::<std::result::Result<Vec<_>, _>>()
        .expect("indexes should load");
    assert!(
        indexes
            .iter()
            .any(|index| index == "idx_documents_version_section_id")
    );
}

#[test]
fn inconsistent_vec_documents_state_returns_explicit_error() {
    let (file, engine) = file_engine();
    engine
        .insert_document(&doc("broken", &[1.0, 0.0]))
        .expect("document should insert");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute("DELETE FROM vec_documents WHERE document_id = 1", [])
        .expect("vector row should be removed");

    let mut engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let error = engine
        .migrate()
        .expect_err("missing vec row should be rejected");
    assert!(matches!(
        error,
        HybridError::InconsistentState {
            issue: ConsistencyIssue::UnexpectedEmptyVectorTable {
                configured_dimension: 2
            }
        }
    ));
}

#[test]
fn configure_vector_dimension_rejects_populated_database() {
    let (_file, engine) = file_engine();
    engine
        .insert_document(&doc("locked", &[1.0, 0.0]))
        .expect("document should insert");

    let error = engine
        .configure_vector_dimension(3)
        .expect_err("populated database should reject dimension reconfiguration");
    assert!(
        error
            .to_string()
            .contains("cannot reconfigure vector dimension")
    );

    let results = engine
        .search(&[1.0, 0.0], 1, Some(1))
        .expect("existing vector index should remain queryable");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].document.title, "locked");
}

#[test]
fn empty_required_field_returns_invalid_document_error() {
    let (_, engine) = file_engine();
    let error = engine
        .insert_document(&IndexedDocument {
            title: "".to_string(),
            snippet: "body".to_string(),
            citation: "memory://broken".to_string(),
            content: "body".to_string(),
            version: None,
            section: None,
            tags: Vec::new(),
            embedding: vec![1.0, 0.0],
        })
        .expect_err("invalid document should fail");

    assert!(error.to_string().contains("title must not be empty"));
}

#[test]
fn migrate_recreates_legacy_schema_destructively() {
    let file = NamedTempFile::new().expect("temp db file should exist");
    let conn = rusqlite::Connection::open(file.path()).expect("db file should open");
    conn.execute_batch(
        "
        CREATE TABLE documents (
            id INTEGER PRIMARY KEY,
            payload_json TEXT NOT NULL,
            title TEXT NOT NULL,
            snippet TEXT NOT NULL,
            citation TEXT NOT NULL,
            version TEXT,
            content TEXT NOT NULL,
            embedding_json TEXT NOT NULL
        );
        CREATE VIRTUAL TABLE documents_fts
        USING fts5(search_text, tokenize='trigram');
        INSERT INTO documents (
            payload_json, title, snippet, citation, version, content, embedding_json
        ) VALUES (
            '{}', 'legacy', 'legacy', 'memory://legacy', '15', 'legacy', '[1.0, 0.0]'
        );
        INSERT INTO documents_fts(rowid, search_text) VALUES (1, 'legacy');
        ",
    )
    .expect("legacy schema should be created");
    drop(conn);

    let mut engine = HybridEngine::open(file.path()).expect("db file should open in engine");
    engine
        .migrate()
        .expect("legacy schema should be reset into current schema");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    let columns = conn
        .prepare("PRAGMA table_info(documents)")
        .expect("pragma should prepare")
        .query_map([], |row| row.get::<_, String>(1))
        .expect("pragma should run")
        .collect::<std::result::Result<Vec<_>, _>>()
        .expect("columns should load");
    assert!(columns.iter().any(|column| column == "tags_text"));
    assert!(!columns.iter().any(|column| column == "embedding_blob"));
    assert!(columns.iter().any(|column| column == "tags_text"));
    assert!(!columns.iter().any(|column| column == "payload_json"));

    let config_columns = conn
        .prepare("PRAGMA table_info(engine_config)")
        .expect("config pragma should prepare")
        .query_map([], |row| row.get::<_, String>(1))
        .expect("config pragma should run")
        .collect::<std::result::Result<Vec<_>, _>>()
        .expect("config columns should load");
    assert_eq!(config_columns, vec!["key".to_string(), "value".to_string()]);

    let count = conn
        .query_row("SELECT COUNT(*) FROM documents", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("count should load");
    assert_eq!(count, 0);

    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");
    assert!(report.is_consistent);
}

#[test]
fn rerun_migrate_preserves_current_documents_and_searchability() {
    let (_file, mut engine) = file_engine();
    engine
        .insert_document(&IndexedDocument {
            title: "middleware auth".to_string(),
            snippet: "searchable body".to_string(),
            citation: "https://example.com/current".to_string(),
            content: "searchable body".to_string(),
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        })
        .expect("document should insert");

    engine
        .migrate()
        .expect("rerunning migrate should preserve current schema");

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "searchable".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            scoring_policy: None,
            filters: None,
        })
        .expect("search should still work after rerun");

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].document.title, "middleware auth");
    assert!(results[0].breakdown.keyword_score > 0.0);
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");
    assert!(report.is_consistent);
}

#[test]
fn consistency_report_is_consistent_for_empty_database() {
    let (_file, engine) = file_engine();

    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(report.is_consistent);
    assert_eq!(report.document_count, 0);
    assert_eq!(report.vector_count, 0);
    assert_eq!(report.configured_dimension, None);
    assert!(!report.vector_table_exists);
    assert_eq!(report.issue, None);
}

#[test]
fn consistency_report_detects_missing_vector_table() {
    let (file, engine) = file_engine();
    engine
        .configure_vector_dimension(2)
        .expect("vector dimension should configure");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute("DROP TABLE vec_documents", [])
        .expect("vector table should drop");

    let engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(!report.is_consistent);
    assert_eq!(report.issue, Some(ConsistencyIssue::MissingVectorTable));
}

#[test]
fn consistency_report_detects_missing_vector_index_state() {
    let (file, engine) = file_engine();
    engine
        .insert_document(&doc("broken", &[1.0, 0.0]))
        .expect("document should insert");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute("DROP TABLE vec_documents", [])
        .expect("vector table should drop");
    conn.execute(
        "DELETE FROM engine_config WHERE key = 'vector_dimension'",
        [],
    )
    .expect("config row should delete");

    let engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(!report.is_consistent);
    assert_eq!(
        report.issue,
        Some(ConsistencyIssue::MissingVectorIndexState)
    );
    let error = engine
        .validate_consistency()
        .expect_err("validate_consistency should fail");
    assert!(matches!(
        error,
        HybridError::InconsistentState {
            issue: ConsistencyIssue::MissingVectorIndexState
        }
    ));
    assert!(
        error
            .to_string()
            .contains("both vec_documents and the configured vector dimension are missing")
    );
}

#[test]
fn consistency_report_detects_missing_configured_dimension() {
    let (file, engine) = file_engine();
    engine
        .configure_vector_dimension(2)
        .expect("vector dimension should configure");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute(
        "DELETE FROM engine_config WHERE key = 'vector_dimension'",
        [],
    )
    .expect("config row should delete");

    let engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(!report.is_consistent);
    assert_eq!(
        report.issue,
        Some(ConsistencyIssue::MissingConfiguredDimension)
    );
}

#[test]
fn consistency_report_detects_invalid_config_value() {
    let (file, engine) = file_engine();
    engine
        .configure_vector_dimension(2)
        .expect("vector dimension should configure");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute(
        "UPDATE engine_config SET value = 'bad-dimension' WHERE key = 'vector_dimension'",
        [],
    )
    .expect("config row should update");

    let engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(!report.is_consistent);
    assert_eq!(
        report.issue,
        Some(ConsistencyIssue::InvalidConfiguredDimension {
            raw: "bad-dimension".to_string(),
        })
    );
}

#[test]
fn consistency_report_detects_document_vector_count_mismatch() {
    let (file, engine) = file_engine();
    engine
        .insert_document(&doc("broken", &[1.0, 0.0]))
        .expect("document should insert");
    engine
        .insert_document(&doc("still-present", &[0.0, 1.0]))
        .expect("document should insert");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute("DELETE FROM vec_documents WHERE document_id = 1", [])
        .expect("vector row should be removed");

    let engine = HybridEngine::open(file.path()).expect("db file should reopen in engine");
    let report = engine
        .consistency_report()
        .expect("consistency report should succeed");

    assert!(!report.is_consistent);
    assert_eq!(
        report.issue,
        Some(ConsistencyIssue::DocumentVectorCountMismatch {
            document_count: 2,
            vector_count: 1,
        })
    );
}

#[test]
fn batch_insert_retains_index_and_source_error() {
    let (_file, mut engine) = file_engine();
    let error = engine
        .insert_documents(&[
            doc("valid", &[1.0, 0.0]),
            IndexedDocument {
                title: "".to_string(),
                snippet: "invalid".to_string(),
                citation: "https://example.com/invalid".to_string(),
                content: "invalid".to_string(),
                version: Some("15".to_string()),
                section: Some("routing".to_string()),
                tags: vec!["auth".to_string()],
                embedding: vec![1.0, 0.0],
            },
        ])
        .expect_err("batch insert should fail");

    match error {
        HybridError::BatchInsert { index, source } => {
            assert_eq!(index, 1);
            assert!(matches!(
                *source,
                HybridError::InvalidDocument { reason } if reason == "title must not be empty"
            ));
        }
        other => panic!("unexpected error: {other}"),
    }
}
