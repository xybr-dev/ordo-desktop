//! T3.15c storage acceptance tests for the links from a Mass plan to Library
//! entries. Databases live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    ExchangeId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId, MassSectionId,
    PresentationSlideId, ResponseEntryId, RevisionId,
};
use domain::mass_planning::{
    CelebrationDetails, EntryRevisions, EntrySource, Evaluation, HeaderChoice, Inclusion,
    ItemContent, LinkedEntry, LocalContent, LocalCopy, MassPlanError, Outcome, PlanDetails,
    PlanItem, PlanItemParts, Reason, Requirement, Schedule, TitleAppearance, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationSlide, ReferenceKind, Response,
    ResponseContent, ResponseSpeaker, ReusableContentError, SlideContent,
};
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use storage::{
    AssetUpload, EntryUses, GeneralPresentationContent, GeneralPresentationRecord, MassPlanContent,
    MassPlanRecord, NewTheme, RecordKind, ResponseEntryContent, ResponseEntryRecord,
    ShutdownOutcome, Storage, StorageConfig, StorageError,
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
            "ordo-plan-link-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn db(&self) -> Connection {
        Connection::open(self.0.join("parish.sqlite3")).expect("open database")
    }

    fn count(&self, sql: &str) -> i64 {
        self.db()
            .query_row(sql, [], |row| row.get(0))
            .expect("count")
    }

    /// Plan, entry and plan-image rows, to show that nothing was written.
    fn counts(&self) -> [i64; 4] {
        [
            "SELECT COUNT(*) FROM mass_plan_revision",
            "SELECT COUNT(*) FROM response_entry_revision",
            "SELECT COUNT(*) FROM general_presentation_revision",
            "SELECT COUNT(*) FROM mass_plan_revision_image",
        ]
        .map(|sql| self.count(sql))
    }

    /// The pictures the rows of one plan revision keep.
    fn images_of(&self, revision: RevisionId) -> Vec<String> {
        let conn = self.db();
        let mut statement = conn
            .prepare(
                "SELECT asset_id FROM mass_plan_revision_image \
                 WHERE revision_id = ?1 ORDER BY asset_id",
            )
            .expect("prepare");
        statement
            .query_map(params![revision.to_string()], |row| row.get(0))
            .expect("query")
            .map(|row| row.expect("row"))
            .collect()
    }

    fn content_of(&self, revision: RevisionId) -> String {
        self.db()
            .query_row(
                "SELECT content FROM mass_plan_revision WHERE id = ?1",
                params![revision.to_string()],
                |row| row.get(0),
            )
            .expect("content")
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

fn item_id(n: u32) -> MassItemId {
    uuid(n).parse().expect("id")
}

/// The two response items and the presentation item of every plan here.
const FIRST: u32 = 1;
const SECOND: u32 = 2;
const NOTICE: u32 = 3;

fn words(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: uuid(50).parse::<ExchangeId>().expect("id"),
            prompt: None,
            response: Response {
                speaker: ResponseSpeaker::All,
                text: text.to_owned(),
            },
        }],
    }
}

fn notices(images: &[ManagedAssetId]) -> PresentationContent {
    let slides = images
        .iter()
        .enumerate()
        .map(|(index, image)| PresentationSlide {
            id: uuid(60 + u32::try_from(index).expect("few"))
                .parse::<PresentationSlideId>()
                .expect("id"),
            auto_play_seconds: None,
            content: SlideContent::Image {
                image: Some(*image),
                header: None,
                caption: None,
                description: None,
            },
        })
        .collect();
    PresentationContent {
        slides,
        ..PresentationContent::default()
    }
}

fn prayer(storage: &Storage, text: &str) -> ResponseEntryRecord {
    bounded(storage.create_response_entry(ResponseEntryContent {
        name: "Greeting".to_owned(),
        content: words(text),
    }))
    .expect("response")
}

fn presentation(storage: &Storage, images: &[ManagedAssetId]) -> GeneralPresentationRecord {
    bounded(
        storage.create_general_presentation(GeneralPresentationContent {
            name: "Notices".to_owned(),
            content: notices(images),
        }),
    )
    .expect("presentation")
}

fn edit_prayer(storage: &Storage, from: &ResponseEntryRecord, text: &str) -> ResponseEntryRecord {
    let base = from.entry.revision();
    bounded(storage.save_response_entry(from.entry.id(), words(text), session(), base))
        .expect("edit")
}

