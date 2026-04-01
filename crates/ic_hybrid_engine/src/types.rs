// Where: src/types.rs
// What: Shared error handling for the hybrid SQLite engine.
// Why: Retrieval request and result types live in the dedicated ic_hybrid_types crate.
use std::{error::Error, fmt};

pub type Result<T> = std::result::Result<T, HybridError>;

#[derive(Debug)]
pub enum HybridError {
    Sqlite(rusqlite::Error),
    SqliteVec { reason: String },
    InvalidDocument { reason: String },
    InvalidVector { reason: String },
    InconsistentState { reason: String },
    BatchInsert { index: usize, reason: String },
}

impl fmt::Display for HybridError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(formatter, "sqlite error: {error}"),
            Self::SqliteVec { reason } => write!(formatter, "sqlite-vec error: {reason}"),
            Self::InvalidDocument { reason } => write!(formatter, "invalid document: {reason}"),
            Self::InvalidVector { reason } => write!(formatter, "invalid vector: {reason}"),
            Self::InconsistentState { reason } => write!(formatter, "inconsistent state: {reason}"),
            Self::BatchInsert { index, reason } => {
                write!(
                    formatter,
                    "batch insert failed at document index {index}: {reason}"
                )
            }
        }
    }
}

impl Error for HybridError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::SqliteVec { .. }
            | Self::InvalidDocument { .. }
            | Self::InvalidVector { .. }
            | Self::InconsistentState { .. }
            | Self::BatchInsert { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for HybridError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}
