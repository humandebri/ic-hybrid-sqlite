// Where: src/tag_index.rs
// What: Helpers for normalized tag storage and tag-driven candidate selection.
// Why: Keep tag matching rules consistent across inserts and candidate queries.
use std::collections::BTreeSet;

use rusqlite::{Connection, params_from_iter, types::Value};

use crate::types::Result;

pub(crate) fn normalized_tags(tags: &[String]) -> Vec<String> {
    let mut normalized = BTreeSet::new();
    for tag in tags {
        let candidate = tag.trim().to_ascii_lowercase();
        if !candidate.is_empty() {
            normalized.insert(candidate);
        }
    }
    normalized.into_iter().collect()
}

pub(crate) fn append_tag_filter(
    sql: &mut String,
    values: &mut Vec<Value>,
    document_id_expr: &str,
    tags: &[String],
) {
    if tags.is_empty() {
        return;
    }

    sql.push_str(" AND ");
    sql.push_str(document_id_expr);
    sql.push_str(" IN (SELECT document_id FROM document_tags WHERE tag IN (");
    append_placeholders(sql, tags.len());
    sql.push_str(") GROUP BY document_id HAVING COUNT(DISTINCT tag) = ?)");

    for tag in tags {
        values.push(Value::from(tag.clone()));
    }
    values.push(Value::from(i64::try_from(tags.len()).unwrap_or(i64::MAX)));
}

pub(crate) fn matching_document_ids(
    conn: &Connection,
    version: Option<&str>,
    section: Option<&str>,
    tags: &[String],
) -> Result<Option<Vec<i64>>> {
    if tags.is_empty() {
        return Ok(None);
    }

    let mut sql = String::from(
        "SELECT dt.document_id
         FROM document_tags dt
         JOIN documents d ON d.id = dt.document_id
         WHERE 1 = 1",
    );
    let mut values = Vec::new();
    append_optional_text_filter(&mut sql, &mut values, "d.version", version);
    append_optional_text_filter(&mut sql, &mut values, "d.section", section);
    sql.push_str("\n           AND dt.tag IN (");
    append_placeholders(&mut sql, tags.len());
    sql.push_str(
        ")
         GROUP BY dt.document_id
         HAVING COUNT(DISTINCT dt.tag) = ?
         ORDER BY dt.document_id",
    );

    values.extend(tags.iter().map(|tag| Value::from(tag.clone())));
    values.push(Value::from(i64::try_from(tags.len()).unwrap_or(i64::MAX)));

    let mut stmt = conn.prepare(&sql)?;
    let ids = stmt
        .query_map(params_from_iter(values.iter()), |row| row.get::<_, i64>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Some(ids))
}

fn append_placeholders(sql: &mut String, count: usize) {
    for index in 0..count {
        if index > 0 {
            sql.push_str(", ");
        }
        sql.push('?');
    }
}

fn append_optional_text_filter(
    sql: &mut String,
    values: &mut Vec<Value>,
    column: &str,
    value: Option<&str>,
) {
    if let Some(value) = value {
        sql.push_str("\n           AND ");
        sql.push_str(column);
        sql.push_str(" = ?");
        values.push(Value::from(value.to_string()));
    }
}
