// Where: crates/ic_hybrid_runtime/src/service.rs
// What: Runtime service used by canister entrypoints and Rust-side regression tests.
// Why: Keep IC-specific wiring and response shaping separate from the engine orchestration layer.
use std::path::{Path, PathBuf};

use ic_hybrid_engine::HybridEngine;
use ic_hybrid_types::{
    HybridQueryRequest, HybridSearchResult, IndexedDocument, VectorSearchResult,
};

use crate::sqlite_runtime::{close_connection, prepare_database};

const CANISTER_VECTOR_SEARCH_LIMIT: u32 = 64;

pub struct HybridRuntime {
    database_path: PathBuf,
}

impl Default for HybridRuntime {
    fn default() -> Self {
        Self::new(crate::sqlite_runtime::default_database_path())
    }
}

impl HybridRuntime {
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

    pub fn reset(&self, dim: u32) -> Result<(), String> {
        self.with_engine(|engine| {
            engine
                .clear_documents()
                .map_err(|error| error.to_string())?;
            if dim > 0 {
                engine
                    .configure_vector_dimension(dim)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        })
    }

    pub fn insert_document(&self, document: IndexedDocument) -> Result<(), String> {
        self.with_engine(|engine| {
            engine
                .insert_document(&document)
                .map_err(|error| error.to_string())
        })
    }

    pub fn insert_documents(&self, documents: Vec<IndexedDocument>) -> Result<(), String> {
        self.with_engine(|engine| {
            engine
                .insert_documents(&documents)
                .map_err(|error| error.to_string())
        })
    }

    pub fn search(&self, query_embedding: Vec<f32>) -> Result<Vec<VectorSearchResult>, String> {
        self.with_engine(|engine| {
            let mut results = engine
                .search(&query_embedding, CANISTER_VECTOR_SEARCH_LIMIT, None)
                .map_err(|error| error.to_string())?;
            results.retain(|item| item.score > 0.0);
            Ok(results)
        })
    }

    pub fn hybrid_query(
        &self,
        request: HybridQueryRequest,
    ) -> Result<Vec<HybridSearchResult>, String> {
        self.with_engine(|engine| {
            engine
                .hybrid_query(&request)
                .map_err(|error| error.to_string())
        })
    }

    pub fn run_migrations(&self) -> Result<(), String> {
        self.with_engine(|engine| engine.migrate().map_err(|error| error.to_string()))
    }

    fn with_engine<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut HybridEngine) -> Result<R, String>,
    {
        prepare_database();
        let mut engine =
            HybridEngine::open(&self.database_path).map_err(|error| error.to_string())?;
        f(&mut engine)
    }
}
