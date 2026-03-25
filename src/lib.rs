// Where: src/lib.rs
// What: Public entrypoints for the standalone SQLite hybrid retrieval library.
// Why: Keep the reusable search engine separate from IC canister wiring.
mod document;
mod query;
mod schema;
mod tag_index;
mod types;
mod vector_search;

pub use crate::types::{
    HybridQueryFilters, HybridQueryRequest, HybridSearchResult, HybridSqliteError, IndexedDocument,
    Result, VectorSearchResult,
};

use std::path::Path;

use rusqlite::Connection;

pub struct HybridSqlite {
    conn: Connection,
}

impl HybridSqlite {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Ok(Self { conn })
    }

    pub fn migrate(&mut self) -> Result<()> {
        schema::migrate(&mut self.conn)
    }

    pub fn clear_documents(&self) -> Result<()> {
        schema::clear_documents(&self.conn)
    }

    pub fn insert_document(&self, document: &IndexedDocument) -> Result<()> {
        document::insert_indexed_document(&self.conn, document)
    }

    pub fn search(
        &self,
        query_embedding: &[f32],
        top_k: u32,
        candidate_limit: Option<u32>,
    ) -> Result<Vec<VectorSearchResult>> {
        vector_search::search(&self.conn, query_embedding, top_k, candidate_limit)
    }

    pub fn hybrid_query(&self, request: &HybridQueryRequest) -> Result<Vec<HybridSearchResult>> {
        query::hybrid_query(&self.conn, request)
    }
}
