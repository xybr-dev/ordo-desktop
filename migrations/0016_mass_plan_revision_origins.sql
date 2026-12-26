-- Where the words of a Mass plan revision came from, when a liturgy file was
-- copied into it (T3.14c). Information only. Written with the revision, removed
-- with the plan. A new table reads no existing row.
CREATE TABLE mass_plan_revision_origin (
    revision_id TEXT NOT NULL PRIMARY KEY REFERENCES mass_plan_revision (id),
    file_name TEXT NOT NULL CHECK (file_name <> '' AND length(file_name) <= 255),
    document_id TEXT NOT NULL,
    source TEXT
);
