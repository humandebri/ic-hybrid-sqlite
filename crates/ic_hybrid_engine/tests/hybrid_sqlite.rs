use ic_hybrid_engine::{
    HybridEngine, HybridQueryFilters, HybridQueryRequest, IndexedDocument, ScoringPolicy,
};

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
        citation: format!("https://example.com/{section}/{title}"),
        content: snippet.to_string(),
        version: Some("15".to_string()),
        section: Some(section.to_string()),
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        embedding: embedding.to_vec(),
    }
}

fn query_request(query_text: &str, query_embedding: &[f32], top_k: u32) -> HybridQueryRequest {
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
fn migrate_creates_searchable_schema() {
    let engine = engine();
    assert!(engine.search(&[1.0, 0.0], 5, None).unwrap().is_empty());
    engine
        .validate_consistency()
        .expect("schema should be consistent");
}

#[test]
fn vector_search_returns_structured_documents_in_rank_order() {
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
    assert_eq!(results[0].document.title, "alpha");
    assert_eq!(results[0].document.section.as_deref(), Some("intro"));
    assert_eq!(results[0].document.tags, vec!["auth".to_string()]);
    assert!(results[0].score > results[1].score);
}

#[test]
fn vector_search_respects_top_k_and_zero_semantics() {
    let engine = engine();
    engine
        .insert_document(&doc("alpha", "strong", "intro", &["auth"], &[1.0, 0.0]))
        .unwrap();
    engine
        .insert_document(&doc("beta", "mid", "intro", &["auth"], &[0.8, 0.2]))
        .unwrap();

    let limited = engine.search(&[1.0, 0.0], 1, Some(0)).unwrap();
    let empty = engine.search(&[1.0, 0.0], 0, Some(8)).unwrap();

    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].document.title, "alpha");
    assert!(empty.is_empty());
}

#[test]
fn hybrid_query_combines_keyword_and_vector_candidates() {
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
        .hybrid_query(&query_request("middleware", &[0.9, 0.1], 2))
        .unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].document.title, "middleware auth");
    assert!(results[0].breakdown.keyword_score > 0.0 || results[0].breakdown.vector_score > 0.0);
    assert!(
        results
            .iter()
            .any(|item| item.document.title == "middleware session")
    );
}

#[test]
fn hybrid_query_filters_by_section_and_tags_with_and_semantics() {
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
            "partial tags",
            "filtered out",
            "routing",
            &["auth"],
            &[0.8, 0.2],
        ))
        .unwrap();

    let mut request = query_request("auth", &[0.8, 0.2], 5);
    request.filters = Some(HybridQueryFilters {
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string(), "routing".to_string()],
    });

    let results = engine.hybrid_query(&request).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].document.title, "auth middleware");
    assert!(
        results[0]
            .match_reasons
            .iter()
            .any(|item| item == "filter:section")
    );
    assert!(
        results[0]
            .match_reasons
            .iter()
            .any(|item| item == "filter:tag:auth")
    );
    assert!(
        results[0]
            .match_reasons
            .iter()
            .any(|item| item == "filter:tag:routing")
    );
}

#[test]
fn scoring_weights_and_policy_affect_rank_as_expected() {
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

    let mut keyword_heavy = query_request("middleware", &[1.0, 0.0], 2);
    keyword_heavy.keyword_weight = Some(1.0);
    keyword_heavy.vector_weight = Some(0.0);

    let mut vector_heavy = query_request("middleware", &[1.0, 0.0], 2);
    vector_heavy.keyword_weight = Some(0.0);
    vector_heavy.vector_weight = Some(1.0);

    let mut rrf = query_request("middleware", &[1.0, 0.0], 2);
    rrf.scoring_policy = Some(ScoringPolicy::RrfFusion);

    let keyword_results = engine.hybrid_query(&keyword_heavy).unwrap();
    let vector_results = engine.hybrid_query(&vector_heavy).unwrap();
    let rrf_results = engine.hybrid_query(&rrf).unwrap();

    assert!(
        keyword_results[0].breakdown.keyword_score >= keyword_results[1].breakdown.keyword_score
    );
    assert!(vector_results[0].breakdown.vector_score >= vector_results[1].breakdown.vector_score);
    assert_eq!(vector_results[0].document.title, "middleware semantic");
    assert_eq!(rrf_results.len(), 2);
}

