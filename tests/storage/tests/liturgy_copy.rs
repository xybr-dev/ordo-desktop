//! T3.14c storage acceptance tests: copying a reviewed liturgy file into several
//! Mass plans at once, and where a revision's words came from. Databases live in
//! unique temporary directories.

use std::collections::BTreeSet;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{EntityId, HistorySessionId, MassItemId, MassPlanId, MassSectionId};
use domain::mass_planning::liturgy_import::{
    Answer, EntryLanguage, ImportReading, LiturgyCelebration, LiturgyChoices, LiturgyDocument,
    LiturgyReview, Named, Outcome as EntryOutcome, validate_liturgy,
};
use domain::mass_planning::{
    CelebrationDetails, EntryRevisions, Evaluation, HydrateCelebration, HydratePlan, Inclusion,
    ItemContent, MassPlans, NewText, NewValue, Outcome, PlanDetails, PlanItem, PlanItemParts,
    ReadingContent, ReadingRole, Reason, Requirement, Schedule, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use domain::revisions::RevisionKind;
use futures_lite::future::block_on;
use rusqlite::{Connection, params, types::Value};
use storage::{
    DamagedOrigin, LiturgyCopy, LiturgyOrigin, MassPlanContent, MassPlanHistoryEntry,
    MassPlanRecord, MassPlanReuse, RecordKind, ReuseInto, ShutdownOutcome, Storage, StorageConfig,
    StorageError,
};

const BOUND: Duration = Duration::from_secs(10);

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
            "ordo-liturgy-copy-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn db(&self) -> Connection {
        Connection::open(self.0.join("parish.sqlite3")).expect("open database")
    }

    /// Every row of every table, as its table and all its values.
    fn everything(&self) -> BTreeSet<String> {
        let conn = self.db();
        let mut names = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .expect("tables");
        let names: Vec<String> = names
            .query_map([], |row| row.get(0))
            .expect("query")
            .map(|name| name.expect("name"))
            .collect();
        let mut rows = BTreeSet::new();
        for name in names {
            let mut table = conn
                .prepare(&format!("SELECT * FROM {name}"))
                .expect("table");
            let columns = table.column_count();
            let found = table
                .query_map([], |row| {
                    (0..columns)
                        .map(|column| row.get::<_, Value>(column))
                        .collect::<Result<Vec<_>, _>>()
                })
                .expect("query");
            rows.extend(found.map(|row| format!("{name} {:?}", row.expect("row"))));
        }
        rows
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
    let storage = Storage::spawn(StorageConfig::in_directory(&dir.0));
    bounded(storage.ready()).expect("storage ready");
    storage
}

fn close(storage: Storage) {
    assert_eq!(bounded(storage.shutdown()), ShutdownOutcome::Clean);
}

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn session() -> HistorySessionId {
    uuid(900).parse().expect("id")
}

const SUNDAY: &str = "2026-12-27";
const FILE: &str = "holy-family.ordo";

fn date(day: &str) -> CivilDate {
    CivilDate::parse(day).expect("date")
}

fn at(day: &str, hour: u8) -> Schedule {
    Schedule {
        date: date(day),
        time: CivilTime::new(hour, 0).expect("time"),
        anticipated: false,
    }
}

/// A Sunday with `count` Cebuano plans, each with an empty Gospel.
fn masses(storage: &Storage, count: u8) -> Vec<MassPlanRecord> {
    let details = CelebrationDetails::new(date(SUNDAY), "Holy Family");
    let celebration = bounded(storage.create_celebration(details)).expect("celebration");
    (1..=count)
        .map(|n| {
            let first = 100 * u32::from(n);
            let section: MassSectionId = uuid(first).parse().expect("id");
            let mut sections =
                MassSections::new(vec![SectionDraft::new(section, "Word")]).expect("sections");
            let gospel = PlanItem::restore(PlanItemParts {
                id: uuid(first + 1).parse::<MassItemId>().expect("id"),
                title: "Gospel".into(),
                own_title: false,
                requirement: Requirement::Required,
                inclusion: Inclusion::new(Evaluation {
                    outcome: Outcome::Included,
                    reason: Reason::Unconditional,
                }),
                theme: None,
                needs_review: false,
                content: ItemContent::Reading {
                    role: Some(ReadingRole::Gospel),
                    own_exchanges: false,
                    reading: ReadingContent::default(),
                },
            })
            .expect("item");
            sections.add_item(section, 0, gospel).expect("add");
            let content = MassPlanContent {
                schedule: at(SUNDAY, 5 + n),
                language: "Cebuano".to_owned(),
                details: PlanDetails::default(),
                template: None,
                title_cue: TitleCue::default(),
                sections,
                bindings: EntryRevisions::new(),
            };
            bounded(storage.create_mass_plan(celebration.celebration.id(), content)).expect("plan")
        })
        .collect()
}

