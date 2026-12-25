//! T3.7d storage acceptance tests for reusing several plans in one step and for
//! Undo of a step that made plans. Databases live in unique temporary
//! directories.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    CelebrationId, ChoirId, EntityId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId,
    MassSectionId, PresentationSlideId,
};
use domain::mass_planning::{
    CelebrationDetails, EntryRevisions, EntrySource, Evaluation, HeaderChoice, Inclusion,
    ItemContent, LinkedEntry, MassPlanError, NewText, NewValue, NotCopied, Outcome, PlanDetails,
    PlanItem, PlanItemParts, ReadingContent, ReadingRole, Reason, Requirement, Schedule,
    ScheduleError, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use domain::reusable_content::{
    LiturgicalRole, PresentationContent, PresentationSlide, ResponseContent, SlideContent,
};
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, params, types::Value};
use storage::{
    AssetUpload, CelebrationRecord, MassPlanContent, MassPlanRecord, MassPlanReuse, NewChoir,
    NewTheme, RecordKind, ResponseEntryContent, ReuseInto, ReusedMassPlans, ShutdownOutcome,
    Storage, StorageConfig, StorageError,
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
            "ordo-plan-step-tests-{tag}-{}-{}-{nanos}",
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

const OLD: &str = "2026-12-20";
const NEW: &str = "2027-12-19";
const NEW_EVE: &str = "2027-12-18";

fn at(day: &str, hour: u8, anticipated: bool) -> Schedule {
    Schedule {
        date: CivilDate::parse(day).expect("date"),
        time: CivilTime::new(hour, 0).expect("time"),
        anticipated,
    }
}

fn advent(day: &str) -> CelebrationDetails {
    CelebrationDetails::new(CivilDate::parse(day).expect("date"), "Fourth of Advent")
}

fn item(n: u32, requirement: Requirement, content: ItemContent) -> PlanItem {
    PlanItem::restore(PlanItemParts {
        id: uuid(n).parse::<MassItemId>().expect("id"),
        title: "Item".into(),
        own_title: false,
        requirement,
        inclusion: Inclusion::new(Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        }),
        theme: None,
        needs_review: false,
        content,
    })
    .expect("item")
}

fn words() -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Inherit,
        exchanges: Vec::new(),
    }
}

/// Three plans of an old Celebration, and what they link.
///
/// Each has a Reading, a response that follows an entry and one that holds a
/// copy of it. The entry has moved on since. All have the same Choir, and the
/// first has its own title.
struct Fixture {
    choir: ChoirId,
    old: CelebrationRecord,
    plans: Vec<MassPlanRecord>,
}

impl Fixture {
    fn new(storage: &Storage) -> Self {
        let old = bounded(storage.create_celebration(advent(OLD))).expect("celebration");
        let entry = bounded(storage.create_response_entry(ResponseEntryContent {
            name: "Greeting".to_owned(),
            content: words(),
        }))
        .expect("entry");
        let (id, base) = (entry.entry.id(), entry.entry.revision());
        let choir = bounded(storage.create_choir(NewChoir {
            name: "Koro".to_owned(),
            short_label: None,
            languages: Vec::new(),
            notes: None,
        }))
        .expect("choir")
        .id;
        let plans = [100, 200, 300].map(|n| {
            let response = |source| ItemContent::Response {
                header: HeaderChoice::Inherit,
                chosen: false,
                source,
            };
            let changed = EntrySource::Changed {
                entry: id,
                base,
                content: words(),
            };
            let reading = ItemContent::Reading {
                role: Some(ReadingRole::Gospel),
                own_exchanges: false,
                reading: ReadingContent {
                    reference: Some("Lk 1".to_owned()),
                    ..ReadingContent::default()
                },
            };
            let section: MassSectionId = uuid(n).parse().expect("id");
            let mut sections =
                MassSections::new(vec![SectionDraft::new(section, "Mass")]).expect("sections");
            for (index, item) in [
                item(n + 1, Requirement::Required, reading),
                item(
                    n + 2,
                    Requirement::Always,
                    response(EntrySource::Linked(id)),
                ),
                item(n + 3, Requirement::Always, response(changed)),
            ]
            .into_iter()
            .enumerate()
            {
                sections.add_item(section, index, item).expect("add");
            }
            let content = MassPlanContent {
                schedule: at(OLD, 9, false),
                language: "English".to_owned(),
                details: PlanDetails {
                    choir: Some(choir),
                    presider: Some("Fr. Ramon".to_owned()),
                    ..PlanDetails::default()
                },
                template: None,
                title_cue: TitleCue {
                    title: (n == 100).then(|| "Own title".to_owned()),
                    ..TitleCue::default()
                },
                sections,
                bindings: EntryRevisions::from([(LinkedEntry::Response(id), base)]),
            };
            bounded(storage.create_mass_plan(old.celebration.id(), content)).expect("plan")
        });
        let mut later = words();
        later.role = LiturgicalRole::Dismissal;
        bounded(storage.save_response_entry(id, later, session(), base)).expect("entry edit");
        Self {
            choir,
            old,
            plans: plans.into(),
        }
    }

