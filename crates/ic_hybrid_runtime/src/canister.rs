// Where: crates/ic_hybrid_runtime/src/canister.rs
// What: IC canister entrypoints and canister-only request/response validation.
// Why: Keep IC-specific constraints and payload shaping out of the runtime service layer.
use candid::{CandidType, encode_one};
use ic_cdk::{init, pre_upgrade, query, update};

use crate::{HybridQueryRequest, HybridRuntime, IndexedDocument, payload::search_payload};

const MAX_BATCH_CANDID_BYTES: usize = 1_900_000;

fn runtime() -> HybridRuntime {
    HybridRuntime::default()
}

#[init]
fn canister_init(documents: Vec<IndexedDocument>) {
    validate_batch_size("init", &documents)
        .expect("init payload must fit within IC message constraints");
    runtime()
        .init(documents)
        .expect("runtime init must succeed");
}

#[pre_upgrade]
fn canister_pre_upgrade() {
    runtime().pre_upgrade();
}

#[update]
fn reset(dim: u32) {
    runtime().reset(dim).expect("reset must succeed");
}

#[update]
fn insert_document(document: IndexedDocument) {
    runtime()
        .insert_document(document)
        .expect("insert must succeed");
}

#[update]
fn insert_documents(documents: Vec<IndexedDocument>) {
    validate_batch_size("insert_documents", &documents)
        .expect("batch insert payload must fit within IC message constraints");
    runtime()
        .insert_documents(documents)
        .expect("batch insert must succeed");
}

#[query]
fn search(query_embedding: Vec<f32>) -> Vec<(f32, String)> {
    runtime()
        .search(query_embedding)
        .expect("vector search must succeed")
        .into_iter()
        .map(|item| (item.score, search_payload(&item)))
        .collect()
}

#[query]
fn hybrid_query(request: HybridQueryRequest) -> Vec<crate::HybridSearchResult> {
    runtime()
        .hybrid_query(request)
        .expect("hybrid query must succeed")
}

fn validate_batch_size<T: CandidType>(api_name: &str, payload: &T) -> Result<(), String> {
    let encoded = encode_one(payload).map_err(|error| {
        format!("failed to encode {api_name} payload for size validation: {error}")
    })?;
    if encoded.len() >= MAX_BATCH_CANDID_BYTES {
        return Err(format!(
            "{api_name} payload too large for IC message constraints: {} bytes exceeds {} byte limit",
            encoded.len(),
            MAX_BATCH_CANDID_BYTES
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_batch_size;
    use crate::IndexedDocument;

    #[test]
    fn oversized_batch_is_rejected_for_canister_entrypoint() {
        let huge = "x".repeat(2_100_000);
        let error = validate_batch_size(
            "insert_documents",
            &vec![IndexedDocument {
                title: "too-large".to_string(),
                snippet: huge.clone(),
                citation: "https://example.com/too-large".to_string(),
                content: huge,
                version: Some("15".to_string()),
                section: Some("routing".to_string()),
                tags: vec!["auth".to_string()],
                embedding: vec![1.0, 0.0],
            }],
        )
        .expect_err("oversized batch should fail");

        assert!(error.contains("insert_documents payload too large"));
    }

    #[test]
    fn oversized_init_batch_is_rejected_for_canister_entrypoint() {
        let huge = "x".repeat(2_100_000);
        let error = validate_batch_size(
            "init",
            &vec![IndexedDocument {
                title: "too-large".to_string(),
                snippet: huge.clone(),
                citation: "https://example.com/too-large".to_string(),
                content: huge,
                version: Some("15".to_string()),
                section: Some("routing".to_string()),
                tags: vec!["auth".to_string()],
                embedding: vec![1.0, 0.0],
            }],
        )
        .expect_err("oversized init batch should fail");

        assert!(error.contains("init payload too large"));
    }
}