/// A file with one Gospel, whose identity is `n`.
fn document(n: u32, text: &str) -> Arc<LiturgyDocument> {
    let id = |n| EntityId::parse(&uuid(n)).expect("id");
    let document = LiturgyDocument {
        id: id(n),
        source: Some("Sulugoon".to_owned()),
        celebration: LiturgyCelebration {
            id: id(801),
            date: date(SUNDAY),
            title: "Holy Family".to_owned(),
        },
        readings: vec![ImportReading {
            id: id(802),
            role: Named::Known(ReadingRole::Gospel),
            language: Some(EntryLanguage::named("Cebuano".to_owned())),
            citation: Some("Lk 2:41".to_owned()),
            title: None,
            text: text.into(),
        }],
        responses: Vec::new(),
    };
    assert_eq!(validate_liturgy(&document), []);
    Arc::new(document)
}

fn origin(document: &LiturgyDocument) -> LiturgyOrigin {
    LiturgyOrigin {
        file_name: FILE.to_owned(),
        document: document.id,
        source: document.source.clone(),
    }
}

/// What the stored plans would get from the file, using it wherever that is
/// asked.
fn reviewed(storage: &Storage, document: &Arc<LiturgyDocument>) -> Vec<LiturgyCopy> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let stored = bounded(storage.mass_planning()).expect("planning");
    let celebrations = stored.celebrations.celebrations.iter();
    let plans = stored.plans.plans.iter();
    let plans = MassPlans::hydrate(
        celebrations
            .map(|it| HydrateCelebration::from(&it.celebration))
            .collect(),
        plans.map(|it| HydratePlan::from(&it.plan)).collect(),
        stored.plans.reserved,
    )
    .expect("hydrate");
    let review = |choices| LiturgyReview::new(document, &plans, date("2026-12-26"), choices);
    let first = review(LiturgyChoices::default());
    let mut choices = first.choices().clone();
    for plan in first.plans() {
        for entry in &plan.entries {
            if entry.outcome == EntryOutcome::NeedsDecision {
                for decision in &entry.decisions {
                    choices.answer(plan.plan, entry.entry, decision, Answer::UseFile);
                }
            }
        }
    }
    let changed = review(choices)
        .apply(&plans, || {
            let mut bytes = [7; 16];
            bytes[..8].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes());
            EntityId::from_random_bytes(bytes)
        })
        .expect("settled");
    changed
        .iter()
        .map(|plan| LiturgyCopy {
            plan: plan.id(),
            reviewed: plans.plan(plan.id()).expect("plan").revision(),
            date: date(SUNDAY),
            content: MassPlanContent::from(plan),
        })
        .collect()
}

fn copy(
    storage: &Storage,
    document: &LiturgyDocument,
    copies: Vec<LiturgyCopy>,
) -> Result<Vec<MassPlanRecord>, StorageError> {
    bounded(storage.copy_liturgy(origin(document), copies))
}

fn note(storage: &Storage, plan: &MassPlanRecord, text: &str) -> MassPlanRecord {
    let mut content = MassPlanContent::from(&plan.plan);
    content.details.notes = Some(text.to_owned());
    let (id, base) = (plan.plan.id(), plan.plan.revision());
    bounded(storage.save_mass_plan(id, content, session(), base)).expect("save")
}

fn history(storage: &Storage, plan: MassPlanId) -> Vec<MassPlanHistoryEntry> {
    bounded(storage.mass_plan_history(plan)).expect("history")
}

type Origin = Result<Option<LiturgyOrigin>, DamagedOrigin>;

fn origins(storage: &Storage, plan: MassPlanId) -> Vec<Origin> {
    let history = history(storage, plan).into_iter();
    history.map(|entry| entry.origin).collect()
}

fn passage(plan: &MassPlanRecord) -> &str {
    match plan.plan.sections().sections()[0].items()[0].content() {
        ItemContent::Reading { reading, .. } => {
            reading.text.as_ref().expect("passage").for_operator()
        }
        other => panic!("not a Reading: {other:?}"),
    }
}

