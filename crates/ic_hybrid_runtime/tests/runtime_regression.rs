// Where: crates/ic_hybrid_runtime/tests/runtime_regression.rs
// What: Runtime regression tests for reset, query delegation, and vector search stability.
// Why: Cover runtime-level behaviors that the engine tests do not exercise directly.
use ic_hybrid_runtime::{HybridQueryRequest, HybridRuntime, IndexedDocument};

fn runtime() -> (tempfile::TempDir, HybridRuntime) {
    let dir = tempfile::tempdir().expect("temp dir should exist");
    let runtime = HybridRuntime::new(dir.path().join("runtime.sqlite3"));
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
fn reset_clears_documents_and_queries() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");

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
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert!(search_results.is_empty());
    assert!(hybrid_results.is_empty());
}

#[test]
fn later_document_can_rank_ahead_without_section_layer() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing stale", "routing", &["stale"], &[0.0, 1.0]))
        .expect("initial document should insert");
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("replacement document should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "routing auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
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
            .any(|item| item == "keyword:candidate")
    );
}

#[test]
fn search_returns_structured_results_for_multiple_documents() {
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
    for result in results {
        assert!(!result.title.trim().is_empty());
        assert!(!result.citation.trim().is_empty());
        assert!(result.section.is_some());
        assert!(result.score.is_finite());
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
fn batch_document_insert_supports_document_level_hybrid_query() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_documents(vec![
            doc("routing auth", "routing", &["auth"], &[1.0, 0.0]),
            doc("storage blob", "storage", &["storage"], &[0.0, 1.0]),
        ])
        .expect("batch documents should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "routing auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .expect("hybrid query should succeed");

    assert_eq!(results[0].title, "routing auth");
}

#[test]
fn large_batch_insert_is_accepted_for_runtime_api() {
    let (_dir, runtime) = runtime();
    let medium = "x".repeat(2_100_000);
    runtime
        .insert_documents(vec![IndexedDocument {
            title: "runtime-direct".to_string(),
            snippet: medium.clone(),
            citation: "https://example.com/runtime-direct".to_string(),
            content: medium,
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        }])
        .expect("runtime API should not enforce canister payload limits");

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
fn hybrid_query_keeps_matching_documents_across_sections() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_document(doc("general auth", "general", &["auth"], &[0.95, 0.05]))
        .expect("document should insert");

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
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

    let results = runtime
        .hybrid_query(HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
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
