// Where: src/document.rs
// What: Document validation, insertion, and row loading for the hybrid SQLite engine.
// Why: Keep storage concerns typed, and keep tag row storage internal to this crate.
use std::collections::HashMap;

use rusqlite::{Connection, params, params_from_iter, types::Value};

use crate::tag_index::normalized_tags;
use crate::types::{HybridSqliteError, Result};
use ic_hybrid_types::{HybridQueryFilters, IndexedDocument, VectorSearchResult};

// This separator is an internal storage detail for the row-level tag copy.
// Public callers should only rely on typed tags in search results.
const TAG_SEPARATOR: char = '\u{1f}';

#[derive(Clone, Debug)]
pub(crate) struct DocumentRow {
    pub(crate) id: i64,
    pub(crate) title: String,
    pub(crate) snippet: String,
    pub(crate) citation: String,
    pub(crate) version: Option<String>,
    pub(crate) section: Option<String>,
    pub(crate) tags: Vec<String>,
    pub(crate) embedding: Vec<f32>,
    pub(crate) vector_score: f32,
}

pub(crate) fn insert_indexed_document(conn: &Connection, document: &IndexedDocument) -> Result<()> {
    validate_document(document)?;
    let normalized_tags = normalized_tags(&document.tags);
    let tags_storage = encode_tags(&normalized_tags);
    let embedding_blob = encode_embedding(&document.embedding);
    let primary_text = search_text_primary(document);
    let secondary_text = search_text_secondary(document);

    conn.execute(
        "INSERT INTO documents (
            title, snippet, citation, version, content, section, tags_text,
            search_text_primary, search_text_secondary, embedding_blob
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            document.title,
            document.snippet,
            document.citation,
            document.version,
            document.content,
            document.section,
            tags_storage,
            primary_text,
            secondary_text,
            embedding_blob,
        ],
    )?;
    let row_id = conn.last_insert_rowid();
    insert_document_tags(conn, row_id, &normalized_tags)?;
    conn.execute(
        "INSERT INTO documents_fts(rowid, primary_text, secondary_text, tags_text)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            row_id,
            primary_text,
            secondary_text,
            normalized_tags.join(" ")
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_indexed_documents(
    conn: &mut Connection,
    documents: &[IndexedDocument],
) -> Result<()> {
    let tx = conn.transaction()?;
    for document in documents {
        insert_indexed_document(&tx, document)?;
    }
    tx.commit()?;
    Ok(())
}

// Where: src/document.rs
// What: Load the final ranked document set by explicit candidate ids.
// Why: Search paths should finish with id-based reads so ranking and filtering stay separate.
pub(crate) fn load_documents_by_ids(
    conn: &Connection,
    candidate_ids: &[i64],
) -> Result<Vec<DocumentRow>> {
    if candidate_ids.is_empty() {
        return Ok(Vec::new());
    }

    let placeholders = (0..candidate_ids.len())
        .map(|_| "?")
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT id, title, snippet, citation, version, section, tags_text, embedding_blob
         FROM documents
         WHERE id IN ({placeholders})"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        rusqlite::params_from_iter(candidate_ids.iter()),
        map_document_row,
    )?;
    let documents = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    let mut by_id = documents
        .into_iter()
        .map(|document| (document.id, document))
        .collect::<HashMap<_, _>>();

    let mut ordered = Vec::with_capacity(candidate_ids.len());
    for id in candidate_ids {
        if let Some(document) = by_id.remove(id) {
            ordered.push(document);
        }
    }
    Ok(ordered)
}

// Where: src/document.rs
// What: Load documents by optional retrieval filters without assuming a ranked candidate set.
// Why: Keep the slower reusable filter path available without mixing it into the hot id-based path.
#[allow(dead_code)]
pub(crate) fn load_documents_by_filters(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
) -> Result<Vec<DocumentRow>> {
    let mut sql = String::from(
        "SELECT id, title, snippet, citation, version, section, tags_text, embedding_blob
         FROM documents
         WHERE 1 = 1",
    );
    let mut values = Vec::new();
    append_optional_text_filter(&mut sql, &mut values, "version", version);
    append_optional_text_filter(&mut sql, &mut values, "section", filters.section.as_deref());

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), map_document_row)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(HybridSqliteError::from)
}