fn upload(storage: &Storage, name: &str) -> ManagedAssetId {
    let background = Background::Image {
        asset: uuid(999).parse().expect("id"),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    };
    bounded(storage.create_theme(NewTheme {
        name: name.to_owned(),
        settings: ordo_black().settings().with_background(background),
        background: Some(AssetUpload {
            media_type: "image/png".to_owned(),
            bytes: name.as_bytes().to_vec(),
        }),
    }))
    .expect("theme")
    .background
    .expect("asset")
    .id
}

fn lose_image(dir: &TempDir, id: ManagedAssetId) {
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    for sql in [
        "DELETE FROM mass_plan_revision_image WHERE asset_id = ?1",
        "DELETE FROM general_presentation_revision_image WHERE asset_id = ?1",
        "DELETE FROM managed_asset WHERE id = ?1",
    ] {
        conn.execute(sql, params![id.to_string()]).expect("delete");
    }
}

fn item(n: u32, entry: LinkedEntry, local: Option<LocalCopy>) -> PlanItem {
    let base = local.as_ref().map(|copy| copy.base);
    let (requirement, content) = match (entry, local.map(|copy| copy.content)) {
        (LinkedEntry::Response(entry), local) => {
            let source = match (base, local) {
                (Some(base), Some(LocalContent::Response(content))) => EntrySource::Changed {
                    entry,
                    base,
                    content,
                },
                _ => EntrySource::Linked(entry),
            };
            let header = HeaderChoice::Inherit;
            let chosen = false;
            (
                Requirement::Always,
                ItemContent::Response {
                    header,
                    chosen,
                    source,
                },
            )
        }
        (LinkedEntry::Presentation(entry), local) => {
            let source = match (base, local) {
                (Some(base), Some(LocalContent::Presentation(content))) => EntrySource::Changed {
                    entry,
                    base,
                    content,
                },
                _ => EntrySource::Linked(entry),
            };
            let context = None;
            (
                Requirement::Optional,
                ItemContent::GeneralPresentation { context, source },
            )
        }
    };
    PlanItem::restore(PlanItemParts {
        id: item_id(n),
        title: "Linked".into(),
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
    .expect("plan item")
}

/// The two entries a plan links, as they were when it was made.
struct Library {
    prayer: ResponseEntryRecord,
    notices: GeneralPresentationRecord,
}

impl Library {
    fn new(storage: &Storage) -> Self {
        Self {
            prayer: prayer(storage, "one"),
            notices: presentation(storage, &[]),
        }
    }

    fn response(&self) -> LinkedEntry {
        LinkedEntry::Response(self.prayer.entry.id())
    }

    fn presentation(&self) -> LinkedEntry {
        LinkedEntry::Presentation(self.notices.entry.id())
    }

    fn copy(&self, text: &str) -> Option<LocalCopy> {
        Some(LocalCopy {
            base: self.prayer.entry.revision(),
            content: LocalContent::Response(words(text)),
        })
    }

    fn pictures(&self, images: &[ManagedAssetId]) -> Option<LocalCopy> {
        Some(LocalCopy {
            base: self.notices.entry.revision(),
            content: LocalContent::Presentation(notices(images)),
        })
    }

    /// Two items of the prayer and one of the presentation, with those
    /// copies, bound to the entries' revisions.
    fn plan(
        &self,
        first: Option<LocalCopy>,
        second: Option<LocalCopy>,
        notice: Option<LocalCopy>,
    ) -> MassPlanContent {
        let mut bindings = EntryRevisions::new();
        if first.is_none() || second.is_none() {
            bindings.insert(self.response(), self.prayer.entry.revision());
        }
        if notice.is_none() {
            bindings.insert(self.presentation(), self.notices.entry.revision());
        }
        let items = [
            item(FIRST, self.response(), first),
            item(SECOND, self.response(), second),
            item(NOTICE, self.presentation(), notice),
        ];
        content(10, items.into(), bindings)
    }
}

/// A plan of section `n` holding `items`.
fn content(n: u32, items: Vec<PlanItem>, bindings: EntryRevisions) -> MassPlanContent {
    let section: MassSectionId = uuid(n).parse().expect("id");
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section, "Gathering")]).expect("sections");
    for (index, item) in items.into_iter().enumerate() {
        sections.add_item(section, index, item).expect("add");
    }
    MassPlanContent {
        schedule: Schedule {
            date: CivilDate::parse("2026-12-25").expect("date"),
            time: CivilTime::new(9, 30).expect("time"),
            anticipated: false,
        },
        language: "English".to_owned(),
        details: PlanDetails::default(),
        template: None,
        title_cue: TitleCue::default(),
        sections,
        bindings,
    }
}

