// Where: crates/ic_hybrid_sqlite/src/service.rs
// What: Public runtime service used by canister entrypoints and host-side runtime tests.
// Why: Keep canister wiring small while preserving a testable runtime core.
use std::path::{Path, PathBuf};

use candid::encode_one;
use ic_hybrid_engine::HybridSqlite;
use ic_hybrid_types::{
    HybridQueryFilters, HybridQueryRequest, HybridSearchResult, IndexedDocument, SectionIndexRecord,
};

use crate::{
    payload::search_payload,
    retrieval_policy::{RetrievalPolicy, infer_retrieval_policy, primary_tag},
    section_index::{
        clear_sections, insert_section_record, resolve_section_candidates, run_section_migrations,
    },
    sqlite_runtime::{Connection, close_connection, open_database_connection, prepare_database},
};

const CANISTER_VECTOR_SEARCH_LIMIT: u32 = 64;
// IC ingress/message constraints need headroom beyond the encoded payload itself.
const MAX_BATCH_CANDID_BYTES: usize = 1_900_000;

pub struct HybridCanisterRuntime {
    database_path: PathBuf,
}

impl Default for HybridCanisterRuntime {
    fn default() -> Self {
        Self::new(crate::sqlite_runtime::default_database_path())
    }
}

impl HybridCanisterRuntime {
    pub fn new(database_path: PathBuf) -> Self {
        Self { database_path }
    }

    pub fn database_path(&self) -> &Path {
        &self.database_path
    }

    pub fn init(&self, documents: Vec<IndexedDocument>) -> Result<(), String> {
        self.run_migrations()?;
        self.reset(0)?;
        self.insert_documents(documents)
    }

    pub fn pre_upgrade(&self) {
        close_connection();
    }

    pub fn reset(&self, _dim: u32) -> Result<(), String> {
        self.with_engine(|engine| engine.clear_documents().map_err(|error| error.to_string()))?;
        let conn = self.open_connection()?;
        conn.execute("DELETE FROM documents", [])
            .map_err(|error| error.to_string())?;
        conn.execute("DELETE FROM documents_fts", [])
            .map_err(|error| error.to_string())?;
        clear_sections(&conn)?;
        Ok(())
    }

    pub fn insert_document(&self, document: IndexedDocument) -> Result<(), String> {
        self.with_engine(|engine| {
            engine
                .insert_document(&document)
                .map_err(|error| error.to_string())
        })
    }

    pub fn insert_documents(&self, documents: Vec<IndexedDocument>) -> Result<(), String> {
        validate_batch_size("insert_documents", &documents)?;
        self.with_engine(|engine| {
            engine
                .insert_documents(&documents)
                .map_err(|error| error.to_string())
        })
    }

    pub fn insert_section(&self, record: SectionIndexRecord) -> Result<(), String> {
        let conn = self.open_connection()?;
        insert_section_record(&conn, &record)
    }

    pub fn insert_sections(&self, records: Vec<SectionIndexRecord>) -> Result<(), String> {
        validate_batch_size("insert_sections", &records)?;
        let mut conn = self.open_connection()?;
        let tx = conn.transaction().map_err(|error| error.to_string())?;
        for record in &records {
            insert_section_record(&tx, record)?;
        }
        tx.commit().map_err(|error| error.to_string())
    }

    pub fn search(&self, query_embedding: Vec<f32>) -> Result<Vec<(f32, String)>, String> {
        self.with_engine(|engine| {
            let mut results = engine
                .search(&query_embedding, CANISTER_VECTOR_SEARCH_LIMIT, None)
                .map_err(|error| error.to_string())?;
            results.retain(|item| item.score > 0.0);
            Ok(results
                .into_iter()
                .map(|item| (item.score, search_payload(&item)))
                .collect())
        })
    }

