// Where: crates/ic_hybrid_runtime/tests/runtime_regression.rs
// What: Runtime regression coverage for adapter delegation, reset behavior, and batch semantics.
// Why: Keep canister-facing adapter responsibilities separate from engine-only tests.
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

fn query(query_text: &str, query_embedding: &[f32], top_k: u32) -> HybridQueryRequest {
    HybridQueryRequest {
        query_text: query_text.to_string(),
        query_embedding: query_embedding.to_vec(),
        version: Some("15".to_string()),
        top_k,
        keyword_candidate_limit: Some(8),
        vector_candidate_limit: Some(8),
        keyword_weight: None,
        vector_weight: None,
        scoring_policy: None,
        filters: None,
    }
}

#[test]
fn reset_clears_documents_and_queries() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("document should insert");

    runtime.reset(0).expect("reset should succeed");

    assert!(runtime.search(vec![1.0, 0.0]).unwrap().is_empty());
    assert!(
        runtime
            .hybrid_query(query("routing", &[1.0, 0.0], 5))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn runtime_hybrid_query_delegates_to_engine_and_keeps_match_reasons() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing stale", "routing", &["stale"], &[0.0, 1.0]))
        .expect("initial document should insert");
    runtime
        .insert_document(doc("routing auth", "routing", &["auth"], &[1.0, 0.0]))
        .expect("replacement document should insert");

    let results = runtime
        .hybrid_query(query("routing auth", &[1.0, 0.0], 2))
        .expect("hybrid query should succeed");

    assert_eq!(results[0].document.title, "routing auth");
    assert!(
        results[0]
            .match_reasons
            .iter()
            .any(|item| item == "keyword:candidate")
    );
}

#[test]
fn search_returns_structured_results_for_multiple_documents() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_documents(vec![
            doc("routing auth", "routing", &["auth", "routing"], &[1.0, 0.0]),
            doc("storage blob", "storage", &["storage"], &[0.8, 0.2]),
        ])
        .expect("documents should insert");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");

    assert_eq!(results.len(), 2);
    for result in results {
        assert!(!result.document.title.trim().is_empty());
        assert!(!result.document.citation.trim().is_empty());
        assert!(result.document.section.is_some());
        assert!(result.score.is_finite());
    }
}

#[test]
fn batch_document_insert_populates_hybrid_results_and_is_atomic() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_documents(vec![
            doc("routing auth", "routing", &["auth"], &[1.0, 0.0]),
            doc("storage blob", "storage", &["storage"], &[0.0, 1.0]),
        ])
        .expect("valid batch should insert");

    let results = runtime
        .hybrid_query(query("routing auth", &[1.0, 0.0], 2))
        .expect("hybrid query should succeed");
    assert_eq!(results[0].document.title, "routing auth");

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

    assert!(error.contains("document index 1"));
}

#[test]
fn runtime_api_does_not_apply_canister_batch_size_limit() {
    let (_dir, runtime) = runtime();
    let large = "x".repeat(2_100_000);
    runtime
        .insert_documents(vec![IndexedDocument {
            title: "runtime-direct".to_string(),
            snippet: large.clone(),
            citation: "https://example.com/runtime-direct".to_string(),
            content: large,
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
            embedding: vec![1.0, 0.0],
        }])
        .expect("runtime API should not enforce canister payload limits");

    assert_eq!(runtime.search(vec![1.0, 0.0]).unwrap().len(), 1);
}

#[test]
fn runtime_keeps_distinct_documents_with_shared_metadata() {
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
        .hybrid_query(query("auth", &[1.0, 0.0], 5))
        .expect("hybrid query should succeed");

    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|item| item.document.section.as_deref() == Some("routing"))
    );
    assert!(
        results
            .iter()
            .any(|item| item.document.section.as_deref() == Some("storage"))
    );
}
