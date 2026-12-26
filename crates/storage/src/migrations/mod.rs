//! Numbered, checksummed, transactional migration runner.
//!
//! The ledger table `ordo_migrations` records each applied migration's id,
//! name, hex SHA-256 of its SQL bytes, and application time. Each migration
//! runs in its own immediate transaction together with its ledger row and
//! `PRAGMA user_version`, so a failure rolls back schema, data, and history.
//!
//! Authoring rules:
//! - Migration SQL must not contain `BEGIN`, `COMMIT`, or `ROLLBACK`. The
//!   runner owns the transaction; a nested transaction control statement would
//!   break the atomicity guarantee above.
//! - `PRAGMA foreign_keys` is a no-op inside a transaction, so policy pragmas
//!   are set before the apply transaction starts, never inside a migration.
//! - The ledger is inspected outside the apply transaction. That is acceptable
//!   for this single-owner spike, where only the storage worker opens the file.
//!   A concurrent second writer would need the inspection inside the
//!   transaction.

use rusqlite::{Connection, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::{AppliedMigration, SchemaStatus, StorageError, is_busy, map_error};

/// One numbered migration. Ids are strictly increasing.
pub(crate) struct Migration {
    pub(crate) id: u32,
    pub(crate) name: &'static str,
    pub(crate) sql: &'static str,
}

const LEDGER_DDL: &str = "CREATE TABLE IF NOT EXISTS ordo_migrations (\
    id INTEGER PRIMARY KEY, \
    name TEXT NOT NULL, \
    checksum TEXT NOT NULL, \
    applied_at TEXT NOT NULL)";

/// The migrations bundled into this build, in order.
pub(crate) fn bundled() -> Vec<Migration> {
    let migrations = vec![
        Migration {
            id: 1,
            name: "0001_parish_profile",
            sql: include_str!("../../../../migrations/0001_parish_profile.sql"),
        },
        Migration {
            id: 2,
            name: "0002_parish_note",
            sql: include_str!("../../../../migrations/0002_parish_note.sql"),
        },
        Migration {
            id: 3,
            name: "0003_parish_foundation",
            sql: include_str!("../../../../migrations/0003_parish_foundation.sql"),
        },
        Migration {
            id: 4,
            name: "0004_edit_revisions",
            sql: include_str!("../../../../migrations/0004_edit_revisions.sql"),
        },
        Migration {
            id: 5,
            name: "0005_library_details",
            sql: include_str!("../../../../migrations/0005_library_details.sql"),
        },
        Migration {
            id: 6,
            name: "0006_arrangement_details",
            sql: include_str!("../../../../migrations/0006_arrangement_details.sql"),
        },
        Migration {
            id: 7,
            name: "0007_section_pagination",
            sql: include_str!("../../../../migrations/0007_section_pagination.sql"),
        },
        Migration {
            id: 8,
            name: "0008_drop_placeholder_tables",
            sql: include_str!("../../../../migrations/0008_drop_placeholder_tables.sql"),
        },
        Migration {
            id: 9,
            name: "0009_theme_revisions",
            sql: include_str!("../../../../migrations/0009_theme_revisions.sql"),
        },
        Migration {
            id: 10,
            name: "0010_mass_templates",
            sql: include_str!("../../../../migrations/0010_mass_templates.sql"),
        },
        Migration {
            id: 11,
            name: "0011_celebrations_and_mass_plans",
            sql: include_str!("../../../../migrations/0011_celebrations_and_mass_plans.sql"),
        },
        Migration {
            id: 12,
            name: "0012_reusable_content",
            sql: include_str!("../../../../migrations/0012_reusable_content.sql"),
        },
        Migration {
            id: 13,
            name: "0013_mass_planning_archive",
            sql: include_str!("../../../../migrations/0013_mass_planning_archive.sql"),
        },
        Migration {
            id: 14,
            name: "0014_mass_plan_revision_images",
            sql: include_str!("../../../../migrations/0014_mass_plan_revision_images.sql"),
        },
        Migration {
            id: 15,
            name: "0015_parish_mass_defaults",
            sql: include_str!("../../../../migrations/0015_parish_mass_defaults.sql"),
        },
        Migration {
            id: 16,
            name: "0016_mass_plan_revision_origins",
            sql: include_str!("../../../../migrations/0016_mass_plan_revision_origins.sql"),
        },
    ];
    debug_assert!(
        migrations.windows(2).all(|pair| pair[0].id < pair[1].id),
        "bundled migration ids must be strictly increasing"
    );
    migrations
}

/// Checksums of earlier texts of an applied migration that existing databases
/// carry, each accepted for that id only. The ledger row is left as it is.
/// Ids 1 and 2 were applied from CRLF checkouts; id 3 once also created the
/// placeholder tables that migration 8 drops.
const SUPERSEDED_CHECKSUMS: &[(u32, &str)] = &[
    (
        1,
        "74de59f82c4076eb93ec6078f2a3b524611749b2a1af04c4fd5ce6d9ee4bca10",
    ),
    (
        2,
        "61e0c52a144ab66d1cc7b794a3715268ffc721743b8d1ce8caf1ec71a0665f21",
    ),
    (
        3,
        "05696e067e7304a23c5289103d2ea5e7fab2c5aa7c50e73d068c28794e62a04b",
    ),
];

/// Hex-encoded SHA-256 of the migration SQL bytes.
pub(crate) fn checksum(sql: &str) -> String {
    Sha256::digest(sql.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Open sequence: validate the ledger, set policy pragmas, apply pending
/// migrations in order, and return the resulting status.
pub(crate) fn open_and_migrate(
    conn: &mut Connection,
    migrations: &[Migration],
) -> Result<SchemaStatus, StorageError> {
    let mut ordered: Vec<&Migration> = migrations.iter().collect();
    ordered.sort_by_key(|migration| migration.id);

    let applied = inspect(conn, &ordered)?;

    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(map_error)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
        row.get::<_, String>(0)
    })
    .map_err(map_error)?;
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(map_error)?;

    for migration in ordered {
        if applied.iter().any(|row| row.id == migration.id) {
            continue;
        }
        apply(conn, migration)?;
    }
    status(conn)
}

/// Read-only validation of the database against the bundled migrations. Runs
/// before anything is mutated. Refuses, in order:
/// 1. a `user_version` or ledger id above the bundled head (`NewerSchema`);
/// 2. a ledger that is not a contiguous prefix of the bundled ids
///    (`UnknownMigrationLedger`);
/// 3. a recorded checksum that differs from the bundled SQL and is not one of
///    that id's [`SUPERSEDED_CHECKSUMS`] (`ChecksumMismatch`).
fn inspect(
    conn: &Connection,
    migrations: &[&Migration],
) -> Result<Vec<AppliedMigration>, StorageError> {
    let applied = read_ledger(conn)?;
    let head = migrations.last().map_or(0, |migration| migration.id);

    let user_version = user_version(conn)?;
    if user_version > i64::from(head) {
        return Err(StorageError::NewerSchema {
            found: u32::try_from(user_version).unwrap_or(u32::MAX),
            supported: head,
        });
    }
    if let Some(found) = applied.iter().map(|row| row.id).max()
        && found > head
    {
        return Err(StorageError::NewerSchema {
            found,
            supported: head,
        });
    }

    for (position, row) in applied.iter().enumerate() {
        let expected = migrations.get(position).map(|migration| migration.id);
        if expected != Some(row.id) {
            return Err(StorageError::UnknownMigrationLedger { id: row.id });
        }
    }
    for (migration, row) in migrations.iter().zip(&applied) {
        if checksum(migration.sql) != row.checksum
            && !SUPERSEDED_CHECKSUMS.contains(&(row.id, row.checksum.as_str()))
        {
            return Err(StorageError::ChecksumMismatch { id: row.id });
        }
    }
    Ok(applied)
}

fn user_version(conn: &Connection) -> Result<i64, StorageError> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_error)
}

