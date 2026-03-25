// Where: src/document.rs
// What: Document parsing, insertion, and row loading for the hybrid SQLite engine.
// Why: Separate document storage concerns from ranking logic for easier reuse and testing.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::types::{HybridQueryFilters, HybridSqliteError, IndexedDocument, Result};

#[derive(Clone, Debug)]
pub(crate) struct DocumentRow {
    pub(crate) id: i64,
    pub(crate) payload_json: String,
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
    let parsed = ParsedPayload::from_json(&document.payload_json)?;
    let tags_json = serde_json::to_string(&parsed.tags)?;
    conn.execute(
        "INSERT INTO documents (
            payload_json, title, snippet, citation, version, content, section, tags_json,
            search_text_primary, search_text_secondary, embedding_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            document.payload_json,
            parsed.title,
            parsed.snippet,
            parsed.citation,
            parsed.version,
            parsed.content,
            parsed.section,
            tags_json,
            parsed.search_text_primary(),
            parsed.search_text_secondary(),
            serde_json::to_string(&document.embedding)?,
        ],
    )?;
    let row_id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO documents_fts(rowid, primary_text, secondary_text, tags_text)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            row_id,
            parsed.search_text_primary(),
            parsed.search_text_secondary(),
            parsed.tags.join(" "),
        ],
    )?;
    Ok(())
}

pub(crate) fn load_documents(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    ids: Option<&[i64]>,
) -> Result<Vec<DocumentRow>> {
    let tag_filter = primary_tag(filters);
    if let Some(candidate_ids) = ids {
        let mut documents = Vec::new();
        for id in candidate_ids {
            if let Some(document) = load_document(conn, *id)? {
                documents.push(document);
            }
        }
        if !documents.is_empty() {
            return Ok(documents);
        }
    }

    let sql = "SELECT id, payload_json, title, snippet, citation, version, section, tags_json, embedding_json
        FROM documents
        WHERE (?1 IS NULL OR version = ?1)
          AND (?2 IS NULL OR section = ?2)
          AND (?3 IS NULL OR tags_json LIKE '%' || ?3 || '%')";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![version, filters.section.as_deref(), tag_filter], map_document_row)?;
    rows.collect::<std::result::Result<Vec<_>, _>>().map_err(HybridSqliteError::from)
}

pub(crate) fn load_document(conn: &Connection, id: i64) -> Result<Option<DocumentRow>> {
    let sql = "SELECT id, payload_json, title, snippet, citation, version, section, tags_json, embedding_json
        FROM documents WHERE id = ?1";
    conn.query_row(sql, params![id], map_document_row)
        .optional()
        .map_err(HybridSqliteError::from)
}

fn map_document_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRow> {
    let embedding_json = row.get::<_, String>(8)?;
    let embedding = serde_json::from_str::<Vec<f32>>(&embedding_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            embedding_json.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;
    let tags_json = row.get::<_, String>(7)?;
    let tags = serde_json::from_str::<Vec<String>>(&tags_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            tags_json.len(),
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;
    Ok(DocumentRow {
        id: row.get(0)?,
        payload_json: row.get(1)?,
        title: row.get(2)?,
        snippet: row.get(3)?,
        citation: row.get(4)?,
        version: row.get(5)?,
        section: row.get(6)?,
        tags,
        embedding,
        vector_score: 0.0,
    })
}

fn primary_tag(filters: &HybridQueryFilters) -> Option<&str> {
    filters.tags.first().map(String::as_str)
}

struct ParsedPayload {
    title: String,
    snippet: String,
    citation: String,
    version: Option<String>,
    content: String,
    section: Option<String>,
    tags: Vec<String>,
}

impl ParsedPayload {
    fn from_json(payload_json: &str) -> Result<Self> {
        let json = serde_json::from_str::<Value>(payload_json)?;
        Ok(Self {
            title: read_text(&json, &["title"]).unwrap_or_else(|| "Untitled".to_string()),
            snippet: read_text(&json, &["snippet", "text", "content"])
                .unwrap_or_else(|| payload_json.to_string()),
            citation: read_text(&json, &["citation", "url", "source_url"])
                .unwrap_or_else(|| "memory://local".to_string()),
            version: read_text(&json, &["version"]),
            content: read_text(&json, &["content", "snippet", "text"])
                .unwrap_or_else(|| payload_json.to_string()),
            section: read_text(&json, &["section"]),
            tags: read_tags(&json),
        })
    }

    fn search_text_primary(&self) -> String {
        [self.title.as_str(), self.section.as_deref().unwrap_or_default()].join(" ")
    }

    fn search_text_secondary(&self) -> String {
        [self.snippet.as_str(), self.content.as_str()].join(" ")
    }
}

fn read_text(json: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        json.get(*key)
            .and_then(|value| value.as_str())
            .map(ToString::to_string)
    })
}

fn read_tags(json: &Value) -> Vec<String> {
    json.get("tags")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}
