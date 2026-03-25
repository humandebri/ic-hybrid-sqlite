// Where: src/types.rs
// What: Public request/response types and shared error handling for the hybrid SQLite engine.
// Why: Keep the library wire-free and reusable outside canister boundaries.
use std::{error::Error, fmt};

pub type Result<T> = std::result::Result<T, HybridSqliteError>;

#[derive(Debug)]
pub enum HybridSqliteError {
    Sqlite(rusqlite::Error),
    InvalidDocument { reason: String },
    InvalidEmbeddingBlob { reason: String },
}

impl fmt::Display for HybridSqliteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(formatter, "sqlite error: {error}"),
            Self::InvalidDocument { reason } => write!(formatter, "invalid document: {reason}"),
            Self::InvalidEmbeddingBlob { reason } => {
                write!(formatter, "invalid embedding blob: {reason}")
            }
        }
    }
}

impl Error for HybridSqliteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::InvalidDocument { .. } | Self::InvalidEmbeddingBlob { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for HybridSqliteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HybridQueryFilters {
    pub section: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct IndexedDocument {
    pub title: String,
    pub snippet: String,
    pub citation: String,
    pub content: String,
    pub version: Option<String>,
    pub section: Option<String>,
    pub tags: Vec<String>,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VectorSearchResult {
    pub score: f32,
    pub title: String,
    pub snippet: String,
    pub citation: String,
    pub version: Option<String>,
    pub section: Option<String>,
    pub tags: Vec<String>,
}
