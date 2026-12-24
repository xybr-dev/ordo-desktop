-- Theme Library storage (T3.3a). Replaces the T2.1 placeholder, which no
-- application code wrote.
-- One linear revision chain per Theme, as for edit_revision; the current state
-- is the revision without a child. No default row means Ordo Black, which is
-- never stored.
DROP TABLE theme;

CREATE TABLE theme (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23')),
    is_parish_default INTEGER NOT NULL DEFAULT 0 CHECK (is_parish_default IN (0, 1)),
    CHECK (is_parish_default = 0 OR archived_at IS NULL)
);

CREATE UNIQUE INDEX theme_one_parish_default ON theme (is_parish_default) WHERE is_parish_default = 1;

CREATE TABLE theme_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    theme_id TEXT NOT NULL REFERENCES theme (id),
    parent_id TEXT UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('creation', 'edit', 'restoration')),
    restored_from_id TEXT,
    content TEXT NOT NULL,
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64 AND content_sha256 NOT GLOB '*[^0-9a-f]*'),
    background_asset_id TEXT REFERENCES managed_asset (id),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    CHECK ((kind = 'creation') = (parent_id IS NULL)),
    CHECK ((kind = 'restoration') = (restored_from_id IS NOT NULL)),
    -- The composite keys below keep a chain inside its own Theme.
    UNIQUE (id, theme_id),
    FOREIGN KEY (parent_id, theme_id) REFERENCES theme_revision (id, theme_id),
    FOREIGN KEY (restored_from_id, theme_id) REFERENCES theme_revision (id, theme_id)
);

CREATE INDEX theme_revision_by_theme ON theme_revision (theme_id, created_at);
CREATE INDEX theme_revision_by_restored_from ON theme_revision (restored_from_id);
CREATE INDEX theme_revision_by_background_asset ON theme_revision (background_asset_id);

-- SQLite lets many rows hold a NULL parent_id under UNIQUE, so one root per
-- Theme needs this partial unique index.
CREATE UNIQUE INDEX theme_revision_one_root ON theme_revision (theme_id) WHERE parent_id IS NULL;
