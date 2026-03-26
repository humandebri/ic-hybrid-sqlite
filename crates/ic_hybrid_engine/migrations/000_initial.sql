CREATE TABLE IF NOT EXISTS documents (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    snippet TEXT NOT NULL,
    citation TEXT NOT NULL,
    version TEXT,
    content TEXT NOT NULL,
    section TEXT,
    tags_text TEXT NOT NULL DEFAULT '',
    search_text_primary TEXT NOT NULL DEFAULT '',
    search_text_secondary TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS engine_config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
