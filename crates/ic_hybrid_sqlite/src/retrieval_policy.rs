// Where: crates/ic_hybrid_sqlite/src/retrieval_policy.rs
// What: Query policy helpers for section narrowing and explainable result shaping.
// Why: Keep canister-specific heuristics out of the engine crate.
use ic_hybrid_types::HybridQueryFilters;

const RRF_K: f32 = 60.0;

#[derive(Clone, Copy)]
pub enum RetrievalPolicyKind {
    Exact,
    Migration,
    Ambiguous,
    Task,
}

impl RetrievalPolicyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Migration => "migration",
            Self::Ambiguous => "ambiguous",
            Self::Task => "task",
        }
    }
}

pub struct RetrievalPolicy {
    pub kind: RetrievalPolicyKind,
    pub keyword_weight: f32,
    pub vector_weight: f32,
    pub section_overflow: usize,
    pub max_section_candidates: Option<usize>,
    pub min_section_candidates: usize,
    pub preferred_sections: Vec<String>,
}

impl RetrievalPolicy {
    pub fn section_id_boost(&self, section_id: &str) -> f32 {
        if self
            .preferred_sections
            .iter()
            .any(|candidate| section_id.eq_ignore_ascii_case(candidate))
        {
            0.02
        } else {
            0.0
        }
    }

    pub fn section_match_boost(&self, section: &Option<String>) -> f32 {
        section
            .as_deref()
            .map(|section_id| self.section_id_boost(section_id))
            .unwrap_or(0.0)
    }

    pub fn tag_match_boost(&self, tags: &[String], filters: &HybridQueryFilters) -> f32 {
        primary_tag(filters)
            .filter(|tag| {
                tags.iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(tag))
            })
            .map(|_| 0.01)
            .unwrap_or(0.0)
    }
}

pub fn infer_retrieval_policy(
    query_text: &str,
    filters: &HybridQueryFilters,
    preferred_sections: Vec<String>,
) -> RetrievalPolicy {
    let normalized = normalize_query_text(query_text);
    let kind = if filters.section.is_some() {
        RetrievalPolicyKind::Exact
    } else if normalized.contains("migrat") || normalized.contains("upgrade") {
        RetrievalPolicyKind::Migration
    } else if normalized.split_whitespace().count() >= 4 {
        RetrievalPolicyKind::Task
    } else {
        RetrievalPolicyKind::Ambiguous
    };

    match kind {
        RetrievalPolicyKind::Exact => RetrievalPolicy {
            kind,
            keyword_weight: 0.8,
            vector_weight: 0.2,
            section_overflow: 1,
            max_section_candidates: Some(1),
            min_section_candidates: 1,
            preferred_sections,
        },
        RetrievalPolicyKind::Migration => RetrievalPolicy {
            kind,
            keyword_weight: 0.7,
            vector_weight: 0.3,
            section_overflow: 3,
            max_section_candidates: Some(4),
            min_section_candidates: 2,
            preferred_sections,
        },
        RetrievalPolicyKind::Task => RetrievalPolicy {
            kind,
            keyword_weight: 0.55,
            vector_weight: 0.45,
            section_overflow: 4,
            max_section_candidates: Some(6),
            min_section_candidates: 3,
            preferred_sections,
        },
        RetrievalPolicyKind::Ambiguous => RetrievalPolicy {
            kind,
            keyword_weight: 0.6,
            vector_weight: 0.4,
            section_overflow: 3,
            max_section_candidates: Some(5),
            min_section_candidates: 2,
            preferred_sections,
        },
    }
}

pub fn reciprocal_rank_from_rank(rank: usize) -> f32 {
    1.0 / (RRF_K + rank as f32 + 1.0)
}

pub fn cosine_similarity(left: &[f32], right: &[f32]) -> f32 {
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

pub fn normalize_query_text(query_text: &str) -> String {
    query_text
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch.is_whitespace() {
                ch.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn primary_tag(filters: &HybridQueryFilters) -> Option<&str> {
    filters.tags.first().map(String::as_str)
}
