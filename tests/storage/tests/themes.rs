//! T3.3a Theme storage acceptance tests. Every await runs under a 10 s bound.
//! Databases and asset directories live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::identity::{EntityId, ManagedAssetId, ThemeId};
use domain::revisions::RevisionKind;
use domain::themes::{
    Alignment, Background, FocalPoint, Layout, LetterCase, Lettering, LineSpacing, Overlay, Rgb,
    RoleStyle, RoleStyles, SafeArea, TextColors, ThemeSettings, Typeface, VerticalPlacement,
    ordo_black,
};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    AssetUpload, NewTheme, RecordKind, ShutdownOutcome, Storage, StorageConfig, StorageError,
    ThemeRecord,
};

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
            "ordo-themes-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn db(&self) -> Connection {
        Connection::open(self.0.join("parish.sqlite3")).expect("open database")
    }

    /// Files in `assets/`, not counting its own subdirectories.
    fn asset_files(&self) -> usize {
        fs::read_dir(self.0.join("assets"))
            .expect("read assets")
            .filter(|entry| entry.as_ref().expect("entry").path().is_file())
            .count()
    }

    fn rows(&self, table: &str) -> i64 {
        self.db()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    /// Theme, revision and asset rows, to show that nothing was written.
    fn counts(&self) -> (i64, i64, i64, usize) {
        (
            self.rows("theme"),
            self.rows("theme_revision"),
            self.rows("managed_asset"),
            self.asset_files(),
        )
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

fn png() -> Option<AssetUpload> {
    Some(AssetUpload {
        bytes: b"picture".to_vec(),
        media_type: "image/png".to_owned(),
    })
}

/// A valid identity that no row has; a new picture replaces it.
fn unstored_asset() -> ManagedAssetId {
    ManagedAssetId::parse("00000000-0000-4000-8000-000000000000").expect("id")
}

fn plain() -> ThemeSettings {
    ordo_black().settings().clone()
}

fn colored(red: u8) -> ThemeSettings {
    plain().with_background(Background::Solid(Rgb { r: red, g: 0, b: 0 }))
}

fn image(asset: ManagedAssetId, overlay: Option<Overlay>) -> Background {
    Background::Image {
        asset,
        focal: FocalPoint::new(30, 70).expect("focal"),
        overlay,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    }
}

/// Settings that differ from role to role in every value a Theme holds.
fn varied(background: Background) -> ThemeSettings {
    let role = |sizes: &[u32], typeface, italic, letter_case, weight, spacing| {
        let lettering = Lettering {
            typeface,
            italic,
            letter_case,
            weight,
            spacing,
        };
        RoleStyle::new(sizes.to_vec(), lettering).expect("role style")
    };
    let atkinson = Typeface::AtkinsonHyperlegibleNext;
    let garamond = Typeface::EbGaramond;
    let (typed, caps) = (LetterCase::AsTyped, LetterCase::Capitals);
    let (tight, normal, loose) = (LineSpacing::Tight, LineSpacing::Normal, LineSpacing::Loose);
    ThemeSettings::new(
        RoleStyles {
            lyrics: role(&[96, 80], atkinson, false, typed, 200, tight),
            response: role(&[150], garamond, true, caps, 400, loose),
            psalm: role(&[120, 100, 90], garamond, false, typed, 800, normal),
            reading_passage: role(&[88], atkinson, false, caps, 300, loose),
            general_text: role(&[70], garamond, true, typed, 500, tight),
            title: role(&[130], atkinson, false, caps, 800, normal),
            song_title: role(&[110], garamond, false, caps, 600, loose),
            subtitle: role(&[60], atkinson, false, typed, 350, tight),
            meta: role(&[48], garamond, true, typed, 450, normal),
            label: role(&[40], atkinson, false, caps, 700, normal),
            citation: role(&[55], garamond, false, typed, 550, loose),
        },
        TextColors {
            text: Rgb {
                r: 250,
                g: 240,
                b: 230,
            },
            accent: Rgb {
                r: 10,
                g: 200,
                b: 30,
            },
            muted: Rgb {
                r: 128,
                g: 129,
                b: 130,
            },
        },
        background,
        Layout {
            alignment: Alignment::Left,
            placement: VerticalPlacement::Upper,
        },
        SafeArea::new(200, 100).expect("safe area"),
    )
    .expect("settings")
}

fn create(storage: &Storage, name: &str, settings: ThemeSettings) -> ThemeRecord {
    bounded(storage.create_theme(NewTheme {
        name: name.to_owned(),
        settings,
        background: None,
    }))
    .expect("create")
}

fn create_pictured(storage: &Storage, name: &str) -> ThemeRecord {
    bounded(storage.create_theme(NewTheme {
        name: name.to_owned(),
        settings: plain().with_background(image(unstored_asset(), None)),
        background: png(),
    }))
    .expect("create")
}

fn save(storage: &Storage, from: &ThemeRecord, settings: ThemeSettings) -> ThemeRecord {
    let (id, revision) = (from.theme.id(), from.theme.revision());
    bounded(storage.save_theme(id, settings, None, revision)).expect("save")
}

fn missing(id: ThemeId) -> StorageError {
    StorageError::NotFound {
        kind: RecordKind::Theme,
        id: id.entity(),
    }
}

#[test]
fn a_fresh_parish_has_no_theme_and_ordo_black_as_its_default() {
    let dir = TempDir::new("fresh");
    let storage = open(&dir);
    let list = bounded(storage.themes()).expect("themes");
    assert!(list.themes.is_empty() && list.damaged.is_empty());
    assert_eq!(bounded(storage.default_theme()), Ok(None));
    close(storage);
}

#[test]
fn every_theme_setting_survives_a_round_trip_and_a_reopen() {
    let dir = TempDir::new("round-trip");
    let storage = open(&dir);
    let overlay = Overlay::new(Rgb { r: 9, g: 8, b: 7 }, 45).expect("overlay");
    let pictured = bounded(storage.create_theme(NewTheme {
        name: "  Lent \"purple\" \u{e9} ".to_owned(),
        settings: varied(image(unstored_asset(), Some(overlay))),
        background: png(),
    }))
    .expect("create");
    let asset = pictured.background.as_ref().expect("asset").id;
    assert_eq!(pictured.theme.name(), "Lent \"purple\" \u{e9}");
    assert_eq!(
        pictured.theme.settings(),
        &varied(image(asset, Some(overlay)))
    );
    let bare = create(&storage, "No overlay", varied(image(asset, None)));
    let solid = create(&storage, "Solid", varied(Background::Solid(Rgb::WHITE)));
    close(storage);

    let storage = open(&dir);
    let list = bounded(storage.themes()).expect("themes");
    assert!(list.damaged.is_empty());
    assert_eq!(list.themes.len(), 3);
    for stored in [pictured, bare, solid] {
        assert!(list.themes.contains(&stored), "{}", stored.theme.name());
        assert_eq!(bounded(storage.theme(stored.theme.id())), Ok(stored));
    }
    close(storage);
}

#[test]
fn a_save_adds_an_edit_revision_and_unchanged_content_adds_none() {
    let dir = TempDir::new("save");
    let storage = open(&dir);
    let created = create(&storage, "Easter", colored(1));
    let id = created.theme.id();

    let same = save(&storage, &created, colored(1));
    assert_eq!(same, created);
    let renamed_same =
        bounded(storage.rename_theme(id, " Easter ".to_owned(), created.theme.revision()));
    assert_eq!(renamed_same, Ok(created.clone()));
    assert_eq!(dir.rows("theme_revision"), 1);

    let saved = save(&storage, &created, colored(2));
    assert_ne!(saved.theme.revision(), created.theme.revision());
    assert_eq!(saved.theme.settings(), &colored(2));
    let renamed = bounded(storage.rename_theme(id, " Paschal ".to_owned(), saved.theme.revision()))
        .expect("rename");
    assert_eq!(renamed.theme.name(), "Paschal");
    assert_eq!(renamed.theme.settings(), &colored(2));

    let history = bounded(storage.theme_history(id)).expect("history");
    let kinds: Vec<_> = history.iter().map(|entry| entry.kind).collect();
    assert_eq!(
        kinds,
        [
            RevisionKind::Creation,
            RevisionKind::Edit,
            RevisionKind::Edit
        ]
    );
    assert_eq!(history[0].theme, created.theme);
    assert_eq!(history[0].parent, None);
    assert_eq!(history[1].theme, saved.theme);
    assert_eq!(history[1].parent, Some(created.theme.revision()));
    assert_eq!(history[2].theme, renamed.theme);
    close(storage);
}

#[test]
fn a_blank_name_is_refused_on_rename() {
    let dir = TempDir::new("blank");
    let storage = open(&dir);
    let created = create(&storage, "Easter", plain());
    let refused = bounded(storage.rename_theme(
        created.theme.id(),
        "  ".to_owned(),
        created.theme.revision(),
    ));
    assert_eq!(
        refused,
        Err(StorageError::InvalidInput {
            field: "name",
            reason: "blank"
        })
    );
    assert_eq!(dir.rows("theme_revision"), 1);
    close(storage);
}

#[test]
fn a_write_from_a_stale_revision_conflicts_and_writes_nothing() {
    let dir = TempDir::new("stale");
    let storage = open(&dir);
    let created = create(&storage, "Easter", colored(1));
    let id = created.theme.id();
    let old = created.theme.revision();
    let saved = save(&storage, &created, colored(2));
    let before = dir.counts();
    let stale = Err(StorageError::StaleRevision {
        entity_latest: saved.theme.revision(),
    });

    let pictured = plain().with_background(image(unstored_asset(), None));
    assert_eq!(bounded(storage.save_theme(id, pictured, png(), old)), stale);
    assert_eq!(
        bounded(storage.save_theme(id, colored(2), None, old)),
        stale
    );
    assert_eq!(
        bounded(storage.rename_theme(id, "Other".to_owned(), old)),
        stale
    );
    assert_eq!(bounded(storage.restore_theme_revision(old, old)), stale);
    assert_eq!(dir.counts(), before);
    assert_eq!(bounded(storage.theme(id)), Ok(saved));
    close(storage);
}

#[test]
fn restore_and_undo_add_revisions_and_keep_those_between() {
    let dir = TempDir::new("restore");
    let storage = open(&dir);
    let first = create(&storage, "Easter", colored(1));
    let id = first.theme.id();
    let second = save(&storage, &first, colored(2));
    let third = save(&storage, &second, colored(3));

    let restored =
        bounded(storage.restore_theme_revision(first.theme.revision(), third.theme.revision()))
            .expect("restore");
    assert_eq!(restored.theme.settings(), &colored(1));
    // Undo is a restore of the revision before.
    let undone =
        bounded(storage.restore_theme_revision(third.theme.revision(), restored.theme.revision()))
            .expect("undo");
    assert_eq!(undone.theme.settings(), &colored(3));

    let history = bounded(storage.theme_history(id)).expect("history");
    assert_eq!(history.len(), 5);
    assert_eq!(history[1].theme, second.theme);
    assert_eq!(history[3].kind, RevisionKind::Restoration);
    assert_eq!(history[3].restored_from, Some(first.theme.revision()));
    assert_eq!(history[4].restored_from, Some(third.theme.revision()));
    assert_eq!(history[4].parent, Some(restored.theme.revision()));
    close(storage);
}

#[test]
fn one_theme_or_ordo_black_is_the_parish_default() {
    let dir = TempDir::new("default");
    let storage = open(&dir);
    let easter = create(&storage, "Easter", plain());
    let lent = create(&storage, "Lent", plain());
    let default_id = |storage: &Storage| {
        bounded(storage.default_theme())
            .expect("default")
            .map(|record| record.theme.id())
    };

    bounded(storage.set_default_theme(Some(easter.theme.id()))).expect("set");
    bounded(storage.set_default_theme(Some(lent.theme.id()))).expect("replace");
    assert_eq!(default_id(&storage), Some(lent.theme.id()));
    let list = bounded(storage.themes()).expect("themes");
    let flags: Vec<_> = list.themes.iter().map(|t| t.is_parish_default).collect();
    assert_eq!(flags.iter().filter(|flag| **flag).count(), 1);
    close(storage);

    let storage = open(&dir);
    assert_eq!(default_id(&storage), Some(lent.theme.id()));
    bounded(storage.set_default_theme(None)).expect("ordo black");
    assert_eq!(default_id(&storage), None);
    bounded(storage.set_default_theme(Some(lent.theme.id()))).expect("set");
    bounded(storage.set_default_theme(Some(ordo_black().id()))).expect("ordo black by id");
    assert_eq!(default_id(&storage), None);

    let unknown = ThemeId::from_entity(EntityId::from_random_bytes([9; 16]));
    bounded(storage.set_default_theme(Some(lent.theme.id()))).expect("set");
    assert_eq!(
        bounded(storage.set_default_theme(Some(unknown))),
        Err(missing(unknown))
    );
    assert_eq!(default_id(&storage), Some(lent.theme.id()));
    close(storage);
}

#[test]
fn an_archived_theme_and_the_default_role_exclude_each_other() {
    let dir = TempDir::new("archive");
    let storage = open(&dir);
    let created = create(&storage, "Easter", colored(1));
    let id = created.theme.id();
    let saved = save(&storage, &created, colored(2));
    let kind = RecordKind::Theme;

    bounded(storage.set_default_theme(Some(id))).expect("set");
    assert_eq!(
        bounded(storage.archive_theme(id)),
        Err(StorageError::ParishDefaultTheme)
    );
    bounded(storage.set_default_theme(None)).expect("ordo black");
    assert_eq!(
        bounded(storage.unarchive_theme(id)),
        Err(StorageError::NotArchived { kind })
    );
    bounded(storage.archive_theme(id)).expect("archive");
    assert_eq!(
        bounded(storage.archive_theme(id)),
        Err(StorageError::AlreadyArchived { kind })
    );
    assert_eq!(
        bounded(storage.set_default_theme(Some(id))),
        Err(StorageError::Archived { kind })
    );
    assert_eq!(bounded(storage.default_theme()), Ok(None));
    assert!(
        bounded(storage.theme(id))
            .expect("read")
            .archived_at
            .is_some()
    );

    // As for an Arrangement: the caller gates edits, storage gates restores.
    assert_eq!(
        bounded(storage.restore_theme_revision(created.theme.revision(), saved.theme.revision())),
        Err(StorageError::Archived { kind })
    );
    let renamed = bounded(storage.rename_theme(id, "Old".to_owned(), saved.theme.revision()))
        .expect("rename");
    save(&storage, &renamed, colored(3));
    close(storage);

    let storage = open(&dir);
    assert!(
        bounded(storage.theme(id))
            .expect("read")
            .archived_at
            .is_some()
    );
    bounded(storage.unarchive_theme(id)).expect("unarchive");
    assert_eq!(bounded(storage.theme(id)).expect("read").archived_at, None);
    close(storage);
}

#[test]
fn ordo_black_cannot_be_saved_renamed_or_archived() {
    let dir = TempDir::new("protected");
    let storage = open(&dir);
    let black = ordo_black();
    let (id, revision) = (black.id(), black.revision());
    let protected = StorageError::ProtectedTheme;

    assert_eq!(
        bounded(storage.save_theme(id, colored(1), None, revision)),
        Err(protected.clone())
    );
    assert_eq!(
        bounded(storage.rename_theme(id, "Mine".to_owned(), revision)),
        Err(protected.clone())
    );
    assert_eq!(bounded(storage.archive_theme(id)), Err(protected.clone()));
    assert_eq!(bounded(storage.unarchive_theme(id)), Err(protected));
    assert_eq!(dir.counts(), (0, 0, 0, 0));
    close(storage);
}

#[test]
fn an_unknown_theme_is_not_found() {
    let dir = TempDir::new("unknown");
    let storage = open(&dir);
    let id = ThemeId::from_entity(EntityId::from_random_bytes([9; 16]));
    let revision = ordo_black().revision();
    assert_eq!(bounded(storage.theme(id)), Err(missing(id)));
    assert_eq!(bounded(storage.theme_history(id)), Err(missing(id)));
    assert_eq!(
        bounded(storage.save_theme(id, plain(), None, revision)),
        Err(missing(id))
    );
    assert_eq!(bounded(storage.archive_theme(id)), Err(missing(id)));
    assert_eq!(
        bounded(storage.restore_theme_revision(revision, revision)),
        Err(StorageError::NotFound {
            kind: RecordKind::Revision,
            id: revision.entity()
        })
    );
    close(storage);
}

#[test]
fn a_picture_is_either_new_or_already_stored() {
    let dir = TempDir::new("picture");
    let storage = open(&dir);
    let unstored = plain().with_background(image(unstored_asset(), None));
    let absent = Err(StorageError::NotFound {
        kind: RecordKind::ManagedAsset,
        id: unstored_asset().entity(),
    });
    let new = |settings, background| NewTheme {
        name: "Easter".to_owned(),
        settings,
        background,
    };
    assert_eq!(
        bounded(storage.create_theme(new(unstored.clone(), None))),
        absent
    );
    assert_eq!(
        bounded(storage.create_theme(new(plain(), png()))),
        Err(StorageError::InvalidInput {
            field: "background",
            reason: "not an image"
        })
    );
    assert_eq!(dir.counts(), (0, 0, 0, 0));

    let source = create_pictured(&storage, "Source");
    let (id, revision) = (source.theme.id(), source.theme.revision());
    assert_eq!(
        bounded(storage.save_theme(id, unstored.clone(), None, revision)),
        absent
    );
    // A copy passes its source's settings and shares the stored picture.
    let copy = create(&storage, "Source copy", source.theme.settings().clone());
    assert_eq!(copy.background, source.background);
    assert_eq!(dir.counts(), (2, 2, 1, 1));

    let replaced = bounded(storage.save_theme(id, unstored, png(), revision)).expect("new picture");
    assert_ne!(replaced.background, source.background);
    // The old picture stays for the older revision.
    assert_eq!(dir.counts(), (2, 3, 2, 2));
    close(storage);
}

#[test]
fn a_save_that_fails_midway_leaves_no_row_and_no_file() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    let created = create(&storage, "Easter", plain());
    let (id, revision) = (created.theme.id(), created.theme.revision());
    let pictured = plain().with_background(image(unstored_asset(), None));
    let before = dir.counts();
    let injected = Err(StorageError::Sqlite("injected write failure".to_owned()));

    // The asset row, then the revision row.
    for step in [1, 2] {
        bounded(storage.inject_write_failure(step)).expect("arm");
        assert_eq!(
            bounded(storage.save_theme(id, pictured.clone(), png(), revision)),
            injected,
            "step {step}"
        );
        assert_eq!(dir.counts(), before, "step {step}");
    }
    bounded(storage.inject_asset_write_failure()).expect("arm");
    let failed = bounded(storage.save_theme(id, pictured, png(), revision));
    assert!(
        matches!(failed, Err(StorageError::AssetWrite(_))),
        "{failed:?}"
    );
    assert_eq!(dir.counts(), before);
    assert_eq!(bounded(storage.theme(id)), Ok(created));
    close(storage);
}

/// Rewrites one revision's stored text, keeping its hash true so that only the
/// content check can refuse it.
fn rewrite(dir: &TempDir, record: &ThemeRecord, change: impl Fn(&str) -> String) {
    let conn = dir.db();
    let revision = record.theme.revision().to_string();
    let text: String = conn
        .query_row(
            "SELECT content FROM theme_revision WHERE id = ?1",
            params![revision],
            |row| row.get(0),
        )
        .expect("content");
    let changed = change(&text);
    assert_ne!(changed, text, "the change must alter the document");
    let hash: String = Sha256::digest(changed.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    conn.execute(
        "UPDATE theme_revision SET content = ?2, content_sha256 = ?3 WHERE id = ?1",
        params![revision, changed, hash],
    )
    .expect("rewrite");
}

/// Damages a default Theme with `damage`, then checks that it is reported and
/// that the other Theme is still listed.
fn assert_damage(tag: &str, damage: impl Fn(&TempDir, &ThemeRecord)) {
    let dir = TempDir::new(tag);
    let storage = open(&dir);
    let bad = create(&storage, "Bad", colored(1));
    let good = create(&storage, "Good", colored(2));
    bounded(storage.set_default_theme(Some(bad.theme.id()))).expect("set");
    close(storage);
    damage(&dir, &bad);

    let storage = open(&dir);
    let error = StorageError::RevisionIntegrity {
        id: bad.theme.revision(),
    };
    let list = bounded(storage.themes()).expect("themes");
    assert_eq!(list.themes, vec![good], "{tag}");
    assert_eq!(list.damaged.len(), 1, "{tag}");
    assert_eq!(list.damaged[0].id, bad.theme.id());
    assert_eq!(list.damaged[0].error, error);
    assert!(list.damaged[0].is_parish_default);
    assert_eq!(
        bounded(storage.theme(bad.theme.id())),
        Err(error.clone()),
        "{tag}"
    );
    assert_eq!(bounded(storage.default_theme()), Err(error.clone()));
    assert_eq!(
        bounded(storage.theme_history(bad.theme.id())),
        Err(error.clone())
    );
    // The way out: another default, then archive the damaged one.
    bounded(storage.set_default_theme(None)).expect("ordo black");
    assert_eq!(
        bounded(storage.set_default_theme(Some(bad.theme.id()))),
        Err(error)
    );
    bounded(storage.archive_theme(bad.theme.id())).expect("archive");
    close(storage);
}

#[test]
fn a_document_this_build_would_not_write_is_reported_as_damage() {
    let cases: [(&str, &str, &str); 9] = [
        ("field", "\"safe_area\":{", "\"glow\":1,\"safe_area\":{"),
        ("version", "\"schema_version\":1", "\"schema_version\":2"),
        ("enum", "\"spacing\":\"normal\"", "\"spacing\":\"wide\""),
        ("weight", "\"weight\":400", "\"weight\":900"),
        ("size", "\"sizes\":[90,", "\"sizes\":[9000,"),
        ("color", "\"#ffffff\"", "\"#FFFFFF\""),
        ("inset", "\"x\":120", "\"x\":5"),
        ("name", "\"name\":\"Bad\"", "\"name\":\" Bad\""),
        ("space", "{\"schema_version\"", "{ \"schema_version\""),
    ];
    for (tag, from, to) in cases {
        assert_damage(tag, |dir, bad| {
            rewrite(dir, bad, |text| text.replacen(from, to, 1));
        });
    }
}

#[test]
fn a_hash_or_background_column_that_disagrees_is_reported_as_damage() {
    assert_damage("hash", |dir, bad| {
        dir.db()
            .execute(
                "UPDATE theme_revision SET content_sha256 = ?2 WHERE id = ?1",
                params![bad.theme.revision().to_string(), "0".repeat(64)],
            )
            .expect("damage");
    });
    assert_damage("column", |dir, bad| {
        let conn = dir.db();
        let asset = unstored_asset().to_string();
        conn.execute(
            "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
             VALUES (?1, ?2, 1, 'image/png', '2023-11-14T22:13:20.000Z')",
            params![asset, "0".repeat(64)],
        )
        .expect("asset row");
        conn.execute(
            "UPDATE theme_revision SET background_asset_id = ?2 WHERE id = ?1",
            params![bad.theme.revision().to_string(), asset],
        )
        .expect("damage");
    });
}

#[test]
fn an_earlier_revision_recovers_a_theme_whose_latest_is_damaged() {
    let dir = TempDir::new("recover");
    let storage = open(&dir);
    let first = create(&storage, "Easter", colored(1));
    let second = save(&storage, &first, colored(2));
    close(storage);
    rewrite(&dir, &second, |text| text.replacen("#020000", "red", 1));

    let storage = open(&dir);
    let restored =
        bounded(storage.restore_theme_revision(first.theme.revision(), second.theme.revision()))
            .expect("restore");
    assert_eq!(restored.theme.settings(), &colored(1));
    assert_eq!(bounded(storage.theme(first.theme.id())), Ok(restored));
    close(storage);
}
