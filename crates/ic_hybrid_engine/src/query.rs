// Where: src/query.rs
// What: Ranking and query execution for vector search and weighted hybrid retrieval.
// Why: Keep scoring logic isolated from schema and document parsing concerns.
use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params_from_iter, types::Value};

use crate::{
    document::{DocumentRow, load_documents_by_ids},
    tag_index::{append_tag_filter, matching_document_ids, normalized_tags},
    types::Result,
};
use ic_hybrid_types::{HybridQueryFilters, HybridQueryRequest, HybridSearchResult};

const KEYWORD_OVERFLOW: usize = 8;
const VECTOR_OVERFLOW: usize = 8;
const DEFAULT_KEYWORD_WEIGHT: f32 = 0.65;
const DEFAULT_VECTOR_WEIGHT: f32 = 0.35;
const RECIPROCAL_RANK_K: f32 = 8.0;

pub(crate) fn hybrid_query(
    conn: &Connection,
    request: &HybridQueryRequest,
) -> Result<Vec<HybridSearchResult>> {
    let version = request.version.as_deref();
    let filters = request.filters.clone().unwrap_or_default();
    let limit = candidate_limit(request);
    let keyword_candidates =
        keyword_candidates(conn, &request.query_text, version, &filters, limit)?;
    let tag_ids = matching_tag_ids(conn, version, &filters)?;
    let candidate_ids = candidate_ids(
        conn,
        version,
        &filters,
        limit,
        &keyword_candidates,
        tag_ids.as_deref(),
    )?;
    // Candidate generation already applies version/section/tag filters.
    // The final load should only materialize those ranked ids in the same order.
    let mut documents = load_documents_by_ids(conn, &candidate_ids)?;
    if documents.is_empty() {
        return Ok(Vec::new());
    }

    let keyword_scores = keyword_score_map(&keyword_candidates);
    let (keyword_weight, vector_weight) =
        normalized_weights(request.keyword_weight, request.vector_weight);
    score_documents_by_vector(&mut documents, &request.query_embedding);

    let mut ranked = documents
        .into_iter()
        .map(|document| {
            map_result(
                document,
                &filters,
                &keyword_scores,
                keyword_weight,
                vector_weight,
            )
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.score.total_cmp(&left.score));
    ranked.truncate(request.top_k.max(1) as usize);
    Ok(ranked)
}

fn map_result(
    document: DocumentRow,
    filters: &HybridQueryFilters,
    keyword_scores: &HashMap<i64, f32>,
    keyword_weight: f32,
    vector_weight: f32,
) -> HybridSearchResult {
    let keyword_score = keyword_scores.get(&document.id).copied().unwrap_or(0.0);
    let score = keyword_weight * keyword_score + vector_weight * document.vector_score;
    HybridSearchResult {
        title: document.title,
        snippet: document.snippet,
        citation: document.citation,
        version: document.version,
        score,
        keyword_score: Some(keyword_score),
        vector_score: Some(document.vector_score),
        section: document.section,
        tags: Some(document.tags.clone()),
        match_reasons: Some(match_reasons(
            &document.tags,
            filters,
            keyword_score,
            document.vector_score,
        )),
    }
}

fn candidate_limit(request: &HybridQueryRequest) -> usize {
    request
        .candidate_limit
        .unwrap_or((request.top_k.max(1) as usize * KEYWORD_OVERFLOW.max(VECTOR_OVERFLOW)) as u32)
        as usize
}

fn candidate_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    limit: usize,
    keyword_candidates: &[(i64, f32)],
    tag_ids: Option<&[i64]>,
) -> Result<Vec<i64>> {
    let mut ids = BTreeSet::new();
    for (id, _) in keyword_candidates {
        if ids.len() >= limit {
            break;
        }
        ids.insert(*id);
    }
    for id in fallback_candidate_ids(conn, version, filters, limit, tag_ids)? {
        if ids.len() >= limit {
            break;
        }
        ids.insert(id);
    }
    Ok(ids.into_iter().collect())
}

