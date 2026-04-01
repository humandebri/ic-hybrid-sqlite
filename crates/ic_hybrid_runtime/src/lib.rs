//! IC canister runtime adapter for the ic-hybrid retrieval engine.
//!
//! This crate owns:
//!
//! - Candid-facing request and response types via [`ic_hybrid_types`]
//! - canister lifecycle entrypoints
//! - runtime-specific SQLite handling for host tests and wasm canisters
//! - canister-specific payload shaping for vector search
//!
//! It does not define ranking, storage, embedding generation, chunking, or
//! network APIs. For direct host-side search, depend on `ic_hybrid_engine`
//! instead.
// Where: crates/ic_hybrid_runtime/src/lib.rs
// What: Module wiring and public exports for the IC runtime crate.
// Why: Keep canister entrypoints isolated from the reusable runtime service implementation.
mod canister;
mod payload;
mod service;
mod sqlite_runtime;

pub use ic_hybrid_types::*;
pub use service::HybridRuntime;
