// Where: crates/ic_hybrid_engine/src/vector_index.rs
// What: sqlite-vec table lifecycle, inserts, and KNN lookups for document embeddings.
// Why: Keep vec0-specific SQL and dimensional invariants out of document/query code.
use rusqlite::{Connection, OptionalExtension, params};

use crate::types::{ConsistencyIssue, ConsistencyReport, HybridError, Result};

const VECTOR_TABLE: &str = "vec_documents";
const VECTOR_DIMENSION_KEY: &str = "vector_dimension";

#[derive(Clone, Copy, Debug)]
pub(crate) struct VectorCandidate {
    pub(crate) id: i64,
    pub(crate) score: f32,
}

pub(crate) fn ensure_dimension(conn: &Connection, dimension: usize) -> Result<()> {
    validate_dimension(dimension, "embedding")?;
    match configured_dimension(conn)? {
        Some(current) if current == dimension => Ok(()),
        Some(current) => Err(HybridError::InvalidVector {
            reason: format!("embedding dimension mismatch: expected {current}, got {dimension}"),
        }),
        None => {
            create_vector_table(conn, dimension)?;
            conn.execute(
                "INSERT INTO engine_config(key, value) VALUES (?1, ?2)",
                params![VECTOR_DIMENSION_KEY, dimension.to_string()],
            )?;
            Ok(())
        }
    }
}

pub(crate) fn configure_dimension(conn: &Connection, dimension: usize) -> Result<()> {
    validate_dimension(dimension, "vector dimension")?;
    if row_count(conn, "documents")? > 0 {
        return Err(HybridError::InvalidVector {
            reason: "cannot reconfigure vector dimension after documents have been inserted"
                .to_string(),
        });
    }
    drop_vector_table(conn)?;
    create_vector_table(conn, dimension)?;
    conn.execute(
        "DELETE FROM engine_config WHERE key = ?1",
        [VECTOR_DIMENSION_KEY],
    )?;
    conn.execute(
        "INSERT INTO engine_config(key, value) VALUES (?1, ?2)",
        params![VECTOR_DIMENSION_KEY, dimension.to_string()],
    )?;
    Ok(())
}

pub(crate) fn clear(conn: &Connection) -> Result<()> {
    drop_vector_table(conn)?;
    if table_exists(conn, "engine_config")? {
        conn.execute(
            "DELETE FROM engine_config WHERE key = ?1",
            [VECTOR_DIMENSION_KEY],
        )?;
    }
    Ok(())
}

pub(crate) fn insert_embedding(
    conn: &Connection,
    document_id: i64,
    embedding: &[f32],
) -> Result<()> {
    ensure_dimension(conn, embedding.len())?;
    let embedding_json = embedding_json(embedding)?;
    conn.execute(
        "INSERT INTO vec_documents(document_id, embedding) VALUES (?1, vec_f32(?2))",
        params![document_id, embedding_json],
    )?;
    Ok(())
}

pub(crate) fn search(
    conn: &Connection,
    query_embedding: &[f32],
    candidate_limit: usize,
) -> Result<Vec<VectorCandidate>> {
    if candidate_limit == 0 {
        return Ok(Vec::new());
    }

    let Some(dimension) = configured_dimension(conn)? else {
        return Ok(Vec::new());
    };
    if query_embedding.len() != dimension {
        return Ok(Vec::new());
    }
    validate_vector_values(query_embedding, "query embedding")?;

    let query_json = embedding_json(query_embedding)?;
    let limit = i64::try_from(candidate_limit).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(
        "SELECT document_id, distance
         FROM vec_documents
         WHERE embedding MATCH ?1
           AND k = ?2",
    )?;
    stmt.query_map(params![query_json, limit], |row| {
        let distance = row.get::<_, f32>(1)?;
        Ok(VectorCandidate {
            id: row.get(0)?,
            score: 1.0 - distance,
        })
    })?
    .collect::<std::result::Result<Vec<_>, _>>()
    .map_err(Into::into)
}

pub(crate) fn configured_dimension(conn: &Connection) -> Result<Option<usize>> {
    raw_configured_dimension(conn)?
        .map(|raw| {
            raw.parse::<usize>()
                .map_err(|_| HybridError::InconsistentState {
                    issue: ConsistencyIssue::InvalidConfiguredDimension { raw },
                })
        })
        .transpose()
}

