use candid::{Decode, Encode};
use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridSearchResult, IndexedDocument, SectionIndexRecord,
};

#[test]
fn request_round_trip_uses_candid_record_shape() {
    let encoded = Encode!(&HybridQueryRequest {
        query_text: "auth".to_string(),
        query_embedding: vec![0.1_f32, 0.2_f32],
        version: Some("15".to_string()),
        top_k: 4,
        candidate_limit: Some(16),
        keyword_weight: Some(0.6),
        vector_weight: Some(0.4),
        filters: Some(HybridQueryFilters {
            section: Some("routing".to_string()),
            tags: vec!["auth".to_string()],
        }),
    })
    .expect("encode should succeed");
    let decoded = Decode!(&encoded, HybridQueryRequest).expect("decode should succeed");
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
    assert!(decoded.candidate_limit.is_none());
}

#[test]
fn result_round_trip_keeps_optional_scores() {
    let encoded = Encode!(&HybridSearchResult {
        title: "Auth".to_string(),
        snippet: "snippet".to_string(),
        citation: "https://example.com".to_string(),
        version: Some("15".to_string()),
        score: 0.7,
        keyword_score: Some(0.4),
        vector_score: Some(0.3),
        section: Some("routing".to_string()),
        tags: Some(vec!["auth".to_string()]),
        match_reasons: Some(vec!["keyword:candidate".to_string()]),
    })
    .expect("encode should succeed");
    let decoded = Decode!(&encoded, HybridSearchResult).expect("decode should succeed");
    assert_eq!(
        decoded.tags.expect("tags should exist"),
        vec!["auth".to_string()]
    );
}

#[test]
fn indexed_document_and_section_record_round_trip() {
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

    let encoded_section = Encode!(&SectionIndexRecord {
        section_id: "routing".to_string(),
        title: "Routing".to_string(),
        summary: "summary".to_string(),
        version: Some("15".to_string()),
        embedding: vec![0.2_f32, 0.3_f32],
    })
    .expect("encode should succeed");
    let decoded_section =
        Decode!(&encoded_section, SectionIndexRecord).expect("decode should succeed");
    assert_eq!(decoded_section.section_id, "routing");
}