fn create(storage: &Storage, content: MassPlanContent) -> Result<MassPlanRecord, StorageError> {
    let date = CivilDate::parse("2026-12-25").expect("date");
    let celebration =
        bounded(storage.create_celebration(CelebrationDetails::new(date, "Christmas")))
            .expect("celebration");
    bounded(storage.create_mass_plan(celebration.celebration.id(), content))
}

fn save(
    storage: &Storage,
    from: &MassPlanRecord,
    content: MassPlanContent,
) -> Result<MassPlanRecord, StorageError> {
    let base = from.plan.revision();
    bounded(storage.save_mass_plan(from.plan.id(), content, session(), base))
}

fn restore(
    storage: &Storage,
    revision: &MassPlanRecord,
    over: &MassPlanRecord,
) -> Result<MassPlanRecord, StorageError> {
    let base = over.plan.revision();
    bounded(storage.restore_mass_plan_revision(revision.plan.revision(), base))
}

fn read(storage: &Storage, id: MassPlanId) -> MassPlanRecord {
    bounded(storage.mass_plan(id)).expect("plan")
}

fn copy_of(record: &MassPlanRecord, n: u32) -> Option<LocalCopy> {
    let item = record.plan.sections().item(item_id(n)).expect("item");
    item.local()
}

fn promote(
    storage: &Storage,
    plan: &MassPlanRecord,
    n: u32,
    reviewed: LocalContent,
    entry: RevisionId,
) -> Result<MassPlanRecord, StorageError> {
    let base = plan.plan.revision();
    bounded(storage.promote_mass_plan_item(
        plan.plan.id(),
        item_id(n),
        reviewed,
        session(),
        base,
        entry,
    ))
}

fn entry_now(storage: &Storage, id: ResponseEntryId) -> ResponseEntryRecord {
    bounded(storage.response_entry(id)).expect("entry")
}

fn missing_revision(revision: RevisionId) -> StorageError {
    StorageError::MissingReference {
        kind: RecordKind::Revision,
        id: revision.entity(),
    }
}

#[test]
fn bindings_and_local_content_survive_a_reopen_as_the_pinned_document() {
    let dir = TempDir::new("pinned");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let given = library.plan(library.copy("mine"), None, None);
    let created = create(&storage, given.clone()).expect("create");
    close(storage);
    let storage = open(&dir);
    let stored = read(&storage, created.plan.id());
    assert_eq!(MassPlanContent::from(&stored.plan), given);

    let entry = library.prayer.entry.id();
    let revision = library.prayer.entry.revision();
    let slides = library.notices.entry.id();
    let shown = library.notices.entry.revision();
    let text = dir.content_of(stored.plan.revision());
    assert!(text.contains(&format!(
        "\"bindings\":[{{\"entry\":{{\"response\":\"{entry}\"}},\"revision\":\"{revision}\"}},\
         {{\"entry\":{{\"presentation\":\"{slides}\"}},\"revision\":\"{shown}\"}}],"
    )));
    assert!(text.contains(&format!(
        "\"content\":{{\"response_prayer\":{{\"entry\":\"{entry}\",\"header\":\"inherit\",\
         \"chosen\":false,\"local\":null}}}}"
    )));
    assert!(text.contains(&format!(
        "\"content\":{{\"response_prayer\":{{\"entry\":\"{entry}\",\"header\":\"inherit\",\
         \"chosen\":false,\"local\":{{\"base\":\"{revision}\",\"content\":{{\
         \"role\":\"greeting\",\"language\":\"English\",\"header\":\"inherit\",\
         \"exchanges\":[{{\"id\":\"{}\",\"prompt\":null,\
         \"response\":{{\"speaker\":\"all\",\"text\":\"mine\"}}}}]}}}}}}}}",
        uuid(50)
    )));
    close(storage);
}

