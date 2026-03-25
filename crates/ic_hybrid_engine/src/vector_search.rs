// Where: src/vector_search.rs
// What: Limited vector-only search with lightweight candidate scoring before payload loads.
// Why: Avoid loading full documents when only the top vector matches are needed.
use rusqlite::Connection;

use crate::{
    document::{load_documents_by_ids, map_vector_search_result},
    types::Result,
};
use ic_hybrid_types::VectorSearchResult;

#[derive(Clone, Copy)]
struct VectorCandidate {
    id: i64,
    score: f32,
}

pub(crate) fn search(
    conn: &Connection,
    query_embedding: &[f32],
    top_k: u32,
    candidate_limit: Option<u32>,
) -> Result<Vec<VectorSearchResult>> {
    let top_k = top_k.max(1) as usize;
    let candidate_limit = normalized_candidate_limit(top_k, candidate_limit);
    let candidates = vector_candidates(conn, query_embedding, candidate_limit)?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let ids = candidates
        .iter()
        .map(|candidate| candidate.id)
        .collect::<Vec<_>>();
    let documents = load_documents_by_ids(conn, &ids)?;
    let documents_by_id = documents
        .into_iter()
        .map(|document| (document.id, document))
        .collect::<std::collections::HashMap<_, _>>();

    Ok(candidates
        .into_iter()
        .filter_map(|candidate| {
            documents_by_id
                .get(&candidate.id)
                .cloned()
                .map(|mut document| {
                    document.vector_score = candidate.score;
                    map_vector_search_result(document)
                })
        })
        .take(top_k)
        .collect())
}

fn vector_candidates(
    conn: &Connection,
    query_embedding: &[f32],
    candidate_limit: usize,
) -> Result<Vec<VectorCandidate>> {
    let mut stmt = conn.prepare("SELECT id, embedding_blob FROM documents ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        let id = row.get::<_, i64>(0)?;
        let embedding_blob = row.get::<_, Vec<u8>>(1)?;
        Ok((id, embedding_blob))
    })?;

    let mut candidates = Vec::with_capacity(candidate_limit);
    for row in rows {
        let (id, embedding_blob) = row?;
        let embedding = crate::document::decode_embedding_blob(&embedding_blob)?;
        let score = cosine_similarity(query_embedding, &embedding);
        if score <= 0.0 {
            continue;
        }
        insert_candidate(
            &mut candidates,
            VectorCandidate { id, score },
            candidate_limit,
        );
    }
    Ok(candidates)
}

fn insert_candidate(
    candidates: &mut Vec<VectorCandidate>,
    candidate: VectorCandidate,
    candidate_limit: usize,
) {
    let position = candidates.partition_point(|existing| compare_candidates(*existing, candidate));
    if position >= candidate_limit {
        return;
    }

    candidates.insert(position, candidate);
    if candidates.len() > candidate_limit {
        let _ = candidates.pop();
    }
}

fn compare_candidates(left: VectorCandidate, right: VectorCandidate) -> bool {
    match left.score.total_cmp(&right.score) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => left.id < right.id,
    }
}

fn normalized_candidate_limit(top_k: usize, candidate_limit: Option<u32>) -> usize {
    candidate_limit.unwrap_or(top_k as u32).max(top_k as u32) as usize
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
