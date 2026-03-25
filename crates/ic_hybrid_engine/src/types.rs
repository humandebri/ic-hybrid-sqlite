// Where: src/types.rs
// What: Shared error handling for the hybrid SQLite engine.
// Why: Retrieval request and result types live in the dedicated ic_hybrid_types crate.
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