#[test]
fn a_binding_or_base_that_is_not_the_entrys_revision_is_refused() {
    let dir = TempDir::new("foreign");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let other = prayer(&storage, "other").entry.revision();
    let planned = create(&storage, library.plan(None, None, None)).expect("create");
    let before = dir.counts();

    let mut bound = library.plan(None, None, None);
    bound.bindings.insert(library.response(), other);
    let based = library.plan(
        Some(LocalCopy {
            base: other,
            content: LocalContent::Response(words("mine")),
        }),
        None,
        None,
    );
    for content in [bound, based] {
        assert_eq!(
            save(&storage, &planned, content),
            Err(missing_revision(other))
        );
    }
    let mut lost = library.plan(None, None, None);
    lost.bindings
        .insert(library.presentation(), library.prayer.entry.revision());
    assert_eq!(
        save(&storage, &planned, lost),
        Err(missing_revision(library.prayer.entry.revision()))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn an_older_plan_revision_with_an_older_binding_can_be_restored() {
    let dir = TempDir::new("older-binding");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let first = create(&storage, library.plan(None, None, None)).expect("create");
    let newer = edit_prayer(&storage, &library.prayer, "two");
    let mut updated = library.plan(None, None, None);
    updated
        .bindings
        .insert(library.response(), newer.entry.revision());
    let second = save(&storage, &first, updated).expect("update");

    let back = restore(&storage, &first, &second).expect("restore");
    assert_eq!(
        back.plan.bindings()[&library.response()],
        library.prayer.entry.revision()
    );
    close(storage);
}

#[test]
fn an_entry_used_only_by_a_changed_item_or_an_old_revision_cannot_be_deleted() {
    let dir = TempDir::new("guard");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let entry = library.prayer.entry.id();
    let changed = library.plan(library.copy("a"), library.copy("b"), None);
    assert!(!changed.bindings.contains_key(&library.response()));
    let planned = create(&storage, changed).expect("create");
    let referenced = StorageError::ReusableContentRefused(ReusableContentError::Referenced(vec![
        ReferenceKind::MassPlan,
    ]));

    assert_eq!(
        bounded(storage.response_entry_uses(entry)),
        Ok(EntryUses {
            mass_plans: 1,
            mass_templates: 0
        })
    );
    bounded(storage.archive_response_entry(entry)).expect("archive");
    assert_eq!(
        bounded(storage.delete_response_entry(entry)),
        Err(referenced.clone())
    );

    // Only the first revision links it now.
    save(
        &storage,
        &planned,
        content(10, Vec::new(), EntryRevisions::new()),
    )
    .expect("empty");
    assert_eq!(
        bounded(storage.delete_response_entry(entry)),
        Err(referenced)
    );
    close(storage);
}

#[test]
fn a_plan_whose_bound_revision_is_damaged_still_loads() {
    let dir = TempDir::new("damaged-bound");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let revision = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(None, None, None)).expect("create");
    edit_prayer(&storage, &library.prayer, "two");
    dir.db()
        .execute(
            "UPDATE response_entry_revision SET content = content || ' ' WHERE id = ?1",
            params![revision.to_string()],
        )
        .expect("damage");

    assert_eq!(read(&storage, planned.plan.id()), planned);
    assert_eq!(
        bounded(storage.response_entry_revision(revision)).map(|_| ()),
        Err(StorageError::RevisionIntegrity { id: revision })
    );
    let mut noted = library.plan(None, None, None);
    noted.details.notes = Some("Still linked".to_owned());
    save(&storage, &planned, noted).expect("save");
    close(storage);
}

#[test]
fn pictures_in_a_copy_follow_the_rules_of_entry_pictures() {
    let dir = TempDir::new("pictures");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let title = upload(&storage, "title");
    let one = upload(&storage, "one");
    let two = upload(&storage, "two");
    let absent: ManagedAssetId = uuid(998).parse().expect("id");
    let refused = StorageError::MissingReference {
        kind: RecordKind::ManagedAsset,
        id: absent.entity(),
    };
    let with = |images: &[ManagedAssetId]| {
        let mut content = library.plan(None, None, library.pictures(images));
        content.title_cue.appearance = TitleAppearance::Background(Background::Image {
            asset: title,
            focal: FocalPoint::new(50, 50).expect("focal"),
            overlay: None,
            fallback: Rgb { r: 1, g: 2, b: 3 },
        });
        content
    };
    assert_eq!(create(&storage, with(&[one, absent])), Err(refused.clone()));

    let first = create(&storage, with(&[one, two])).expect("create");
    let mut kept = vec![one.to_string(), two.to_string()];
    kept.sort();
    assert_eq!(dir.images_of(first.plan.revision()), kept);
    assert_eq!(
        save(&storage, &first, with(&[absent])),
        Err(refused.clone())
    );

    // A picture the current revision already names may stay.
    let second = save(&storage, &first, with(&[two])).expect("drop one");
    lose_image(&dir, one);
    let gone = StorageError::MissingReference {
        kind: RecordKind::ManagedAsset,
        id: one.entity(),
    };
    assert_eq!(restore(&storage, &first, &second), Err(gone));
    lose_image(&dir, two);
    let mut noted = with(&[two]);
    noted.details.notes = Some("Same picture".to_owned());
    let third = save(&storage, &second, noted).expect("held");
    assert_eq!(dir.images_of(third.plan.revision()), Vec::<String>::new());
    close(storage);
}

#[test]
fn deleting_a_plan_removes_only_its_picture_rows() {
    let dir = TempDir::new("delete-rows");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let one = upload(&storage, "one");
    let first =
        create(&storage, library.plan(None, None, library.pictures(&[one]))).expect("first");
    // A second plan has identities of its own.
    let copy = item(20, library.presentation(), library.pictures(&[one]));
    let other = content(11, vec![copy], EntryRevisions::new());
    let second = create(&storage, other).expect("second");

    bounded(storage.archive_mass_plan(first.plan.id())).expect("archive");
    bounded(storage.delete_mass_plan(first.plan.id())).expect("delete");
    assert_eq!(dir.images_of(first.plan.revision()), Vec::<String>::new());
    assert_eq!(dir.images_of(second.plan.revision()), [one.to_string()]);
    close(storage);
}

#[test]
fn promoting_writes_the_entry_and_moves_the_plan_in_one_step() {
    let dir = TempDir::new("promote");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let entry = library.prayer.entry.id();
    let base = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(library.copy("mine"), None, None)).expect("create");

    let promoted = promote(
        &storage,
        &planned,
        FIRST,
        LocalContent::Response(words("mine")),
        base,
    )
    .expect("promote");
    let saved = entry_now(&storage, entry);
    assert_eq!(saved.entry.content(), &words("mine"));
    assert_ne!(saved.entry.revision(), base);
    assert_eq!(saved.entry.name(), "Greeting");
    assert_eq!(copy_of(&promoted, FIRST), None);
    // The second item was linked all along and moves with the binding.
    assert_eq!(
        promoted.plan.bindings()[&library.response()],
        saved.entry.revision()
    );
    assert_eq!(read(&storage, planned.plan.id()), promoted);
    close(storage);
}

