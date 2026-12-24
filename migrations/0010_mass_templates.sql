-- Mass template storage (T3.5a).
-- One linear revision chain per template, as for theme_revision; the current
-- state is the revision without a child. Sections and items, identities
-- included, live in the revision content.
CREATE TABLE mass_template (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    language TEXT NOT NULL CHECK (length(language) > 0),
    is_fallback INTEGER NOT NULL DEFAULT 0 CHECK (is_fallback IN (0, 1)),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23')),
    CHECK (is_fallback = 0 OR archived_at IS NULL)
);

CREATE UNIQUE INDEX mass_template_one_fallback ON mass_template (language) WHERE is_fallback = 1;

CREATE TABLE mass_template_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    template_id TEXT NOT NULL REFERENCES mass_template (id),
    parent_id TEXT UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('creation', 'edit', 'restoration')),
    session_id TEXT CHECK (session_id IS NULL OR (length(session_id) = 36 AND session_id NOT GLOB '*[^0-9a-f-]*' AND length(replace(session_id, '-', '')) = 32 AND substr(session_id, 9, 1) = '-' AND substr(session_id, 14, 1) = '-' AND substr(session_id, 19, 1) = '-' AND substr(session_id, 24, 1) = '-' AND substr(session_id, 15, 1) = '4' AND substr(session_id, 20, 1) IN ('8', '9', 'a', 'b'))),
    restored_from_id TEXT,
    content TEXT NOT NULL,
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64 AND content_sha256 NOT GLOB '*[^0-9a-f]*'),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    CHECK ((kind = 'creation') = (parent_id IS NULL)),
    CHECK ((kind = 'edit') = (session_id IS NOT NULL)),
    CHECK ((kind = 'restoration') = (restored_from_id IS NOT NULL)),
    -- The composite keys below keep a chain inside its own template.
    UNIQUE (id, template_id),
    FOREIGN KEY (parent_id, template_id) REFERENCES mass_template_revision (id, template_id),
    FOREIGN KEY (restored_from_id, template_id) REFERENCES mass_template_revision (id, template_id)
);

CREATE INDEX mass_template_revision_by_template ON mass_template_revision (template_id, created_at);
CREATE INDEX mass_template_revision_by_restored_from ON mass_template_revision (restored_from_id);

-- SQLite lets many rows hold a NULL parent_id under UNIQUE, so one root per
-- template needs this partial unique index.
CREATE UNIQUE INDEX mass_template_revision_one_root ON mass_template_revision (template_id) WHERE parent_id IS NULL;
