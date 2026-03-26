// Where: crates/ic_hybrid_engine/tests/pbt_invariants.rs
// What: Property-based tests for hybrid engine invariants over varied inputs.
// Why: Exercise broad combinations of documents and query parameters beyond example-based tests.
use ic_hybrid_engine::{HybridEngine, HybridQueryFilters, HybridQueryRequest, IndexedDocument};
use proptest::prelude::*;

const EMBEDDING_DIM: usize = 4;

fn engine() -> HybridEngine {
    let mut engine = HybridEngine::open_in_memory().expect("db should open");
    engine.migrate().expect("migrations should apply");
    engine
}

fn safe_text() -> impl Strategy<Value = String> {
    "[a-z0-9 ]{1,24}"
        .prop_map(|value| value.trim().to_string())
        .prop_filter("text must not be empty after trim", |value| {
            !value.is_empty()
        })
}

fn safe_tags() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[a-z]{1,8}", 0..4)
}

fn embedding() -> impl Strategy<Value = Vec<f32>> {
    prop::collection::vec(-1.0_f32..1.0_f32, EMBEDDING_DIM)
}

fn document() -> impl Strategy<Value = IndexedDocument> {
    (
        safe_text(),
        safe_text(),
        safe_text(),
        prop::option::of("[a-z]{1,8}"),
        safe_tags(),
        embedding(),
    )
        .prop_map(
            |(title, snippet, version, section, tags, embedding)| IndexedDocument {
                title,
                snippet: snippet.clone(),
                citation: format!("https://example.com/{snippet}"),
                content: format!("{snippet} body"),
                version: Some(version),
                section,
                tags,
                embedding,
            },
        )
}

fn filters() -> impl Strategy<Value = Option<HybridQueryFilters>> {
    (
        prop::option::of("[a-z]{1,8}"),
        prop::collection::vec("[a-z]{1,8}", 0..3),
    )
        .prop_map(|(section, tags)| {
            if section.is_none() && tags.is_empty() {
                None
            } else {
                Some(HybridQueryFilters { section, tags })
            }
        })
}

proptest! {
    #[test]
    fn hybrid_query_keeps_basic_invariants(
        documents in prop::collection::vec(document(), 1..8),
        query_text in safe_text(),
        query_embedding in embedding(),
        top_k in 1_u32..8,
        keyword_candidate_limit in prop::option::of(1_u32..16),
        vector_candidate_limit in prop::option::of(1_u32..16),
        keyword_weight in prop::option::of(0.0_f32..1.0),
        vector_weight in prop::option::of(0.0_f32..1.0),
        filters in filters(),
    ) {
        let engine = engine();
        for document in &documents {
            engine.insert_document(document).expect("document should insert");
        }

        let results = engine.hybrid_query(&HybridQueryRequest {
            query_text,
            query_embedding,
            version: None,
            top_k,
            keyword_candidate_limit,
            vector_candidate_limit,
            keyword_weight,
            vector_weight,
            filters,
        }).expect("hybrid_query should not fail");

        prop_assert!(results.len() <= top_k as usize);
        for result in results {
            prop_assert!(result.score.is_finite());
            prop_assert!(!result.title.trim().is_empty());
            if let Some(keyword_score) = result.keyword_score {
                prop_assert!(keyword_score.is_finite());
            }
            if let Some(vector_score) = result.vector_score {
                prop_assert!(vector_score.is_finite());
            }
        }
    }

    #[test]
    fn clear_documents_empties_searchable_state(
        documents in prop::collection::vec(document(), 1..6),
        query_embedding in embedding(),
    ) {
        let engine = engine();
        for document in &documents {
            engine.insert_document(document).expect("document should insert");
        }
        engine.clear_documents().expect("clear should succeed");

        let search_results = engine.search(&query_embedding, 8, Some(8)).expect("search should succeed");
        let hybrid_results = engine.hybrid_query(&HybridQueryRequest {
            query_text: "auth".to_string(),
            query_embedding,
            version: None,
            top_k: 8,
            keyword_candidate_limit: Some(8),
            vector_candidate_limit: Some(8),
            keyword_weight: None,
            vector_weight: None,
            filters: None,
        }).expect("hybrid query should succeed");

        prop_assert!(search_results.is_empty());
        prop_assert!(hybrid_results.is_empty());
    }
}
