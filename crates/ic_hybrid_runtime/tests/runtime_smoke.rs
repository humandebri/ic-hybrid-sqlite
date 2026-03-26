use ic_hybrid_runtime::{HybridQueryRequest, HybridRuntime, IndexedDocument};

fn runtime() -> (tempfile::TempDir, HybridRuntime) {
    let dir = tempfile::tempdir().expect("temp dir should exist");
    let runtime = HybridRuntime::new(dir.path().join("runtime.sqlite3"));
    runtime.run_migrations().expect("migrations should apply");
    (dir, runtime)
}

fn doc(title: &str, section: &str, embedding: &[f32]) -> IndexedDocument {
    IndexedDocument {
        title: title.to_string(),
        snippet: format!("{title} snippet"),
        citation: format!("https://example.com/{section}/{title}"),
        content: format!("{title} content"),
        version: Some("15".to_string()),
        section: Some(section.to_string()),
        tags: vec![section.to_string()],
        embedding: embedding.to_vec(),
    }
}

#[test]
fn search_returns_vector_results() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing", "routing", &[1.0, 0.0]))
        .expect("document should insert");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].title, "routing");
    assert_eq!(results[0].section.as_deref(), Some("routing"));
}

#[test]
fn hybrid_query_returns_expected_document_without_section_candidates() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_document(doc("storage blob", "storage", &[0.0, 1.0]))
        .expect("document should insert");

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
        .expect("query should succeed");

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
