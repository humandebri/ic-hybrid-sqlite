//! IC runtime crate for hybrid SQLite retrieval.
//!
//! This crate owns:
//!
//! - Candid-facing request and response types via [`ic_hybrid_types`]
//! - canister lifecycle entrypoints
//! - runtime-specific SQLite handling for host tests and wasm canisters
//! - section index management and canister-specific result shaping
//!
//! For direct engine access outside the canister runtime, depend on
//! `ic_hybrid_engine` instead.
// Where: crates/ic_hybrid_sqlite/src/lib.rs
// What: IC runtime façade and canister entrypoints for hybrid SQLite retrieval.
// Why: Keep canister lifecycle and runtime concerns separate from the reusable engine crate.
mod payload;
mod retrieval_policy;
mod section_index;
mod service;
mod sqlite_runtime;

pub use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridSearchResult, IndexedDocument,
    SectionIndexRecord, VectorSearchResult,
};
pub use service::HybridCanisterRuntime;

use ic_cdk::{init, pre_upgrade, query, update};

fn runtime() -> HybridCanisterRuntime {
    HybridCanisterRuntime::default()
}

#[init]
fn canister_init(documents: Vec<IndexedDocument>) {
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
    runtime()
        .insert_documents(documents)
        .expect("batch insert must succeed");
}

#[update]
fn insert_section(record: SectionIndexRecord) {
    runtime()
        .insert_section(record)
        .expect("insert must succeed");
}

#[update]
fn insert_sections(records: Vec<SectionIndexRecord>) {
    runtime()
        .insert_sections(records)
        .expect("batch section insert must succeed");
}

#[query]
fn search(query_embedding: Vec<f32>) -> Vec<(f32, String)> {
    runtime()
        .search(query_embedding)
        .expect("vector search must succeed")
}

#[query]
fn hybrid_query(request: HybridQueryRequest) -> Vec<HybridSearchResult> {
    runtime()
        .hybrid_query(request)
        .expect("hybrid query must succeed")
}
