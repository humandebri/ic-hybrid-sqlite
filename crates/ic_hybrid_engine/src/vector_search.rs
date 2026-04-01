// Where: src/vector_search.rs
// What: Vector-only search implemented on top of sqlite-vec KNN queries.
// Why: Keep search focused on result shaping while vec0 SQL details stay in vector_index.
use rusqlite::Connection;

use crate::{
    document::{load_documents_by_ids, map_vector_search_result},
    types::Result,
    vector_index,
};
use ic_hybrid_types::VectorSearchResult;

pub(crate) fn search(
    conn: &Connection,
    query_embedding: &[f32],
    top_k: u32,
    candidate_limit: Option<u32>,
) -> Result<Vec<VectorSearchResult>> {
    let top_k = usize::try_from(top_k).unwrap_or(usize::MAX);
    if top_k == 0 {
        return Ok(Vec::new());
    }
    let candidate_limit = normalized_candidate_limit(top_k, candidate_limit);
    let candidates = vector_index::search(conn, query_embedding, candidate_limit)?;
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
                .map(|document| map_vector_search_result(document, candidate.score))
        })
        .take(top_k)
        .collect())
}

fn normalized_candidate_limit(top_k: usize, candidate_limit: Option<u32>) -> usize {
    match candidate_limit {
        Some(limit) => usize::try_from(limit).unwrap_or(usize::MAX),
        None => top_k,
    }
    .max(top_k)
}
