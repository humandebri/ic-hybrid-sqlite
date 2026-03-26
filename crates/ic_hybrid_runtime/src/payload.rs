// Where: crates/ic_hybrid_runtime/src/payload.rs
// What: JSON shaping for the canister vector-search API.
// Why: The canister search endpoint returns a small `(score, String)` payload for callers.
use ic_hybrid_types::VectorSearchResult;
use serde_json::json;

pub fn search_payload(result: &VectorSearchResult) -> String {
    json!({
        "title": result.title,
        "snippet": result.snippet,
        "citation": result.citation,
        "version": result.version,
        "section": result.section,
        "tags": result.tags,
    })
    .to_string()
}
