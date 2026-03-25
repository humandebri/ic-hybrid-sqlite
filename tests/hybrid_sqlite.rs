use ic_hybrid_sqlite::{
    HybridQueryFilters, HybridQueryRequest, HybridSqlite, IndexedDocument,
};

fn engine() -> HybridSqlite {
    let mut engine = HybridSqlite::open_in_memory().expect("db should open");
    engine.migrate().expect("migrations should apply");
    engine
}

fn doc(title: &str, snippet: &str, section: &str, tags: &[&str], embedding: &[f32]) -> IndexedDocument {
    IndexedDocument {
        payload_json: serde_json::json!({
            "title": title,
            "snippet": snippet,
            "content": snippet,
            "citation": format!("https://example.com/{section}"),
            "section": section,
            "tags": tags,
            "version": "15",
        })
        .to_string(),
        embedding: embedding.to_vec(),
    }
}

#[test]
fn migrate_creates_fts_tables() {
    let engine = engine();
    let rows = engine
        .search(&[1.0, 0.0, 0.0])
        .expect("search should run on migrated schema");
    assert!(rows.is_empty());
}

#[test]
fn vector_search_returns_ranked_payloads() {
    let engine = engine();
    engine.insert_document(&doc("alpha", "vector strong", "intro", &["auth"], &[1.0, 0.0])) .unwrap();
    engine.insert_document(&doc("beta", "vector weak", "intro", &["auth"], &[0.2, 0.8])) .unwrap();

    let results = engine.search(&[1.0, 0.0]).unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0].0 > results[1].0);
    assert!(results[0].1.contains("alpha"));
}

#[test]
fn hybrid_query_combines_keyword_and_vector_scores() {
    let engine = engine();
    engine.insert_document(&doc("middleware auth", "exact keyword hit", "routing", &["auth"], &[0.1, 0.9])) .unwrap();
    engine.insert_document(&doc("session guard", "semantic match only", "routing", &["auth"], &[0.9, 0.1])) .unwrap();

    let results = engine.hybrid_query(&HybridQueryRequest {
        query_text: "middleware".to_string(),
        query_embedding: vec![0.9, 0.1],
        version: Some("15".to_string()),
        top_k: 2,
        candidate_limit: Some(8),
        keyword_weight: Some(0.65),
        vector_weight: Some(0.35),
        filters: None,
    }).unwrap();

    assert_eq!(results.len(), 2);
    assert!(results[0].keyword_score.unwrap() > 0.0 || results[0].vector_score.unwrap() > 0.0);
    assert!(results.iter().any(|item| item.title == "middleware auth"));
    assert!(results.iter().any(|item| item.title == "session guard"));
}

#[test]
fn hybrid_query_filters_by_section_and_tag() {
    let engine = engine();
    engine.insert_document(&doc("auth middleware", "allowed", "routing", &["auth"], &[0.8, 0.2])) .unwrap();
    engine.insert_document(&doc("cache config", "filtered out", "caching", &["perf"], &[0.8, 0.2])) .unwrap();

    let results = engine.hybrid_query(&HybridQueryRequest {
        query_text: "auth".to_string(),
        query_embedding: vec![0.8, 0.2],
        version: Some("15".to_string()),
        top_k: 5,
        candidate_limit: Some(8),
        keyword_weight: None,
        vector_weight: None,
        filters: Some(HybridQueryFilters {
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
        }),
    }).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].title, "auth middleware");
    assert!(results[0].match_reasons.as_ref().unwrap().iter().any(|item| item == "filter:section"));
}

#[test]
fn weights_change_ranking() {
    let engine = engine();
    engine.insert_document(&doc("middleware exact", "keyword win", "routing", &["auth"], &[0.0, 1.0])) .unwrap();
    engine.insert_document(&doc("semantic winner", "vector win", "routing", &["auth"], &[1.0, 0.0])) .unwrap();

    let keyword_heavy = engine.hybrid_query(&HybridQueryRequest {
        query_text: "middleware".to_string(),
        query_embedding: vec![1.0, 0.0],
        version: Some("15".to_string()),
        top_k: 2,
        candidate_limit: Some(8),
        keyword_weight: Some(0.9),
        vector_weight: Some(0.1),
        filters: None,
    }).unwrap();
    let vector_heavy = engine.hybrid_query(&HybridQueryRequest {
        query_text: "middleware".to_string(),
        query_embedding: vec![1.0, 0.0],
        version: Some("15".to_string()),
        top_k: 2,
        candidate_limit: Some(8),
        keyword_weight: Some(0.1),
        vector_weight: Some(0.9),
        filters: None,
    }).unwrap();

    assert_ne!(keyword_heavy[0].title, vector_heavy[0].title);
}

#[test]
fn empty_query_and_dim_mismatch_are_safe() {
    let engine = engine();
    engine.insert_document(&doc("only doc", "body", "routing", &["auth"], &[1.0, 0.0])) .unwrap();

    let search_results = engine.search(&[1.0, 0.0, 0.0]).unwrap();
    assert!(search_results.is_empty());

    let hybrid_results = engine.hybrid_query(&HybridQueryRequest {
        query_text: "".to_string(),
        query_embedding: vec![1.0, 0.0, 0.0],
        version: Some("15".to_string()),
        top_k: 5,
        candidate_limit: Some(4),
        keyword_weight: None,
        vector_weight: None,
        filters: None,
    }).unwrap();
    assert_eq!(hybrid_results.len(), 1);
    assert_eq!(hybrid_results[0].title, "only doc");
    assert_eq!(hybrid_results[0].vector_score, Some(0.0));
}
