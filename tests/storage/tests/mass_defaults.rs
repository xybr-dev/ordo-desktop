//! T3.10a storage acceptance tests for the Parish's defaults. Every await runs
//! under a 10 s bound. Databases live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::mass_planning::MassDefaults;
use futures_lite::future::block_on;
use rusqlite::Connection;
use storage::{SeenDefaults, ShutdownOutcome, Storage, StorageConfig, StorageError};

const BOUND: Duration = Duration::from_secs(10);

/// Drives a Storage future to completion, failing the test after `BOUND`.
fn bounded<F>(future: F) -> F::Output
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(block_on(future));
    });
    rx.recv_timeout(BOUND)
        .expect("storage operation did not complete within 10 s")
}

/// Unique temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "ordo-defaults-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Windows can hold a handle to a just-closed database for a moment.
        for _ in 0..5 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn open(dir: &TempDir) -> Storage {
    let storage = Storage::spawn(StorageConfig::in_directory(&dir.0));
    bounded(storage.ready()).expect("storage ready");
    storage
}

fn close(storage: Storage) {
    assert_eq!(bounded(storage.shutdown()), ShutdownOutcome::Clean);
}

fn raw(dir: &TempDir) -> Connection {
    Connection::open(dir.0.join("parish.sqlite3")).expect("open the database")
}

fn some_defaults() -> MassDefaults {
    let mut defaults = MassDefaults::default();
    for name in ["Fr. Ramon", "Fr. Jun", "Bishop Cruz"] {
        defaults.add_presider(name).expect("add");
    }
    defaults.choose_default(Some(1)).expect("choose");
    defaults
        .set_location(Some("Main church"))
        .expect("location");
    defaults
}

fn replace(
    storage: &Storage,
    expected: &MassDefaults,
    new: &MassDefaults,
) -> Result<(), StorageError> {
    let seen = SeenDefaults::Read(expected.clone());
    bounded(storage.replace_mass_defaults(seen, new.clone()))
}

#[test]
fn the_defaults_come_back_in_their_order_after_a_restart() {
    let dir = TempDir::new("round-trip");
    let storage = open(&dir);
    assert_eq!(
        bounded(storage.mass_defaults()),
        Ok(MassDefaults::default())
    );
    let mut saved = some_defaults();
    replace(&storage, &MassDefaults::default(), &saved).expect("save");
    let before = saved.clone();
    saved.move_presider(2, 0).expect("move");
    saved.set_location(None).expect("clear");
    replace(&storage, &before, &saved).expect("save again");
    close(storage);

    let storage = open(&dir);
    assert_eq!(bounded(storage.mass_defaults()), Ok(saved));
    close(storage);
}

#[test]
fn a_replacement_made_from_an_old_state_writes_nothing() {
    let dir = TempDir::new("stale");
    let storage = open(&dir);
    let saved = some_defaults();
    replace(&storage, &MassDefaults::default(), &saved).expect("save");

    let mut other = MassDefaults::default();
    other.add_presider("Fr. Late").expect("add");
    assert_eq!(
        replace(&storage, &MassDefaults::default(), &other),
        Err(StorageError::StaleParishDefaults)
    );
    assert_eq!(bounded(storage.mass_defaults()), Ok(saved));
    close(storage);
}

#[test]
fn the_database_refuses_blank_and_doubled_names_and_a_second_default() {
    let dir = TempDir::new("constraints");
    let storage = open(&dir);
    replace(&storage, &MassDefaults::default(), &some_defaults()).expect("save");
    close(storage);
    let conn = raw(&dir);
    for (name, default) in [
        ("''", 0),
        ("'  '", 0),
        ("' Fr. Padded'", 0),
        ("'fr. ramon'", 0),
        ("'Fr. New'", 1),
    ] {
        let sql = format!(
            "INSERT INTO parish_regular_presider (position, name, is_default) \
             VALUES (9, {name}, {default})"
        );
        assert!(conn.execute(&sql, []).is_err(), "{sql}");
    }
    let blank = "UPDATE parish_default_location SET location = ' '";
    assert!(conn.execute(blank, []).is_err());
}

