// Where: crates/ic_hybrid_engine/tests/fuzz_operations.rs
// What: Seeded randomized operation test for the engine API.
// Why: Approximate fuzzing by hammering varied operation sequences and asserting invariant safety.
use ic_hybrid_engine::{HybridEngine, HybridQueryRequest, IndexedDocument};
use rand::{Rng, SeedableRng, rngs::StdRng};

const SEEDS: std::ops::Range<u64> = 0..16;
const OPS_PER_SEED: usize = 64;
const EMBEDDING_DIM: usize = 4;

fn engine() -> HybridEngine {
    let mut engine = HybridEngine::open_in_memory().expect("db should open");
    engine.migrate().expect("migrations should apply");
    engine
}

fn random_embedding(rng: &mut StdRng) -> Vec<f32> {
    (0..EMBEDDING_DIM)
        .map(|_| rng.random_range(-1.0_f32..1.0_f32))
        .collect()
}

fn random_document(rng: &mut StdRng, index: usize) -> IndexedDocument {
    let section = if rng.random_bool(0.5) {
        "routing"
    } else {
        "storage"
    };
    let tag = if rng.random_bool(0.5) {
        "auth"
    } else {
        "cache"
    };
    IndexedDocument {
        title: format!("doc-{index}-{section}"),
        snippet: format!("snippet {index} {tag}"),
        citation: format!("https://example.com/{section}/{index}"),
        content: format!("content {index} {tag}"),
        version: Some(if rng.random_bool(0.5) { "15" } else { "16" }.to_string()),
        section: Some(section.to_string()),
        tags: vec![tag.to_string(), section.to_string()],
        embedding: random_embedding(rng),
    }
}

#[test]
fn seeded_randomized_operation_sequences_do_not_break_invariants() {
    for seed in SEEDS {
        let mut engine = engine();
        let mut rng = StdRng::seed_from_u64(seed);
        let mut inserted = 0_usize;

        for _ in 0..OPS_PER_SEED {
            match rng.random_range(0_u8..5) {
                0 => {
                    let document = random_document(&mut rng, inserted);
                    engine
                        .insert_document(&document)
                        .expect("insert should succeed");
                    inserted += 1;
                }
                1 => {
                    let results = engine
                        .search(
                            &random_embedding(&mut rng),
                            rng.random_range(1_u32..8),
                            Some(rng.random_range(1_u32..8)),
                        )
                        .expect("search should succeed");
                    for result in results {
                        assert!(result.score.is_finite());
                        assert!(!result.document.title.is_empty());
                    }
                }
                2 => {
                    let results = engine
                        .hybrid_query(&HybridQueryRequest {
                            query_text: if rng.random_bool(0.5) {
                                "auth".to_string()
                            } else {
                                "routing".to_string()
                            },
                            query_embedding: random_embedding(&mut rng),
                            version: None,
                            top_k: rng.random_range(1_u32..8),
                            keyword_candidate_limit: Some(rng.random_range(1_u32..12)),
                            vector_candidate_limit: Some(rng.random_range(1_u32..12)),
                            keyword_weight: Some(rng.random_range(0.0_f32..1.0_f32)),
                            vector_weight: Some(rng.random_range(0.0_f32..1.0_f32)),
                            scoring_policy: None,
                            filters: None,
                        })
                        .expect("hybrid_query should succeed");
                    for result in results {
                        assert!(result.score.is_finite());
                        assert!(!result.document.citation.is_empty());
                    }
                }
                3 => {
                    engine.clear_documents().expect("clear should succeed");
                }
                _ => {
                    engine.migrate().expect("migrate should succeed");
                }
            }
        }
    }
}
