// Where: src/schema.rs
// What: Schema creation and reset helpers for the SQLite hybrid retrieval database.
// Why: Keep migration mechanics small and explicit without canister-specific tooling.
use rusqlite::Connection;

use crate::types::Result;

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/000_initial.sql"),
    include_str!("../migrations/001_retrieval_metadata.sql"),
];

pub fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    for migration in MIGRATIONS {
        tx.execute_batch(migration)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn clear_documents(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM documents", [])?;
    conn.execute("DELETE FROM documents_fts", [])?;
    Ok(())
}