    pub fn hybrid_query(
        &self,
        request: HybridQueryRequest,
    ) -> Result<Vec<HybridSearchResult>, String> {
        let filters = request.filters.clone().unwrap_or_default();
        let preferred_sections = filters
            .section
            .clone()
            .into_iter()
            .chain(filters.tags.iter().cloned())
            .collect::<Vec<_>>();
        let policy = infer_retrieval_policy(&request.query_text, &filters, preferred_sections);
        let conn = self.open_connection()?;
        let version = request.version.as_deref();
        let section_ids = resolve_section_candidates(&conn, &request, version, &filters, &policy)?;
        let target_sections = if let Some(section) = filters.section.clone() {
            vec![Some(section)]
        } else {
            let mut sections = vec![None];
            sections.extend(section_ids.iter().cloned().map(Some));
            sections
        };

        let mut by_key: std::collections::HashMap<String, HybridSearchResult> =
            std::collections::HashMap::new();
        for section in &target_sections {
            let mut scoped_filters = filters.clone();
            scoped_filters.section = section.clone();
            let scoped_request = HybridQueryRequest {
                filters: Some(scoped_filters),
                ..request.clone()
            };
            let results = self.with_engine(|engine| {
                engine
                    .hybrid_query(&scoped_request)
                    .map_err(|error| error.to_string())
            })?;
            for result in results {
                let adjusted =
                    adjust_result(result, &filters, &policy, &section_ids, section.as_deref());
                let key = result_key(&adjusted);
                match by_key.get(&key) {
                    Some(existing) if existing.score >= adjusted.score => {}
                    _ => {
                        by_key.insert(key, adjusted);
                    }
                }
            }
        }

        let mut ranked = by_key.into_values().collect::<Vec<_>>();
        ranked.sort_by(|left, right| right.score.total_cmp(&left.score));
        ranked.truncate(request.top_k.max(1) as usize);
        Ok(ranked)
    }

    pub fn run_migrations(&self) -> Result<(), String> {
        self.with_engine(|engine| engine.migrate().map_err(|error| error.to_string()))?;
        let conn = self.open_connection()?;
        run_section_migrations(&conn)
    }

    fn open_connection(&self) -> Result<Connection, String> {
        open_database_connection(&self.database_path).map_err(|error| error.to_string())
    }

    fn with_engine<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut HybridSqlite) -> Result<R, String>,
    {
        prepare_database();
        let mut engine =
            HybridSqlite::open(&self.database_path).map_err(|error| error.to_string())?;
        f(&mut engine)
    }
}

fn validate_batch_size<T: candid::CandidType>(api_name: &str, payload: &T) -> Result<(), String> {
    let encoded = encode_one(payload).map_err(|error| {
        format!("failed to encode {api_name} payload for size validation: {error}")
    })?;
    if encoded.len() >= MAX_BATCH_CANDID_BYTES {
        return Err(format!(
            "{api_name} payload too large for IC message constraints: {} bytes exceeds {} byte limit",
            encoded.len(),
            MAX_BATCH_CANDID_BYTES
        ));
    }
    Ok(())
}

fn adjust_result(
    mut result: HybridSearchResult,
    filters: &HybridQueryFilters,
    policy: &RetrievalPolicy,
    section_ids: &[String],
    scoped_section: Option<&str>,
) -> HybridSearchResult {
    let tags = result.tags.clone().unwrap_or_default();
    let section = result.section.clone();
    result.score += policy.section_match_boost(&section) + policy.tag_match_boost(&tags, filters);
    result.match_reasons = Some(match_reasons(
        &tags,
        &section,
        filters,
        section_ids,
        policy,
        result.keyword_score.unwrap_or(0.0),
        result.vector_score.unwrap_or(0.0),
    ));
    if filters.section.is_none() && scoped_section.is_some() && result.section.is_none() {
        result.section = scoped_section.map(ToString::to_string);
    }
    result
}

fn match_reasons(
    tags: &[String],
    section: &Option<String>,
    filters: &HybridQueryFilters,
    section_ids: &[String],
    policy: &RetrievalPolicy,
    keyword_score: f32,
    vector_score: f32,
) -> Vec<String> {
    let mut reasons = vec![format!("policy:{}", policy.kind.as_str())];
    if keyword_score > 0.0 {
        reasons.push("candidate:keyword".to_string());
        reasons.push("keyword:candidate".to_string());
    } else {
        reasons.push("candidate:fallback".to_string());
    }
    if vector_score > 0.0 {
        reasons.push("vector:candidate".to_string());
    }
    if !section_ids.is_empty() {
        reasons.push("section:candidate".to_string());
    }
    if filters.section.is_some() {
        reasons.push("filter:section".to_string());
    }
    if let Some(tag) = primary_tag(filters) {
        if tags
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(tag))
        {
            reasons.push(format!("filter:tag:{tag}"));
        }
    }
    if let Some(section_id) = section.as_deref() {
        if policy.section_id_boost(section_id) > 0.0 {
            reasons.push(format!("policy:section:{section_id}"));
        }
    }
    reasons
}

fn result_key(result: &HybridSearchResult) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        result.title,
        result.snippet,
        result.citation,
        result.version.as_deref().unwrap_or_default(),
        result.section.as_deref().unwrap_or_default(),
        result.tags.clone().unwrap_or_default().join("\u{1f}")
    )
}