fn read_ledger(conn: &Connection) -> Result<Vec<AppliedMigration>, StorageError> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'ordo_migrations'",
            [],
            |row| row.get(0),
        )
        .map_err(map_error)?;
    if exists == 0 {
        return Ok(Vec::new());
    }

    let mut statement = conn
        .prepare("SELECT id, name, checksum FROM ordo_migrations ORDER BY id")
        .map_err(map_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(map_error)?;

    let mut applied = Vec::new();
    for row in rows {
        let (id, name, checksum) = row.map_err(map_error)?;
        let id = u32::try_from(id)
            .map_err(|_| StorageError::Sqlite(format!("invalid ledger id {id}")))?;
        applied.push(AppliedMigration { id, name, checksum });
    }
    Ok(applied)
}

/// Applies one migration atomically: schema SQL, ledger row, and
/// `user_version` commit together or not at all.
fn apply(conn: &mut Connection, migration: &Migration) -> Result<(), StorageError> {
    let id = migration.id;
    let failed = |error: rusqlite::Error| migration_error(id, error);

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(failed)?;
    tx.execute_batch(LEDGER_DDL).map_err(failed)?;
    tx.execute_batch(migration.sql).map_err(failed)?;
    tx.execute(
        "INSERT INTO ordo_migrations (id, name, checksum, applied_at) \
         VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![i64::from(id), migration.name, checksum(migration.sql)],
    )
    .map_err(failed)?;
    tx.pragma_update(None, "user_version", id).map_err(failed)?;
    tx.commit().map_err(failed)?;
    Ok(())
}