#[test]
fn a_damaged_row_is_reported_and_not_skipped() {
    let dir = TempDir::new("damaged");
    let storage = open(&dir);
    let saved = some_defaults();
    replace(&storage, &MassDefaults::default(), &saved).expect("save");
    close(storage);
    raw(&dir)
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON; \
             UPDATE parish_regular_presider SET name = ' ' WHERE position = 2",
        )
        .expect("damage");

    let storage = open(&dir);
    assert!(matches!(
        bounded(storage.mass_defaults()),
        Err(StorageError::DamagedParishDefaults)
    ));
    assert_eq!(
        replace(&storage, &saved, &MassDefaults::default()),
        Err(StorageError::DamagedParishDefaults)
    );
    close(storage);
    let kept: i64 = raw(&dir)
        .query_row("SELECT COUNT(*) FROM parish_regular_presider", [], |row| {
            row.get(0)
        })
        .expect("count");
    assert_eq!(kept, 3);
}

#[test]
fn damaged_defaults_are_replaced_only_by_a_caller_who_saw_them_damaged() {
    let dir = TempDir::new("repair");
    let storage = open(&dir);
    let saved = some_defaults();
    replace(&storage, &MassDefaults::default(), &saved).expect("save");
    let repair = |new: &MassDefaults| {
        bounded(storage.replace_mass_defaults(SeenDefaults::Damaged, new.clone()))
    };
    assert_eq!(
        repair(&MassDefaults::default()),
        Err(StorageError::StaleParishDefaults)
    );
    assert_eq!(bounded(storage.mass_defaults()), Ok(saved.clone()));

    raw(&dir)
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON; \
             UPDATE parish_regular_presider SET name = x'00ff' WHERE position = 0",
        )
        .expect("damage");
    assert_eq!(
        bounded(storage.mass_defaults()),
        Err(StorageError::DamagedParishDefaults)
    );
    assert_eq!(repair(&saved), Ok(()));
    assert_eq!(bounded(storage.mass_defaults()), Ok(saved));
    close(storage);
}

#[test]
fn a_save_interrupted_at_any_step_leaves_the_old_defaults() {
    let dir = TempDir::new("interrupted");
    let storage = open(&dir);
    let mut old = MassDefaults::default();
    old.add_presider("Fr. Before").expect("add");
    old.choose_default(Some(0)).expect("choose");
    old.set_location(Some("Chapel")).expect("location");
    replace(&storage, &MassDefaults::default(), &old).expect("save");
    let new = some_defaults();

    // Two removals, three presiders and the location.
    for step in 1..=6 {
        bounded(storage.inject_write_failure(step)).expect("arm");
        assert_eq!(
            replace(&storage, &old, &new),
            Err(StorageError::Sqlite("injected write failure".to_owned())),
            "step {step}"
        );
        assert_eq!(
            bounded(storage.mass_defaults()),
            Ok(old.clone()),
            "step {step}"
        );
    }
    replace(&storage, &old, &new).expect("save");
    assert_eq!(bounded(storage.mass_defaults()), Ok(new));
    close(storage);
}

#[test]
fn a_parish_made_before_the_defaults_opens_with_none() {
    let dir = TempDir::new("upgrade");
    close(open(&dir));
    raw(&dir)
        .execute_batch(
            "DROP TABLE parish_regular_presider; DROP TABLE parish_default_location; \
             DROP TABLE mass_plan_revision_origin; \
             DELETE FROM ordo_migrations WHERE id >= 15; PRAGMA user_version = 14",
        )
        .expect("downgrade");

    let storage = open(&dir);
    assert_eq!(
        bounded(storage.mass_defaults()),
        Ok(MassDefaults::default())
    );
    replace(&storage, &MassDefaults::default(), &some_defaults()).expect("save");
    close(storage);
}
