-- An earlier text of migration 3 also created three empty placeholder tables.
-- Nothing ever wrote to them. Dropping them leaves databases from either text
-- with the same schema; their real tables arrive with the tasks that own them.
DROP TABLE IF EXISTS presentation_snapshot;
DROP TABLE IF EXISTS celebration_package;
DROP TABLE IF EXISTS parish_backup;
