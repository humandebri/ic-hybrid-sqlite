// Where: crates/ic_hybrid_sqlite/src/section_index.rs
// What: Section table management and section-candidate narrowing for the canister runtime.
// Why: The canister owns section metadata while the engine stays focused on document retrieval.
use std::collections::HashMap;

use ic_hybrid_types::{HybridQueryFilters, HybridQueryRequest, SectionIndexRecord};

use crate::{
    retrieval_policy::{
        RetrievalPolicy, cosine_similarity, normalize_query_text, reciprocal_rank_from_rank,
    },
    sqlite_runtime::{Connection, rusqlite},
};

const SECTIONS_MIGRATION: &str = include_str!("../migrations/002_sections.sql");

pub fn run_section_migrations(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(SECTIONS_MIGRATION)
        .map_err(|error| error.to_string())
}

pub fn clear_sections(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM sections", [])
        .map_err(|error| error.to_string())?;
    conn.execute("DELETE FROM sections_fts", [])
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn insert_section_record(conn: &Connection, record: &SectionIndexRecord) -> Result<(), String> {
    let scope_key = section_scope_key(&record.section_id, record.version.as_deref());
    conn.execute(
        "INSERT INTO sections (scope_key, section_id, title, summary, version, embedding_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(scope_key) DO UPDATE SET
            title = excluded.title,
            summary = excluded.summary,
            version = excluded.version,
            embedding_json = excluded.embedding_json",
        rusqlite::params![
            scope_key,
            record.section_id,
            record.title,
            record.summary,
            record.version,
            serde_json::to_string(&record.embedding).map_err(|error| error.to_string())?,
        ],
    )
    .map_err(|error| error.to_string())?;
    let row_id = conn
        .query_row(
            "SELECT id FROM sections WHERE scope_key = ?1",
            rusqlite::params![section_scope_key(
                &record.section_id,
                record.version.as_deref()
            )],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|error| error.to_string())?;
    conn.execute(
        "DELETE FROM sections_fts WHERE rowid = ?1",
        rusqlite::params![row_id],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO sections_fts(rowid, title, summary) VALUES (?1, ?2, ?3)",
        rusqlite::params![row_id, record.title, record.summary],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn resolve_section_candidates(
    conn: &Connection,
    request: &HybridQueryRequest,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    policy: &RetrievalPolicy,
) -> Result<Vec<String>, String> {
    if let Some(section) = filters.section.clone() {
        return Ok(vec![section]);
    }
    let sections = load_sections(conn, version)?;
    if sections.is_empty() {
        return Ok(Vec::new());
    }

    let limit = section_limit(request, policy);
    let keyword_ids = keyword_section_ids(conn, &request.query_text, version, limit)?;
    let vector_ids = vector_section_ids(&sections, &request.query_embedding, limit);
    let keyword_ranks = rank_map_string(&keyword_ids);
    let vector_ranks = rank_map_string(&vector_ids);

    let mut ranked = sections
        .into_iter()
        .map(|section| {
            let keyword_score = keyword_ranks
                .get(&section.section_id)
                .copied()
                .map(reciprocal_rank_from_rank)
                .unwrap_or(0.0);
            let vector_score = vector_ranks
                .get(&section.section_id)
                .copied()
                .map(reciprocal_rank_from_rank)
                .unwrap_or(0.0);
            let score = keyword_score * policy.keyword_weight
                + vector_score * policy.vector_weight
                + policy.section_id_boost(&section.section_id);
            (section.section_id, score)
        })
        .filter(|(_, score)| *score > 0.0)
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
    ranked.truncate(limit);
    Ok(ranked
        .into_iter()
        .map(|(section_id, _)| section_id)
        .collect())
}

fn load_sections(conn: &Connection, version: Option<&str>) -> Result<Vec<SectionRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT section_id, embedding_json
             FROM sections
             WHERE (?1 IS NULL OR version = ?1)",
        )
        .map_err(|error| error.to_string())?;
    stmt.query_map(rusqlite::params![version], |row| {
        let embedding_json = row.get::<_, String>(1)?;
        let embedding = serde_json::from_str::<Vec<f32>>(&embedding_json).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                embedding_json.len(),
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        Ok(SectionRow {
            section_id: row.get(0)?,
            embedding,
        })
    })
    .map_err(|error| error.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|error| error.to_string())
}

fn keyword_section_ids(
    conn: &Connection,
    query_text: &str,
    version: Option<&str>,
    limit: usize,
) -> Result<Vec<String>, String> {
    let normalized = normalize_query_text(query_text);
    if normalized.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT s.section_id
             FROM sections_fts f
             JOIN sections s ON s.id = f.rowid
             WHERE sections_fts MATCH ?1
               AND (?2 IS NULL OR s.version = ?2)
             ORDER BY bm25(sections_fts, 4.0, 1.0)
             LIMIT ?3",
        )
        .map_err(|error| error.to_string())?;
    stmt.query_map(
        rusqlite::params![normalized, version, limit as i64],
        |row| row.get::<_, String>(0),
    )
    .map_err(|error| error.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|error| error.to_string())
}

fn vector_section_ids(
    sections: &[SectionRow],
    query_embedding: &[f32],
    limit: usize,
) -> Vec<String> {
    let mut ranked = sections
        .iter()
        .map(|section| {
            (
                section.section_id.clone(),
                cosine_similarity(query_embedding, &section.embedding),
            )
        })
        .filter(|(_, score)| *score > 0.0)
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
    ranked.truncate(limit);
    ranked
        .into_iter()
        .map(|(section_id, _)| section_id)
        .collect()
}

fn section_limit(request: &HybridQueryRequest, policy: &RetrievalPolicy) -> usize {
    let derived = (request.top_k.max(1) as usize * policy.section_overflow)
        .max(policy.min_section_candidates);
    policy
        .max_section_candidates
        .map(|limit| derived.min(limit))
        .unwrap_or(derived)
}

fn rank_map_string(ids: &[String]) -> HashMap<String, usize> {
    ids.iter()
        .cloned()
        .enumerate()
        .map(|(rank, id)| (id, rank))
        .collect()
}

fn section_scope_key(section_id: &str, version: Option<&str>) -> String {
    format!("{}::{section_id}", version.unwrap_or_default())
}

struct SectionRow {
    section_id: String,
    embedding: Vec<f32>,
}
