//! SQLite hybrid retrieval engine used by the IC runtime adapter.
//!
//! This crate contains the reusable engine logic for:
//!
//! - document insertion via [`IndexedDocument`]
//! - vector-only retrieval via [`HybridEngine::search`]
//! - keyword + vector hybrid retrieval via [`HybridEngine::hybrid_query`]
//! - destructive legacy schema replacement via [`HybridEngine::migrate`]
//! - state validation via [`HybridEngine::validate_consistency`] and
//!   [`HybridEngine::consistency_report`]
//!
//! It intentionally excludes IC canister lifecycle, Candid service plumbing,
//! request shaping, embedding generation, chunking, HTTP, queues, auth, and
//! runtime-specific database handling.
//!
//! # Minimal Flow
//!
//! ```rust
//! use ic_hybrid_engine::{HybridEngine, HybridQueryRequest, IndexedDocument};
//!
//! let mut engine = HybridEngine::open_in_memory()?;
//! engine.migrate()?;
//!
//! engine.insert_document(&IndexedDocument {
//!     title: "middleware auth".to_string(),
//!     snippet: "keyword and vector match".to_string(),
//!     citation: "https://example.com/routing".to_string(),
//!     content: "keyword and vector match".to_string(),
//!     version: Some("15".to_string()),
//!     section: Some("routing".to_string()),
//!     tags: vec!["auth".to_string()],
//!     embedding: vec![0.9, 0.1],
//! })?;
//!
//! let results = engine.hybrid_query(&HybridQueryRequest {
//!     query_text: "middleware".to_string(),
//!     query_embedding: vec![0.9, 0.1],
//!     version: Some("15".to_string()),
//!     top_k: 5,
//!     keyword_candidate_limit: None,
//!     vector_candidate_limit: None,
//!     keyword_weight: None,
//!     vector_weight: None,
//!     scoring_policy: None,
//!     filters: None,
//! })?;
//!
//! assert_eq!(results[0].document.title, "middleware auth");
//! assert!(engine.consistency_report()?.is_consistent);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Migration Policy
//!
//! - current schema is the only supported on-disk layout
//! - legacy `payload_json`-style schemas are treated as disposable and are
//!   recreated from scratch by `migrate()`
//! - re-running `migrate()` on the current schema preserves stored documents and
//!   rebuilds derived search structures only when needed
//!
//! Internal SQLite table details and row encodings are implementation details,
//! not stable public API.
// Where: src/lib.rs
// What: Public entrypoints for the reusable SQLite hybrid retrieval engine.
// Why: Keep ranking and storage logic separate from IC canister runtime wiring.
mod document;
mod query;
mod schema;
mod sqlite_vec;
mod tag_index;
mod types;
mod vector_index;
mod vector_search;

pub use crate::types::{ConsistencyIssue, ConsistencyReport, HybridError, Result};
pub use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridScoreBreakdown, HybridSearchResult,
    IndexedDocument, ScoringPolicy, SearchDocument, VectorSearchResult,
};

use std::path::Path;

use rusqlite::Connection;

pub struct HybridEngine {
    conn: Connection,
}

impl HybridEngine {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        sqlite_vec::register_auto_extension()?;
        let conn = Connection::open(path)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        sqlite_vec::register_auto_extension()?;
        let conn = Connection::open_in_memory()?;
        Ok(Self { conn })
    }

    pub fn migrate(&mut self) -> Result<()> {
        schema::migrate(&mut self.conn)
    }

    pub fn clear_documents(&self) -> Result<()> {
        schema::clear_documents(&self.conn)
    }

    pub fn validate_consistency(&self) -> Result<()> {
        vector_index::validate_consistency(&self.conn)
    }

    pub fn consistency_report(&self) -> Result<ConsistencyReport> {
        vector_index::consistency_report(&self.conn)
    }

    // Where: crates/ic_hybrid_engine/src/lib.rs
    // What: Explicitly fix the sqlite-vec dimension before the first insert.
    // Why: vec0 tables are fixed-dimension, so reconfiguring after inserts would desync stored documents and vectors.
    pub fn configure_vector_dimension(&self, dimension: u32) -> Result<()> {
        vector_index::configure_dimension(
            &self.conn,
            usize::try_from(dimension).unwrap_or(usize::MAX),
        )
    }

    pub fn insert_document(&self, document: &IndexedDocument) -> Result<()> {
        document::insert_indexed_document(&self.conn, document)
    }

    pub fn insert_documents(&mut self, documents: &[IndexedDocument]) -> Result<()> {
        document::insert_indexed_documents(&mut self.conn, documents)
    }

    pub fn search(
        &self,
        query_embedding: &[f32],
        top_k: u32,
        candidate_limit: Option<u32>,
    ) -> Result<Vec<VectorSearchResult>> {
        vector_search::search(&self.conn, query_embedding, top_k, candidate_limit)
    }

    pub fn hybrid_query(&self, request: &HybridQueryRequest) -> Result<Vec<HybridSearchResult>> {
        query::hybrid_query(&self.conn, request)
    }
}