    /// The three plans at 7:00, 9:00 and the evening before.
    fn all(&self) -> Vec<MassPlanReuse> {
        let schedules = [at(NEW, 7, false), at(NEW, 9, false), at(NEW_EVE, 18, true)];
        self.plans
            .iter()
            .zip(schedules)
            .map(|(plan, schedule)| reuse(plan, schedule))
            .collect()
    }
}

fn reuse(plan: &MassPlanRecord, schedule: Schedule) -> MassPlanReuse {
    MassPlanReuse {
        source: plan.plan.id(),
        shown: plan.plan.revision(),
        schedule,
        choir: NewValue::Keep,
        presider: NewText::Keep,
        location: NewText::Set(Some("Chapel".to_owned())),
    }
}

fn into_new(storage: &Storage, fixture: &Fixture) -> ReusedMassPlans {
    bounded(storage.reuse_mass_plans(ReuseInto::New(advent(NEW)), fixture.all())).expect("reuse")
}

fn note(storage: &Storage, plan: &MassPlanRecord) -> MassPlanRecord {
    let mut content = MassPlanContent::from(&plan.plan);
    content.details.notes = Some("Candles".to_owned());
    let (id, base) = (plan.plan.id(), plan.plan.revision());
    bounded(storage.save_mass_plan(id, content, session(), base)).expect("save")
}

/// What the plan's items hold, in order.
fn items_of(plan: &MassPlanRecord) -> Vec<ItemContent> {
    plan.plan.sections().sections()[0]
        .items()
        .iter()
        .map(|item| item.content().clone())
        .collect()
}

fn injected() -> StorageError {
    StorageError::Sqlite("injected write failure".to_owned())
}

fn refused(error: MassPlanError) -> StorageError {
    StorageError::MassPlanRefused(error)
}

fn missing_plan(id: MassPlanId) -> StorageError {
    StorageError::NotFound {
        kind: RecordKind::MassPlan,
        id: EntityId::parse(&id.to_string()).expect("id"),
    }
}

