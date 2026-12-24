-- Archive for Celebrations and Mass plans (T3.7a). Archiving is visibility, not
-- content, so it is on the row and writes no revision.
ALTER TABLE celebration ADD COLUMN archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23'));
ALTER TABLE mass_plan ADD COLUMN archived_at TEXT CHECK (archived_at IS NULL OR (archived_at GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]:[0-5][0-9].[0-9][0-9][0-9]Z' AND strftime('%Y-%m-%dT%H:%M:%fZ', archived_at) IS archived_at AND substr(archived_at, 12, 2) <= '23'));
