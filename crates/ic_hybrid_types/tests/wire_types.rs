use candid::{Decode, Encode};
use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridScoreBreakdown, HybridSearchResult,
    IndexedDocument, ScoringPolicy, SearchDocument,
};

#[test]
fn request_round_trip_uses_candid_record_shape() {
    let encoded = Encode!(&HybridQueryRequest {
        query_text: "auth".to_string(),
        query_embedding: vec![0.1_f32, 0.2_f32],
        version: Some("15".to_string()),
        top_k: 4,
        keyword_candidate_limit: Some(16),
        vector_candidate_limit: Some(24),
        keyword_weight: Some(0.6),
        vector_weight: Some(0.4),
        scoring_policy: Some(ScoringPolicy::WeightedSumFusion),
        filters: Some(HybridQueryFilters {
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
        }),
    })
    .expect("encode should succeed");
    let decoded = Decode!(&encoded, HybridQueryRequest).expect("decode should succeed");
    assert_eq!(decoded.keyword_candidate_limit, Some(16));
    assert_eq!(decoded.vector_candidate_limit, Some(24));
    assert_eq!(
        decoded.scoring_policy,
        Some(ScoringPolicy::WeightedSumFusion)
    );
    assert_eq!(
        decoded
            .filters
            .expect("filters should exist")
            .section
            .as_deref(),
        Some("routing")
    );
}

#[test]
fn request_old_shape_still_decodes() {
    #[derive(candid::CandidType)]
    struct OldHybridQueryRequest {
        query_text: String,
        query_embedding: Vec<f32>,
        version: Option<String>,
        top_k: u32,
    }

    let encoded = Encode!(&OldHybridQueryRequest {
        query_text: "auth".to_string(),
        query_embedding: vec![0.1_f32, 0.2_f32],
        version: Some("15".to_string()),
        top_k: 4,
    })
    .expect("encode should succeed");
    let decoded = Decode!(&encoded, HybridQueryRequest).expect("decode should succeed");
    assert!(decoded.filters.is_none());
    assert!(decoded.keyword_candidate_limit.is_none());
    assert!(decoded.vector_candidate_limit.is_none());
    assert!(decoded.scoring_policy.is_none());
}

#[test]
fn result_round_trip_keeps_structured_scores() {
    let encoded = Encode!(&HybridSearchResult {
        document: SearchDocument {
            title: "Auth".to_string(),
            snippet: "snippet".to_string(),
            citation: "https://example.com".to_string(),
            version: Some("15".to_string()),
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
        },
        score: 0.7,
        breakdown: HybridScoreBreakdown {
            keyword_score: 0.4,
            vector_score: 0.3,
        },
        match_reasons: vec!["keyword:candidate".to_string()],
    })
    .expect("encode should succeed");
    let decoded = Decode!(&encoded, HybridSearchResult).expect("decode should succeed");
    assert_eq!(decoded.document.tags, vec!["auth".to_string()]);
}

#[test]
fn indexed_document_round_trip() {
    let encoded_doc = Encode!(&IndexedDocument {
        title: "Auth".to_string(),
        snippet: "snippet".to_string(),
        citation: "https://example.com".to_string(),
        content: "body".to_string(),
        version: Some("15".to_string()),
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string()],
        embedding: vec![0.1_f32, 0.2_f32],
    })
    .expect("encode should succeed");
    let decoded_doc = Decode!(&encoded_doc, IndexedDocument).expect("decode should succeed");
    assert_eq!(decoded_doc.embedding.len(), 2);
}