#[test]
fn three_plans_from_history_are_reused_with_a_new_celebration_and_undone_without_a_trace() {
    let dir = TempDir::new("whole");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let before = dir.everything();

    let reused = into_new(&storage, &fixture);
    let celebration = &reused.celebration.celebration;
    assert_eq!(celebration.details(), &advent(NEW));
    assert_eq!(reused.plans.len(), 3);
    for (index, (made, summary)) in reused.plans.iter().enumerate() {
        let from = &fixture.plans[index].plan;
        let plan = &made.plan;
        assert_eq!(plan.celebration(), celebration.id());
        assert_eq!(plan.schedule(), fixture.all()[index].schedule);
        // Neither the binding nor the copy moves to the entry's newer revision.
        assert_eq!(plan.bindings(), from.bindings());
        assert_eq!(items_of(made), items_of(&fixture.plans[index]));
        assert_eq!(plan.details().choir, Some(fixture.choir));
        assert_eq!(plan.details().presider.as_deref(), Some("Fr. Ramon"));
        assert_eq!(plan.details().location.as_deref(), Some("Chapel"));
        assert_eq!(plan.title_cue().title, None);
        assert_eq!(summary.copied, 3);
        // The Reading and the copy, but not the response that follows its entry.
        let items = plan.sections().sections()[0].items();
        assert_eq!(summary.needs_review, [items[0].id(), items[2].id()]);
        let left: &[_] = if index == 0 {
            &[NotCopied::TitleText]
        } else {
            &[]
        };
        assert_eq!(summary.not_copied, left);
    }
    // Everything stored before is still there, byte for byte.
    assert!(dir.everything().is_superset(&before));

    close(storage);
    let storage = open(&dir);
    for (made, _) in &reused.plans {
        assert_eq!(
            bounded(storage.mass_plan(made.plan.id())).as_ref(),
            Ok(made)
        );
    }
    bounded(storage.undo_making_mass_plans(reused.made)).expect("undo");
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn a_reuse_or_undo_that_fails_at_any_write_leaves_everything_as_it_was() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let arm = |step| bounded(storage.inject_write_failure(step)).expect("arm");

    let before = dir.everything();
    let mut step = 1;
    let reused = loop {
        arm(step);
        let into = ReuseInto::New(advent(NEW));
        match bounded(storage.reuse_mass_plans(into, fixture.all())) {
            Ok(reused) => break reused,
            Err(error) => assert_eq!(error, injected(), "step {step}"),
        }
        assert_eq!(dir.everything(), before, "step {step}");
        step += 1;
    };
    // The Celebration's two rows, then two and four identities for each plan.
    assert_eq!(step, 2 + 3 * 6 + 1);

    let made = dir.everything();
    let mut step = 1;
    loop {
        arm(step);
        match bounded(storage.undo_making_mass_plans(reused.made.clone())) {
            Ok(()) => break,
            Err(error) => assert_eq!(error, injected(), "step {step}"),
        }
        assert_eq!(dir.everything(), made, "step {step}");
        step += 1;
    }
    assert_eq!(step, 3 * 4 + 2 + 1);
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn one_source_that_cannot_be_used_stops_the_whole_reuse() {
    let dir = TempDir::new("refused");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let changed = note(&storage, &fixture.plans[2]);
    let archived = bounded(storage.create_celebration(advent(NEW))).expect("celebration");
    let archived = archived.celebration.id();
    bounded(storage.archive_celebration(archived)).expect("archive");
    let before = dir.everything();
    let into_new = |plans| {
        let into = ReuseInto::New(advent(NEW));
        bounded(storage.reuse_mass_plans(into, plans)).map(|_| ())
    };

    let stale = MassPlanError::StaleSource(changed.plan.id());
    assert_eq!(into_new(fixture.all()), Err(refused(stale)));

    let mut current = fixture.all();
    current[2].shown = changed.plan.revision();
    let mut plans = current.clone();
    plans[1].source = uuid(999).parse().expect("id");
    assert_eq!(into_new(plans.clone()), Err(missing_plan(plans[1].source)));

    let mut plans = current.clone();
    plans[2].schedule.anticipated = false;
    let unconfirmed = MassPlanError::ReuseSchedule {
        source: changed.plan.id(),
        cause: ScheduleError::PrecedingDayUnconfirmed,
    };
    assert_eq!(into_new(plans), Err(refused(unconfirmed)));
    assert_eq!(
        into_new(vec![]),
        Err(refused(MassPlanError::NothingToReuse))
    );

    let into = |id: CelebrationId| {
        let into = ReuseInto::Existing(id);
        bounded(storage.reuse_mass_plans(into, current.clone())).map(|_| ())
    };
    assert_eq!(
        into(archived),
        Err(StorageError::Archived {
            kind: RecordKind::Celebration
        })
    );
    assert_eq!(
        into(fixture.old.celebration.id()),
        Err(refused(MassPlanError::SameCelebration))
    );
    assert_eq!(dir.everything(), before);

    let of_second = |error| {
        Err(StorageError::ReuseSource {
            plan: fixture.plans[1].plan.id(),
            error: Box::new(error),
        })
    };
    let unknown: ChoirId = uuid(998).parse().expect("id");
    let mut plans = current.clone();
    plans[1].choir = NewValue::Set(Some(unknown));
    let missing = StorageError::MissingReference {
        kind: RecordKind::Choir,
        id: EntityId::parse(&uuid(998)).expect("id"),
    };
    assert_eq!(into_new(plans), of_second(missing));
    assert_eq!(dir.everything(), before);

    let damaged = fixture.plans[1].plan.revision();
    dir.db()
        .execute(
            "UPDATE mass_plan_revision SET content = content || ' ' WHERE id = ?1",
            params![damaged.to_string()],
        )
        .expect("damage");
    let before = dir.everything();
    assert_eq!(
        into_new(current.clone()),
        of_second(StorageError::RevisionIntegrity { id: damaged })
    );
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn an_archived_plan_is_reused_into_an_existing_celebration_that_undo_leaves_in_place() {
    let dir = TempDir::new("existing");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    bounded(storage.archive_celebration(fixture.old.celebration.id())).expect("archive");
    let target = bounded(storage.create_celebration(advent(NEW))).expect("celebration");
    let into = || ReuseInto::Existing(target.celebration.id());
    let first = reuse(&fixture.plans[0], at(NEW, 7, false));
    let kept = bounded(storage.reuse_mass_plans(into(), vec![first])).expect("first");
    let before = dir.everything();

    let reused = bounded(storage.reuse_mass_plans(into(), fixture.all())).expect("reuse");
    assert_eq!(reused.celebration, target);
    // Neither a change to the target nor to a source is a change to what was made.
    let (id, base) = (target.celebration.id(), target.celebration.revision());
    let renamed = CelebrationDetails {
        title: "Renamed".to_owned(),
        ..advent(NEW)
    };
    bounded(storage.save_celebration(id, renamed.clone(), session(), base)).expect("rename");
    bounded(storage.undo_making_mass_plans(reused.made)).expect("undo");

    let left = bounded(storage.mass_plans()).expect("plans").plans;
    let ids: BTreeSet<_> = left.iter().map(|record| record.plan.id()).collect();
    let mut expected: BTreeSet<_> = fixture.plans.iter().map(|made| made.plan.id()).collect();
    expected.insert(kept.plans[0].0.plan.id());
    assert_eq!(ids, expected);
    let stored = bounded(storage.celebration(id)).expect("target stays");
    assert_eq!(stored.celebration.details(), &renamed);
    assert!(dir.everything().is_superset(&before));
    close(storage);
}

/// Reuses three plans, lets `change` happen and checks that Undo is refused with
/// the error `change` returns and removes nothing.
fn assert_undo_refused(
    tag: &str,
    change: impl Fn(&Storage, &Fixture, &ReusedMassPlans) -> StorageError,
) {
    let dir = TempDir::new(tag);
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let reused = into_new(&storage, &fixture);
    let expected = change(&storage, &fixture, &reused);
    let before = dir.everything();
    assert_eq!(
        bounded(storage.undo_making_mass_plans(reused.made)),
        Err(expected),
        "{tag}"
    );
    assert_eq!(dir.everything(), before, "{tag}");
    close(storage);
}

#[test]
fn undo_is_refused_once_anything_the_step_made_was_changed_or_archived() {
    let archived = |kind| StorageError::Archived { kind };
    assert_undo_refused("undo-edited", |storage, _, reused| {
        let saved = note(storage, &reused.plans[2].0);
        StorageError::StaleRevision {
            entity_latest: saved.plan.revision(),
        }
    });
    assert_undo_refused("undo-edited-back", |storage, _, reused| {
        let made = &reused.plans[2].0;
        let edited = note(storage, made);
        let (id, base) = (edited.plan.id(), edited.plan.revision());
        let content = MassPlanContent::from(&made.plan);
        let back =
            bounded(storage.save_mass_plan(id, content, session(), base)).expect("edit back");
        StorageError::StaleRevision {
            entity_latest: back.plan.revision(),
        }
    });
    assert_undo_refused("undo-renamed", |storage, _, reused| {
        let made = &reused.celebration.celebration;
        let renamed = CelebrationDetails {
            title: "Renamed".to_owned(),
            ..advent(NEW)
        };
        let saved =
            bounded(storage.save_celebration(made.id(), renamed, session(), made.revision()))
                .expect("rename");
        StorageError::StaleRevision {
            entity_latest: saved.celebration.revision(),
        }
    });
    assert_undo_refused("undo-gained", |storage, fixture, reused| {
        let id = reused.celebration.celebration.id();
        let another = vec![reuse(&fixture.plans[0], at(NEW, 11, false))];
        bounded(storage.reuse_mass_plans(ReuseInto::Existing(id), another)).expect("another");
        refused(MassPlanError::CelebrationHasPlans(id))
    });
    assert_undo_refused("undo-plan-archived", |storage, _, reused| {
        bounded(storage.archive_mass_plan(reused.plans[1].0.plan.id())).expect("archive");
        archived(RecordKind::MassPlan)
    });
    assert_undo_refused("undo-archived", |storage, _, reused| {
        let id = reused.celebration.celebration.id();
        bounded(storage.archive_celebration(id)).expect("archive");
        archived(RecordKind::Celebration)
    });
    assert_undo_refused("undo-twice", |storage, _, reused| {
        bounded(storage.undo_making_mass_plans(reused.made.clone())).expect("undo");
        missing_plan(reused.plans[0].0.plan.id())
    });
}

#[test]
fn undo_still_works_after_archive_and_restore() {
    let dir = TempDir::new("restored");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let before = dir.everything();
    let reused = into_new(&storage, &fixture);
    let plan = reused.plans[0].0.plan.id();
    bounded(storage.archive_mass_plan(plan)).expect("archive plan");
    bounded(storage.unarchive_mass_plan(plan)).expect("restore plan");
    let celebration = reused.celebration.celebration.id();
    bounded(storage.archive_celebration(celebration)).expect("archive");
    bounded(storage.unarchive_celebration(celebration)).expect("restore");
    bounded(storage.undo_making_mass_plans(reused.made)).expect("undo");
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn undo_leaves_a_plan_that_was_reused_from_one_it_removes() {
    let dir = TempDir::new("reused-again");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let first = into_new(&storage, &fixture);
    let again = vec![reuse(&first.plans[0].0, at(OLD, 7, false))];
    let second =
        bounded(storage.reuse_mass_plans(ReuseInto::New(advent(OLD)), again)).expect("again");
    bounded(storage.undo_making_mass_plans(first.made)).expect("undo");
    let kept = &second.plans[0].0;
    assert_eq!(
        bounded(storage.mass_plan(kept.plan.id())).as_ref(),
        Ok(kept)
    );
    assert_eq!(
        bounded(storage.mass_plan(first.plans[0].0.plan.id())),
        Err(missing_plan(first.plans[0].0.plan.id()))
    );
    close(storage);
}

/// A stored picture.
fn picture(storage: &Storage) -> ManagedAssetId {
    let background = Background::Image {
        asset: uuid(999).parse().expect("id"),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    };
    bounded(storage.create_theme(NewTheme {
        name: "Pictured".to_owned(),
        settings: ordo_black().settings().with_background(background),
        background: Some(AssetUpload {
            media_type: "image/png".to_owned(),
            bytes: vec![1, 2, 3],
        }),
    }))
    .expect("theme")
    .background
    .expect("asset")
    .id
}

#[test]
fn undo_takes_the_picture_rows_of_its_plans_and_keeps_the_picture_and_the_sources_row() {
    let dir = TempDir::new("picture");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let slide = PresentationSlide {
        id: uuid(60).parse::<PresentationSlideId>().expect("id"),
        auto_play_seconds: None,
        content: SlideContent::Image {
            image: Some(picture(&storage)),
            header: None,
            caption: None,
            description: None,
        },
    };
    let notices = ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(PresentationContent {
            slides: vec![slide],
            ..PresentationContent::default()
        }),
    };
    let section: MassSectionId = uuid(400).parse().expect("id");
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section, "Mass")]).expect("sections");
    sections
        .add_item(section, 0, item(401, Requirement::Optional, notices))
        .expect("add");
    let content = MassPlanContent {
        sections,
        bindings: BTreeMap::new(),
        ..MassPlanContent::from(&fixture.plans[0].plan)
    };
    let (source, _) =
        bounded(storage.add_mass_plan(fixture.old.celebration.id(), content)).expect("add");
    let picture_rows = || {
        dir.everything()
            .iter()
            .filter(|row| row.starts_with("mass_plan_revision_image "))
            .count()
    };
    let before = dir.everything();
    assert_eq!(picture_rows(), 1);
    let again = vec![reuse(&source, at(NEW, 7, false))];
    let reused =
        bounded(storage.reuse_mass_plans(ReuseInto::New(advent(NEW)), again)).expect("reuse");
    assert_eq!(picture_rows(), 2);
    bounded(storage.undo_making_mass_plans(reused.made)).expect("undo");
    assert_eq!(dir.everything(), before);
    close(storage);
}