#[test]
fn promoting_reviewed_content_that_differs_keeps_the_copy_on_the_new_revision() {
    let dir = TempDir::new("promote-differs");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let planned = create(
        &storage,
        library.plan(library.copy("mine"), library.copy("other"), None),
    )
    .expect("create");

    let promoted = promote(
        &storage,
        &planned,
        FIRST,
        LocalContent::Response(words("reviewed")),
        library.prayer.entry.revision(),
    )
    .expect("promote");
    let saved = entry_now(&storage, library.prayer.entry.id());
    assert_eq!(saved.entry.content(), &words("reviewed"));
    assert_eq!(
        copy_of(&promoted, FIRST),
        Some(LocalCopy {
            base: saved.entry.revision(),
            content: LocalContent::Response(words("mine")),
        })
    );
    assert_eq!(copy_of(&promoted, SECOND), library.copy("other"));
    assert!(!promoted.plan.bindings().contains_key(&library.response()));
    close(storage);
}

#[test]
fn promoting_what_the_entry_already_holds_adds_no_entry_revision() {
    let dir = TempDir::new("promote-same");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let base = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(library.copy("one"), None, None)).expect("create");
    let promoted = promote(
        &storage,
        &planned,
        FIRST,
        LocalContent::Response(words("one")),
        base,
    )
    .expect("promote");
    assert_eq!(copy_of(&promoted, FIRST), None);
    assert_eq!(
        entry_now(&storage, library.prayer.entry.id())
            .entry
            .revision(),
        base
    );
    close(storage);
}

