-- The tables of the first commit (7246638), for `make_the_fixtures` in src-tauri/src/db.rs.
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notes (
    id           TEXT PRIMARY KEY,
    revision     INTEGER NOT NULL DEFAULT 0,
    title        TEXT NOT NULL DEFAULT '',
    content      TEXT NOT NULL DEFAULT '',
    content_type TEXT NOT NULL DEFAULT 'text/vnd.coqui',
    created      TEXT NOT NULL,
    modified     TEXT NOT NULL
);
-- Titles are unique and case-sensitive (Title and title differ); untitled notes are exempt.
DROP INDEX IF EXISTS idx_notes_title;
CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_title_unique ON notes(title) WHERE title <> '';

CREATE TABLE IF NOT EXISTS note_tag (
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (note_id, tag)
);
CREATE INDEX IF NOT EXISTS idx_note_tag_tag ON note_tag(tag);

-- Edges between notes. A link is stored by the target as written; `dst_id` is the
-- note it names now, or NULL while no note has that title. Looking up everything
-- that points at a note is one indexed query on `dst_id`.
CREATE TABLE IF NOT EXISTS note_edge (
    src_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    dst_id  TEXT REFERENCES notes(id) ON DELETE SET NULL,
    kind    TEXT NOT NULL,
    ord     INTEGER NOT NULL,
    written TEXT NOT NULL,
    PRIMARY KEY (src_id, kind, ord)
);
CREATE INDEX IF NOT EXISTS idx_note_edge_dst ON note_edge(dst_id);
CREATE INDEX IF NOT EXISTS idx_note_edge_dangling ON note_edge(kind, written) WHERE dst_id IS NULL;

-- One row per value. Types: text, number, boolean, time. A time is a span
-- [start, end): a bare date is the whole day it names.
CREATE TABLE IF NOT EXISTS note_field (
    note_id          TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    ord              INTEGER NOT NULL DEFAULT 0,
    value_type       TEXT NOT NULL CHECK (value_type IN ('text', 'number', 'boolean', 'time')),
    value_text       TEXT,
    value_num        REAL,
    value_bool       INTEGER,
    value_time_start TEXT,
    value_time_end   TEXT,
    PRIMARY KEY (note_id, name, ord)
);
CREATE INDEX IF NOT EXISTS idx_note_field_name_text ON note_field(name, value_text);
CREATE INDEX IF NOT EXISTS idx_note_field_name_num  ON note_field(name, value_num);
INSERT INTO meta VALUES ('schema_version', '1');
