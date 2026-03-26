use ic_hybrid_engine::{HybridEngine, HybridQueryFilters, HybridQueryRequest, IndexedDocument};

fn engine() -> HybridEngine {
    let mut engine = HybridEngine::open_in_memory().expect("db should open");
    engine.migrate().expect("migrations should apply");
    engine
}

fn doc(
    title: &str,
    snippet: &str,
    section: &str,
    tags: &[&str],
    embedding: &[f32],
) -> IndexedDocument {
    IndexedDocument {
        title: title.to_string(),
        snippet: snippet.to_string(),
        citation: format!("https://example.com/{section}"),
        content: snippet.to_string(),
        version: Some("15".to_string()),
        section: Some(section.to_string()),
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        embedding: embedding.to_vec(),
    }
}

#[test]
fn migrate_creates_fts_tables() {
    let engine = engine();
    let rows = engine
        .search(&[1.0, 0.0, 0.0], 5, None)
        .expect("search should run on migrated schema");
    assert!(rows.is_empty());
}

#[test]
fn vector_search_returns_ranked_documents() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "alpha",
            "vector strong",
            "intro",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc("beta", "vector weak", "intro", &["auth"], &[0.2, 0.8]))
        .unwrap();

    let results = engine.search(&[1.0, 0.0], 2, Some(2)).unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0].score > results[1].score);
    assert_eq!(results[0].title, "alpha");
    assert_eq!(results[0].section.as_deref(), Some("intro"));
    assert_eq!(results[0].tags, vec!["auth".to_string()]);
}

#[test]
fn search_respects_top_k_and_normalizes_candidate_limit() {
    let engine = engine();
    engine
        .insert_document(&doc("alpha", "strong", "intro", &["auth"], &[1.0, 0.0]))
        .unwrap();
    engine
        .insert_document(&doc("beta", "mid", "intro", &["auth"], &[0.8, 0.2]))
        .unwrap();
    engine
        .insert_document(&doc("gamma", "weak", "intro", &["auth"], &[0.5, 0.5]))
        .unwrap();

    let results = engine.search(&[1.0, 0.0], 2, Some(1)).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].title, "alpha");
    assert_eq!(results[1].title, "beta");
}

#[test]
fn search_keeps_ranked_candidate_order_after_document_load() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "first inserted",
            "lower score",
            "intro",
            &["auth"],
            &[0.6, 0.4],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "second inserted",
            "higher score",
            "intro",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();

    let results = engine.search(&[1.0, 0.0], 2, Some(2)).unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].title, "second inserted");
    assert_eq!(results[1].title, "first inserted");
    assert!(results[0].score > results[1].score);
}

#[test]
fn hybrid_query_combines_keyword_and_vector_scores() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "middleware auth",
            "keyword and vector match",
            "routing",
            &["auth"],
            &[0.9, 0.1],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "middleware session",
            "same keyword but weaker vector score",
            "routing",
            &["auth"],
            &[0.1, 0.9],
        ))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "middleware".to_string(),
            query_embedding: vec![0.9, 0.1],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(0.65),
            vector_weight: Some(0.35),
            filters: None,
        })
        .unwrap();

    assert_eq!(results.len(), 2);
    assert!(results[0].keyword_score.unwrap() > 0.0 || results[0].vector_score.unwrap() > 0.0);
    assert!(results.iter().any(|item| item.title == "middleware auth"));
    assert!(
        results
            .iter()
            .any(|item| item.title == "middleware session")
    );
    assert_eq!(results[0].title, "middleware auth");
}

#[test]
fn hybrid_query_filters_by_section_and_all_tags() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "auth middleware",
            "allowed",
            "routing",
            &["auth", "routing"],
            &[0.8, 0.2],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "auth middleware partial tags",
            "filtered out",
            "routing",
            &["auth"],
            &[0.8, 0.2],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "wrong section",
            "filtered out",
            "caching",
            &["auth", "routing"],
            &[0.8, 0.2],
        ))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding: vec![0.8, 0.2],
            version: Some("15".to_string()),
            top_k: 5,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: Some(HybridQueryFilters {
                section: Some("routing".to_string()),
                tags: vec!["auth".to_string(), "routing".to_string()],
            }),
        })
        .unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].title, "auth middleware");
    assert!(
        results[0]
            .match_reasons
            .as_ref()
            .unwrap()
            .iter()
            .any(|item| item == "filter:section")
    );
    assert!(
        results[0]
            .match_reasons
            .as_ref()
            .unwrap()
            .iter()
            .any(|item| item == "filter:tag:auth")
    );
    assert!(
        results[0]
            .match_reasons
            .as_ref()
            .unwrap()
            .iter()
            .any(|item| item == "filter:tag:routing")
    );
}

#[test]
fn weight_extremes_prioritize_expected_score_component() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "middleware exact strong",
            "keyword win in title",
            "routing",
            &["auth"],
            &[0.0, 1.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "middleware semantic",
            "middleware vector win in snippet",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();

    let keyword_heavy = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "middleware".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            filters: None,
        })
        .unwrap();
    let vector_heavy = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "middleware".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(0.0),
            vector_weight: Some(1.0),
            filters: None,
        })
        .unwrap();

    assert!(keyword_heavy[0].keyword_score.unwrap() >= keyword_heavy[1].keyword_score.unwrap());
    assert!(vector_heavy[0].vector_score.unwrap() >= vector_heavy[1].vector_score.unwrap());
    assert_eq!(vector_heavy[0].title, "middleware semantic");
}

