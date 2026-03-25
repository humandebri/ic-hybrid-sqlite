// Where: crates/ic_hybrid_sqlite/tests/runtime_regression.rs
// What: Runtime regression tests for reset, section overwrite, and JSON payload stability.
// Why: Cover canister-facing behaviors that the engine tests do not exercise directly.
use ic_hybrid_sqlite::{
    HybridCanisterRuntime, HybridQueryRequest, IndexedDocument, SectionIndexRecord,
};
use serde_json::Value;

fn runtime() -> (tempfile::TempDir, HybridCanisterRuntime) {
    let dir = tempfile::tempdir().expect("temp dir should exist");
    let runtime = HybridCanisterRuntime::new(dir.path().join("runtime.sqlite3"));
    runtime.run_migrations().expect("migrations should apply");
    (dir, runtime)
}

fn doc(title: &str, section: &str, tags: &[&str], embedding: &[f32]) -> IndexedDocument {
    IndexedDocument {
        title: title.to_string(),
        snippet: format!("{title} snippet"),
        citation: format!("https://example.com/{section}/{title}"),
        content: format!("{title} content"),
        version: Some("15".to_string()),
        section: Some(section.to_string()),
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        embedding: embedding.to_vec(),
    }
}

#[test]
fn reset_clears_documents_and_sections() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing".to_string(),
            summary: "routing auth summary".to_string(),
            version: Some("15".to_string()),
            embedding: vec![1.0, 0.0],
        })
        .expect("section should insert");

    runtime.reset(0).expect("reset should succeed");

    let search_results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");
    let hybrid_results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "routing".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert!(search_results.is_empty());
    assert!(hybrid_results.is_empty());
}

#[test]
fn insert_section_overwrites_existing_scope_key() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing Old".to_string(),
            summary: "outdated summary".to_string(),
            version: Some("15".to_string()),
            embedding: vec![0.0, 1.0],
        })
        .expect("initial section should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing New".to_string(),
            summary: "routing auth middleware".to_string(),
            version: Some("15".to_string()),
            embedding: vec![1.0, 0.0],
        })
        .expect("replacement section should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "routing auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert_eq!(results[0].title, "routing auth");
    assert!(
        results[0]
            .match_reasons
            .as_ref()
            .expect("match reasons should exist")
            .iter()
            .any(|item| item == "section:candidate")
    );
}

#[test]
fn search_payload_is_valid_json_for_multiple_documents() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc(
            "routing auth",
            "routing",
            &["auth", "routing"],
            &[1.0, 0.0],
        ))
        .expect("document should insert");
    runtime
        .insert_document(doc("storage blob", "storage", &["storage"], &[0.8, 0.2]))
        .expect("document should insert");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");

    assert!(!results.is_empty());
    for (_score, payload) in results {
        let json: Value = serde_json::from_str(&payload).expect("payload should parse as json");
        assert!(json["title"].as_str().is_some());
        assert!(json["citation"].as_str().is_some());
        assert!(json["section"].as_str().is_some());
    }
}

#[test]
fn batch_document_insert_populates_search_results() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_documents(vec![
            doc("routing auth", "routing", &["auth", "routing"], &[1.0, 0.0]),
            doc("storage blob", "storage", &["storage"], &[0.8, 0.2]),
        ])
        .expect("batch documents should insert");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");

    assert_eq!(results.len(), 2);
}

#[test]
fn batch_section_insert_supports_section_narrowing() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_documents(vec![
            doc("routing auth", "routing", &["auth"], &[1.0, 0.0]),
            doc("storage blob", "storage", &["storage"], &[0.0, 1.0]),
        ])
        .expect("batch documents should insert");
    runtime
        .insert_sections(vec![
            SectionIndexRecord {
                section_id: "routing".to_string(),
                title: "Routing".to_string(),
                summary: "routing auth summary".to_string(),
                version: Some("15".to_string()),
                embedding: vec![1.0, 0.0],
            },
            SectionIndexRecord {
                section_id: "storage".to_string(),
                title: "Storage".to_string(),
                summary: "storage blob summary".to_string(),
                version: Some("15".to_string()),
                embedding: vec![0.0, 1.0],
            },
        ])
        .expect("batch sections should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "routing auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert_eq!(results[0].title, "routing auth");
}

#[test]
fn oversized_batch_is_rejected() {
    let (_dir, runtime) = runtime();
    let huge = "x".repeat(2_100_000);
    let error = runtime
        .insert_documents(vec![IndexedDocument {
            title: "too-large".to_string(),
            snippet: huge.clone(),
            citation: "https://example.com/too-large".to_string(),
            content: huge,
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        }])
        .expect_err("oversized batch should fail");

    assert!(error.contains("insert_documents payload too large"));
}

#[test]
fn large_batch_under_limit_is_accepted() {
    let (_dir, runtime) = runtime();
    let medium = "x".repeat(900_000);
    runtime
        .insert_documents(vec![IndexedDocument {
            title: "under-limit".to_string(),
            snippet: medium.clone(),
            citation: "https://example.com/under-limit".to_string(),
            content: medium,
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        }])
        .expect("large but bounded batch should succeed");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");
    assert_eq!(results.len(), 1);
}

#[test]
fn failed_batch_document_insert_is_atomic() {
    let (_dir, runtime) = runtime();
    let error = runtime
        .insert_documents(vec![
            doc("valid", "routing", &["auth"], &[1.0, 0.0]),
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
        .expect_err("batch should fail");

    assert!(error.contains("title must not be empty"));
    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");
    assert!(results.is_empty());
}

#[test]
fn hybrid_query_keeps_matching_documents_without_section_index_entries() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_document(doc("general auth", "general", &["auth"], &[0.95, 0.05]))
        .expect("document should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing".to_string(),
            summary: "routing auth summary".to_string(),
            version: Some("15".to_string()),
            embedding: vec![1.0, 0.0],
        })
        .expect("section should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    let titles = results
        .into_iter()
        .map(|item| item.title)
        .collect::<Vec<_>>();
    assert!(titles.iter().any(|title| title == "routing auth"));
    assert!(titles.iter().any(|title| title == "general auth"));
}

#[test]
fn hybrid_query_does_not_collapse_distinct_documents_with_same_metadata() {
    let (_dir, runtime) = runtime();
    let shared_citation = "https://example.com/auth";
    runtime
        .insert_document(IndexedDocument {
            title: "Auth Guide".to_string(),
            snippet: "Routing auth snippet".to_string(),
            citation: shared_citation.to_string(),
            content: "Routing auth content".to_string(),
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        })
        .expect("routing document should insert");
    runtime
        .insert_document(IndexedDocument {
            title: "Auth Guide".to_string(),
            snippet: "Storage auth snippet".to_string(),
            citation: shared_citation.to_string(),
            content: "Storage auth content".to_string(),
            version: Some("15".to_string()),
            section: Some("storage".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![0.95, 0.05],
        })
        .expect("storage document should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing".to_string(),
            summary: "routing auth summary".to_string(),
            version: Some("15".to_string()),
            embedding: vec![1.0, 0.0],
        })
        .expect("routing section should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "storage".to_string(),
            title: "Storage".to_string(),
            summary: "storage auth summary".to_string(),
            version: Some("15".to_string()),
            embedding: vec![0.95, 0.05],
        })
        .expect("storage section should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|item| item.section.as_deref() == Some("routing"))
    );
    assert!(
        results
            .iter()
            .any(|item| item.section.as_deref() == Some("storage"))
    );
}
