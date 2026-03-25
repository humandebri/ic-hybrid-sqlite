CREATE TABLE IF NOT EXISTS document_tags (
    document_id INTEGER NOT NULL,
    tag TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_document_tags_tag_document
ON document_tags(tag, document_id);

CREATE INDEX IF NOT EXISTS idx_documents_version_section_id
ON documents(version, section, id);

CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts
USING fts5(primary_text, secondary_text, tags_text, tokenize='trigram');
