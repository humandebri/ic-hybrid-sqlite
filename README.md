# ic-hybrid-sqlite

Standalone Rust library for SQLite-backed hybrid retrieval.

## What It Is

This crate provides a small host-side retrieval engine with:

- typed document inserts
- trigram FTS keyword matching
- cosine-similarity reranking
- weighted keyword/vector hybrid ranking
- section and tag filtering

It is a good fit when you want an embeddable Rust library with simple SQLite-backed retrieval and you do not need a separate search service.

## Good Fit / Not A Fit

Good fit:

- local or embedded retrieval inside a Rust application
- small to medium datasets where exact SQLite storage is acceptable
- applications that want explicit typed APIs instead of crate-managed JSON payloads

Not a fit:

- ICP canister deployment by itself
- ANN or large-scale vector indexing
- compatibility with older `payload_json` database layouts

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

## Quick Flow

Typical usage is:

1. Open SQLite with `HybridSqlite::open()` or `open_in_memory()`.
2. Call `migrate()` once, then insert typed `IndexedDocument` values.
3. Use `search()` for vector-only retrieval or `hybrid_query()` for keyword + vector ranking.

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

Filter-heavy example:

```rust
use ic_hybrid_sqlite::{HybridQueryFilters, HybridQueryRequest, HybridSqlite};

# let mut engine = HybridSqlite::open_in_memory()?;
# engine.migrate()?;
let results = engine.hybrid_query(&HybridQueryRequest {
    query_text: "middleware".to_string(),
    query_embedding: vec![0.9, 0.1],
    version: Some("15".to_string()),
    top_k: 5,
    candidate_limit: Some(16),
    keyword_weight: Some(0.7),
    vector_weight: Some(0.3),
    filters: Some(HybridQueryFilters {
        section: Some("routing".to_string()),
        tags: vec!["auth".to_string(), "middleware".to_string()],
    }),
})?;
# assert!(results.len() <= 5);
# Ok::<(), Box<dyn std::error::Error>>(())
```

This query combines keyword and vector signals, then keeps only documents in section `routing` that contain both requested tags after normalization.

## Search Semantics

`search()`:

- vector-only retrieval
- returns `VectorSearchResult`
- uses `top_k` as the final result cap
- uses `candidate_limit` as the reranking working set size; if omitted, it defaults to at least `top_k`

`hybrid_query()`:

- combines FTS keyword candidates with vector reranking
- returns `HybridSearchResult`
- supports optional `section` and all-tags filters through `HybridQueryFilters`
- normalizes `keyword_weight` and `vector_weight`; if both are omitted, crate defaults are used

Keyword matching:

- searches across title/section, snippet/content, and normalized tags
- uses SQLite FTS5 trigram tokenization

Filtering:

- `section` is an exact-match filter
- `tags` are normalized to lowercase and treated as an all-tags filter, not any-tag

Dimension mismatch:

- if the query embedding length does not match a stored embedding, vector similarity becomes `0.0`
- this is treated as a safe miss, not a panic

## Stable Public API

This crate currently treats the following as the public Rust API surface:

- `HybridSqlite::{open, open_in_memory, migrate, clear_documents, insert_document, search, hybrid_query}`
- `IndexedDocument`
- `HybridQueryRequest`
- `HybridQueryFilters`
- `HybridSearchResult`
- `VectorSearchResult`
- `HybridSqliteError`

The following are intentionally not part of the public contract:

- internal SQLite table details beyond the documented migration behavior
- `documents.tags_text` storage format
- candidate generation internals and ranking overflow strategy
- compatibility with legacy `payload_json` schemas

## Error Contract

`HybridSqliteError` variants are intended to be interpreted as follows:

- `InvalidDocument`: caller-provided document fields failed basic validation such as empty required text fields
- `InvalidEmbeddingBlob`: stored database bytes do not decode into a valid finite `f32` embedding sequence
- `Sqlite`: SQLite open/query/migration/storage errors, including malformed external database state that does not fit the managed schema

In practice:

- `InvalidDocument` is usually a caller input issue
- `InvalidEmbeddingBlob` usually indicates corrupted or manually modified database content
- `Sqlite` may be transient or operational depending on the underlying SQLite failure

Common `Sqlite` cases in this crate are:

- file open, path, or permission failures
- malformed externally supplied database contents
- migration failures on unexpected on-disk state
- normal SQLite query or transaction failures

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
- Versioning is currently `0.x`; the public Rust API is intended to stay reasonably stable, but breaking changes may still happen while schema and retrieval behavior are being clarified.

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

Use the JSON output for manual before/after comparisons on the same machine and similar load conditions. The harness is meant for relative before/after checks, not for publishing absolute latency claims, and it does not fail on regression because timings are environment-dependent.
