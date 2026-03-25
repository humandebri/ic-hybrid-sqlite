# ic-hybrid-sqlite

Standalone Rust library for SQLite-backed hybrid retrieval.

## Features

- SQLite `FTS5(trigram)` keyword search
- cosine similarity vector reranking
- weighted keyword/vector fusion
- section and tag filters
- explainable match reasons
- bundled SQLite build via `rusqlite`

## API

```rust
use ic_hybrid_sqlite::{HybridQueryRequest, HybridSqlite};

let mut engine = HybridSqlite::open_in_memory()?;
engine.migrate()?;

let results = engine.hybrid_query(&HybridQueryRequest {
    query_text: "middleware".to_string(),
    query_embedding: vec![0.9, 0.1],
    version: Some("15".to_string()),
    top_k: 5,
    candidate_limit: None,
    keyword_weight: None,
    vector_weight: None,
    filters: None,
})?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Notes

- This crate is host-side Rust only.
- It intentionally excludes IC canister lifecycle and Candid types.
- Initial schema includes `000_initial.sql` and `001_retrieval_metadata.sql` only.
