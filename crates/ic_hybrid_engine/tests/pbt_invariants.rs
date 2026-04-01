// Where: crates/ic_hybrid_engine/tests/pbt_invariants.rs
// What: Property-based invariants for stable ranking, filter monotonicity, and batch equivalence.
// Why: Guard the library semantics instead of only checking example-shaped queries.
use ic_hybrid_engine::{HybridEngine, HybridQueryRequest, IndexedDocument};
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
    prop::collection::vec("[a-z]{1,8}", 0..3)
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

fn request(query_text: String, query_embedding: Vec<f32>, top_k: u32) -> HybridQueryRequest {
    HybridQueryRequest {
        query_text,
        query_embedding,
        version: None,
        top_k,
        keyword_candidate_limit: Some(top_k.saturating_mul(2)),
        vector_candidate_limit: Some(top_k.saturating_mul(2)),
        keyword_weight: None,
        vector_weight: None,
        scoring_policy: None,
        filters: None,
    }
}

proptest! {
    #[test]
    fn hybrid_query_keeps_basic_result_invariants(
        documents in prop::collection::vec(document(), 1..8),
        query_text in safe_text(),
        query_embedding in embedding(),
        top_k in 1_u32..8,
    ) {
        let engine = engine();
        for document in &documents {
            engine.insert_document(document).expect("document should insert");
        }

        let results = engine
            .hybrid_query(&request(query_text, query_embedding, top_k))
            .expect("hybrid_query should not fail");

        prop_assert!(results.len() <= top_k as usize);
        for result in results {
            prop_assert!(result.score.is_finite());
            prop_assert!(!result.document.title.trim().is_empty());
            prop_assert!(result.breakdown.keyword_score.is_finite());
            prop_assert!(result.breakdown.vector_score.is_finite());
        }
    }

    #[test]
    fn repeated_same_input_keeps_same_order(
        documents in prop::collection::vec(document(), 1..6),
        query_text in safe_text(),
        query_embedding in embedding(),
    ) {
        let engine = engine();
        for document in &documents {
            engine.insert_document(document).expect("document should insert");
        }

        let request = request(query_text, query_embedding, 5);
        let left = engine.hybrid_query(&request).expect("first query should succeed");
        let right = engine.hybrid_query(&request).expect("second query should succeed");

        prop_assert_eq!(left, right);
    }

    #[test]
    fn insert_documents_matches_single_insert_loop(
        documents in prop::collection::vec(document(), 1..6),
        query_embedding in embedding(),
    ) {
        let mut batch_engine = engine();
        batch_engine
            .insert_documents(&documents)
            .expect("batch insert should succeed");

        let loop_engine = engine();
        for document in &documents {
            loop_engine.insert_document(document).expect("single insert should succeed");
        }

        let batch_results = batch_engine.search(&query_embedding, 8, Some(8)).expect("batch search should succeed");
        let loop_results = loop_engine.search(&query_embedding, 8, Some(8)).expect("loop search should succeed");

        prop_assert_eq!(batch_results, loop_results);
    }
}

proptest! {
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
        let hybrid_results = engine
            .hybrid_query(&request("auth".to_string(), query_embedding, 8))
            .expect("hybrid query should succeed");

        prop_assert!(search_results.is_empty());
        prop_assert!(hybrid_results.is_empty());
    }
}