#[test]
fn a_promotion_keeps_a_presentations_pictures_with_both_records() {
    let dir = TempDir::new("promote-pictures");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let one = upload(&storage, "one");
    let planned =
        create(&storage, library.plan(None, None, library.pictures(&[one]))).expect("create");
    let promoted = promote(
        &storage,
        &planned,
        NOTICE,
        LocalContent::Presentation(notices(&[one])),
        library.notices.entry.revision(),
    )
    .expect("promote");
    assert_eq!(copy_of(&promoted, NOTICE), None);
    assert_eq!(
        dir.count("SELECT COUNT(*) FROM general_presentation_revision_image"),
        1
    );
    close(storage);
}

#[test]
fn a_promotion_that_is_behind_or_refused_writes_nothing() {
    let dir = TempDir::new("promote-refused");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let entry = library.prayer.entry.id();
    let base = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(library.copy("mine"), None, None)).expect("create");
    let reviewed = || LocalContent::Response(words("mine"));

    // The entry moved on.
    let newer = edit_prayer(&storage, &library.prayer, "two");
    let latest = newer.entry.revision();
    let before = dir.counts();
    assert_eq!(
        promote(&storage, &planned, FIRST, reviewed(), base),
        Err(StorageError::StaleEntryRevision {
            entry_latest: latest
        })
    );

    // The plan moved on.
    let mut noted = library.plan(library.copy("mine"), None, None);
    noted.details.notes = Some("Later".to_owned());
    let moved = save(&storage, &planned, noted).expect("save");
    assert_eq!(
        promote(&storage, &planned, FIRST, reviewed(), latest),
        Err(StorageError::StaleRevision {
            entity_latest: moved.plan.revision()
        })
    );

    // A linked item has nothing of its own, and content must fit the entry.
    let refused = |error| Err(StorageError::MassPlanRefused(error));
    assert_eq!(
        promote(&storage, &moved, SECOND, reviewed(), latest),
        refused(MassPlanError::NotChanged(item_id(SECOND)))
    );
    assert_eq!(
        promote(
            &storage,
            &moved,
            FIRST,
            LocalContent::Presentation(notices(&[])),
            latest
        ),
        refused(MassPlanError::ContentNotAllowed(item_id(FIRST)))
    );
    bounded(storage.archive_response_entry(entry)).expect("archive");
    assert_eq!(
        promote(&storage, &moved, FIRST, reviewed(), latest),
        Err(StorageError::Archived {
            kind: RecordKind::ResponseEntry
        })
    );
    bounded(storage.unarchive_response_entry(entry)).expect("unarchive");
    assert_eq!(
        dir.counts(),
        [before[0] + 1, before[1], before[2], before[3]]
    );

    // The plan's write fails after the entry's.
    dir.db()
        .execute_batch(
            "CREATE TRIGGER refuse_plan BEFORE INSERT ON mass_plan_revision \
             BEGIN SELECT RAISE(ABORT, 'refused'); END",
        )
        .expect("trigger");
    let before = dir.counts();
    assert!(promote(&storage, &moved, FIRST, reviewed(), latest).is_err());
    assert_eq!(dir.counts(), before);
    assert_eq!(entry_now(&storage, entry).entry.revision(), latest);
    close(storage);
}

#[test]
fn a_promotion_on_an_archived_plan_or_celebration_writes_nothing() {
    let dir = TempDir::new("promote-archived");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let base = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(library.copy("mine"), None, None)).expect("create");
    let attempt = |kind| {
        let before = dir.counts();
        let reviewed = LocalContent::Response(words("mine"));
        assert_eq!(
            promote(&storage, &planned, FIRST, reviewed, base),
            Err(StorageError::Archived { kind })
        );
        assert_eq!(dir.counts(), before);
    };

    bounded(storage.archive_mass_plan(planned.plan.id())).expect("archive");
    attempt(RecordKind::MassPlan);
    bounded(storage.unarchive_mass_plan(planned.plan.id())).expect("unarchive");
    bounded(storage.archive_celebration(planned.plan.celebration())).expect("archive");
    attempt(RecordKind::Celebration);
    close(storage);
}