pub(crate) fn consistency_report(conn: &Connection) -> Result<ConsistencyReport> {
    let document_count = row_count(conn, "documents")?;
    let table_exists = table_exists(conn, VECTOR_TABLE)?;
    let vector_count = if table_exists {
        row_count(conn, VECTOR_TABLE)?
    } else {
        0
    };
    let raw_dimension = raw_configured_dimension(conn)?;
    let configured_dimension = raw_dimension
        .as_deref()
        .map(str::parse::<usize>)
        .transpose()
        .ok()
        .flatten();

    if let Some(raw) = raw_dimension {
        if raw.parse::<usize>().is_err() {
            return Ok(ConsistencyReport {
                document_count,
                vector_count,
                configured_dimension: None,
                vector_table_exists: table_exists,
                is_consistent: false,
                issue: Some(ConsistencyIssue::InvalidConfiguredDimension { raw }),
            });
        }
    }

    if document_count == 0 {
        if configured_dimension.is_none() && !table_exists {
            return Ok(ConsistencyReport {
                document_count,
                vector_count,
                configured_dimension,
                vector_table_exists: table_exists,
                is_consistent: true,
                issue: None,
            });
        }
        if configured_dimension.is_some() && table_exists && vector_count == 0 {
            return Ok(ConsistencyReport {
                document_count,
                vector_count,
                configured_dimension,
                vector_table_exists: table_exists,
                is_consistent: true,
                issue: None,
            });
        }
    }

    let issue = match (configured_dimension, table_exists) {
        (None, false) if document_count > 0 => Some(ConsistencyIssue::MissingVectorIndexState),
        (Some(_), false) => Some(ConsistencyIssue::MissingVectorTable),
        (None, true) => Some(ConsistencyIssue::MissingConfiguredDimension),
        (Some(dimension), true) if document_count > 0 && vector_count == 0 => {
            Some(ConsistencyIssue::UnexpectedEmptyVectorTable {
                configured_dimension: dimension,
            })
        }
        (Some(_), true) if vector_count != document_count => {
            Some(ConsistencyIssue::DocumentVectorCountMismatch {
                document_count,
                vector_count,
            })
        }
        _ => None,
    };

    Ok(ConsistencyReport {
        document_count,
        vector_count,
        configured_dimension,
        vector_table_exists: table_exists,
        is_consistent: issue.is_none(),
        issue,
    })
}

pub(crate) fn validate_consistency(conn: &Connection) -> Result<()> {
    let report = consistency_report(conn)?;
    if let Some(issue) = report.issue {
        Err(HybridError::InconsistentState { issue })
    } else {
        Ok(())
    }
}

pub(crate) fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let exists = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?1 LIMIT 1",
            [table],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    Ok(exists)
}

fn create_vector_table(conn: &Connection, dimension: usize) -> Result<()> {
    let sql = format!(
        "CREATE VIRTUAL TABLE vec_documents USING vec0(
            document_id integer primary key,
            embedding float[{dimension}] distance_metric=cosine
        )"
    );
    conn.execute_batch(&sql)?;
    Ok(())
}

fn drop_vector_table(conn: &Connection) -> Result<()> {
    conn.execute("DROP TABLE IF EXISTS vec_documents", [])?;
    Ok(())
}

fn row_count(conn: &Connection, table: &str) -> Result<i64> {
    let query = format!("SELECT COUNT(*) FROM {table}");
    Ok(conn.query_row(&query, [], |row| row.get::<_, i64>(0))?)
}

fn raw_configured_dimension(conn: &Connection) -> Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM engine_config WHERE key = ?1",
        [VECTOR_DIMENSION_KEY],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(Into::into)
}

fn validate_embedding(dimension: usize, label: &str) -> Result<()> {
    if dimension == 0 {
        return Err(HybridError::InvalidVector {
            reason: format!("{label} must not be empty"),
        });
    }
    Ok(())
}

fn validate_vector_values(values: &[f32], label: &str) -> Result<()> {
    validate_dimension(values.len(), label)?;
    if values.iter().any(|value| !value.is_finite()) {
        return Err(HybridError::InvalidVector {
            reason: format!("{label} must contain only finite values"),
        });
    }
    Ok(())
}

pub(crate) fn validate_document_embedding(values: &[f32]) -> Result<()> {
    validate_vector_values(values, "embedding")
}

fn validate_dimension(dimension: usize, label: &str) -> Result<()> {
    validate_embedding(dimension, label)
}

fn embedding_json(values: &[f32]) -> Result<String> {
    validate_vector_values(values, "embedding")?;
    let mut json = String::from("[");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&value.to_string());
    }
    json.push(']');
    Ok(json)
}
