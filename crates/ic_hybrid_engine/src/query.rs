// Where: src/query.rs
// What: Ranking and query execution for weighted keyword + sqlite-vec hybrid retrieval.
// Why: Keep score fusion isolated from storage, vec0 lifecycle, and runtime wiring.
use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params_from_iter, types::Value};

use crate::{
    document::{DocumentRow, append_optional_text_filter, document_matches_filters, load_documents_by_ids},
    tag_index::{append_tag_filter, matching_document_ids, normalized_tags},
    types::Result,
    vector_index,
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
    let top_k = normalized_top_k(request);
    let keyword_limit = keyword_candidate_limit(request);
    let vector_limit = vector_candidate_limit(request);
    let fallback_limit = fallback_candidate_limit(top_k, keyword_limit, vector_limit);
    let keyword_candidates =
        keyword_candidates(conn, &request.query_text, version, &filters, keyword_limit)?;
    let vector_candidates = vector_index::search(conn, &request.query_embedding, vector_limit)?;
    let tag_ids = matching_tag_ids(conn, version, &filters)?;
    let candidate_ids = candidate_ids(
        conn,
        version,
        &filters,
        &keyword_candidates,
        &vector_candidates,
        fallback_limit,
        tag_ids.as_deref(),
    )?;

    let documents = load_documents_by_ids(conn, &candidate_ids)?
        .into_iter()
        .filter(|document| document_matches_filters(document, version, &filters))
        .collect::<Vec<_>>();
    if documents.is_empty() {
        return Ok(Vec::new());
    }

    let keyword_scores = keyword_score_map(&keyword_candidates);
    let vector_scores = vector_score_map(&vector_candidates);
    let (keyword_weight, vector_weight) =
        normalized_weights(request.keyword_weight, request.vector_weight);

    let mut ranked = documents
        .into_iter()
        .map(|document| {
            map_result(
                document,
                &filters,
                &keyword_scores,
                &vector_scores,
                keyword_weight,
                vector_weight,
            )
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.score.total_cmp(&left.score));
    ranked.truncate(top_k);
    Ok(ranked)
}

fn map_result(
    document: DocumentRow,
    filters: &HybridQueryFilters,
    keyword_scores: &HashMap<i64, f32>,
    vector_scores: &HashMap<i64, f32>,
    keyword_weight: f32,
    vector_weight: f32,
) -> HybridSearchResult {
    let keyword_score = keyword_scores.get(&document.id).copied().unwrap_or(0.0);
    let vector_score = vector_scores.get(&document.id).copied().unwrap_or(0.0);
    let score = keyword_weight * keyword_score + vector_weight * vector_score;
    HybridSearchResult {
        title: document.title,
        snippet: document.snippet,
        citation: document.citation,
        version: document.version,
        score,
        keyword_score: Some(keyword_score),
        vector_score: Some(vector_score),
        section: document.section,
        tags: Some(document.tags.clone()),
        match_reasons: Some(match_reasons(&document.tags, filters, keyword_score, vector_score)),
    }
}

fn keyword_candidate_limit(request: &HybridQueryRequest) -> usize {
    usize::try_from(
        request.keyword_candidate_limit.unwrap_or(
            u32::try_from(
                usize::try_from(request.top_k.max(1)).unwrap_or(usize::MAX) * KEYWORD_OVERFLOW,
            )
            .unwrap_or(u32::MAX),
        ),
    )
    .unwrap_or(usize::MAX)
}

fn vector_candidate_limit(request: &HybridQueryRequest) -> usize {
    usize::try_from(
        request.vector_candidate_limit.unwrap_or(
            u32::try_from(
                usize::try_from(request.top_k.max(1)).unwrap_or(usize::MAX) * VECTOR_OVERFLOW,
            )
            .unwrap_or(u32::MAX),
        ),
    )
    .unwrap_or(usize::MAX)
}

fn normalized_top_k(request: &HybridQueryRequest) -> usize {
    usize::try_from(request.top_k.max(1)).unwrap_or(usize::MAX)
}

fn fallback_candidate_limit(top_k: usize, keyword_limit: usize, vector_limit: usize) -> usize {
    top_k.max(keyword_limit).max(vector_limit)
}

fn candidate_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    keyword_candidates: &[(i64, f32)],
    vector_candidates: &[vector_index::VectorCandidate],
    fallback_limit: usize,
    tag_ids: Option<&[i64]>,
) -> Result<Vec<i64>> {
    let mut ids = BTreeSet::new();
    for (id, _) in keyword_candidates {
        ids.insert(*id);
    }
    for candidate in vector_candidates {
        ids.insert(candidate.id);
    }
    if ids.is_empty() || tag_ids.is_some() {
        for id in fallback_candidate_ids(
            conn,
            version,
            filters,
            fallback_limit,
            tag_ids,
        )? {
            ids.insert(id);
        }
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
    append_optional_text_filter(&mut sql, &mut values, "d.section", filters.section.as_deref());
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

fn vector_score_map(
    vector_candidates: &[vector_index::VectorCandidate],
) -> HashMap<i64, f32> {
    vector_candidates
        .iter()
        .map(|candidate| (candidate.id, candidate.score))
        .collect()
}

fn matching_tag_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
) -> Result<Option<Vec<i64>>> {
    let normalized = normalized_tags(&filters.tags);
    matching_document_ids(conn, version, filters.section.as_deref(), &normalized)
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
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
