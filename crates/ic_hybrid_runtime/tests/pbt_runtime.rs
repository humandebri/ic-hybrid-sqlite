// Where: crates/ic_hybrid_runtime/tests/pbt_runtime.rs
// What: Property-based tests for runtime-level invariants over varied canister operations.
// Why: Exercise the canister-facing layer with broader input combinations and reset behavior.
use ic_hybrid_runtime::{HybridQueryRequest, HybridRuntime, IndexedDocument};
use proptest::prelude::*;

const EMBEDDING_DIM: usize = 4;

fn runtime() -> (tempfile::TempDir, HybridRuntime) {
    let dir = tempfile::tempdir().expect("temp dir should exist");
    let runtime = HybridRuntime::new(dir.path().join("runtime.sqlite3"));
    runtime.run_migrations().expect("migrations should apply");
    (dir, runtime)
}

fn safe_text() -> impl Strategy<Value = String> {
    "[a-z0-9 ]{1,24}"
        .prop_map(|value| value.trim().to_string())
        .prop_filter("text must not be empty after trim", |value| {
            !value.is_empty()
        })
}

fn document() -> impl Strategy<Value = IndexedDocument> {
    (
        safe_text(),
        safe_text(),
        prop::option::of("[a-z]{1,8}"),
        prop::collection::vec("[a-z]{1,8}", 0..3),
        prop::collection::vec(-1.0_f32..1.0_f32, EMBEDDING_DIM),
    )
        .prop_map(
            |(title, snippet, section, tags, embedding)| IndexedDocument {
                title,
                snippet: snippet.clone(),
                citation: format!("https://example.com/{snippet}"),
                content: format!("{snippet} content"),
                version: Some("15".to_string()),
                section,
                tags,
                embedding,
            },
        )
}

proptest! {
    #[test]
    fn runtime_queries_preserve_basic_invariants(
        documents in prop::collection::vec(document(), 1..6),
        query_text in safe_text(),
        query_embedding in prop::collection::vec(-1.0_f32..1.0_f32, EMBEDDING_DIM),
        top_k in 1_u32..6,
    ) {
        let (_dir, runtime) = runtime();
        for document in documents {
            runtime.insert_document(document).expect("document should insert");
        }

        let search_results = runtime.search(query_embedding.clone()).expect("search should succeed");
        for result in &search_results {
            prop_assert!(result.score.is_finite());
            prop_assert!(!result.document.title.trim().is_empty());
        }

        let hybrid_results = runtime.hybrid_query(HybridQueryRequest {
            query_text,
            query_embedding,
            version: Some("15".to_string()),
            top_k,
            keyword_candidate_limit: Some(top_k.saturating_mul(2)),
            vector_candidate_limit: Some(top_k.saturating_mul(2)),
            keyword_weight: None,
            vector_weight: None,
            scoring_policy: None,
            filters: None,
        }).expect("hybrid query should succeed");

        prop_assert!(hybrid_results.len() <= top_k as usize);
        for result in hybrid_results {
            prop_assert!(result.score.is_finite());
            prop_assert!(!result.document.title.trim().is_empty());
        }
    }
}
