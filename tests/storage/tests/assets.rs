//! T2.1c managed asset and cache acceptance tests. Every await runs under a
//! 10 s bound so a hang fails the test instead of blocking the run. Databases
//! and asset directories live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::identity::ManagedAssetId;
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, OpenFlags};
use storage::{
    AssetUpload, ContentHash, NewTheme, ShutdownOutcome, Storage, StorageConfig, StorageError,
    ThemeRecord,
};

const BOUND: Duration = Duration::from_secs(10);

/// SHA-256 of the ASCII bytes `abc` (FIPS 180-4 test vector).
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// Runs `work` on its own thread; returns a receiver so the caller can bound the wait.
fn spawn_bounded<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}

/// Drives a Storage future to completion, failing the test after `BOUND`.
fn bounded<F>(future: F) -> F::Output
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    spawn_bounded(move || block_on(future))
        .recv_timeout(BOUND)
        .expect("storage operation did not complete within 10 s")
}

/// Unique temporary directory under `std::env::temp_dir()`, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "ordo-assets-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn config(&self) -> StorageConfig {
        StorageConfig::in_directory(&self.0)
    }

    fn db(&self) -> PathBuf {
        self.0.join("parish.sqlite3")
    }

    fn assets(&self) -> PathBuf {
        self.0.join("assets")
    }

    fn staging(&self) -> PathBuf {
        self.0.join("assets").join(".staging")
    }

    fn cache(&self) -> PathBuf {
        self.0.join("cache")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Windows can hold a handle to a just-closed database for a moment, so
        // removal is retried briefly rather than failing or leaking the directory.
        for _ in 0..5 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn open(dir: &TempDir) -> Storage {
    let storage = Storage::spawn(dir.config());
    bounded(storage.ready()).expect("storage ready");
    storage
}

fn close(storage: Storage) {
    assert_eq!(bounded(storage.shutdown()), ShutdownOutcome::Clean);
}

fn png(bytes: &[u8]) -> Option<AssetUpload> {
    Some(AssetUpload {
        bytes: bytes.to_vec(),
        media_type: "image/png".to_owned(),
    })
}

/// Ordo Black's settings, over an image when there is a picture to store.
/// Storage replaces the placeholder asset with the new one.
fn theme_input(name: &str, background: Option<AssetUpload>) -> NewTheme {
    let settings = ordo_black().settings().clone();
    let settings = if background.is_some() {
        settings.with_background(Background::Image {
            asset: ManagedAssetId::parse("00000000-0000-4000-8000-000000000000").expect("id"),
            focal: FocalPoint::new(50, 50).expect("focal"),
            overlay: None,
            fallback: Rgb::BLACK,
        })
    } else {
        settings
    };
    NewTheme {
        name: name.to_owned(),
        settings,
        background,
    }
}

fn create(storage: &Storage, name: &str, bytes: &[u8]) -> ThemeRecord {
    bounded(storage.create_theme(theme_input(name, png(bytes)))).expect("theme")
}

/// Names of the entries directly in `assets/`, sorted, `.staging` excluded.
fn asset_names(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir.assets())
        .expect("read assets")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("utf8")
        })
        .filter(|name| name != ".staging" && name != ".unreferenced")
        .collect();
    names.sort();
    names
}

fn quarantine(dir: &TempDir) -> PathBuf {
    dir.assets().join(".unreferenced")
}

/// Makes `link` a directory redirect to `target`: a junction on Windows,
/// which needs no privilege, and a symlink elsewhere.
fn redirect(link: &std::path::Path, target: &std::path::Path) {
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("symlink");
}

fn staging_is_empty(dir: &TempDir) -> bool {
    fs::read_dir(dir.staging()).expect("read staging").count() == 0
}

