use ic_hybrid_sqlite::{
    HybridCanisterRuntime, HybridQueryRequest, IndexedDocument, SectionIndexRecord,
};

fn runtime() -> (tempfile::TempDir, HybridCanisterRuntime) {
    let dir = tempfile::tempdir().expect("temp dir should exist");
    let runtime = HybridCanisterRuntime::new(dir.path().join("runtime.sqlite3"));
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
fn search_returns_json_payload() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing", "routing", &[1.0, 0.0]))
        .expect("document should insert");

    let results = runtime
        .search(vec![1.0, 0.0])
        .expect("search should succeed");

    assert_eq!(results.len(), 1);
    assert!(results[0].1.contains("\"title\":\"routing\""));
    assert!(results[0].1.contains("\"section\":\"routing\""));
}

#[test]
fn hybrid_query_uses_section_index_candidates() {
    let (_dir, runtime) = runtime();
    runtime
        .insert_document(doc("routing auth", "routing", &[1.0, 0.0]))
        .expect("document should insert");
    runtime
        .insert_document(doc("storage blob", "storage", &[0.0, 1.0]))
        .expect("document should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "routing".to_string(),
            title: "Routing".to_string(),
            summary: "routing auth middleware".to_string(),
            version: Some("15".to_string()),
            embedding: vec![1.0, 0.0],
        })
        .expect("section should insert");
    runtime
        .insert_section(SectionIndexRecord {
            section_id: "storage".to_string(),
            title: "Storage".to_string(),
            summary: "storage blobs persistence".to_string(),
            version: Some("15".to_string()),
            embedding: vec![0.0, 1.0],
        })
        .expect("section should insert");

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
        .expect("query should succeed");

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