pub(crate) fn map_vector_search_result(document: DocumentRow) -> VectorSearchResult {
    VectorSearchResult {
        score: document.vector_score,
        title: document.title,
        snippet: document.snippet,
        citation: document.citation,
        version: document.version,
        section: document.section,
        tags: document.tags,
    }
}

fn map_document_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRow> {
    let embedding_blob = row.get::<_, Vec<u8>>(7)?;
    let embedding = decode_embedding_blob(&embedding_blob).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            embedding_blob.len(),
            rusqlite::types::Type::Blob,
            Box::new(error),
        )
    })?;
    let tags_storage = row.get::<_, String>(6)?;
    let tags = decode_tags(&tags_storage).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            tags_storage.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;

    Ok(DocumentRow {
        id: row.get(0)?,
        title: row.get(1)?,
        snippet: row.get(2)?,
        citation: row.get(3)?,
        version: row.get(4)?,
        section: row.get(5)?,
        tags,
        embedding,
        vector_score: 0.0,
    })
}

#[allow(dead_code)]
fn append_optional_text_filter(
    sql: &mut String,
    values: &mut Vec<Value>,
    column: &str,
    value: Option<&str>,
) {
    if let Some(value) = value {
        sql.push_str("\n          AND ");
        sql.push_str(column);
        sql.push_str(" = ?");
        values.push(Value::from(value.to_string()));
    }
}

fn validate_document(document: &IndexedDocument) -> Result<()> {
    for (field, value) in [
        ("title", document.title.trim()),
        ("snippet", document.snippet.trim()),
        ("citation", document.citation.trim()),
        ("content", document.content.trim()),
    ] {
        if value.is_empty() {
            return Err(HybridSqliteError::InvalidDocument {
                reason: format!("{field} must not be empty"),
            });
        }
    }
    Ok(())
}

fn search_text_primary(document: &IndexedDocument) -> String {
    [
        document.title.as_str(),
        document.section.as_deref().unwrap_or_default(),
    ]
    .join(" ")
}

fn search_text_secondary(document: &IndexedDocument) -> String {
    [document.snippet.as_str(), document.content.as_str()].join(" ")
}

fn encode_tags(tags: &[String]) -> String {
    tags.join(&TAG_SEPARATOR.to_string())
}

fn decode_tags(tags_storage: &str) -> Result<Vec<String>> {
    if tags_storage.is_empty() {
        return Ok(Vec::new());
    }
    Ok(tags_storage
        .split(TAG_SEPARATOR)
        .filter(|tag| !tag.is_empty())
        .map(ToString::to_string)
        .collect())
}

fn encode_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(embedding.len() * std::mem::size_of::<f32>());
    for value in embedding {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub(crate) fn decode_embedding_blob(bytes: &[u8]) -> Result<Vec<f32>> {
    if bytes.len() % std::mem::size_of::<f32>() != 0 {
        return Err(HybridSqliteError::InvalidEmbeddingBlob {
            reason: format!("byte length {} is not divisible by 4", bytes.len()),
        });
    }

    let mut embedding = Vec::with_capacity(bytes.len() / std::mem::size_of::<f32>());
    for chunk in bytes.chunks_exact(std::mem::size_of::<f32>()) {
        let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !value.is_finite() {
            return Err(HybridSqliteError::InvalidEmbeddingBlob {
                reason: "embedding contains non-finite value".to_string(),
            });
        }
        embedding.push(value);
    }
    Ok(embedding)
}

fn insert_document_tags(conn: &Connection, document_id: i64, tags: &[String]) -> Result<()> {
    for tag in tags {
        conn.execute(
            "INSERT INTO document_tags(document_id, tag) VALUES (?1, ?2)",
            params![document_id, tag],
        )?;
    }
    Ok(())
}
