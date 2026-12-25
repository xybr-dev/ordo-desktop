-- The Parish's Regular Presiders and Default Mass location (T3.10a, Decision 89).
-- New tables only, so a Parish made before them has empty defaults.
CREATE TABLE parish_regular_presider (
    position INTEGER NOT NULL PRIMARY KEY CHECK (position >= 0),
    name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (name <> '' AND name = trim(name, char(32, 9, 10, 11, 12, 13))),
    is_default INTEGER NOT NULL CHECK (is_default IN (0, 1))
);

CREATE UNIQUE INDEX parish_regular_presider_one_default ON parish_regular_presider (is_default) WHERE is_default = 1;

CREATE TABLE parish_default_location (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    location TEXT NOT NULL CHECK (location <> '' AND location = trim(location, char(32, 9, 10, 11, 12, 13)))
);
