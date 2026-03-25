// Where: src/types.rs
// What: Public request/response types and shared error handling for the hybrid SQLite engine.
// Why: Keep the library wire-free and reusable outside canister boundaries.
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, HybridSqliteError>;

#[derive(Debug, Error)]
pub enum HybridSqliteError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HybridQueryFilters {
    pub section: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HybridQueryRequest {
    pub query_text: String,
    pub query_embedding: Vec<f32>,
    pub version: Option<String>,
    pub top_k: u32,
    pub candidate_limit: Option<u32>,
    pub keyword_weight: Option<f32>,
    pub vector_weight: Option<f32>,
    pub filters: Option<HybridQueryFilters>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HybridSearchResult {
    pub title: String,
    pub snippet: String,
    pub citation: String,
    pub version: Option<String>,
    pub score: f32,
    pub keyword_score: Option<f32>,
    pub vector_score: Option<f32>,
    pub section: Option<String>,
    pub tags: Option<Vec<String>>,
    pub match_reasons: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct IndexedDocument {
    pub payload_json: String,
    pub embedding: Vec<f32>,
}
