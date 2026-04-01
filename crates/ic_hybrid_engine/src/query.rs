// Where: src/query.rs
// What: Candidate retrieval and score fusion for hybrid keyword + sqlite-vec queries.
// Why: Keep retrieval stages isolated so ranking policy changes do not affect storage or filter logic.
use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params_from_iter, types::Value};

use crate::{
    document::{
        DocumentRow, append_optional_text_filter, document_matches_filters, load_documents_by_ids,
        map_search_document,
    },
    tag_index::{append_tag_filter, matching_document_ids, normalized_tags},
    types::Result,
    vector_index,
};
use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridScoreBreakdown, HybridSearchResult, ScoringPolicy,
};

const KEYWORD_OVERFLOW: usize = 8;
const VECTOR_OVERFLOW: usize = 8;
const DEFAULT_KEYWORD_WEIGHT: f32 = 0.65;
const DEFAULT_VECTOR_WEIGHT: f32 = 0.35;
const RECIPROCAL_RANK_K: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
struct RankedCandidate {
    rank: usize,
    score: f32,
}

#[derive(Clone, Copy, Debug)]
struct FusionWeights {
    keyword: f32,
    vector: f32,
}

#[derive(Debug)]
struct ScoredResult {
    id: i64,
    result: HybridSearchResult,
}

pub(crate) fn hybrid_query(
    conn: &Connection,
    request: &HybridQueryRequest,
) -> Result<Vec<HybridSearchResult>> {
    let top_k = normalized_top_k(request.top_k);
    if top_k == 0 {
        return Ok(Vec::new());
    }

    let version = request.version.as_deref();
    let filters = request.filters.clone().unwrap_or_default();
    let keyword_limit = keyword_candidate_limit(request, top_k);
    let vector_limit = vector_candidate_limit(request, top_k);
    let fallback_limit = fallback_candidate_limit(top_k, keyword_limit, vector_limit);

    let keyword_candidates =
        collect_keyword_candidates(conn, &request.query_text, version, &filters, keyword_limit)?;
    let vector_candidates =
        collect_vector_candidates(conn, &request.query_embedding, vector_limit)?;
    let tag_ids = matching_tag_ids(conn, version, &filters)?;
    let candidate_ids = collect_candidate_ids(
        conn,
        version,
        &filters,
        &keyword_candidates,
        &vector_candidates,
        fallback_limit,
        tag_ids.as_deref(),
    )?;
    let documents = collect_documents(conn, &candidate_ids, version, &filters)?;
    if documents.is_empty() {
        return Ok(Vec::new());
    }

    let weights = normalized_weights(request.keyword_weight, request.vector_weight);
    let policy = request
        .scoring_policy
        .clone()
        .unwrap_or(ScoringPolicy::DefaultFusion);
    let keyword_map = candidate_map(&keyword_candidates);
    let vector_map = candidate_map(&vector_candidates);

    let mut ranked = documents
        .into_iter()
        .map(|document| {
            score_document(
                document,
                &filters,
                &keyword_map,
                &vector_map,
                weights,
                &policy,
            )
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| {
        right
            .result
            .score
            .total_cmp(&left.result.score)
            .then_with(|| left.id.cmp(&right.id))
    });
    ranked.truncate(top_k);
    Ok(ranked.into_iter().map(|item| item.result).collect())
}

fn score_document(
    document: DocumentRow,
    filters: &HybridQueryFilters,
    keyword_map: &HashMap<i64, RankedCandidate>,
    vector_map: &HashMap<i64, RankedCandidate>,
    weights: FusionWeights,
    policy: &ScoringPolicy,
) -> ScoredResult {
    let keyword = keyword_map.get(&document.id).copied();
    let vector = vector_map.get(&document.id).copied();
    let breakdown = HybridScoreBreakdown {
        keyword_score: keyword.map(|candidate| candidate.score).unwrap_or(0.0),
        vector_score: vector.map(|candidate| candidate.score).unwrap_or(0.0),
    };
    let score = score_with_policy(policy, keyword, vector, weights);
    let match_reasons = match_reasons(&document.tags, filters, &breakdown);

    ScoredResult {
        id: document.id,
        result: HybridSearchResult {
            document: map_search_document(document),
            score,
            breakdown,
            match_reasons,
        },
    }
}

fn score_with_policy(
    policy: &ScoringPolicy,
    keyword: Option<RankedCandidate>,
    vector: Option<RankedCandidate>,
    weights: FusionWeights,
) -> f32 {
    match policy {
        ScoringPolicy::DefaultFusion | ScoringPolicy::WeightedSumFusion => {
            weighted_sum_score(keyword, vector, weights)
        }
        ScoringPolicy::RrfFusion => reciprocal_rank_fusion_score(keyword, vector, weights),
    }
}

fn weighted_sum_score(
    keyword: Option<RankedCandidate>,
    vector: Option<RankedCandidate>,
    weights: FusionWeights,
) -> f32 {
    weights.keyword * keyword.map(|candidate| candidate.score).unwrap_or(0.0)
        + weights.vector * vector.map(|candidate| candidate.score).unwrap_or(0.0)
}

fn reciprocal_rank_fusion_score(
    keyword: Option<RankedCandidate>,
    vector: Option<RankedCandidate>,
    weights: FusionWeights,
) -> f32 {
    weights.keyword
        * keyword
            .map(|candidate| reciprocal_rank(candidate.rank))
            .unwrap_or(0.0)
        + weights.vector
            * vector
                .map(|candidate| reciprocal_rank(candidate.rank))
                .unwrap_or(0.0)
}

fn keyword_candidate_limit(request: &HybridQueryRequest, top_k: usize) -> usize {
    usize::try_from(
        request
            .keyword_candidate_limit
            .unwrap_or(u32::try_from(top_k.saturating_mul(KEYWORD_OVERFLOW)).unwrap_or(u32::MAX)),
    )
    .unwrap_or(usize::MAX)
}

fn vector_candidate_limit(request: &HybridQueryRequest, top_k: usize) -> usize {
    usize::try_from(
        request
            .vector_candidate_limit
            .unwrap_or(u32::try_from(top_k.saturating_mul(VECTOR_OVERFLOW)).unwrap_or(u32::MAX)),
    )
    .unwrap_or(usize::MAX)
}

fn normalized_top_k(top_k: u32) -> usize {
    usize::try_from(top_k).unwrap_or(usize::MAX)
}

fn fallback_candidate_limit(top_k: usize, keyword_limit: usize, vector_limit: usize) -> usize {
    top_k.max(keyword_limit).max(vector_limit)
}

fn collect_candidate_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    keyword_candidates: &[RankedDocument],
    vector_candidates: &[RankedDocument],
    fallback_limit: usize,
    tag_ids: Option<&[i64]>,
) -> Result<Vec<i64>> {
    let mut ids = BTreeSet::new();
    for candidate in keyword_candidates {
        ids.insert(candidate.id);
    }
    for candidate in vector_candidates {
        ids.insert(candidate.id);
    }
    if ids.is_empty() || tag_ids.is_some() {
        for id in fallback_candidate_ids(conn, version, filters, fallback_limit, tag_ids)? {
            ids.insert(id);
        }
    }
    Ok(ids.into_iter().collect())
}

