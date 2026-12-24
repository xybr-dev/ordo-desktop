//! Removing pagination approval loses nothing: parishes that hold the old
//! section states, and revision payloads that recorded them, still open and
//! restore. Every await runs under a 10 s bound. Databases live in unique
//! temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::identity::{EntityId, RevisionId};
use domain::revisions::RevisionEntity;
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    ArrangementRecord, NewArrangement, NewSection, NewSong, RevisionContent, ShutdownOutcome,
    Storage, StorageConfig,
};

const BOUND: Duration = Duration::from_secs(10);
const STAMP: &str = "2023-11-14T22:13:20.000Z";

/// The state each of the three sections carries in an old parish or payload.
const OLD_STATES: [&str; 3] = ["approved", "needs_review", "draft"];

/// The lyrics of the three sections, with a slide break and a CRLF to keep.
const LYRICS: [&str; 3] = [
    "Tinapay sa langit\n\nKalan-on sa kalag",
    "Dayandayan\r\nang gugma",
    "Amen",
];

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
            "ordo-approval-removed-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn db(&self) -> PathBuf {
        self.0.join("parish.sqlite3")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        for _ in 0..5 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn open(dir: &TempDir) -> Storage {
    let storage = Storage::spawn(StorageConfig::new(dir.db()));
    bounded(storage.ready()).expect("storage ready");
    storage
}

fn shutdown(storage: Storage) {
    assert_eq!(bounded(storage.shutdown()), ShutdownOutcome::Clean);
}

fn raw(dir: &TempDir) -> Connection {
    Connection::open(dir.db()).expect("open raw connection")
}

fn entity_id(byte: u8) -> EntityId {
    EntityId::from_random_bytes([byte; 16])
}

fn hex_sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// An Arrangement with one section per entry of [`LYRICS`].
fn three_sections(storage: &Storage) -> ArrangementRecord {
    let song = bounded(storage.create_song(NewSong {
        title: "Tinapay sa Langit".to_owned(),
        aliases: Vec::new(),
        original_attribution: None,
        provenance: None,
        rights_notes: None,
        liturgical_moments: Vec::new(),
        occasions: Vec::new(),
    }))
    .expect("song");
    bounded(
        storage.create_arrangement(NewArrangement {
            song: song.id,
            title: Some("Cebuano SATB".to_owned()),
            notes: None,
            languages: vec!["Cebuano".to_owned()],
            choirs: Vec::new(),
            rendition_attribution: None,
            occasions: Vec::new(),
            sections: LYRICS
                .iter()
                .map(|lyrics| NewSection {
                    label: None,
                    lyrics: (*lyrics).to_owned(),
                })
                .collect(),
            sequence: vec![0, 1, 2],
        }),
    )
    .expect("arrangement")
}

fn lyrics(record: &ArrangementRecord) -> Vec<String> {
    record.sections.iter().map(|s| s.lyrics.clone()).collect()
}

/// The stored section states of a parish, in section order.
fn stored_states(dir: &TempDir) -> Vec<String> {
    raw(dir)
        .prepare("SELECT pagination_state FROM arrangement_section ORDER BY position")
        .expect("states")
        .query_map([], |row| row.get(0))
        .expect("state query")
        .map(|row| row.expect("state"))
        .collect()
}

#[test]
fn a_parish_with_every_old_section_state_opens_with_its_lyrics_unchanged() {
    let dir = TempDir::new("parish");
    let storage = open(&dir);
    let created = three_sections(&storage);
    shutdown(storage);
    let conn = raw(&dir);
    for (section, state) in created.sections.iter().zip(OLD_STATES) {
        conn.execute(
            "UPDATE arrangement_section SET pagination_state = ?2 WHERE id = ?1",
            params![section.id.to_string(), state],
        )
        .expect("old state");
    }
    drop(conn);

    let storage = open(&dir);
    let reopened = bounded(storage.arrangement(created.id)).expect("arrangement");
    assert_eq!(lyrics(&reopened), LYRICS);
    bounded(storage.latest_revision(RevisionEntity::Arrangement(created.id))).expect("head");
    shutdown(storage);
    assert_eq!(stored_states(&dir), OLD_STATES, "reading rewrites no row");
}

#[test]
fn an_old_revision_with_every_state_restores_its_lyrics() {
    let dir = TempDir::new("payload");
    let storage = open(&dir);
    let created = three_sections(&storage);
    let entity = RevisionEntity::Arrangement(created.id);
    let creation = bounded(storage.latest_revision(entity)).expect("creation");
    shutdown(storage);

    // The payload an approving build wrote for the same three sections.
    let conn = raw(&dir);
    let new_text: String = conn
        .query_row(
            "SELECT content FROM edit_revision WHERE id = ?1",
            params![creation.to_string()],
            |row| row.get(0),
        )
        .expect("creation text");
    assert_eq!(new_text.matches(r#""pagination":"draft""#).count(), 3);
    let mut old_text = new_text.clone();
    let mut from = 0;
    for state in OLD_STATES {
        let field = r#""pagination":"draft""#;
        let at = from + old_text[from..].find(field).expect("a section's state");
        let replacement = format!(r#""pagination":"{state}""#);
        old_text.replace_range(at..at + field.len(), &replacement);
        from = at + replacement.len();
    }
    let old = RevisionId::from_entity(entity_id(0x5a));
    conn.execute(
        "INSERT INTO edit_revision \
         (id, song_id, arrangement_id, parent_id, kind, session_id, restored_from_id, \
         content, content_sha256, created_at) \
         VALUES (?1, NULL, ?2, ?3, 'edit', ?1, NULL, ?4, ?5, ?6)",
        params![
            old.to_string(),
            created.id.to_string(),
            creation.to_string(),
            old_text,
            hex_sha256(&old_text),
            STAMP
        ],
    )
    .expect("old revision");
    drop(conn);

    let storage = open(&dir);
    assert_eq!(bounded(storage.history(entity)).expect("history").len(), 2);
    let Ok(RevisionContent::Arrangement(content)) = bounded(storage.revision_content(old)) else {
        panic!("the old revision must verify and decode");
    };
    assert_eq!(
        content
            .sections
            .iter()
            .map(|s| &s.lyrics)
            .collect::<Vec<_>>(),
        LYRICS
    );
    let (_, restoration) = bounded(storage.restore_revision(old, old)).expect("restore");
    let restored = bounded(storage.arrangement(created.id)).expect("arrangement");
    assert_eq!(lyrics(&restored), LYRICS);
    shutdown(storage);

    let text: String = raw(&dir)
        .query_row(
            "SELECT content FROM edit_revision WHERE id = ?1",
            params![restoration.id.to_string()],
            |row| row.get(0),
        )
        .expect("restoration text");
    assert_eq!(text, new_text, "a new revision records no old state");
    assert_eq!(stored_states(&dir), ["draft"; 3]);
}