#[test]
fn empty_query_filter_only_and_dim_mismatch_use_fallback_without_vector_score() {
    let engine = engine();
    engine
        .insert_document(&doc("only doc", "body", "routing", &["auth"], &[1.0, 0.0]))
        .unwrap();

    assert!(
        engine
            .search(&[1.0, 0.0, 0.0], 5, Some(4))
            .unwrap()
            .is_empty()
    );

    let mut request = query_request("", &[1.0, 0.0, 0.0], 5);
    request.filters = Some(HybridQueryFilters {
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string()],
    });

    let results = engine.hybrid_query(&request).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].document.title, "only doc");
    assert_eq!(results[0].breakdown.keyword_score, 0.0);
    assert_eq!(results[0].breakdown.vector_score, 0.0);
}

#[test]
fn keyword_miss_and_tag_only_filters_still_fill_from_fallback_candidates() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "auth alpha",
            "tag only",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "auth beta",
            "tag only",
            "routing",
            &["auth"],
            &[0.5, 0.5],
        ))
        .unwrap();

    let mut request = query_request("(((", &[1.0, 0.0, 0.0], 2);
    request.filters = Some(HybridQueryFilters {
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string()],
    });
    request.keyword_candidate_limit = Some(0);
    request.vector_candidate_limit = Some(0);

    let results = engine.hybrid_query(&request).unwrap();

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].document.title, "auth alpha");
    assert_eq!(results[1].document.title, "auth beta");
    assert!(
        results
            .iter()
            .all(|result| result.breakdown.keyword_score == 0.0)
    );
    assert!(
        results
            .iter()
            .all(|result| result.breakdown.vector_score == 0.0)
    );
}

#[test]
fn keyword_search_matches_secondary_text_and_tags_and_sanitizes_input() {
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
            "routing auth",
            "operators should be treated as plain separators",
            "routing",
            &["raretag"],
            &[0.8, 0.2],
        ))
        .unwrap();

    let snippet_results = engine
        .hybrid_query(&query_request("rarephrase", &[0.0, 1.0], 2))
        .unwrap();
    let tag_results = engine
        .hybrid_query(&query_request("raretag", &[0.0, 1.0], 2))
        .unwrap();
    let sanitized_results = engine
        .hybrid_query(&query_request("routing:(auth)", &[0.0, 1.0], 1))
        .unwrap();

    assert!(
        snippet_results
            .iter()
            .any(|result| result.document.title == "alpha" && result.breakdown.keyword_score > 0.0)
    );
    assert!(tag_results.iter().any(|result| {
        result.document.title == "routing auth" && result.breakdown.keyword_score > 0.0
    }));
    assert_eq!(sanitized_results[0].document.title, "routing auth");
    assert!(
        sanitized_results[0]
            .match_reasons
            .iter()
            .any(|item| item == "keyword:candidate")
    );
}

#[test]
fn hybrid_query_is_stable_for_same_input() {
    let engine = engine();
    engine
        .insert_document(&doc(
            "alpha",
            "same score",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();
    engine
        .insert_document(&doc(
            "beta",
            "same score",
            "routing",
            &["auth"],
            &[1.0, 0.0],
        ))
        .unwrap();

    let left = engine
        .hybrid_query(&query_request("missing", &[1.0, 0.0], 2))
        .unwrap();
    let right = engine
        .hybrid_query(&query_request("missing", &[1.0, 0.0], 2))
        .unwrap();

    assert_eq!(left, right);
}
