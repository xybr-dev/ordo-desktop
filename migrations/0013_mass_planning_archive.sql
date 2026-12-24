-- Archive for Celebrations and Mass plans (T3.7a). Archiving is visibility, not
-- content, so it is on the row and writes no revision.
--
-- The columns have no CHECK: adding one with a CHECK makes SQLite test every
-- existing row against all of the table's CHECKs, so one damaged row would stop
-- the Parish from opening. An unreadable value is damage of that record alone.
ALTER TABLE celebration ADD COLUMN archived_at TEXT;
ALTER TABLE mass_plan ADD COLUMN archived_at TEXT;
