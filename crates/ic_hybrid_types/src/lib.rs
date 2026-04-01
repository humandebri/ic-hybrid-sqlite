// Where: crates/ic_hybrid_types/src/lib.rs
// What: Canonical retrieval request and result types for engine and IC runtime layers.
// Why: Keep the wire contract in one place and eliminate duplicate retrieval type definitions.
use candid::CandidType;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, CandidType, PartialEq, Eq)]
pub struct HybridQueryFilters {
    pub section: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct HybridQueryRequest {
    pub query_text: String,
    pub query_embedding: Vec<f32>,
    pub version: Option<String>,
    pub top_k: u32,
    pub keyword_candidate_limit: Option<u32>,
    pub vector_candidate_limit: Option<u32>,
    pub keyword_weight: Option<f32>,
    pub vector_weight: Option<f32>,
    pub scoring_policy: Option<ScoringPolicy>,
    pub filters: Option<HybridQueryFilters>,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub enum ScoringPolicy {
    DefaultFusion,
    RrfFusion,
    WeightedSumFusion,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct SearchDocument {
    pub title: String,
    pub snippet: String,
    pub citation: String,
    pub version: Option<String>,
    pub section: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct HybridScoreBreakdown {
    pub keyword_score: f32,
    pub vector_score: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct HybridSearchResult {
    pub document: SearchDocument,
    pub score: f32,
    pub breakdown: HybridScoreBreakdown,
    pub match_reasons: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct IndexedDocument {
    pub title: String,
    pub snippet: String,
    pub citation: String,
    pub content: String,
    pub version: Option<String>,
    pub section: Option<String>,
    pub tags: Vec<String>,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, CandidType, PartialEq)]
pub struct VectorSearchResult {
    pub document: SearchDocument,
    pub score: f32,
}