fn collect_documents(
    conn: &Connection,
    candidate_ids: &[i64],
    version: Option<&str>,
    filters: &HybridQueryFilters,
) -> Result<Vec<DocumentRow>> {
    Ok(load_documents_by_ids(conn, candidate_ids)?
        .into_iter()
        .filter(|document| document_matches_filters(document, version, filters))
        .collect())
}

#[derive(Clone, Copy, Debug)]
struct RankedDocument {
    id: i64,
    rank: usize,
    score: f32,
}

fn collect_keyword_candidates(
    conn: &Connection,
    query_text: &str,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    limit: usize,
) -> Result<Vec<RankedDocument>> {
    let normalized = normalize_query_text(query_text);
    if normalized.is_empty() || limit == 0 {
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
        .map(|(rank, id)| RankedDocument {
            id,
            rank,
            score: reciprocal_rank(rank),
        })
        .collect())
}

fn collect_vector_candidates(
    conn: &Connection,
    query_embedding: &[f32],
    limit: usize,
) -> Result<Vec<RankedDocument>> {
    Ok(vector_index::search(conn, query_embedding, limit)?
        .into_iter()
        .enumerate()
        .map(|(rank, candidate)| RankedDocument {
            id: candidate.id,
            rank,
            score: candidate.score,
        })
        .collect())
}

fn fallback_candidate_ids(
    conn: &Connection,
    version: Option<&str>,
    filters: &HybridQueryFilters,
    limit: usize,
    tag_ids: Option<&[i64]>,
) -> Result<Vec<i64>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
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

fn candidate_map(candidates: &[RankedDocument]) -> HashMap<i64, RankedCandidate> {
    candidates
        .iter()
        .map(|candidate| {
            (
                candidate.id,
                RankedCandidate {
                    rank: candidate.rank,
                    score: candidate.score,
                },
            )
        })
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

fn normalized_weights(keyword_weight: Option<f32>, vector_weight: Option<f32>) -> FusionWeights {
    let keyword = keyword_weight.unwrap_or(DEFAULT_KEYWORD_WEIGHT).max(0.0);
    let vector = vector_weight.unwrap_or(DEFAULT_VECTOR_WEIGHT).max(0.0);
    let sum = keyword + vector;
    if sum <= 0.0 {
        FusionWeights {
            keyword: DEFAULT_KEYWORD_WEIGHT,
            vector: DEFAULT_VECTOR_WEIGHT,
        }
    } else {
        FusionWeights {
            keyword: keyword / sum,
            vector: vector / sum,
        }
    }
}

fn match_reasons(
    tags: &[String],
    filters: &HybridQueryFilters,
    breakdown: &HybridScoreBreakdown,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if breakdown.keyword_score > 0.0 {
        reasons.push("keyword:candidate".to_string());
    }
    if breakdown.vector_score > 0.0 {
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
