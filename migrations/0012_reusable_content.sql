-- Reusable Library content storage (T3.15b): Responses & Prayers and General
-- Presentations. One linear revision chain per entry, as for
-- mass_template_revision; the current state is the revision without a child.
-- Name and content are revision content.
CREATE TABLE response_entry (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23'))
);

CREATE TABLE response_entry_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    entry_id TEXT NOT NULL REFERENCES response_entry (id),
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
    -- The composite keys below keep a chain inside its own entry.
    UNIQUE (id, entry_id),
    FOREIGN KEY (parent_id, entry_id) REFERENCES response_entry_revision (id, entry_id),
    FOREIGN KEY (restored_from_id, entry_id) REFERENCES response_entry_revision (id, entry_id)
);

CREATE INDEX response_entry_revision_by_entry ON response_entry_revision (entry_id, created_at);
CREATE INDEX response_entry_revision_by_restored_from ON response_entry_revision (restored_from_id);
CREATE UNIQUE INDEX response_entry_revision_one_root ON response_entry_revision (entry_id) WHERE parent_id IS NULL;

CREATE TABLE general_presentation (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23'))
);

CREATE TABLE general_presentation_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    presentation_id TEXT NOT NULL REFERENCES general_presentation (id),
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
    -- The composite keys below keep a chain inside its own presentation.
    UNIQUE (id, presentation_id),
    FOREIGN KEY (parent_id, presentation_id) REFERENCES general_presentation_revision (id, presentation_id),
    FOREIGN KEY (restored_from_id, presentation_id) REFERENCES general_presentation_revision (id, presentation_id)
);

CREATE INDEX general_presentation_revision_by_presentation ON general_presentation_revision (presentation_id, created_at);
CREATE INDEX general_presentation_revision_by_restored_from ON general_presentation_revision (restored_from_id);
CREATE UNIQUE INDEX general_presentation_revision_one_root ON general_presentation_revision (presentation_id) WHERE parent_id IS NULL;

-- The images each revision names, one row per image, so that they are kept like
-- the picture of a theme_revision. Written with the revision.
CREATE TABLE general_presentation_revision_image (
    revision_id TEXT NOT NULL REFERENCES general_presentation_revision (id),
    asset_id TEXT NOT NULL REFERENCES managed_asset (id),
    PRIMARY KEY (revision_id, asset_id)
);

CREATE INDEX general_presentation_revision_image_by_asset ON general_presentation_revision_image (asset_id);
