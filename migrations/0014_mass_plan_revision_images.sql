-- The images that Mass plan revisions name in an item's own copy of its content
-- (T3.15c), one row per image, so that they are kept like the images of a
-- general_presentation_revision. Written with the revision, removed with the
-- plan. A new table reads no existing row.
CREATE TABLE mass_plan_revision_image (
    revision_id TEXT NOT NULL REFERENCES mass_plan_revision (id),
    asset_id TEXT NOT NULL REFERENCES managed_asset (id),
    PRIMARY KEY (revision_id, asset_id)
);

CREATE INDEX mass_plan_revision_image_by_asset ON mass_plan_revision_image (asset_id);
