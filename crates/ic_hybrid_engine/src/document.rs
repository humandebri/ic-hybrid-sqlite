// Where: src/document.rs
// What: Document validation, insertion, filtering, and row loading for the hybrid engine.
// Why: Keep text storage concerns typed while the vector index lives in sqlite-vec.
use std::collections::HashMap;

use rusqlite::{Connection, params, params_from_iter, types::Value};

use crate::{
    tag_index::normalized_tags,
    types::{HybridError, Result},
    vector_index,
};
use ic_hybrid_types::{HybridQueryFilters, IndexedDocument, SearchDocument, VectorSearchResult};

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
}

pub(crate) fn insert_indexed_document(conn: &Connection, document: &IndexedDocument) -> Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    match insert_indexed_document_in_tx(conn, document) {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

pub(crate) fn insert_indexed_documents(
    conn: &mut Connection,
    documents: &[IndexedDocument],
) -> Result<()> {
    let tx = conn.transaction()?;
    for (index, document) in documents.iter().enumerate() {
        insert_indexed_document_in_tx(&tx, document).map_err(|error| HybridError::BatchInsert {
            index,
            reason: error.to_string(),
        })?;
    }
    tx.commit()?;
    Ok(())
}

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
        "SELECT id, title, snippet, citation, version, section, tags_text
         FROM documents
         WHERE id IN ({placeholders})"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(candidate_ids.iter()), map_document_row)?;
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

pub(crate) fn document_matches_filters(
    document: &DocumentRow,
    version: Option<&str>,
    filters: &HybridQueryFilters,
) -> bool {
    if let Some(expected_version) = version {
        if document.version.as_deref() != Some(expected_version) {
            return false;
        }
    }
    if let Some(expected_section) = filters.section.as_deref() {
        if document.section.as_deref() != Some(expected_section) {
            return false;
        }
    }

    let normalized_filter_tags = normalized_tags(&filters.tags);
    normalized_filter_tags.iter().all(|tag| {
        document
            .tags
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(tag))
    })
}

pub(crate) fn map_vector_search_result(document: DocumentRow, score: f32) -> VectorSearchResult {
    VectorSearchResult {
        document: map_search_document(document),
        score,
    }
}

pub(crate) fn map_search_document(document: DocumentRow) -> SearchDocument {
    SearchDocument {
        title: document.title,
        snippet: document.snippet,
        citation: document.citation,
        version: document.version,
        section: document.section,
        tags: document.tags,
    }
}

fn insert_indexed_document_in_tx(conn: &Connection, document: &IndexedDocument) -> Result<()> {
    validate_document(document)?;
    let normalized_tags = normalized_tags(&document.tags);
    let tags_storage = encode_tags(&normalized_tags);
    let primary_text = search_text_primary(document);
    let secondary_text = search_text_secondary(document);

    conn.execute(
        "INSERT INTO documents (
            title, snippet, citation, version, content, section, tags_text,
            search_text_primary, search_text_secondary
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
    vector_index::insert_embedding(conn, row_id, &document.embedding)?;
    Ok(())
}

fn map_document_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRow> {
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
    })
}

#[allow(dead_code)]
pub(crate) fn append_optional_text_filter(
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
            return Err(HybridError::InvalidDocument {
                reason: format!("{field} must not be empty"),
            });
        }
    }
    vector_index::validate_document_embedding(&document.embedding)?;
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

fn insert_document_tags(conn: &Connection, document_id: i64, tags: &[String]) -> Result<()> {
    for tag in tags {
        conn.execute(
            "INSERT INTO document_tags(document_id, tag) VALUES (?1, ?2)",
            params![document_id, tag],
        )?;
    }
    Ok(())
}