fn migration_error(id: u32, error: rusqlite::Error) -> StorageError {
    if is_busy(&error) {
        StorageError::Busy
    } else {
        StorageError::MigrationFailed {
            id,
            message: error.to_string(),
        }
    }
}

/// Reports the ledger and connection policy. Reads only.
pub(crate) fn status(conn: &Connection) -> Result<SchemaStatus, StorageError> {
    let applied = read_ledger(conn)?;
    let version = applied.last().map_or(0, |row| row.id);
    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(map_error)?;
    let foreign_keys: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .map_err(map_error)?;
    Ok(SchemaStatus {
        version,
        applied,
        journal_mode,
        foreign_keys: foreign_keys != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    fn open(dir: &TempDir) -> Connection {
        let conn = Connection::open(dir.path().join("migrate.sqlite3"));
        assert!(conn.is_ok());
        conn.unwrap_or_else(|_| unreachable!())
    }

    fn scalar_i64(conn: &Connection, sql: &str) -> i64 {
        let value = conn.query_row(sql, [], |row| row.get(0));
        assert!(value.is_ok(), "query failed: {sql}");
        value.unwrap_or(-1)
    }

    #[test]
    fn fresh_database_applies_in_order_and_records_checksums() {
        let dir = TempDir::new("fresh");
        let mut conn = open(&dir);
        let status = open_and_migrate(&mut conn, &bundled());
        assert!(status.is_ok());
        let status = status.unwrap_or_else(|_| unreachable!());

        assert_eq!(status.version, 16);
        assert_eq!(status.applied.len(), 16);
        assert_eq!(status.applied[0].id, 1);
        assert_eq!(status.applied[0].name, "0001_parish_profile");
        assert_eq!(status.applied[1].id, 2);
        assert_eq!(status.applied[1].name, "0002_parish_note");
        assert_eq!(status.applied[2].id, 3);
        assert_eq!(status.applied[2].name, "0003_parish_foundation");
        assert_eq!(status.applied[3].id, 4);
        assert_eq!(status.applied[3].name, "0004_edit_revisions");
        assert_eq!(status.applied[4].id, 5);
        assert_eq!(status.applied[4].name, "0005_library_details");
        assert_eq!(status.applied[5].id, 6);
        assert_eq!(status.applied[5].name, "0006_arrangement_details");
        assert_eq!(status.applied[6].id, 7);
        assert_eq!(status.applied[6].name, "0007_section_pagination");
        assert_eq!(status.applied[7].id, 8);
        assert_eq!(status.applied[7].name, "0008_drop_placeholder_tables");
        assert_eq!(status.applied[8].id, 9);
        assert_eq!(status.applied[8].name, "0009_theme_revisions");
        assert_eq!(status.applied[9].id, 10);
        assert_eq!(status.applied[9].name, "0010_mass_templates");
        assert_eq!(status.applied[10].id, 11);
        assert_eq!(status.applied[10].name, "0011_celebrations_and_mass_plans");
        assert_eq!(status.applied[11].id, 12);
        assert_eq!(status.applied[11].name, "0012_reusable_content");
        assert_eq!(status.applied[12].id, 13);
        assert_eq!(status.applied[12].name, "0013_mass_planning_archive");
        assert_eq!(status.applied[13].id, 14);
        assert_eq!(status.applied[13].name, "0014_mass_plan_revision_images");
        assert_eq!(status.applied[14].id, 15);
        assert_eq!(status.applied[14].name, "0015_parish_mass_defaults");
        assert_eq!(status.applied[15].id, 16);
        assert_eq!(status.applied[15].name, "0016_mass_plan_revision_origins");
        let bundled = bundled();
        assert_eq!(status.applied[0].checksum, checksum(bundled[0].sql));
        assert_eq!(status.applied[1].checksum, checksum(bundled[1].sql));
        assert_eq!(status.applied[2].checksum, checksum(bundled[2].sql));
        assert_eq!(status.applied[3].checksum, checksum(bundled[3].sql));
        assert_eq!(status.applied[4].checksum, checksum(bundled[4].sql));
        assert_eq!(status.applied[5].checksum, checksum(bundled[5].sql));
        assert_eq!(status.applied[6].checksum, checksum(bundled[6].sql));
        assert_eq!(status.applied[7].checksum, checksum(bundled[7].sql));
        assert_eq!(status.applied[8].checksum, checksum(bundled[8].sql));
        assert_eq!(status.applied[9].checksum, checksum(bundled[9].sql));
        assert_eq!(status.applied[0].checksum.len(), 64);
        assert_eq!(status.journal_mode, "wal");
        assert!(status.foreign_keys);
        assert_eq!(scalar_i64(&conn, "PRAGMA user_version"), 16);
    }

    #[test]
    fn rerunning_at_head_is_a_no_op() {
        let dir = TempDir::new("rerun");
        let mut conn = open(&dir);
        let first = open_and_migrate(&mut conn, &bundled());
        let stamps = |conn: &Connection| {
            let mut statement = conn
                .prepare("SELECT applied_at FROM ordo_migrations ORDER BY id")
                .unwrap_or_else(|_| unreachable!());
            statement
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap_or_else(|_| unreachable!())
                .map(|row| row.unwrap_or_default())
                .collect::<Vec<_>>()
        };
        let before = stamps(&conn);
        let second = open_and_migrate(&mut conn, &bundled());
        assert_eq!(first, second);
        assert_eq!(before, stamps(&conn));
    }

    #[test]
    fn failed_migration_rolls_back_schema_data_and_ledger() {
        let dir = TempDir::new("rollback");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        assert!(
            conn.execute(
                "INSERT INTO parish_profile (id, name) VALUES (1, 'Kept')",
                []
            )
            .is_ok()
        );

        let mut broken = bundled();
        broken.push(Migration {
            id: 17,
            name: "0017_broken",
            sql: "CREATE TABLE extra_table (x INTEGER); INSERT INTO missing_table VALUES (1);",
        });
        let result = open_and_migrate(&mut conn, &broken);
        assert!(
            matches!(result, Err(StorageError::MigrationFailed { id: 17, .. })),
            "unexpected result: {result:?}"
        );

        let extra = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'extra_table'",
        );
        assert_eq!(extra, 0);
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM ordo_migrations"),
            16
        );
        assert_eq!(scalar_i64(&conn, "PRAGMA user_version"), 16);
        assert_eq!(
            scalar_i64(
                &conn,
                "SELECT COUNT(*) FROM parish_profile WHERE name = 'Kept'"
            ),
            1
        );
    }

    #[test]
    fn newer_schema_is_refused_without_mutation() {
        let dir = TempDir::new("newer");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        assert!(
            conn.execute(
                "INSERT INTO ordo_migrations (id, name, checksum, applied_at) \
                 VALUES (999, 'future', 'x', 'now')",
                []
            )
            .is_ok()
        );
        let tables_before = scalar_i64(&conn, "SELECT COUNT(*) FROM sqlite_master");

        let result = open_and_migrate(&mut conn, &bundled());
        assert_eq!(
            result,
            Err(StorageError::NewerSchema {
                found: 999,
                supported: 16
            })
        );
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM ordo_migrations"),
            17
        );
        assert_eq!(scalar_i64(&conn, "PRAGMA user_version"), 16);
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM sqlite_master"),
            tables_before
        );
    }

    #[test]
    fn user_version_above_head_is_refused_without_mutation() {
        let dir = TempDir::new("user-version-newer");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        assert!(conn.pragma_update(None, "user_version", 17).is_ok());
        let tables_before = scalar_i64(&conn, "SELECT COUNT(*) FROM sqlite_master");

        assert_eq!(
            open_and_migrate(&mut conn, &bundled()),
            Err(StorageError::NewerSchema {
                found: 17,
                supported: 16
            })
        );
        assert_eq!(scalar_i64(&conn, "PRAGMA user_version"), 17);
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM ordo_migrations"),
            16
        );
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM sqlite_master"),
            tables_before
        );
    }

    #[test]
    fn non_prefix_ledger_is_refused() {
        let dir = TempDir::new("gap-ledger");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        // Ledger becomes [2] with no row 1: not a prefix of the bundled ids.
        assert!(
            conn.execute("DELETE FROM ordo_migrations WHERE id = 1", [])
                .is_ok()
        );

        assert_eq!(
            open_and_migrate(&mut conn, &bundled()),
            Err(StorageError::UnknownMigrationLedger { id: 2 })
        );
        assert_eq!(
            scalar_i64(&conn, "SELECT COUNT(*) FROM ordo_migrations"),
            15
        );
    }

    #[test]
    fn bundled_ids_are_strictly_increasing() {
        let ids: Vec<u32> = bundled().iter().map(|migration| migration.id).collect();
        assert!(!ids.is_empty());
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "ids: {ids:?}");
    }

    #[test]
    fn bundled_sql_contains_no_transaction_control() {
        for migration in bundled() {
            let tokens = migration
                .sql
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map(|token| token.to_ascii_uppercase());
            for token in tokens {
                assert!(
                    !matches!(token.as_str(), "BEGIN" | "COMMIT" | "ROLLBACK"),
                    "migration {} contains transaction control `{token}`",
                    migration.name
                );
            }
        }
    }

    const SUPERSEDED_0003: &str = include_str!("fixtures/0003_parish_foundation.superseded.sql");

    /// Applies `sql` as migration `id` and records `recorded` in the ledger,
    /// as a build that bundled that text would have.
    fn apply_recorded(conn: &mut Connection, id: u32, sql: &'static str, recorded: &str) {
        let migration = Migration {
            id,
            name: bundled()[id as usize - 1].name,
            sql,
        };
        assert!(apply(conn, &migration).is_ok(), "apply {id}");
        assert_eq!(
            conn.execute(
                "UPDATE ordo_migrations SET checksum = ?1 WHERE id = ?2",
                params![recorded, i64::from(id)],
            )
            .ok(),
            Some(1)
        );
    }

    fn schema(conn: &Connection) -> Vec<(String, String, String, Option<String>)> {
        let mut statement = conn
            .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
            .unwrap_or_else(|_| unreachable!());
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap_or_else(|_| unreachable!())
            .map(|row| row.unwrap_or_else(|_| unreachable!()))
            .collect()
    }

    #[test]
    fn a_database_from_the_superseded_migration_3_opens_and_matches_a_fresh_one() {
        const SONG: &str = "41414141-4141-4141-8141-414141414141";
        let dir = TempDir::new("superseded-3");
        let mut conn = open(&dir);
        let old_checksum = checksum(SUPERSEDED_0003);
        assert_eq!(
            old_checksum,
            "05696e067e7304a23c5289103d2ea5e7fab2c5aa7c50e73d068c28794e62a04b"
        );
        for migration in bundled().iter().take(7) {
            let sql = if migration.id == 3 {
                SUPERSEDED_0003
            } else {
                migration.sql
            };
            apply_recorded(&mut conn, migration.id, sql, &checksum(sql));
        }
        assert!(
            conn.execute(
                "INSERT INTO song (id, title, created_at) \
                 VALUES (?1, 'Kept', '2023-11-14T22:13:20.000Z')",
                params![SONG],
            )
            .is_ok()
        );

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));
        assert_eq!(
            scalar_i64(
                &conn,
                "SELECT COUNT(*) FROM song WHERE title = 'Kept' \
                 AND id = '41414141-4141-4141-8141-414141414141'"
            ),
            1
        );
        // The ledger still says what was really applied.
        let ledger = read_ledger(&conn).unwrap_or_default();
        assert_eq!(ledger[2].checksum, old_checksum);

        let fresh_dir = TempDir::new("superseded-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_10_database_upgrades_to_the_same_schema_as_a_fresh_one() {
        let dir = TempDir::new("upgrade-10");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..10]).is_ok());

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));

        let fresh_dir = TempDir::new("upgrade-10-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_9_database_upgrades_to_the_same_schema_as_a_fresh_one() {
        let dir = TempDir::new("upgrade-9");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..9]).is_ok());

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));

        let fresh_dir = TempDir::new("upgrade-9-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_8_database_upgrades_to_the_same_schema_as_a_fresh_one() {
        let dir = TempDir::new("upgrade-8");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..8]).is_ok());

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));

        let fresh_dir = TempDir::new("upgrade-8-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_8_database_with_an_old_theme_row_upgrades_and_keeps_its_picture() {
        const ID: &str = "41414141-4141-4141-8141-414141414141";
        let dir = TempDir::new("upgrade-8-theme");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..8]).is_ok());
        assert_eq!(
            conn.execute(
                "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
                 VALUES (?1, ?2, 3, 'image/png', '2023-11-14T22:13:20.000Z')",
                params![ID, "a".repeat(64)],
            )
            .ok(),
            Some(1)
        );
        assert_eq!(
            conn.execute(
                "INSERT INTO theme (id, name, background_asset_id, created_at) \
                 VALUES (?1, 'Old', ?1, '2023-11-14T22:13:20.000Z')",
                params![ID],
            )
            .ok(),
            Some(1)
        );

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));
        assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM managed_asset"), 1);
        assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM theme"), 0);

        let fresh_dir = TempDir::new("upgrade-8-theme-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_11_database_with_content_upgrades_and_keeps_it() {
        const ID: &str = "41414141-4141-4141-8141-414141414141";
        let dir = TempDir::new("upgrade-11");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..11]).is_ok());
        assert_eq!(
            conn.execute(
                "INSERT INTO celebration (id, created_at) VALUES (?1, '2026-12-25T00:00:00.000Z')",
                params![ID],
            )
            .ok(),
            Some(1)
        );
        assert_eq!(
            conn.execute(
                "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
                 VALUES (?1, ?2, 3, 'image/png', '2026-12-25T00:00:00.000Z')",
                params![ID, "a".repeat(64)],
            )
            .ok(),
            Some(1)
        );

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));
        assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM celebration"), 1);
        assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM managed_asset"), 1);
        assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM response_entry"), 0);

        let fresh_dir = TempDir::new("upgrade-11-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn a_schema_12_database_with_celebrations_and_plans_upgrades_with_them_active() {
        const ID: &str = "41414141-4141-4141-8141-414141414141";
        let dir = TempDir::new("upgrade-12");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()[..12]).is_ok());
        assert_eq!(
            conn.execute(
                "INSERT INTO celebration (id, created_at) VALUES (?1, '2026-12-25T00:00:00.000Z')",
                params![ID],
            )
            .ok(),
            Some(1)
        );
        assert_eq!(
            conn.execute(
                "INSERT INTO mass_plan (id, celebration_id, created_at) \
                 VALUES (?1, ?1, '2026-12-25T00:00:00.000Z')",
                params![ID],
            )
            .ok(),
            Some(1)
        );

        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));
        for table in [
            "SELECT COUNT(*) FROM celebration WHERE archived_at IS NULL",
            "SELECT COUNT(*) FROM mass_plan WHERE archived_at IS NULL",
        ] {
            assert_eq!(scalar_i64(&conn, table), 1);
        }
        let fresh_dir = TempDir::new("upgrade-12-fresh");
        let mut fresh = open(&fresh_dir);
        assert!(open_and_migrate(&mut fresh, &bundled()).is_ok());
        assert_eq!(schema(&conn), schema(&fresh));
    }

    #[test]
    fn crlf_checksums_of_migrations_1_and_2_are_accepted() {
        let dir = TempDir::new("crlf");
        let mut conn = open(&dir);
        let recorded = [
            "74de59f82c4076eb93ec6078f2a3b524611749b2a1af04c4fd5ce6d9ee4bca10",
            "61e0c52a144ab66d1cc7b794a3715268ffc721743b8d1ce8caf1ec71a0665f21",
        ];
        for (migration, recorded) in bundled().iter().zip(recorded) {
            assert_eq!(checksum(&migration.sql.replace('\n', "\r\n")), recorded);
            apply_recorded(&mut conn, migration.id, migration.sql, recorded);
        }
        let status = open_and_migrate(&mut conn, &bundled());
        assert_eq!(status.map(|status| status.version), Ok(16));
        // And again once the database is at the head.
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
    }

    #[test]
    fn a_superseded_checksum_on_another_id_is_refused() {
        let superseded = [
            (
                1,
                "74de59f82c4076eb93ec6078f2a3b524611749b2a1af04c4fd5ce6d9ee4bca10",
            ),
            (
                2,
                "61e0c52a144ab66d1cc7b794a3715268ffc721743b8d1ce8caf1ec71a0665f21",
            ),
            (
                3,
                "05696e067e7304a23c5289103d2ea5e7fab2c5aa7c50e73d068c28794e62a04b",
            ),
        ];
        let dir = TempDir::new("superseded-wrong-id");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        for (own, value) in superseded {
            for id in 1..=8_u32 {
                if id == own {
                    continue;
                }
                let original = checksum(bundled()[id as usize - 1].sql);
                let set = |conn: &Connection, value: &str| {
                    conn.execute(
                        "UPDATE ordo_migrations SET checksum = ?1 WHERE id = ?2",
                        params![value, i64::from(id)],
                    )
                    .ok()
                };
                assert_eq!(set(&conn, value), Some(1));
                assert_eq!(
                    open_and_migrate(&mut conn, &bundled()),
                    Err(StorageError::ChecksumMismatch { id })
                );
                assert_eq!(set(&conn, &original), Some(1));
            }
        }
    }

    #[test]
    fn checksum_mismatch_is_refused() {
        let dir = TempDir::new("checksum");
        let mut conn = open(&dir);
        assert!(open_and_migrate(&mut conn, &bundled()).is_ok());
        assert!(
            conn.execute(
                "UPDATE ordo_migrations SET checksum = 'tampered' WHERE id = 1",
                []
            )
            .is_ok()
        );
        assert_eq!(
            open_and_migrate(&mut conn, &bundled()),
            Err(StorageError::ChecksumMismatch { id: 1 })
        );
    }
}