#[test]
fn one_added_plan_is_undone_while_deleting_it_still_needs_the_archive() {
    let dir = TempDir::new("one");
    let storage = open(&dir);
    let fixture = Fixture::new(&storage);
    let id = fixture.old.celebration.id();
    let before = dir.everything();
    let content = |n: u32| {
        let section: MassSectionId = uuid(n).parse().expect("id");
        MassPlanContent {
            sections: MassSections::new(vec![SectionDraft::new(section, "Mass")])
                .expect("sections"),
            bindings: BTreeMap::new(),
            ..MassPlanContent::from(&fixture.plans[0].plan)
        }
    };
    let (plan, made) = bounded(storage.add_mass_plan(id, content(400))).expect("add");
    assert_eq!(
        bounded(storage.delete_mass_plan(plan.plan.id())),
        Err(StorageError::NotArchived {
            kind: RecordKind::MassPlan
        })
    );
    bounded(storage.undo_making_mass_plans(made)).expect("undo");
    assert_eq!(dir.everything(), before);

    let (plan, made) = bounded(storage.add_mass_plan(id, content(400))).expect("add again");
    let saved = note(&storage, &plan);
    assert_eq!(
        bounded(storage.undo_making_mass_plans(made)),
        Err(StorageError::StaleRevision {
            entity_latest: saved.plan.revision()
        })
    );
    assert_eq!(bounded(storage.mass_plan(plan.plan.id())), Ok(saved));
    close(storage);
}
