// Where: src/types.rs
// What: Shared error handling for the hybrid SQLite engine.
// Why: Retrieval request and result types live in the dedicated ic_hybrid_types crate.
use std::{error::Error, fmt};

pub type Result<T> = std::result::Result<T, HybridError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsistencyIssue {
    MissingVectorIndexState,
    MissingVectorTable,
    MissingConfiguredDimension,
    InvalidConfiguredDimension {
        raw: String,
    },
    DocumentVectorCountMismatch {
        document_count: i64,
        vector_count: i64,
    },
    UnexpectedEmptyVectorTable {
        configured_dimension: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsistencyReport {
    pub document_count: i64,
    pub vector_count: i64,
    pub configured_dimension: Option<usize>,
    pub vector_table_exists: bool,
    pub is_consistent: bool,
    pub issue: Option<ConsistencyIssue>,
}

#[derive(Debug)]
pub enum HybridError {
    Sqlite(rusqlite::Error),
    SqliteVec {
        reason: String,
    },
    InvalidDocument {
        reason: String,
    },
    InvalidVector {
        reason: String,
    },
    InconsistentState {
        issue: ConsistencyIssue,
    },
    BatchInsert {
        index: usize,
        source: Box<HybridError>,
    },
}

impl fmt::Display for HybridError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(formatter, "sqlite error: {error}"),
            Self::SqliteVec { reason } => write!(formatter, "sqlite-vec error: {reason}"),
            Self::InvalidDocument { reason } => write!(formatter, "invalid document: {reason}"),
            Self::InvalidVector { reason } => write!(formatter, "invalid vector: {reason}"),
            Self::InconsistentState { issue } => {
                write!(formatter, "inconsistent state: {}", display_issue(issue))
            }
            Self::BatchInsert { index, source } => {
                write!(
                    formatter,
                    "batch insert failed at document index {index}: {source}"
                )
            }
        }
    }
}

impl Error for HybridError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::BatchInsert { source, .. } => Some(source),
            Self::SqliteVec { .. }
            | Self::InvalidDocument { .. }
            | Self::InvalidVector { .. }
            | Self::InconsistentState { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for HybridError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

fn display_issue(issue: &ConsistencyIssue) -> String {
    match issue {
        ConsistencyIssue::MissingVectorIndexState => {
            "documents exist but both vec_documents and the configured vector dimension are missing"
                .to_string()
        }
        ConsistencyIssue::MissingVectorTable => {
            "vector dimension is configured but vec_documents is missing".to_string()
        }
        ConsistencyIssue::MissingConfiguredDimension => {
            "vec_documents exists without a configured vector dimension".to_string()
        }
        ConsistencyIssue::InvalidConfiguredDimension { raw } => {
            format!("invalid vector dimension config `{raw}`")
        }
        ConsistencyIssue::DocumentVectorCountMismatch {
            document_count,
            vector_count,
        } => {
            format!(
                "documents and vec_documents are out of sync: {document_count} documents vs {vector_count} vectors"
            )
        }
        ConsistencyIssue::UnexpectedEmptyVectorTable {
            configured_dimension,
        } => {
            format!(
                "vec_documents is empty while documents exist for configured dimension {configured_dimension}"
            )
        }
    }
}