#[test]
fn empty_query_and_dim_mismatch_are_safe() {
    let engine = engine();
    engine
        .insert_document(&doc("only doc", "body", "routing", &["auth"], &[1.0, 0.0]))
        .unwrap();

    let search_results = engine.search(&[1.0, 0.0, 0.0], 5, Some(4)).unwrap();
    assert!(search_results.is_empty());

    let hybrid_results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "".to_string(),
            query_embedding: vec![1.0, 0.0, 0.0],
            version: Some("15".to_string()),
            top_k: 5,
            keyword_candidate_limit: Some(4),
            vector_candidate_limit: Some(4),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        })
        .unwrap();
    assert_eq!(hybrid_results.len(), 1);
    assert_eq!(hybrid_results[0].title, "only doc");
    assert_eq!(hybrid_results[0].vector_score, Some(0.0));
}

#[test]
fn keyword_miss_uses_fallback_candidates() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "semantic winner",
            "no direct keyword hit",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "semantic loser",
            "no direct keyword hit",
            "routing",
            &["auth"],
            &[0.1, 0.9],
        ))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "middleware".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(0.65),
            vector_weight: Some(0.35),
            filters: None,
        })
        .unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].title, "semantic winner");
    assert_eq!(results[0].keyword_score, Some(0.0));
}

#[test]
fn tag_filters_fill_top_k_when_other_candidate_sources_are_empty() {
    let engine = engine();
    engine
        .insert_document(&doc("auth alpha", "tag only", "routing", &["auth"], &[1.0, 0.0]))
        .unwrap();
    engine
        .insert_document(&doc("auth beta", "tag only", "routing", &["auth"], &[0.5, 0.5]))
        .unwrap();
    engine
        .insert_document(&doc("auth gamma", "tag only", "routing", &["auth"], &[0.0, 1.0]))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "(((".to_string(),
            query_embedding: vec![1.0, 0.0, 0.0],
            version: Some("15".to_string()),
            top_k: 3,
            keyword_candidate_limit: Some(2),
            vector_candidate_limit: Some(2),
            keyword_weight: None,
            vector_weight: None,
            filters: Some(HybridQueryFilters {
                section: Some("routing".to_string()),
                tags: vec!["auth".to_string()],
            }),
        })
        .expect("tag filters should supply enough fallback candidates");

    assert_eq!(results.len(), 3);
    assert_eq!(results[0].title, "auth alpha");
    assert_eq!(results[1].title, "auth beta");
    assert_eq!(results[2].title, "auth gamma");
    assert!(results.iter().all(|result| result.keyword_score == Some(0.0)));
    assert!(results.iter().all(|result| result.vector_score == Some(0.0)));
}

#[test]
fn keyword_hit_still_keeps_semantic_only_candidate() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "middleware exact",
            "keyword winner",
            "routing",
            &["auth"],
            &[0.1, 0.9],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "session guard",
            "semantic-only candidate",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "middleware".to_string(),
            query_embedding: vec![1.0, 0.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(0.65),
            vector_weight: Some(0.35),
            filters: None,
        })
        .unwrap();

    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|result| result.title == "middleware exact")
    );
    let semantic_only = results
        .iter()
        .find(|result| result.title == "session guard")
        .unwrap();
    assert_eq!(semantic_only.keyword_score, Some(0.0));
    assert!(semantic_only.vector_score.unwrap() > 0.99);
}

#[test]
fn keyword_search_matches_secondary_text_and_tags() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "alpha",
            "contains rarephrase in snippet",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "beta",
            "no keyword in text",
            "routing",
            &["raretag"],
            &[0.8, 0.2],
        ))
        .unwrap();

    let snippet_results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "rarephrase".to_string(),
            query_embedding: vec![0.0, 1.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            filters: None,
        })
        .unwrap();
    assert!(
        snippet_results
            .iter()
            .any(|result| result.title == "alpha" && result.keyword_score.unwrap() > 0.0)
    );

    let tag_results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "raretag".to_string(),
            query_embedding: vec![0.0, 1.0],
            version: Some("15".to_string()),
            top_k: 2,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            filters: None,
        })
        .unwrap();
    assert!(
        tag_results
            .iter()
            .any(|result| result.title == "beta" && result.keyword_score.unwrap() > 0.0)
    );
}

#[test]
fn keyword_search_sanitizes_fts_operators_from_user_input() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "routing auth",
            "operators should be treated as plain separators",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();

    let results = engine
        .hybrid_query(&HybridQueryRequest {
            query_text: "routing:(auth)".to_string(),
            query_embedding: vec![0.0, 1.0],
            version: Some("15".to_string()),
            top_k: 1,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(1),
            keyword_weight: Some(1.0),
            vector_weight: Some(0.0),
            filters: None,
        })
        .expect("sanitized query should not fail");

    assert_eq!(results.len(), 1);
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