/// Theme row count, read through a separate read-only connection.
fn theme_count(dir: &TempDir) -> i64 {
    let conn = Connection::open_with_flags(dir.db(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("read-only open");
    conn.query_row("SELECT COUNT(*) FROM theme", [], |row| row.get(0))
        .expect("count")
}

/// Asset row count, read through a separate read-only connection.
fn asset_count(dir: &TempDir) -> i64 {
    let conn = Connection::open_with_flags(dir.db(), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("read-only open");
    conn.query_row("SELECT COUNT(*) FROM managed_asset", [], |row| row.get(0))
        .expect("count")
}

fn background_id(theme: &ThemeRecord) -> ManagedAssetId {
    theme.background.as_ref().expect("background").id
}

#[test]
fn theme_background_commits_with_its_asset() {
    let dir = TempDir::new("commit");
    let storage = open(&dir);
    let created = create(&storage, "Easter", b"abc");

    let asset = created.background.clone().expect("background");
    assert_eq!(
        asset.sha256,
        ABC_SHA256.parse::<ContentHash>().expect("hash")
    );
    assert_eq!(asset.byte_len, 3);
    assert_eq!(asset.media_type, "image/png");
    assert_eq!(
        bounded(storage.theme(created.theme.id())),
        Ok(created.clone())
    );
    assert_eq!(bounded(storage.read_asset(asset.id)), Ok(b"abc".to_vec()));
    assert_eq!(asset_names(&dir), vec![asset.id.to_string()]);
    assert!(staging_is_empty(&dir));
    close(storage);

    let reopened = open(&dir);
    assert_eq!(bounded(reopened.theme(created.theme.id())), Ok(created));
    assert_eq!(bounded(reopened.read_asset(asset.id)), Ok(b"abc".to_vec()));
    assert_eq!(asset_names(&dir), vec![asset.id.to_string()]);
    assert!(staging_is_empty(&dir));
    let report = bounded(reopened.verify_assets()).expect("report");
    assert_eq!(report.checked, 1);
    assert!(report.missing.is_empty() && report.corrupt.is_empty());
    close(reopened);
}

#[test]
fn theme_without_background_is_a_plain_row() {
    let dir = TempDir::new("plain");
    let storage = open(&dir);
    let created = bounded(storage.create_theme(theme_input("Plain", None))).expect("theme");
    assert_eq!(created.background, None);
    assert_eq!(bounded(storage.theme(created.theme.id())), Ok(created));
    assert!(asset_names(&dir).is_empty());
    close(storage);
}

#[test]
fn failed_asset_write_leaves_nothing() {
    let dir = TempDir::new("write-fail");
    let storage = open(&dir);
    let kept = create(&storage, "Kept", b"kept bytes");
    let before = asset_names(&dir);

    bounded(storage.inject_asset_write_failure()).expect("arm");
    let failed = bounded(storage.create_theme(theme_input("Doomed", png(b"doomed bytes"))));
    assert!(
        matches!(failed, Err(StorageError::AssetWrite(_))),
        "{failed:?}"
    );

    assert_eq!(asset_names(&dir), before);
    assert!(staging_is_empty(&dir));
    assert_eq!(bounded(storage.verify_assets()).expect("report").checked, 1);
    assert_eq!(
        bounded(storage.read_asset(background_id(&kept))),
        Ok(b"kept bytes".to_vec())
    );
    close(storage);
    assert_eq!(theme_count(&dir), 1);
    assert_eq!(asset_count(&dir), 1);
}

#[test]
fn failed_row_write_removes_the_file() {
    let dir = TempDir::new("row-fail");
    let storage = open(&dir);
    create(&storage, "Kept", b"kept bytes");
    let before = asset_names(&dir);

    for step in [1, 2, 3] {
        bounded(storage.inject_write_failure(step)).expect("arm");
        let failed = bounded(storage.create_theme(theme_input("Doomed", png(b"doomed bytes"))));
        assert_eq!(
            failed,
            Err(StorageError::Sqlite("injected write failure".to_owned())),
            "step {step}"
        );
        assert_eq!(asset_names(&dir), before, "step {step}");
        assert!(staging_is_empty(&dir), "step {step}");
    }
    assert_eq!(bounded(storage.verify_assets()).expect("report").checked, 1);
    close(storage);
    assert_eq!(theme_count(&dir), 1);
    assert_eq!(asset_count(&dir), 1);
}

#[test]
fn orphan_files_are_swept_on_open() {
    let dir = TempDir::new("sweep");
    let storage = open(&dir);
    let kept = create(&storage, "Kept", b"kept bytes");
    close(storage);

    let orphan = dir.assets().join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f");
    let part = dir
        .staging()
        .join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f.part");
    let notes = dir.assets().join("notes.txt");
    fs::write(&orphan, b"orphan").expect("orphan");
    fs::write(&part, b"half").expect("part");
    fs::write(&notes, b"keep me").expect("notes");

    let reopened = open(&dir);
    assert!(!orphan.exists());
    assert_eq!(
        fs::read(quarantine(&dir).join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f")).expect("kept"),
        b"orphan"
    );
    assert!(!part.exists());
    assert!(notes.exists());
    assert!(dir.assets().join(background_id(&kept).to_string()).exists());
    let report = bounded(reopened.verify_assets()).expect("report");
    assert_eq!(report.checked, 1);
    assert!(report.missing.is_empty() && report.corrupt.is_empty());
    close(reopened);
}

#[test]
fn corrupt_or_missing_asset_is_reported() {
    let dir = TempDir::new("integrity");
    let storage = open(&dir);
    let intact = create(&storage, "Intact", b"intact bytes");
    let flipped = create(&storage, "Flipped", b"flipped bytes");
    let removed = create(&storage, "Removed", b"removed bytes");
    close(storage);

    let flipped_id = background_id(&flipped);
    let removed_id = background_id(&removed);
    let flipped_path = dir.assets().join(flipped_id.to_string());
    let mut bytes = fs::read(&flipped_path).expect("read");
    bytes[0] ^= 0xff;
    fs::write(&flipped_path, bytes).expect("flip");
    fs::remove_file(dir.assets().join(removed_id.to_string())).expect("remove");

    let reopened = open(&dir);
    let report = bounded(reopened.verify_assets()).expect("report");
    assert_eq!(report.checked, 3);
    assert_eq!(report.corrupt, vec![flipped_id]);
    assert_eq!(report.missing, vec![removed_id]);
    assert_eq!(
        bounded(reopened.read_asset(flipped_id)),
        Err(StorageError::AssetIntegrity { id: flipped_id })
    );
    assert_eq!(
        bounded(reopened.read_asset(removed_id)),
        Err(StorageError::AssetIntegrity { id: removed_id })
    );
    assert_eq!(
        bounded(reopened.read_asset(background_id(&intact))),
        Ok(b"intact bytes".to_vec())
    );
    // Reads never repair: the removed file stays removed.
    assert!(!dir.assets().join(removed_id.to_string()).exists());
    close(reopened);
}

#[test]
fn cache_is_disposable() {
    let dir = TempDir::new("cache");
    let storage = open(&dir);
    let theme = create(&storage, "Cached", b"cached bytes");
    let id = background_id(&theme);
    assert!(dir.cache().is_dir());

    fs::write(dir.cache().join("thumb.bin"), b"thumb").expect("cache file");
    fs::create_dir_all(dir.cache().join("nested")).expect("cache dir");
    fs::write(dir.cache().join("nested").join("x"), b"x").expect("nested file");
    bounded(storage.clear_cache()).expect("clear");
    assert!(dir.cache().is_dir());
    assert_eq!(fs::read_dir(dir.cache()).expect("read").count(), 0);
    assert_eq!(bounded(storage.theme(theme.theme.id())), Ok(theme.clone()));
    assert_eq!(
        bounded(storage.read_asset(id)),
        Ok(b"cached bytes".to_vec())
    );
    close(storage);

    fs::remove_dir_all(dir.cache()).expect("delete cache");
    let reopened = open(&dir);
    assert!(dir.cache().is_dir());
    assert_eq!(bounded(reopened.theme(theme.theme.id())), Ok(theme));
    assert_eq!(
        bounded(reopened.read_asset(id)),
        Ok(b"cached bytes".to_vec())
    );
    close(reopened);
}

/// Opens `config` and asserts it is refused with exactly this error.
fn assert_refused(config: StorageConfig, field: &'static str, reason: &'static str) {
    let storage = Storage::spawn(config);
    let status = bounded(storage.ready());
    assert_eq!(
        status.map(|_| ()),
        Err(StorageError::InvalidInput { field, reason })
    );
}

/// A refused configuration creates no database, assets or cache directory.
fn assert_untouched(dir: &TempDir) {
    assert!(!dir.db().exists(), "database was created");
    assert!(!dir.assets().exists(), "assets dir was created");
    assert!(!dir.cache().exists(), "cache dir was created");
}

#[test]
fn overlapping_cache_and_assets_is_refused() {
    let dir = TempDir::new("overlap");
    assert_refused(
        StorageConfig {
            cache_dir: dir.assets().join("c"),
            ..dir.config()
        },
        "cache_dir",
        "overlaps assets",
    );
    assert_refused(
        StorageConfig {
            assets_dir: dir.cache().join("a"),
            ..dir.config()
        },
        "cache_dir",
        "overlaps assets",
    );
    assert_refused(
        StorageConfig {
            cache_dir: dir.assets(),
            ..dir.config()
        },
        "cache_dir",
        "overlaps assets",
    );
    assert_untouched(&dir);
}

#[test]
fn relative_spelling_cannot_hide_an_overlap() {
    let dir = TempDir::new("relative");
    let cwd = std::env::current_dir().expect("cwd");
    let hidden = cwd.join("assets").join("c");
    assert_refused(
        StorageConfig {
            assets_dir: PathBuf::from("./assets"),
            cache_dir: hidden.clone(),
            ..dir.config()
        },
        "cache_dir",
        "overlaps assets",
    );
    assert!(!hidden.exists());
    assert_untouched(&dir);
}

#[test]
fn parent_components_are_refused() {
    let dir = TempDir::new("parent");
    assert_refused(
        StorageConfig {
            cache_dir: dir.0.join("..").join("elsewhere"),
            ..dir.config()
        },
        "cache_dir",
        "relative parent",
    );
    assert_refused(
        StorageConfig {
            assets_dir: dir.0.join("sub").join("..").join("assets"),
            ..dir.config()
        },
        "assets_dir",
        "relative parent",
    );
    assert_refused(
        StorageConfig {
            path: dir.0.join("..").join("p.sqlite3"),
            ..dir.config()
        },
        "path",
        "relative parent",
    );
    assert_untouched(&dir);
}

#[test]
fn cache_containing_the_database_is_refused() {
    let dir = TempDir::new("contains-db");
    let other = TempDir::new("contains-db-assets");
    // The cache is the database's own directory: clear_cache would delete it.
    assert_refused(
        StorageConfig {
            assets_dir: other.assets(),
            cache_dir: dir.0.clone(),
            ..dir.config()
        },
        "cache_dir",
        "contains database",
    );
    // An ancestor of the database directory is refused too.
    assert_refused(
        StorageConfig {
            path: dir.0.join("nested").join("parish.sqlite3"),
            assets_dir: other.assets(),
            cache_dir: dir.0.clone(),
            ..dir.config()
        },
        "cache_dir",
        "contains database",
    );
    assert!(!dir.db().exists(), "database was created");
    assert!(!other.assets().exists(), "assets dir was created");
}

#[test]
fn open_sweep_never_runs_while_another_writer_holds_the_lock() {
    let dir = TempDir::new("sweep-lock");
    let storage = open(&dir);
    let kept = create(&storage, "Kept", b"kept bytes");
    close(storage);

    let orphan = dir.assets().join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f");
    let part = dir
        .staging()
        .join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f.part");
    fs::write(&orphan, b"in flight").expect("orphan");
    fs::write(&part, b"half").expect("part");

    // Another process is between its file rename and its commit: it holds the
    // write lock, so this open must not treat its file as an orphan.
    let holder = Connection::open(dir.db()).expect("holder");
    holder.execute_batch("BEGIN IMMEDIATE").expect("hold lock");
    let busy = StorageConfig {
        busy_timeout: Duration::from_millis(150),
        ..dir.config()
    };
    let locked = Storage::spawn(busy);
    bounded(locked.ready()).expect("open succeeds without sweeping");
    assert!(orphan.exists());
    assert!(part.exists());
    close(locked);

    holder.execute_batch("ROLLBACK").expect("release");
    drop(holder);
    let reopened = open(&dir);
    assert!(!orphan.exists());
    assert!(!part.exists());
    assert_eq!(
        bounded(reopened.read_asset(background_id(&kept))),
        Ok(b"kept bytes".to_vec())
    );
    close(reopened);
}

#[test]
fn existing_file_at_a_drawn_asset_id_is_skipped_and_untouched() {
    let dir = TempDir::new("draw-again");
    let now = domain::identity::Timestamp::from_millis(1_700_000_000_000);
    let storage =
        Storage::spawn_with_sources(dir.config(), vec![[0x11; 16], [0x22; 16], [0x33; 16]], now);
    bounded(storage.ready()).expect("ready");

    // A file already sits at the first scripted id (planted after open, so the
    // sweep does not remove it).
    let first = domain::identity::EntityId::from_random_bytes([0x11; 16]);
    let planted = dir.assets().join(first.to_string());
    fs::write(&planted, b"planted").expect("plant");

    let theme = create(&storage, "Drawn again", b"abc");
    // The first scripted id was skipped, so the second one was used.
    assert_eq!(
        background_id(&theme).entity(),
        domain::identity::EntityId::from_random_bytes([0x22; 16])
    );
    assert_eq!(fs::read(&planted).expect("planted"), b"planted");
    assert_eq!(
        bounded(storage.read_asset(background_id(&theme))),
        Ok(b"abc".to_vec())
    );
    close(storage);
}

#[test]
fn unsupported_media_type_writes_nothing() {
    let dir = TempDir::new("media");
    let storage = open(&dir);
    let gif = bounded(storage.create_theme(theme_input(
        "Gif",
        Some(AssetUpload {
            bytes: b"GIF89a".to_vec(),
            media_type: "image/gif".to_owned(),
        }),
    )));
    assert_eq!(
        gif,
        Err(StorageError::InvalidInput {
            field: "media_type",
            reason: "unsupported"
        })
    );
    let empty = bounded(storage.create_theme(theme_input("Empty", png(b""))));
    assert_eq!(
        empty,
        Err(StorageError::InvalidInput {
            field: "background",
            reason: "empty"
        })
    );
    let blank = bounded(storage.create_theme(theme_input("  ", png(b"abc"))));
    assert_eq!(
        blank,
        Err(StorageError::InvalidInput {
            field: "name",
            reason: "blank"
        })
    );
    assert!(asset_names(&dir).is_empty());
    assert!(staging_is_empty(&dir));
    assert_eq!(bounded(storage.verify_assets()).expect("report").checked, 0);
    close(storage);
    assert_eq!(theme_count(&dir), 0);
    assert_eq!(asset_count(&dir), 0);
}

#[test]
fn a_replaced_database_quarantines_originals_instead_of_deleting_them() {
    let dir = TempDir::new("quarantine");
    let storage = open(&dir);
    let theme = create(&storage, "Kept", b"original bytes");
    let name = background_id(&theme).to_string();
    close(storage);

    // The database goes missing, so the next open creates an empty one.
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(dir.0.join(format!("parish.sqlite3{suffix}")));
    }
    close(open(&dir));
    assert!(!dir.assets().join(&name).exists());
    assert_eq!(
        fs::read(quarantine(&dir).join(&name)).expect("quarantined"),
        b"original bytes"
    );

    // A second file of the same name never overwrites the first.
    fs::write(dir.assets().join(&name), b"later bytes").expect("plant");
    close(open(&dir));
    assert!(!dir.assets().join(&name).exists());
    let mut kept: Vec<Vec<u8>> = fs::read_dir(quarantine(&dir))
        .expect("read quarantine")
        .map(|entry| fs::read(entry.expect("entry").path()).expect("read"))
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        vec![b"later bytes".to_vec(), b"original bytes".to_vec()]
    );
}

#[test]
fn staging_cleanup_removes_only_canonical_part_files() {
    let dir = TempDir::new("staging-names");
    close(open(&dir));
    let id = "5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f";
    let ours = dir.staging().join(format!("{id}.part"));
    let others = [
        dir.staging().join(id),
        dir.staging().join("x.part"),
        dir.staging().join("notes.txt"),
        dir.staging()
            .join(format!("{}.part", id.to_uppercase()))
            .with_extension("PART2"),
    ];
    fs::write(&ours, b"half").expect("part");
    for path in &others {
        fs::write(path, b"not ours").expect("other");
    }
    close(open(&dir));
    assert!(!ours.exists());
    for path in &others {
        assert!(path.exists(), "{}", path.display());
    }
}

#[test]
fn a_redirected_staging_directory_is_not_followed() {
    let dir = TempDir::new("staging-redirect");
    let elsewhere = TempDir::new("staging-redirect-target");
    close(open(&dir));
    fs::remove_dir(dir.staging()).expect("remove staging");
    let target = elsewhere
        .0
        .join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f.part");
    fs::write(&target, b"someone else's").expect("target");
    redirect(&dir.staging(), &elsewhere.0);

    close(open(&dir));
    assert!(target.exists());
    // Unlink the redirect before the directories are removed.
    fs::remove_dir(dir.staging())
        .or_else(|_| fs::remove_file(dir.staging()))
        .expect("unlink");
}

#[test]
fn a_redirected_quarantine_directory_leaves_the_orphan_in_place() {
    let dir = TempDir::new("quarantine-redirect");
    let elsewhere = TempDir::new("quarantine-redirect-target");
    close(open(&dir));
    redirect(&quarantine(&dir), &elsewhere.0);
    let orphan = dir.assets().join("5f0c2b1e-9d3a-4c7b-8e21-0a4b6c8d1e2f");
    fs::write(&orphan, b"orphan").expect("orphan");

    close(open(&dir));
    assert!(orphan.exists());
    fs::remove_dir(quarantine(&dir))
        .or_else(|_| fs::remove_file(quarantine(&dir)))
        .expect("unlink");
}

#[test]
fn clear_cache_is_refused_after_a_failed_open() {
    let dir = TempDir::new("clear-refused");
    let kept = dir.0.join("keep.txt");
    fs::write(&kept, b"keep").expect("file");
    // Refused: the cache would be the database's own directory.
    let storage = Storage::spawn(StorageConfig {
        assets_dir: TempDir::new("clear-refused-assets").assets(),
        cache_dir: dir.0.clone(),
        ..dir.config()
    });
    assert!(bounded(storage.ready()).is_err());
    assert_eq!(bounded(storage.clear_cache()), Err(StorageError::NotReady));
    assert!(kept.exists(), "a refused directory was deleted");
    close(storage);
}

#[cfg(windows)]
#[test]
fn letter_case_cannot_hide_an_overlap() {
    let dir = TempDir::new("case");
    assert_refused(
        StorageConfig {
            cache_dir: dir.0.join("Assets"),
            ..dir.config()
        },
        "cache_dir",
        "overlaps assets",
    );
    assert_refused(
        StorageConfig {
            path: dir.0.join("Nested").join("parish.sqlite3"),
            cache_dir: dir.0.join("NESTED"),
            ..dir.config()
        },
        "cache_dir",
        "contains database",
    );
    assert!(!dir.assets().exists(), "assets dir was created");
}