#[test]
fn a_file_is_copied_into_every_mass_and_history_says_so_after_a_restart() {
    let dir = TempDir::new("whole");
    let storage = open(&dir);
    let made = masses(&storage, 3);
    let file = document(1, "Niadtong panahona.");
    let saved = copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    let ids = |plans: &[MassPlanRecord]| -> BTreeSet<_> {
        plans.iter().map(|record| record.plan.id()).collect()
    };
    assert_eq!(saved.len(), 3);
    assert_eq!(ids(&saved), ids(&made));
    drop(file);
    close(storage);

    let storage = open(&dir);
    let file = document(1, "Niadtong panahona.");
    let mut sessions = BTreeSet::new();
    for record in &saved {
        let id = record.plan.id();
        assert_eq!(passage(record), "Niadtong panahona.");
        assert_eq!(bounded(storage.mass_plan(id)).as_ref(), Ok(record));
        let history = history(&storage, id);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].origin, Ok(None));
        assert_eq!(history[1].id, record.plan.revision());
        assert_eq!(history[1].origin, Ok(Some(origin(&file))));
        let revision = history[1].revision.as_ref().expect("readable");
        assert_eq!(revision.kind, RevisionKind::Edit);
        sessions.insert(revision.session.expect("a session"));
    }
    assert_eq!(sessions.len(), 1, "one copy is one edit session");
    close(storage);
}

#[test]
fn a_later_edit_a_restored_revision_and_a_reused_plan_do_not_carry_the_origin() {
    let dir = TempDir::new("not-carried");
    let storage = open(&dir);
    masses(&storage, 1);
    let file = document(1, "Niadtong panahona.");
    let copied = copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    let imported = copied[0].plan.revision();
    let edited = note(&storage, &copied[0], "Candles");
    let sessions = history(&storage, edited.plan.id());
    let sessions = sessions.iter().skip(1);
    let sessions: BTreeSet<_> = sessions
        .map(|entry| entry.revision.as_ref().expect("readable").session)
        .collect();
    assert_eq!(sessions.len(), 2, "History keeps the copy apart");
    let base = edited.plan.revision();
    let restored = bounded(storage.restore_mass_plan_revision(imported, base)).expect("restored");
    assert_eq!(passage(&restored), "Niadtong panahona.");
    let from_file = Ok(Some(origin(&file)));
    assert_eq!(
        origins(&storage, restored.plan.id()),
        [Ok(None), from_file, Ok(None), Ok(None)]
    );

    let next = "2027-12-26";
    let reuse = MassPlanReuse {
        source: restored.plan.id(),
        shown: restored.plan.revision(),
        schedule: at(next, 9),
        choir: NewValue::Keep,
        presider: NewText::Keep,
        location: NewText::Keep,
    };
    let into = ReuseInto::New(CelebrationDetails::new(date(next), "Holy Family"));
    let reused = bounded(storage.reuse_mass_plans(into, vec![reuse])).expect("reused");
    assert_eq!(origins(&storage, reused.plans[0].0.plan.id()), [Ok(None)]);
    close(storage);
}

#[test]
fn a_stale_an_archived_and_a_deleted_plan_are_named_and_no_plan_is_written() {
    let dir = TempDir::new("refused");
    let storage = open(&dir);
    masses(&storage, 5);
    let file = document(1, "Niadtong panahona.");
    let copies = reviewed(&storage, &file);
    let [_, stale, archived, deleted, _] = [0, 1, 2, 3, 4].map(|at| copies[at].plan);
    let current = bounded(storage.mass_plan(stale)).expect("plan");
    let changed = note(&storage, &current, "Candles");
    bounded(storage.archive_mass_plan(archived)).expect("archive");
    bounded(storage.archive_mass_plan(deleted)).expect("archive");
    bounded(storage.delete_mass_plan(deleted)).expect("delete");
    let before = dir.everything();

    let refused = vec![
        (
            stale,
            StorageError::StaleRevision {
                entity_latest: changed.plan.revision(),
            },
        ),
        (
            archived,
            StorageError::Archived {
                kind: RecordKind::MassPlan,
            },
        ),
        (
            deleted,
            StorageError::NotFound {
                kind: RecordKind::MassPlan,
                id: EntityId::parse(&deleted.to_string()).expect("id"),
            },
        ),
    ];
    assert_eq!(
        copy(&storage, &file, copies),
        Err(StorageError::LiturgyCopyRefused(refused))
    );
    assert_eq!(dir.everything(), before);

    let again = reviewed(&storage, &file);
    assert_eq!(copy(&storage, &file, again).expect("copied").len(), 3);
    let kept = bounded(storage.mass_plan(stale)).expect("plan");
    assert_eq!(kept.plan.details().notes.as_deref(), Some("Candles"));
    close(storage);
}