#[test]
fn a_binding_or_base_naming_another_entrys_revision_is_refused() {
    let dir = TempDir::new("other-entry");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let prayers = prayer(&storage, "other").entry.revision();
    let slides = presentation(&storage, &[]).entry.revision();
    let planned = create(&storage, library.plan(None, None, None)).expect("create");
    let before = dir.counts();

    let based = |base, content| Some(LocalCopy { base, content });
    let bound = |entry, revision| {
        let mut content = library.plan(None, None, None);
        content.bindings.insert(entry, revision);
        content
    };
    let cases = [
        (bound(library.response(), prayers), prayers),
        (
            library.plan(
                based(prayers, LocalContent::Response(words("mine"))),
                None,
                None,
            ),
            prayers,
        ),
        (bound(library.presentation(), slides), slides),
        (
            library.plan(
                None,
                None,
                based(slides, LocalContent::Presentation(notices(&[]))),
            ),
            slides,
        ),
    ];
    for (content, foreign) in cases {
        assert_eq!(
            save(&storage, &planned, content),
            Err(missing_revision(foreign))
        );
    }
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn saving_the_earlier_content_after_a_promotion_brings_back_base_and_binding() {
    let dir = TempDir::new("undo-promote");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let entry = library.prayer.entry.id();
    let given = library.plan(library.copy("mine"), None, None);
    let planned = create(&storage, given.clone()).expect("create");
    let promoted = promote(
        &storage,
        &planned,
        FIRST,
        LocalContent::Response(words("mine")),
        library.prayer.entry.revision(),
    )
    .expect("promote");
    let saved = entry_now(&storage, entry);

    let undone = save(&storage, &promoted, given.clone()).expect("save");
    assert_eq!(MassPlanContent::from(&undone.plan), given);
    assert_eq!(entry_now(&storage, entry), saved);
    close(storage);
}

#[test]
fn a_held_binding_may_stay_when_its_revision_row_is_gone() {
    let dir = TempDir::new("gone-bound");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let revision = library.prayer.entry.revision();
    let planned = create(&storage, library.plan(library.copy("mine"), None, None)).expect("create");
    edit_prayer(&storage, &library.prayer, "two");
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    let gone = conn
        .execute(
            "DELETE FROM response_entry_revision WHERE id = ?1",
            params![revision.to_string()],
        )
        .expect("delete");
    assert_eq!(gone, 1);
    drop(conn);

    let mut noted = library.plan(library.copy("mine"), None, None);
    noted.details.notes = Some("Still linked".to_owned());
    save(&storage, &planned, noted).expect("save");
    close(storage);
}

#[test]
fn a_version_13_parish_with_a_damaged_plan_row_upgrades() {
    let dir = TempDir::new("upgrade");
    let storage = open(&dir);
    let library = Library::new(&storage);
    let healthy = create(&storage, library.plan(None, None, None)).expect("healthy");
    let other = content(12, Vec::new(), EntryRevisions::new());
    let damaged = create(&storage, other).expect("damaged");
    close(storage);
    dir.db()
        .execute_batch(
            "DROP TABLE mass_plan_revision_image; \
             DROP TABLE parish_regular_presider; DROP TABLE parish_default_location; \
             DROP TABLE mass_plan_revision_origin; \
             DELETE FROM ordo_migrations WHERE id >= 14; PRAGMA user_version = 13",
        )
        .expect("downgrade");
    let conn = dir.db();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON")
        .expect("pragma");
    conn.execute(
        "UPDATE mass_plan SET created_at = 'yesterday' WHERE id = ?1",
        params![damaged.plan.id().to_string()],
    )
    .expect("damage");
    drop(conn);

    let storage = open(&dir);
    assert_eq!(
        bounded(storage.ready()).map(|status| status.version),
        Ok(16)
    );
    let list = bounded(storage.mass_plans()).expect("list");
    assert_eq!(list.plans, std::slice::from_ref(&healthy));
    assert_eq!(list.damaged.len(), 1);
    let one = upload(&storage, "one");
    let saved = save(
        &storage,
        &healthy,
        library.plan(None, None, library.pictures(&[one])),
    )
    .expect("save");
    assert_eq!(dir.images_of(saved.plan.revision()), [one.to_string()]);
    close(storage);
}