fn keyword_candidates(
    conn: &Connection,
    query_text: &str,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    limit: usize,
) -> Result<Vec<(i64, f32)>> {
    let normalized = normalize_query_text(query_text);
    if normalized.is_empty() {
        return Ok(Vec::new());
    }
    let normalized_tags = normalized_tags(&filters.tags);

    let mut sql = String::from(
        "SELECT d.id
        FROM documents_fts f
        JOIN documents d ON d.id = f.rowid
        WHERE documents_fts MATCH ?",
    );
    let mut values = vec![Value::from(normalized)];
    append_optional_text_filter(&mut sql, &mut values, "d.version", version);
    append_optional_text_filter(
        &mut sql,
        &mut values,
        "d.section",
        filters.section.as_deref(),
    );
    append_tag_filter(&mut sql, &mut values, "d.id", &normalized_tags);
    sql.push_str("\n        ORDER BY bm25(documents_fts, 6.0, 1.0, 3.0)\n        LIMIT ?");
    values.push(Value::from(i64::try_from(limit).unwrap_or(i64::MAX)));
    let mut stmt = conn.prepare(&sql)?;
    let ids = stmt
        .query_map(params_from_iter(values.iter()), |row| row.get::<_, i64>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(ids
        .into_iter()
        .enumerate()
        .map(|(rank, id)| (id, reciprocal_rank(rank)))
        .collect())
}

fn fallback_candidate_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    limit: usize,
    tag_ids: Option<&[i64]>,
) -> Result<Vec<i64>> {
    if let Some(ids) = tag_ids {
        return Ok(ids.iter().copied().take(limit).collect());
    }

    let mut sql = String::from(
        "SELECT id
        FROM documents
        WHERE 1 = 1",
    );
    let mut values = Vec::new();
    append_optional_text_filter(&mut sql, &mut values, "version", version);
    append_optional_text_filter(&mut sql, &mut values, "section", filters.section.as_deref());
    sql.push_str("\n        ORDER BY id\n        LIMIT ?");
    values.push(Value::from(i64::try_from(limit).unwrap_or(i64::MAX)));
    let mut stmt = conn.prepare(&sql)?;
    stmt.query_map(params_from_iter(values.iter()), |row| row.get::<_, i64>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

fn keyword_score_map(keyword_candidates: &[(i64, f32)]) -> HashMap<i64, f32> {
    keyword_candidates.iter().copied().collect()
}

fn matching_tag_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
) -> Result<Option<Vec<i64>>> {
    let normalized = normalized_tags(&filters.tags);
    matching_document_ids(conn, version, filters.section.as_deref(), &normalized)
}

fn score_documents_by_vector(documents: &mut [DocumentRow], query_embedding: &[f32]) {
    for document in documents {
        document.vector_score = cosine_similarity(query_embedding, &document.embedding);
    }
}

fn normalized_weights(keyword_weight: Option<f32>, vector_weight: Option<f32>) -> (f32, f32) {
    let keyword = keyword_weight.unwrap_or(DEFAULT_KEYWORD_WEIGHT).max(0.0);
    let vector = vector_weight.unwrap_or(DEFAULT_VECTOR_WEIGHT).max(0.0);
    let sum = keyword + vector;
    if sum <= 0.0 {
        (DEFAULT_KEYWORD_WEIGHT, DEFAULT_VECTOR_WEIGHT)
    } else {
        (keyword / sum, vector / sum)
    }
}

fn match_reasons(
    tags: &[String],
    filters: &HybridQueryFilters,
    keyword_score: f32,
    vector_score: f32,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if keyword_score > 0.0 {
        reasons.push("keyword:candidate".to_string());
    }
    if vector_score > 0.0 {
        reasons.push("vector:candidate".to_string());
    }
    if filters.section.is_some() {
        reasons.push("filter:section".to_string());
    }
    for tag in normalized_tags(&filters.tags) {
        if tags
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(&tag))
        {
            reasons.push(format!("filter:tag:{tag}"));
        }
    }
    reasons
}

fn reciprocal_rank(rank: usize) -> f32 {
    1.0 / (RECIPROCAL_RANK_K + rank as f32 + 1.0)
}

fn cosine_similarity(left: &[f32], right: &[f32]) -> f32 {
    if left.is_empty() || right.is_empty() || left.len() != right.len() {
        return 0.0;
    }
    let dot = left.iter().zip(right).map(|(l, r)| l * r).sum::<f32>();
    let left_norm = left.iter().map(|value| value * value).sum::<f32>().sqrt();
    let right_norm = right.iter().map(|value| value * value).sum::<f32>().sqrt();
    if left_norm == 0.0 || right_norm == 0.0 {
        0.0
    } else {
        dot / (left_norm * right_norm)
    }
}

fn normalize_query_text(query_text: &str) -> String {
    query_text
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == ' ' || ch == '.' || ch == '#' || ch == '-' {
                ch
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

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