#[test]
fn every_plan_whose_content_is_refused_is_named_and_stops_the_whole_copy() {
    let dir = TempDir::new("content");
    let storage = open(&dir);
    masses(&storage, 4);
    let file = document(1, "Niadtong panahona.");
    let mut copies = reviewed(&storage, &file);
    for at in [1, 3] {
        copies[at].content.details.choir = Some(uuid(998).parse().expect("id"));
    }
    let missing = || StorageError::MissingReference {
        kind: RecordKind::Choir,
        id: EntityId::parse(&uuid(998)).expect("id"),
    };
    let refused = vec![(copies[1].plan, missing()), (copies[3].plan, missing())];
    let before = dir.everything();
    assert_eq!(
        copy(&storage, &file, copies),
        Err(StorageError::LiturgyCopyRefused(refused))
    );
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn a_celebration_that_moved_after_the_review_stops_the_copy() {
    let dir = TempDir::new("moved");
    let storage = open(&dir);
    let made = masses(&storage, 2);
    let file = document(1, "Niadtong panahona.");
    let copies = reviewed(&storage, &file);
    let id = made[0].plan.celebration();
    let stored = bounded(storage.mass_planning()).expect("planning");
    let base = stored.celebrations.celebrations[0].celebration.revision();
    let moved = CelebrationDetails::new(date("2027-01-03"), "Holy Family");
    bounded(storage.save_celebration(id, moved, session(), base)).expect("moved");
    let before = dir.everything();
    let refused = copies
        .iter()
        .map(|copy| (copy.plan, StorageError::CelebrationMoved { id }))
        .collect();
    assert_eq!(
        copy(&storage, &file, copies),
        Err(StorageError::LiturgyCopyRefused(refused))
    );
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn the_same_review_copied_twice_is_refused_the_second_time() {
    let dir = TempDir::new("again");
    let storage = open(&dir);
    masses(&storage, 1);
    let file = document(1, "Niadtong panahona.");
    let copies = reviewed(&storage, &file);
    let saved = copy(&storage, &file, copies.clone()).expect("copied");
    let before = dir.everything();
    let entity_latest = saved[0].plan.revision();
    let stale = StorageError::StaleRevision { entity_latest };
    assert_eq!(
        copy(&storage, &file, copies),
        Err(StorageError::LiturgyCopyRefused(vec![(
            saved[0].plan.id(),
            stale
        )]))
    );
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn a_copy_that_fails_at_any_write_changes_no_plan() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    masses(&storage, 3);
    let file = document(1, "Niadtong panahona.");
    let copies = reviewed(&storage, &file);
    let before = dir.everything();
    let mut step = 1;
    loop {
        bounded(storage.inject_write_failure(step)).expect("arm");
        match copy(&storage, &file, copies.clone()) {
            Ok(_) => break,
            Err(error) => assert_eq!(
                error,
                StorageError::Sqlite("injected write failure".to_owned()),
                "step {step}"
            ),
        }
        assert_eq!(dir.everything(), before, "step {step}");
        step += 1;
    }
    // A revision and its origin for each plan.
    assert_eq!(step, 3 * 2 + 1);
    close(storage);
}

#[test]
fn copying_the_same_file_again_writes_nothing() {
    let dir = TempDir::new("twice");
    let storage = open(&dir);
    masses(&storage, 2);
    let file = document(1, "Niadtong panahona.");
    let saved = copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    let before = dir.everything();
    let again = reviewed(&storage, &file);
    assert_eq!(again, []);
    assert_eq!(copy(&storage, &file, again), Ok(Vec::new()));

    let same = saved.iter().map(|record| LiturgyCopy {
        plan: record.plan.id(),
        reviewed: record.plan.revision(),
        date: date(SUNDAY),
        content: MassPlanContent::from(&record.plan),
    });
    assert_eq!(copy(&storage, &file, same.collect()), Ok(saved));
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn two_files_in_a_row_each_keep_their_own_origin() {
    let dir = TempDir::new("two-files");
    let storage = open(&dir);
    masses(&storage, 1);
    let first = document(1, "Niadtong panahona.");
    copy(&storage, &first, reviewed(&storage, &first)).expect("first");
    let second = document(2, "Sa sinugdan.");
    let mut unnamed = origin(&second);
    unnamed.source = None;
    let copies = reviewed(&storage, &second);
    let saved = bounded(storage.copy_liturgy(unnamed.clone(), copies)).expect("second");
    assert_eq!(passage(&saved[0]), "Sa sinugdan.");
    assert_eq!(
        origins(&storage, saved[0].plan.id()),
        [Ok(None), Ok(Some(origin(&first))), Ok(Some(unnamed))]
    );
    close(storage);
}

#[test]
fn deleting_a_plan_deletes_its_origins_and_no_others() {
    let dir = TempDir::new("deleted");
    let storage = open(&dir);
    masses(&storage, 2);
    let file = document(1, "Niadtong panahona.");
    let saved = copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    let (gone, kept) = (saved[0].plan.id(), saved[1].plan.id());
    bounded(storage.archive_mass_plan(gone)).expect("archive");
    bounded(storage.delete_mass_plan(gone)).expect("delete");
    let rows: Vec<String> = dir
        .everything()
        .into_iter()
        .filter(|row| row.starts_with("mass_plan_revision_origin "))
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains(&saved[1].plan.revision().to_string()));
    assert_eq!(origins(&storage, kept), [Ok(None), Ok(Some(origin(&file)))]);
    close(storage);
}

#[test]
fn an_origin_that_cannot_be_read_is_told_apart_from_none_and_hides_no_revision() {
    let dir = TempDir::new("damaged");
    let storage = open(&dir);
    masses(&storage, 1);
    let file = document(1, "Niadtong panahona.");
    let saved = copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    let id = saved[0].plan.id();
    for damage in [
        "UPDATE mass_plan_revision_origin SET document_id = 'x' WHERE revision_id = ?1",
        "UPDATE mass_plan_revision_origin SET document_id = '00000000-0000-4000-8000-000000000001', \
         file_name = x'00ff' WHERE revision_id = ?1",
        "UPDATE mass_plan_revision_origin SET file_name = 'C:\\masses\\a.ordo' \
         WHERE revision_id = ?1",
        "UPDATE mass_plan_revision_origin SET file_name = 'a.ordo', source = x'00ff' \
         WHERE revision_id = ?1",
    ] {
        dir.db()
            .execute(damage, params![saved[0].plan.revision().to_string()])
            .expect("damage");
        let history = history(&storage, id);
        assert_eq!(history[0].origin, Ok(None), "{damage}");
        assert_eq!(history[1].origin, Err(DamagedOrigin), "{damage}");
        assert!(history[1].revision.is_ok(), "{damage}");
        assert_eq!(bounded(storage.mass_plan(id)).as_ref(), Ok(&saved[0]));
    }
    close(storage);
}

#[test]
fn only_a_files_name_is_kept_and_never_a_path() {
    let dir = TempDir::new("name");
    let storage = open(&dir);
    masses(&storage, 1);
    let file = document(1, "Niadtong panahona.");
    let before = dir.everything();
    let copy_named = |name: &str| {
        let named = LiturgyOrigin {
            file_name: name.to_owned(),
            ..origin(&file)
        };
        let copies = reviewed(&storage, &file);
        bounded(storage.copy_liturgy(named, copies)).map(|saved| saved.len())
    };
    for (name, reason) in [
        (" ", "blank"),
        ("C:\\masses\\a.ordo", "a path"),
        ("masses/a.ordo", "a path"),
        (&"ñ".repeat(256), "too long"),
    ] {
        let field = "file name";
        let refused = StorageError::InvalidInput { field, reason };
        assert_eq!(copy_named(name), Err(refused), "{name}");
    }
    assert_eq!(dir.everything(), before);
    assert_eq!(copy_named(&"ñ".repeat(255)), Ok(1));
    close(storage);
}

#[test]
fn a_version_15_parish_with_plans_upgrades_and_takes_a_file() {
    let dir = TempDir::new("upgrade");
    let storage = open(&dir);
    let made = masses(&storage, 1);
    let edited = note(&storage, &made[0], "Candles");
    let id = edited.plan.id();
    close(storage);
    dir.db()
        .execute_batch(
            "DROP TABLE mass_plan_revision_origin; \
             DELETE FROM ordo_migrations WHERE id >= 16; PRAGMA user_version = 15",
        )
        .expect("downgrade");

    let storage = open(&dir);
    assert_eq!(bounded(storage.mass_plan(id)), Ok(edited));
    assert_eq!(origins(&storage, id), [Ok(None), Ok(None)]);
    let file = document(1, "Niadtong panahona.");
    copy(&storage, &file, reviewed(&storage, &file)).expect("copied");
    assert_eq!(
        origins(&storage, id),
        [Ok(None), Ok(None), Ok(Some(origin(&file)))]
    );
    close(storage);
}
