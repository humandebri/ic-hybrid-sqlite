use ic_hybrid_engine::{HybridQueryRequest, HybridSqlite, IndexedDocument};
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

fn file_engine() -> (NamedTempFile, HybridSqlite) {
    let file = NamedTempFile::new().expect("temp db file should exist");
    let mut engine = HybridSqlite::open(file.path()).expect("db file should open");
    engine.migrate().expect("migrations should apply");
    (file, engine)
}

#[test]
fn persisted_embeddings_are_stored_as_blob_and_round_trip() {
    let (file, engine) = file_engine();
    let embedding = [1.0_f32, 0.25_f32, -3.5_f32];
    engine
        .insert_document(&doc("blob doc", &embedding))
        .expect("document should insert");

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    let stored_blob = conn
        .query_row("SELECT embedding_blob FROM documents LIMIT 1", [], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .expect("embedding blob should be stored");

    assert_eq!(
        stored_blob.len(),
        embedding.len() * std::mem::size_of::<f32>()
    );

    let results = engine
        .search(&embedding, 1, Some(1))
        .expect("search should succeed");
    assert_eq!(results.len(), 1);
    assert!(results[0].score > 0.99);
    assert_eq!(results[0].title, "blob doc");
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
        results[0].tags,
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
fn invalid_embedding_blob_returns_explicit_error() {
    let (file, engine) = file_engine();
    drop(engine);

    let conn = rusqlite::Connection::open(file.path()).expect("db file should reopen");
    conn.execute(
        "INSERT INTO documents (
            title, snippet, citation, version, content, embedding_blob, section,
            tags_text, search_text_primary, search_text_secondary
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![
            "broken",
            "broken",
            "memory://broken",
            "15",
            "broken",
            vec![1_u8, 2_u8, 3_u8],
            "routing",
            "",
            "broken routing",
            "broken",
        ],
    )
    .expect("broken row should insert");

    let engine = HybridSqlite::open(file.path()).expect("db file should reopen in engine");
    let error = engine
        .search(&[1.0, 0.0], 5, None)
        .expect_err("invalid blob should fail");
    let message = error.to_string();
    assert!(message.contains("invalid embedding blob"));
    assert!(message.contains("not divisible by 4"));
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

    let mut engine = HybridSqlite::open(file.path()).expect("db file should open in engine");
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
    assert!(columns.iter().any(|column| column == "embedding_blob"));
    assert!(columns.iter().any(|column| column == "tags_text"));
    assert!(!columns.iter().any(|column| column == "payload_json"));

    let count = conn
        .query_row("SELECT COUNT(*) FROM documents", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("count should load");
    assert_eq!(count, 0);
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
            candidate_limit: Some(8),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            filters: None,
        })
        .expect("search should still work after rerun");

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].title, "middleware auth");
    assert!(results[0].keyword_score.unwrap() > 0.0);
}
