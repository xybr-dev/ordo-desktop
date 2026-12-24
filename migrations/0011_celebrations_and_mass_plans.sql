-- Celebration and Mass plan storage (T3.6b).
-- One linear revision chain per record, as for mass_template_revision; the
-- current state is the revision without a child. A plan's Celebration is fixed
-- at creation; everything else is revision content.
CREATE TABLE celebration (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23')
);

CREATE TABLE celebration_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    celebration_id TEXT NOT NULL REFERENCES celebration (id),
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
    -- The composite keys below keep a chain inside its own record.
    UNIQUE (id, celebration_id),
    FOREIGN KEY (parent_id, celebration_id) REFERENCES celebration_revision (id, celebration_id),
    FOREIGN KEY (restored_from_id, celebration_id) REFERENCES celebration_revision (id, celebration_id)
);

CREATE INDEX celebration_revision_by_celebration ON celebration_revision (celebration_id, created_at);
CREATE INDEX celebration_revision_by_restored_from ON celebration_revision (restored_from_id);
CREATE UNIQUE INDEX celebration_revision_one_root ON celebration_revision (celebration_id) WHERE parent_id IS NULL;

CREATE TABLE mass_plan (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    celebration_id TEXT NOT NULL REFERENCES celebration (id),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23')
);

CREATE INDEX mass_plan_by_celebration ON mass_plan (celebration_id);

-- Every section and item identity a plan has ever used. It stays that plan's
-- after the item is removed, so rows are only added.
CREATE TABLE mass_plan_identity (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    plan_id TEXT NOT NULL REFERENCES mass_plan (id),
    kind TEXT NOT NULL CHECK (kind IN ('section', 'item'))
);

CREATE INDEX mass_plan_identity_by_plan ON mass_plan_identity (plan_id);

CREATE TABLE mass_plan_revision (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(id) = 36 AND id NOT GLOB '*[^0-9a-f-]*' AND length(replace(id, '-', '')) = 32 AND substr(id, 9, 1) = '-' AND substr(id, 14, 1) = '-' AND substr(id, 19, 1) = '-' AND substr(id, 24, 1) = '-' AND substr(id, 15, 1) = '4' AND substr(id, 20, 1) IN ('8', '9', 'a', 'b')),
    plan_id TEXT NOT NULL REFERENCES mass_plan (id),
    parent_id TEXT UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('creation', 'edit', 'restoration')),
    session_id TEXT CHECK (session_id IS NULL OR (length(session_id) = 36 AND session_id NOT GLOB '*[^0-9a-f-]*' AND length(replace(session_id, '-', '')) = 32 AND substr(session_id, 9, 1) = '-' AND substr(session_id, 14, 1) = '-' AND substr(session_id, 19, 1) = '-' AND substr(session_id, 24, 1) = '-' AND substr(session_id, 15, 1) = '4' AND substr(session_id, 20, 1) IN ('8', '9', 'a', 'b'))),
    restored_from_id TEXT,
    content TEXT NOT NULL,
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64 AND content_sha256 NOT GLOB '*[^0-9a-f]*'),
    -- The title Cue's own picture, so that it is kept like a Theme's.
    title_asset_id TEXT REFERENCES managed_asset (id),
    created_at TEXT NOT NULL CHECK (created_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', created_at) IS created_at AND substr(created_at, 12, 2) <= '23'),
    CHECK ((kind = 'creation') = (parent_id IS NULL)),
    CHECK ((kind = 'edit') = (session_id IS NOT NULL)),
    CHECK ((kind = 'restoration') = (restored_from_id IS NOT NULL)),
    -- The composite keys below keep a chain inside its own record.
    UNIQUE (id, plan_id),
    FOREIGN KEY (parent_id, plan_id) REFERENCES mass_plan_revision (id, plan_id),
    FOREIGN KEY (restored_from_id, plan_id) REFERENCES mass_plan_revision (id, plan_id)
);

CREATE INDEX mass_plan_revision_by_plan ON mass_plan_revision (plan_id, created_at);
CREATE INDEX mass_plan_revision_by_restored_from ON mass_plan_revision (restored_from_id);
CREATE UNIQUE INDEX mass_plan_revision_one_root ON mass_plan_revision (plan_id) WHERE parent_id IS NULL;

CREATE INDEX mass_plan_revision_by_title_asset ON mass_plan_revision (title_asset_id);
