// Where: src/schema.rs
// What: Schema creation, reset, and validation helpers for the hybrid retrieval database.
// Why: Keep migration mechanics explicit while rejecting vector index corruption we cannot rebuild.
use rusqlite::{Connection, params};

use crate::{types::Result, vector_index};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/000_initial.sql"),
    include_str!("../migrations/001_retrieval_metadata.sql"),
];
const TAG_SEPARATOR: char = '\u{1f}';
const REQUIRED_DOCUMENT_COLUMNS: &[&str] = &[
    "id",
    "title",
    "snippet",
    "citation",
    "version",
    "content",
    "section",
    "tags_text",
    "search_text_primary",
    "search_text_secondary",
];
const REQUIRED_ENGINE_CONFIG_COLUMNS: &[&str] = &["key", "value"];
const REQUIRED_FTS_COLUMNS: &[&str] = &["primary_text", "secondary_text", "tags_text"];

pub fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    if schema_is_legacy(&tx)? {
        drop_all_tables(&tx)?;
    }
    for migration in MIGRATIONS {
        tx.execute_batch(migration)?;
    }
    if derived_indexes_need_rebuild(&tx)? {
        rebuild_derived_indexes(&tx)?;
    }
    vector_index::validate_consistency(&tx)?;
    tx.commit()?;
    Ok(())
}

pub fn clear_documents(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        BEGIN IMMEDIATE;
        DELETE FROM document_tags;
        DELETE FROM documents;
        DELETE FROM documents_fts;
        COMMIT;
        ",
    )?;
    vector_index::clear(conn)?;
    Ok(())
}

fn schema_is_legacy(conn: &Connection) -> Result<bool> {
    if !vector_index::table_exists(conn, "documents")? {
        return Ok(false);
    }
    let document_columns = table_columns(conn, "documents")?;
    if REQUIRED_DOCUMENT_COLUMNS
        .iter()
        .any(|required| !document_columns.iter().any(|column| column == required))
    {
        return Ok(true);
    }
    if !vector_index::table_exists(conn, "engine_config")? {
        return Ok(true);
    }
    let config_columns = table_columns(conn, "engine_config")?;
    Ok(REQUIRED_ENGINE_CONFIG_COLUMNS
        .iter()
        .any(|required| !config_columns.iter().any(|column| column == required)))
}

fn derived_indexes_need_rebuild(conn: &Connection) -> Result<bool> {
    if !vector_index::table_exists(conn, "documents")? {
        return Ok(false);
    }
    let document_count = row_count(conn, "documents")?;
    if document_count == 0 {
        return Ok(false);
    }
    if !fts_columns_are_current(conn)? || row_count(conn, "documents_fts")? != document_count {
        return Ok(true);
    }
    if !vector_index::table_exists(conn, "document_tags")? {
        return Ok(true);
    }
    let tagged_documents = conn.query_row(
        "SELECT COUNT(*) FROM documents WHERE tags_text <> ''",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(tagged_documents > 0 && row_count(conn, "document_tags")? == 0)
}

fn rebuild_derived_indexes(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM document_tags", [])?;
    conn.execute("DELETE FROM documents_fts", [])?;

    let rows = {
        let mut stmt = conn.prepare(
            "SELECT id, tags_text, search_text_primary, search_text_secondary
             FROM documents
             ORDER BY id",
        )?;
        stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?
    };

    for (document_id, tags_text, primary_text, secondary_text) in rows {
        let search_tags = decode_tags_text(&tags_text).join(" ");
        conn.execute(
            "INSERT INTO documents_fts(rowid, primary_text, secondary_text, tags_text)
             VALUES (?1, ?2, ?3, ?4)",
            params![document_id, primary_text, secondary_text, search_tags],
        )?;
        for tag in decode_tags_text(&tags_text) {
            conn.execute(
                "INSERT INTO document_tags(document_id, tag) VALUES (?1, ?2)",
                params![document_id, tag],
            )?;
        }
    }
    Ok(())
}

fn decode_tags_text(tags_text: &str) -> Vec<String> {
    if tags_text.is_empty() {
        return Vec::new();
    }
    tags_text
        .split(TAG_SEPARATOR)
        .filter(|tag| !tag.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn drop_all_tables(conn: &Connection) -> Result<()> {
    conn.execute("DROP TABLE IF EXISTS documents_fts", [])?;
    conn.execute("DROP TABLE IF EXISTS document_tags", [])?;
    conn.execute("DROP TABLE IF EXISTS engine_config", [])?;
    vector_index::clear(conn)?;
    conn.execute("DROP TABLE IF EXISTS documents", [])?;
    Ok(())
}

fn fts_columns_are_current(conn: &Connection) -> Result<bool> {
    if !vector_index::table_exists(conn, "documents_fts")? {
        return Ok(false);
    }
    Ok(table_columns(conn, "documents_fts")? == REQUIRED_FTS_COLUMNS)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let pragma = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&pragma)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

fn row_count(conn: &Connection, table: &str) -> Result<i64> {
    let query = format!("SELECT COUNT(*) FROM {table}");
    Ok(conn.query_row(&query, [], |row| row.get::<_, i64>(0))?)
}
