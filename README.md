# ic-hybrid-sqlite

Standalone Rust library for SQLite-backed hybrid retrieval.

## Scope

This crate is a host-side Rust library only.

- It can be built and tested as a normal Rust crate.
- It is not an ICP canister project.
- It does not include `icp.yaml`, Candid files, canister entrypoints, or deployment recipes.
- It does not provide IC lifecycle hooks, stable memory wiring, or canister APIs.

If you want to use it from an ICP project, treat it as an internal Rust module or dependency and add a separate canister wrapper around it.

## Features

- SQLite `FTS5(trigram)` keyword search
- cosine similarity vector reranking
- weighted keyword/vector fusion
- section and tag filters
- explainable match reasons
- typed insert and read APIs with no crate-level JSON dependency
- bundled SQLite build via `rusqlite`

## API

```rust
use ic_hybrid_sqlite::{HybridQueryRequest, HybridSqlite, IndexedDocument};

let mut engine = HybridSqlite::open_in_memory()?;
engine.migrate()?;

engine.insert_document(&IndexedDocument {
    title: "middleware auth".to_string(),
    snippet: "keyword and vector match".to_string(),
    citation: "https://example.com/routing".to_string(),
    content: "keyword and vector match".to_string(),
    version: Some("15".to_string()),
    section: Some("routing".to_string()),
    tags: vec!["auth".to_string()],
    embedding: vec![0.9, 0.1],
})?;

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

let vector_results = engine.search(&[0.9, 0.1], 5, None)?;
assert_eq!(results[0].title, "middleware auth");
assert_eq!(vector_results[0].title, "middleware auth");
# Ok::<(), Box<dyn std::error::Error>>(())
```

The crate does not decode or encode JSON for you. If your outer API is JSON-based, decode into your own DTOs and then map into `IndexedDocument` and the query types exposed by this crate.

## Current Status

What is verified in this repository:

- `cargo test` passes in this repository.
- in-memory open, migrate, insert, vector search, hybrid search, filters, weight tuning, and invalid document validation are covered by tests
- the crate is usable as a local Rust library today

What is not present in this repository:

- ICP local network configuration
- `icp` CLI project configuration
- canister deployment manifests
- Candid interface definitions
- end-to-end deployment or canister execution tests

This means the library itself works as a Rust crate, but this repository alone is not enough to deploy and run on ICP.

## Notes

- The crate intentionally excludes IC canister lifecycle and Candid types.
- Initial schema includes `000_initial.sql` and `001_retrieval_metadata.sql` only.
- SQLite is bundled through `rusqlite`, which keeps setup simple but increases build-time dependency surface.
- Embeddings are stored as little-endian `BLOB` values, not JSON text.
- Tags are normalized into `document_tags` for filtering, while `documents.tags_text` keeps an internal flat text copy only for result shaping.
- The row-level tag text format is an internal crate detail and is not part of the public contract.
- The current schema is intentionally breaking; old databases that still depend on `payload_json` are not preserved.
- `migrate()` treats legacy document schemas as disposable and recreates the managed retrieval tables from scratch.
- Re-running `migrate()` on the current schema preserves `documents` rows and rebuilds derived search structures only when needed.

## Dependency And Performance Notes

Current direct dependencies are intentionally small:

- `rusqlite`

The expensive dependency is effectively SQLite itself through `rusqlite`. That is also the main source of capability here, so removing it would mean rewriting storage and text search from scratch, which is usually a bad trade.

For performance, the current biggest limits are in implementation strategy rather than dependency count:

- embeddings are stored as binary `BLOB`, which removes parse overhead during reads
- reranking is done in Rust over loaded candidates, not inside SQLite
- fallback candidate loading can broaden the working set even for weak queries
- tag filtering uses the normalized `document_tags` relation rather than scanning row text

If performance becomes the priority, the highest-value next steps are usually:

1. Tighten candidate generation so reranking touches fewer rows.
2. Add lightweight benchmarks around insert and query paths.
3. Profile before changing storage formats, because small dependency changes will not materially move query latency.

## Simple Benchmark Workflow

This repository includes a minimal ignored benchmark harness for same-machine before/after comparisons.

Run it with:

```bash
cargo test --test performance_regression -- --ignored --nocapture
```

The harness measures fixed scenarios against the same seeded dataset:

1. limited `search()`
2. `hybrid_query()` keyword-heavy
3. `hybrid_query()` keyword miss fallback
4. `hybrid_query()` with section + tag filters

It runs the same cases for both 1k and 10k document datasets.

The run prints average/min/max timings and also writes JSON output to:

```text
target/perf/performance_regression.json
```

Use the JSON output for manual before/after comparisons. At this stage the harness records results but does not fail on regression, because timings are environment-dependent.
