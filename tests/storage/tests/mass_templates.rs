//! T3.5a Mass template storage acceptance tests. Every await runs under a 10 s
//! bound. Databases live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::identity::{
    ArrangementId, EntityId, HistorySessionId, MassItemId, MassSectionId, MassTemplateId,
    RevisionId, Timestamp,
};
use domain::mass_planning::{
    ConditionalRule, HeaderChoice, HydrateTemplate, LiturgicalDay, MassTemplateDraft,
    MassTemplateError, MassTemplates, ReadingExchanges, ReadingRole, Requirement, RuleMode, Season,
    TemplateDetails, TemplateItem, TemplateItemKind,
};
use domain::mass_sections::{MassSections, SectionDraft, SectionError};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, Prompt, PromptSpeaker, Response,
    ResponseContent, ResponseSpeaker,
};
use domain::revisions::RevisionKind;
use domain::song_library::{DurableReference, RecordRef};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    ArrangementRecord, GeneralPresentationContent, MassTemplateContent, MassTemplateRecord,
    NewArrangement, NewSection, NewSong, RecordKind, ResponseEntryContent, ShutdownOutcome,
    Storage, StorageConfig, StorageError,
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
            "ordo-templates-tests-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn db(&self) -> Connection {
        Connection::open(self.0.join("parish.sqlite3")).expect("open database")
    }

    fn rows(&self, table: &str) -> i64 {
        self.db()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    /// Template and revision rows, to show that nothing was written.
    fn counts(&self) -> (i64, i64) {
        (
            self.rows("mass_template"),
            self.rows("mass_template_revision"),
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

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn section_id(n: u32) -> MassSectionId {
    uuid(n).parse().expect("id")
}

fn item_id(n: u32) -> MassItemId {
    uuid(n).parse().expect("id")
}

fn session(n: u32) -> HistorySessionId {
    uuid(n).parse().expect("id")
}

fn hold(n: u32) -> TemplateItem {
    let kind = TemplateItemKind::Hold;
    TemplateItem::new(item_id(n), "Silence", Requirement::Always, kind).expect("item")
}

/// One section, `n`, holding one Hold, `n + 1`.
fn simple(n: u32) -> MassSections<TemplateItem> {
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(n), "Gathering")]).expect("sections");
    sections
        .add_item(section_id(n), 0, hold(n + 1))
        .expect("item");
    sections
}

fn draft(name: &str, language: &str, n: u32) -> MassTemplateDraft {
    MassTemplateDraft::new(name, language, simple(n))
}

fn create(storage: &Storage, name: &str, n: u32) -> MassTemplateRecord {
    bounded(storage.create_mass_template(draft(name, "English", n))).expect("create")
}

fn content(record: &MassTemplateRecord) -> MassTemplateContent {
    MassTemplateContent::from(&record.template)
}

fn renamed(record: &MassTemplateRecord, name: &str) -> MassTemplateContent {
    MassTemplateContent {
        name: name.to_owned(),
        ..content(record)
    }
}

fn save(
    storage: &Storage,
    from: &MassTemplateRecord,
    content: MassTemplateContent,
) -> MassTemplateRecord {
    bounded(storage.save_mass_template(
        from.template.id(),
        content,
        session(900),
        from.template.revision(),
    ))
    .expect("save")
}

fn refused(error: MassTemplateError) -> StorageError {
    StorageError::MassTemplateRefused(error)
}

/// Content that uses every item kind, requirement, day and season.
fn every_value(arrangement: ArrangementId) -> MassTemplateContent {
    use LiturgicalDay::{Feast, Solemnity, Sunday, Weekday};
    use Season::{Advent, Christmas, Easter, Lent, OrdinaryTime};
    let rule = |mode, days: &[LiturgicalDay], seasons: &[Season]| {
        let rule = ConditionalRule::new(mode, days.iter().copied(), seasons.iter().copied());
        Requirement::Conditional(rule.expect("rule"))
    };
    let reading = |role| TemplateItemKind::ReadingSlot {
        role,
        exchanges: ReadingExchanges::default(),
    };
    let items = [
        (
            "Entrance",
            Requirement::Required,
            TemplateItemKind::SongSlot {
                moment: "Entrance".to_owned(),
            },
        ),
        (
            "First Reading",
            Requirement::Optional,
            reading(ReadingRole::FirstReading),
        ),
        (
            "Psalm",
            rule(RuleMode::IncludeOnlyOn, &[Sunday, Solemnity], &[]),
            reading(ReadingRole::ResponsorialPsalm),
        ),
        (
            "Second Reading",
            rule(RuleMode::OmitOn, &[Feast, Weekday], &[Advent, Christmas]),
            reading(ReadingRole::SecondReading),
        ),
        (
            "Acclamation",
            rule(RuleMode::OmitOn, &[], &[OrdinaryTime, Lent, Easter]),
            reading(ReadingRole::GospelAcclamation),
        ),
        (
            "Gospel",
            Requirement::Required,
            reading(ReadingRole::Gospel),
        ),
        (
            "Fixed",
            Requirement::Required,
            TemplateItemKind::Song { arrangement },
        ),
        (
            "Creed",
            Requirement::Always,
            TemplateItemKind::ResponsePrayer {
                entry: uuid(701).parse().expect("id"),
            },
        ),
        (
            "Notices",
            Requirement::Optional,
            TemplateItemKind::GeneralPresentation {
                entry: uuid(702).parse().expect("id"),
            },
        ),
        ("Silence", Requirement::Always, TemplateItemKind::Hold),
    ];
    let mut sections = MassSections::new(vec![
        SectionDraft::new(section_id(1), "Word"),
        SectionDraft::new(section_id(2), "Empty"),
    ])
    .expect("sections");
    for (index, (title, requirement, kind)) in items.into_iter().enumerate() {
        let id = item_id(101 + u32::try_from(index).expect("index"));
        let item = TemplateItem::new(id, title, requirement, kind).expect("item");
        sections.add_item(section_id(1), index, item).expect("add");
    }
    MassTemplateContent {
        name: "Every value".to_owned(),
        details: TemplateDetails {
            purpose: Some("Sundays".to_owned()),
            days: [Sunday, Solemnity, Feast, Weekday].into(),
            seasons: [Advent, Christmas, OrdinaryTime, Lent, Easter].into(),
            response_header: Some("R.".to_owned()),
            psalm_header: Some("Psalm".to_owned()),
        },
        sections,
    }
}

const LITERAL: &str = concat!(
    r#"{"schema_version":1,"name":"Every value","details":{"purpose":"Sundays","#,
    r#""days":["sunday","solemnity","feast","weekday"],"#,
    r#""seasons":["advent","christmas","ordinary_time","lent","easter"],"#,
    r#""response_header":"R.","psalm_header":"Psalm"},"sections":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000001","label":"Word","items":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000101","title":"Entrance","#,
    r#""requirement":"required","kind":{"song_slot":{"moment":"Entrance"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000102","title":"First Reading","#,
    r#""requirement":"optional","kind":{"reading_slot":{"role":"first_reading"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000103","title":"Psalm","#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday","solemnity"],"#,
    r#""seasons":[]}},"kind":{"reading_slot":{"role":"responsorial_psalm"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000104","title":"Second Reading","#,
    r#""requirement":{"conditional":{"mode":"omit_on","days":["feast","weekday"],"#,
    r#""seasons":["advent","christmas"]}},"kind":{"reading_slot":{"role":"second_reading"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000105","title":"Acclamation","#,
    r#""requirement":{"conditional":{"mode":"omit_on","days":[],"#,
    r#""seasons":["ordinary_time","lent","easter"]}},"#,
    r#""kind":{"reading_slot":{"role":"gospel_acclamation"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000106","title":"Gospel","#,
    r#""requirement":"required","kind":{"reading_slot":{"role":"gospel"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000107","title":"Fixed","#,
    r#""requirement":"required","#,
    r#""kind":{"song":{"arrangement":"00000000-0000-4000-8000-000000000700"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000108","title":"Creed","#,
    r#""requirement":"always","#,
    r#""kind":{"response_prayer":{"entry":"00000000-0000-4000-8000-000000000701"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000109","title":"Notices","#,
    r#""requirement":"optional","#,
    r#""kind":{"general_presentation":{"entry":"00000000-0000-4000-8000-000000000702"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000110","title":"Silence","#,
    r#""requirement":"always","kind":"hold"}]},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000002","label":"Empty","items":[]}]}"#,
);

fn stored_text(dir: &TempDir, revision: RevisionId) -> String {
    dir.db()
        .query_row(
            "SELECT content FROM mass_template_revision WHERE id = ?1",
            params![revision.to_string()],
            |row| row.get(0),
        )
        .expect("content")
}

/// Stores the two entries `every_value` links, as `uuid(701)` and `uuid(702)`.
fn linked_entries(dir: &TempDir) {
    let bytes = |n: u32| {
        let hex = uuid(n).replace('-', "");
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
    };
    // The second identity is the Response's revision.
    let ids = vec![bytes(701), bytes(703), bytes(702)];
    let now = Timestamp::from_millis(1_800_000_000_000);
    let storage = Storage::spawn_with_sources(StorageConfig::in_directory(&dir.0), ids, now);
    bounded(storage.create_response_entry(ResponseEntryContent {
        name: "Creed".to_owned(),
        content: ResponseContent {
            role: LiturgicalRole::Other,
            language: "English".to_owned(),
            header: HeaderChoice::Inherit,
            exchanges: Vec::new(),
        },
    }))
    .expect("response");
    bounded(
        storage.create_general_presentation(GeneralPresentationContent {
            name: "Notices".to_owned(),
            content: PresentationContent::default(),
        }),
    )
    .expect("presentation");
    close(storage);
}

#[test]
fn a_fresh_parish_has_no_template() {
    let dir = TempDir::new("fresh");
    let storage = open(&dir);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!((list.templates, list.damaged), (vec![], vec![]));
    assert_eq!(bounded(storage.mass_template_identities()), Ok(vec![]));
    close(storage);
}

#[test]
fn every_value_survives_a_round_trip_and_a_reopen_as_the_pinned_document() {
    let dir = TempDir::new("round-trip");
    linked_entries(&dir);
    let storage = open(&dir);
    let linked = arrangement(&storage);
    let values = every_value(linked.id);
    let mut new = MassTemplateDraft::new(&values.name, "tagalog", values.sections.clone());
    new.details = values.details.clone();
    let created = bounded(storage.create_mass_template(new)).expect("create");
    assert_eq!(content(&created), values);
    assert_eq!(created.template.language(), "Tagalog");
    assert!(created.template.is_fallback());
    assert_eq!(created.created_at, created.edited_at);
    assert_eq!(created.archived_at, None);
    let pinned = LITERAL.replace(&uuid(700), &linked.id.to_string());
    assert_eq!(stored_text(&dir, created.template.revision()), pinned);
    close(storage);

    let storage = open(&dir);
    assert_eq!(
        bounded(storage.mass_template(created.template.id())),
        Ok(created.clone())
    );
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.templates, vec![created]);
    close(storage);
}

#[test]
fn a_reading_slot_stores_its_exchanges_and_one_without_any_is_stored_as_before() {
    let dir = TempDir::new("exchanges");
    let storage = open(&dir);
    let exchange = |n: u32, prompt: Option<&str>, text: &str| Exchange {
        id: uuid(n).parse().expect("id"),
        prompt: prompt.map(|text| Prompt {
            speaker: PromptSpeaker::Lector,
            text: text.into(),
        }),
        response: Response {
            speaker: ResponseSpeaker::All,
            text: text.to_owned(),
        },
    };
    let slot = |n: u32, exchanges| {
        let role = ReadingRole::Gospel;
        let kind = TemplateItemKind::ReadingSlot { role, exchanges };
        TemplateItem::new(item_id(n), "Gospel", Requirement::Required, kind).expect("item")
    };
    let full = ReadingExchanges {
        opening: vec![exchange(50, Some("A reading"), "Glory to you, O Lord")],
        closing: vec![exchange(51, None, "Praise to you")],
    };
    let mut given = draft("Sunday", "English", 10);
    given
        .sections
        .add_item(section_id(10), 0, slot(12, full.clone()))
        .expect("add");
    given
        .sections
        .add_item(section_id(10), 1, slot(13, ReadingExchanges::default()))
        .expect("add");
    let created = bounded(storage.create_mass_template(given)).expect("create");
    let text = stored_text(&dir, created.template.revision());
    let pinned = concat!(
        r#"{"id":"00000000-0000-4000-8000-000000000012","title":"Gospel","#,
        r#""requirement":"required","kind":{"reading_slot":{"role":"gospel","#,
        r#""opening":[{"id":"00000000-0000-4000-8000-000000000050","#,
        r#""prompt":{"speaker":"lector","text":"A reading"},"#,
        r#""response":{"speaker":"all","text":"Glory to you, O Lord"}}],"#,
        r#""closing":[{"id":"00000000-0000-4000-8000-000000000051","prompt":null,"#,
        r#""response":{"speaker":"all","text":"Praise to you"}}]}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000013","title":"Gospel","#,
        r#""requirement":"required","kind":{"reading_slot":{"role":"gospel"}}}"#,
    );
    assert!(text.contains(pinned), "{text}");
    close(storage);

    let storage = open(&dir);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.templates, vec![created.clone()]);
    let found = list.templates[0]
        .template
        .sections()
        .item(item_id(12))
        .expect("item");
    assert!(matches!(
        found.kind(),
        TemplateItemKind::ReadingSlot { exchanges, .. } if *exchanges == full
    ));
    close(storage);
    // An empty list is spelled by leaving it out.
    rewrite(&dir, created.template.revision(), |text| {
        text.replacen(
            r#"{"role":"gospel"}"#,
            r#"{"role":"gospel","opening":[]}"#,
            1,
        )
    });
    let storage = open(&dir);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.templates, vec![]);
    assert_eq!(list.damaged.len(), 1);
    close(storage);
}

#[test]
fn a_save_adds_an_edit_revision_of_its_session_and_unchanged_content_adds_none() {
    let dir = TempDir::new("save");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let id = created.template.id();
    assert_eq!(save(&storage, &created, content(&created)), created);
    assert_eq!(dir.counts(), (1, 1));

    let first = save(&storage, &created, renamed(&created, "Lord's Day"));
    let second = save(&storage, &first, renamed(&first, "Sunday Mass"));
    let third = bounded(storage.save_mass_template(
        id,
        renamed(&second, "Sunday"),
        session(901),
        second.template.revision(),
    ))
    .expect("save");
    assert_eq!(third.template.name(), "Sunday");

    let history = bounded(storage.mass_template_history(id)).expect("history");
    let states: Vec<_> = history
        .iter()
        .map(|entry| {
            let revision = entry.revision.as_ref().expect("readable");
            assert_eq!(entry.created_at, Some(revision.created_at));
            (
                entry.id,
                revision.parent,
                revision.kind,
                revision.session,
                revision.content.name.clone(),
            )
        })
        .collect();
    let at = |record: &MassTemplateRecord| record.template.revision();
    let edit = RevisionKind::Edit;
    assert_eq!(
        states,
        vec![
            (
                at(&created),
                None,
                RevisionKind::Creation,
                None,
                "Sunday".to_owned()
            ),
            (
                at(&first),
                Some(at(&created)),
                edit,
                Some(session(900)),
                "Lord's Day".to_owned()
            ),
            (
                at(&second),
                Some(at(&first)),
                edit,
                Some(session(900)),
                "Sunday Mass".to_owned()
            ),
            (
                at(&third),
                Some(at(&second)),
                edit,
                Some(session(901)),
                "Sunday".to_owned()
            ),
        ]
    );
    close(storage);
}

#[test]
fn a_write_from_a_stale_revision_conflicts_and_writes_nothing() {
    let dir = TempDir::new("stale");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let saved = save(&storage, &created, renamed(&created, "Lord's Day"));
    let conflict = Err(StorageError::StaleRevision {
        entity_latest: saved.template.revision(),
    });
    let before = dir.counts();
    let (id, old) = (created.template.id(), created.template.revision());
    assert_eq!(
        bounded(storage.save_mass_template(id, renamed(&created, "Other"), session(1), old)),
        conflict
    );
    assert_eq!(
        bounded(storage.restore_mass_template_revision(old, old)),
        conflict
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn restoring_across_a_rename_adds_a_revision_with_the_old_name_unless_it_is_taken() {
    let dir = TempDir::new("restore");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let saved = save(&storage, &created, renamed(&created, "Lord's Day"));
    let (old, latest) = (created.template.revision(), saved.template.revision());
    let restored = bounded(storage.restore_mass_template_revision(old, latest)).expect("restore");
    assert_eq!(content(&restored), content(&created));
    let history = bounded(storage.mass_template_history(created.template.id())).expect("history");
    assert_eq!(history.len(), 3);
    let last = history[2].revision.as_ref().expect("readable");
    assert_eq!(
        (last.kind, last.restored_from, last.session),
        (RevisionKind::Restoration, Some(old), None)
    );

    // Undo is a restore of the previous revision; then another template takes
    // the old name.
    let undone =
        bounded(storage.restore_mass_template_revision(latest, restored.template.revision()))
            .expect("undo");
    create(&storage, " sunday ", 20);
    let before = dir.counts();
    assert_eq!(
        bounded(storage.restore_mass_template_revision(old, undone.template.revision())),
        Err(refused(MassTemplateError::DuplicateName))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_write_the_library_refuses_leaves_nothing() {
    let dir = TempDir::new("refused");
    let storage = open(&dir);
    let sunday = create(&storage, "Sunday", 10);
    let weekday = create(&storage, "Weekday", 20);
    let before = dir.counts();
    let made = |draft| bounded(storage.create_mass_template(draft));
    assert_eq!(
        made(draft("SUNDAY", "English", 30)),
        Err(refused(MassTemplateError::DuplicateName))
    );
    assert_eq!(
        made(draft(" ", "English", 30)),
        Err(refused(MassTemplateError::BlankName))
    );
    assert_eq!(
        made(draft("New", "Klingon", 30)),
        Err(refused(MassTemplateError::UnlistedLanguage(
            "Klingon".to_owned()
        )))
    );
    let section_taken = |n| {
        refused(MassTemplateError::Section(SectionError::DuplicateSection(
            section_id(n),
        )))
    };
    assert_eq!(made(draft("New", "English", 10)), Err(section_taken(10)));
    let mut borrowed = simple(30);
    borrowed
        .add_item(section_id(30), 0, hold(21))
        .expect("item");
    assert_eq!(
        made(MassTemplateDraft::new("New", "English", borrowed)),
        Err(refused(MassTemplateError::Section(
            SectionError::DuplicateItem(item_id(21))
        )))
    );
    let mut taken = content(&weekday);
    taken.sections = simple(10);
    assert_eq!(
        bounded(storage.save_mass_template(
            weekday.template.id(),
            taken,
            session(1),
            weekday.template.revision(),
        )),
        Err(section_taken(10))
    );
    assert_eq!(dir.counts(), before);

    // An identity a template dropped stays its own.
    let mut emptied = content(&sunday);
    emptied.sections.remove_item(item_id(11)).expect("remove");
    save(&storage, &sunday, emptied);
    let mut borrowed = simple(30);
    borrowed
        .add_item(section_id(30), 0, hold(11))
        .expect("item");
    assert_eq!(
        made(MassTemplateDraft::new("New", "English", borrowed)),
        Err(refused(MassTemplateError::Section(
            SectionError::DuplicateItem(item_id(11))
        )))
    );
    close(storage);
}

#[test]
fn the_stored_library_hydrates_with_the_identities_earlier_revisions_used() {
    let dir = TempDir::new("hydrate");
    let storage = open(&dir);
    let sunday = create(&storage, "Sunday", 10);
    let mut replaced = content(&sunday);
    replaced.sections = simple(50);
    save(&storage, &sunday, replaced);
    create(&storage, "Weekday", 20);
    let list = bounded(storage.mass_templates()).expect("list");
    let reserved = bounded(storage.mass_template_identities()).expect("identities");
    let stored = |records: &[MassTemplateRecord]| -> Vec<HydrateTemplate> {
        records
            .iter()
            .map(|record| HydrateTemplate::from(&record.template))
            .collect()
    };
    let used = reserved
        .iter()
        .find(|entry| entry.template == sunday.template.id())
        .expect("sunday");
    assert_eq!(used.sections, vec![section_id(10), section_id(50)]);
    assert_eq!(used.items, vec![item_id(11), item_id(51)]);
    let mut library =
        MassTemplates::hydrate(stored(&list.templates), reserved.clone()).expect("hydrate");
    assert_eq!(library.templates().count(), 2);
    assert!(
        library
            .create(
                uuid(800).parse().expect("id"),
                uuid(801).parse().expect("id"),
                draft("New", "English", 10)
            )
            .is_err()
    );
    close(storage);

    // A hand-edited collision between two templates is reported, not renamed.
    let weekday = &list.templates[1];
    rewrite(&dir, weekday.template.revision(), |text| {
        text.replace(&uuid(20), &uuid(50))
    });
    let storage = open(&dir);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.damaged, vec![]);
    let reserved = bounded(storage.mass_template_identities()).expect("identities");
    let error = MassTemplates::hydrate(stored(&list.templates), reserved).expect_err("collision");
    assert_eq!(
        error.cause,
        MassTemplateError::Section(SectionError::DuplicateSection(section_id(50)))
    );
    close(storage);
}

fn fallbacks(storage: &Storage) -> Vec<MassTemplateId> {
    bounded(storage.mass_templates())
        .expect("list")
        .templates
        .iter()
        .filter(|record| record.template.is_fallback())
        .map(|record| record.template.id())
        .collect()
}

#[test]
fn a_language_has_at_most_one_fallback_and_archiving_takes_it_away() {
    let dir = TempDir::new("fallback");
    let storage = open(&dir);
    let first = create(&storage, "Sunday", 10).template.id();
    let second = create(&storage, "Weekday", 20).template.id();
    let tagalog = bounded(storage.create_mass_template(draft("Linggo", "Tagalog", 30)))
        .expect("create")
        .template
        .id();
    assert_eq!(fallbacks(&storage), vec![first, tagalog]);
    let revisions = dir.counts();

    assert_eq!(
        bounded(storage.choose_fallback_mass_template(second)),
        Ok(Some(first))
    );
    assert_eq!(
        bounded(storage.choose_fallback_mass_template(second)),
        Ok(None)
    );
    assert_eq!(fallbacks(&storage), vec![second, tagalog]);

    bounded(storage.archive_mass_template(second)).expect("archive");
    assert_eq!(fallbacks(&storage), vec![tagalog]);
    let kind = RecordKind::MassTemplate;
    let archived = bounded(storage.mass_template(second)).expect("read");
    assert!(archived.template.is_archived());
    assert!(archived.archived_at.is_some());
    assert_eq!(
        bounded(storage.archive_mass_template(second)),
        Err(StorageError::AlreadyArchived { kind })
    );
    let read_only = Err(StorageError::Archived { kind });
    assert_eq!(
        bounded(storage.choose_fallback_mass_template(second)),
        Err(StorageError::Archived { kind })
    );
    let revision = archived.template.revision();
    assert_eq!(
        bounded(storage.save_mass_template(
            second,
            renamed(&archived, "Other"),
            session(1),
            revision
        )),
        read_only.clone()
    );
    assert_eq!(
        bounded(storage.restore_mass_template_revision(revision, revision)),
        read_only
    );
    // The first template of a language is not made fallback again by others.
    let third = create(&storage, "Feast", 40).template.id();
    assert_eq!(fallbacks(&storage), vec![tagalog]);

    bounded(storage.unarchive_mass_template(second)).expect("unarchive");
    assert_eq!(fallbacks(&storage), vec![tagalog]);
    assert_eq!(
        bounded(storage.unarchive_mass_template(third)),
        Err(StorageError::NotArchived { kind })
    );
    assert_eq!(dir.counts(), (revisions.0 + 1, revisions.1 + 1));
    let unknown: MassTemplateId = uuid(999).parse().expect("id");
    assert_eq!(
        bounded(storage.archive_mass_template(unknown)),
        Err(StorageError::NotFound {
            kind,
            id: EntityId::parse(&uuid(999)).expect("id")
        })
    );
    close(storage);
}

#[test]
fn a_write_that_fails_midway_keeps_the_old_state() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    let first = create(&storage, "Sunday", 10);
    let second = create(&storage, "Weekday", 20);
    let before = dir.counts();
    let injected = StorageError::Sqlite("injected write failure".to_owned());
    let arm = |step| bounded(storage.inject_write_failure(step)).expect("arm");

    for step in [1, 2] {
        arm(step);
        assert_eq!(
            bounded(storage.create_mass_template(draft("New", "Cebuano", 30))),
            Err(injected.clone()),
            "step {step}"
        );
        arm(step);
        assert_eq!(
            bounded(storage.choose_fallback_mass_template(second.template.id())),
            Err(injected.clone()),
            "step {step}"
        );
    }
    arm(1);
    assert_eq!(
        bounded(storage.archive_mass_template(first.template.id())),
        Err(injected.clone())
    );
    arm(1);
    assert_eq!(
        bounded(storage.save_mass_template(
            first.template.id(),
            renamed(&first, "Other"),
            session(1),
            first.template.revision()
        )),
        Err(injected)
    );
    assert_eq!(dir.counts(), before);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.templates, vec![first, second]);
    close(storage);
}

/// Rewrites one revision's stored text, keeping its hash true so that only the
/// content check can refuse it.
fn rewrite(dir: &TempDir, revision: RevisionId, change: impl Fn(&str) -> String) {
    let text = stored_text(dir, revision);
    let changed = change(&text);
    assert_ne!(changed, text, "the change must alter the document");
    let hash: String = Sha256::digest(changed.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    dir.db()
        .execute(
            "UPDATE mass_template_revision SET content = ?2, content_sha256 = ?3 WHERE id = ?1",
            params![revision.to_string(), changed, hash],
        )
        .expect("rewrite");
}

fn tamper(dir: &TempDir, sql: &str, id: String) {
    let conn = dir.db();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON")
        .expect("pragma");
    assert_eq!(conn.execute(sql, params![id]).expect("tamper"), 1);
}

/// Damages one template and checks that it alone is reported.
fn assert_damage(tag: &str, damage: impl Fn(&TempDir, &MassTemplateRecord)) {
    let dir = TempDir::new(tag);
    let storage = open(&dir);
    let bad = create(&storage, "Bad", 10);
    let good = create(&storage, "Good", 20);
    close(storage);
    damage(&dir, &bad);

    let storage = open(&dir);
    let id = bad.template.id();
    let error = StorageError::RevisionIntegrity {
        id: bad.template.revision(),
    };
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.templates, vec![good], "{tag}");
    assert_eq!(list.damaged.len(), 1, "{tag}");
    assert_eq!(list.damaged[0].id, id);
    assert_eq!(list.damaged[0].error, error, "{tag}");
    assert!(list.damaged[0].is_fallback);
    assert!(!list.damaged[0].is_archived);
    assert_eq!(
        bounded(storage.mass_template(id)),
        Err(error.clone()),
        "{tag}"
    );
    assert_eq!(
        bounded(storage.choose_fallback_mass_template(id)),
        Err(error.clone())
    );
    // A damaged template can still be put away, unless its row is unreadable.
    let archived = bounded(storage.archive_mass_template(id));
    let expected = if tag == "row" { Err(error) } else { Ok(()) };
    assert_eq!(archived, expected, "{tag}");
    close(storage);
}

#[test]
fn a_document_this_build_would_not_write_is_damage_of_that_template_alone() {
    let cases = [
        ("field", "\"sections\":", "\"glow\":1,\"sections\":"),
        ("version", "\"schema_version\":1", "\"schema_version\":2"),
        ("enum", "\"always\"", "\"sometimes\""),
        ("kind", "\"hold\"", "\"pause\""),
        ("requirement", "\"always\"", "\"required\""),
        ("id", "000000000010", "00000000001X"),
        ("label", "\"Gathering\"", "\" \""),
        ("name", "\"name\":\"Bad\"", "\"name\":\" \""),
        ("purpose", "\"purpose\":null", "\"purpose\":\"\""),
        ("days", "\"days\":[]", "\"days\":[\"sunday\",\"sunday\"]"),
        ("space", "{\"schema_version\"", "{ \"schema_version\""),
    ];
    for (tag, from, to) in cases {
        assert_damage(tag, |dir, bad| {
            rewrite(dir, bad.template.revision(), |text| {
                text.replacen(from, to, 1)
            });
        });
    }
}

#[test]
fn a_hash_or_row_that_disagrees_or_is_not_utf_8_is_damage() {
    let revision = |bad: &MassTemplateRecord| bad.template.revision().to_string();
    assert_damage("hash", |dir, bad| {
        tamper(
            dir,
            "UPDATE mass_template_revision SET content_sha256 = \
             '0000000000000000000000000000000000000000000000000000000000000000' WHERE id = ?1",
            revision(bad),
        );
    });
    assert_damage("utf8", |dir, bad| {
        tamper(
            dir,
            "UPDATE mass_template_revision SET content = CAST(X'ff' AS TEXT) WHERE id = ?1",
            revision(bad),
        );
    });
    for (tag, sql) in [
        (
            "language",
            "UPDATE mass_template SET language = 'Klingon' WHERE id = ?1",
        ),
        (
            "row",
            "UPDATE mass_template SET created_at = CAST(X'ff' AS TEXT) WHERE id = ?1",
        ),
    ] {
        assert_damage(tag, |dir, bad| {
            tamper(dir, sql, bad.template.id().to_string());
        });
    }
}

#[test]
fn a_damaged_latest_revision_keeps_its_place_and_an_earlier_one_recovers_it() {
    let dir = TempDir::new("recover");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let saved = save(&storage, &created, renamed(&created, "Lord's Day"));
    close(storage);
    rewrite(&dir, saved.template.revision(), |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });

    let storage = open(&dir);
    let latest = saved.template.revision();
    let error = StorageError::RevisionIntegrity { id: latest };
    let history = bounded(storage.mass_template_history(created.template.id())).expect("history");
    assert_eq!(history.len(), 2);
    assert!(history[0].revision.is_ok());
    assert_eq!(history[1].revision, Err(error.clone()));
    assert!(history[1].created_at.is_some());
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.damaged[0].edited_at, history[1].created_at);
    assert_eq!(
        bounded(storage.restore_mass_template_revision(latest, latest)),
        Err(error)
    );
    let restored =
        bounded(storage.restore_mass_template_revision(created.template.revision(), latest))
            .expect("restore");
    assert_eq!(content(&restored), content(&created));
    close(storage);
}

#[test]
fn a_fork_or_a_detached_loop_in_a_chain_is_reported_as_damage() {
    for (tag, links) in [
        ("loop", [(51, 52), (52, 51)]),
        ("fork", [(51, 0), (52, 51)]),
    ] {
        let dir = TempDir::new(tag);
        let storage = open(&dir);
        let created = create(&storage, "Sunday", 10);
        close(storage);

        let conn = dir.db();
        conn.execute_batch("PRAGMA foreign_keys = OFF")
            .expect("pragma");
        for (revision, parent) in links {
            // Parent 0 stands for the real root, which already has no child.
            let parent = if parent == 0 {
                created.template.revision().to_string()
            } else {
                uuid(parent)
            };
            conn.execute(
                "INSERT INTO mass_template_revision (id, template_id, parent_id, kind, \
                 session_id, content, content_sha256, created_at) \
                 SELECT ?1, template_id, ?2, 'edit', ?4, content, content_sha256, created_at \
                 FROM mass_template_revision WHERE id = ?3",
                params![
                    uuid(revision),
                    parent,
                    created.template.revision().to_string(),
                    uuid(900)
                ],
            )
            .expect("insert");
        }
        if tag == "fork" {
            // A second head: a revision that follows nothing anyone has.
            conn.execute(
                "UPDATE mass_template_revision SET parent_id = ?1 WHERE id = ?2",
                params![uuid(60), uuid(52)],
            )
            .expect("orphan");
        }
        drop(conn);

        let storage = open(&dir);
        assert!(
            matches!(
                bounded(storage.mass_template_history(created.template.id())),
                Err(StorageError::RevisionIntegrity { .. })
            ),
            "{tag}"
        );
        close(storage);
    }
}

#[test]
fn a_revision_cannot_follow_or_restore_another_templates_revision() {
    let dir = TempDir::new("cross");
    let storage = open(&dir);
    let sunday = create(&storage, "Sunday", 10);
    let weekday = create(&storage, "Weekday", 20);
    close(storage);

    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    let insert =
        |n, kind: &str, parent: &MassTemplateRecord, restored: Option<&MassTemplateRecord>| {
            conn.execute(
                "INSERT INTO mass_template_revision (id, template_id, parent_id, kind, \
             restored_from_id, content, content_sha256, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, '{}', ?6, '2023-11-14T22:13:20.000Z')",
                params![
                    uuid(n),
                    sunday.template.id().to_string(),
                    parent.template.revision().to_string(),
                    kind,
                    restored.map(|record| record.template.revision().to_string()),
                    "0".repeat(64)
                ],
            )
        };
    for result in [
        insert(71, "restoration", &weekday, Some(&sunday)),
        insert(72, "restoration", &sunday, Some(&weekday)),
    ] {
        let error = result.expect_err("crosses templates").to_string();
        assert!(error.contains("FOREIGN KEY"), "{error}");
    }
    insert(73, "restoration", &sunday, Some(&sunday)).expect("within one template");
}

fn arrangement(storage: &Storage) -> ArrangementRecord {
    let song = bounded(storage.create_song(NewSong {
        title: "Gloria".to_owned(),
        aliases: Vec::new(),
        original_attribution: None,
        provenance: None,
        rights_notes: None,
        liturgical_moments: Vec::new(),
        occasions: Vec::new(),
    }))
    .expect("song");
    bounded(storage.create_arrangement(NewArrangement {
        song: song.id,
        title: None,
        languages: vec!["English".to_owned()],
        choirs: Vec::new(),
        rendition_attribution: None,
        occasions: Vec::new(),
        notes: None,
        sections: vec![NewSection {
            label: None,
            lyrics: "Glory".to_owned(),
        }],
        sequence: vec![0],
    }))
    .expect("arrangement")
}

#[test]
fn a_link_in_a_current_revision_is_a_use_of_the_arrangement_and_its_song() {
    let dir = TempDir::new("uses");
    linked_entries(&dir);
    let storage = open(&dir);
    let linked = arrangement(&storage);
    let mut values = every_value(linked.id);
    values.details = TemplateDetails::default();
    let new = MassTemplateDraft::new("Linked", "English", values.sections.clone());
    let template = bounded(storage.create_mass_template(new)).expect("create");
    let used = vec![DurableReference::Other {
        kind: "Mass template",
        id: EntityId::parse(&template.template.id().to_string()).expect("id"),
    }];
    let uses = |target| bounded(storage.deletion_facts(target)).map(|facts| facts.references);
    let targets = [
        RecordRef::Arrangement(linked.id),
        RecordRef::Song(linked.song),
    ];
    for target in targets {
        assert_eq!(uses(target), Ok(used.clone()));
    }
    bounded(storage.archive_mass_template(template.template.id())).expect("archive");
    for target in targets {
        assert_eq!(
            uses(target),
            Ok(used.clone()),
            "an archived template counts"
        );
    }
    bounded(storage.unarchive_mass_template(template.template.id())).expect("unarchive");

    // Only the current revision counts.
    let mut unlinked = content(&template);
    unlinked.sections.remove_item(item_id(107)).expect("remove");
    save(&storage, &template, unlinked);
    for target in targets {
        assert_eq!(uses(target), Ok(vec![]));
    }
    close(storage);
}

/// A template item linking `arrangement`, in section `n`.
fn linking(n: u32, arrangement: ArrangementId) -> MassSections<TemplateItem> {
    let mut sections = simple(n);
    let kind = TemplateItemKind::Song { arrangement };
    let item =
        TemplateItem::new(item_id(n + 2), "Fixed", Requirement::Required, kind).expect("item");
    sections.add_item(section_id(n), 1, item).expect("add");
    sections
}

fn missing(n: u32) -> StorageError {
    StorageError::MissingReference {
        kind: RecordKind::Arrangement,
        id: EntityId::parse(&uuid(n)).expect("id"),
    }
}

/// Removes an Arrangement's row behind storage's back.
fn lose(dir: &TempDir, id: ArrangementId) {
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    let removed = conn
        .execute(
            "DELETE FROM arrangement WHERE id = ?1",
            params![id.to_string()],
        )
        .expect("delete");
    assert_eq!(removed, 1);
}

#[test]
fn a_new_link_to_an_arrangement_that_does_not_exist_is_refused_and_writes_nothing() {
    let dir = TempDir::new("no-arrangement");
    let storage = open(&dir);
    let gone: ArrangementId = uuid(700).parse().expect("id");
    let sunday = create(&storage, "Sunday", 10);
    let before = dir.counts();

    let new = MassTemplateDraft::new("New", "English", linking(30, gone));
    assert_eq!(
        bounded(storage.create_mass_template(new)),
        Err(missing(700))
    );
    let mut linked = content(&sunday);
    linked.sections = linking(10, gone);
    assert_eq!(
        bounded(storage.save_mass_template(
            sunday.template.id(),
            linked,
            session(1),
            sunday.template.revision()
        )),
        Err(missing(700))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_link_already_current_may_stay_but_its_copy_or_restore_is_refused_once_the_arrangement_is_gone()
{
    let dir = TempDir::new("lost-arrangement");
    let storage = open(&dir);
    let linked = arrangement(&storage);
    let new = MassTemplateDraft::new("Sunday", "English", linking(10, linked.id));
    let created = bounded(storage.create_mass_template(new)).expect("create");
    close(storage);
    lose(&dir, linked.id);

    let storage = open(&dir);
    let id = created.template.id();
    let gone = StorageError::MissingReference {
        kind: RecordKind::Arrangement,
        id: EntityId::parse(&linked.id.to_string()).expect("id"),
    };
    assert_eq!(bounded(storage.mass_template(id)), Ok(created.clone()));
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.damaged, vec![]);

    // The link is current, so it may stay.
    let renamed_record = save(&storage, &created, renamed(&created, "Lord's Day"));

    // A copy of the template is a new link.
    let mut library = MassTemplates::hydrate(
        vec![HydrateTemplate::from(&renamed_record.template)],
        Vec::new(),
    )
    .expect("hydrate");
    let mut next = 800;
    let copy = library
        .duplicate(
            id,
            uuid(801).parse().expect("id"),
            uuid(802).parse().expect("id"),
            "Copy",
            "English",
            || {
                next += 10;
                EntityId::parse(&uuid(next)).expect("id")
            },
        )
        .expect("duplicate");
    let mut draft = MassTemplateDraft::new("Copy", "English", copy.sections().clone());
    draft.details = copy.details().clone();
    let before = dir.counts();
    assert_eq!(
        bounded(storage.create_mass_template(draft)),
        Err(gone.clone())
    );
    assert_eq!(dir.counts(), before);

    // Once unlinked, restoring the old state would link it anew.
    let mut unlinked = content(&renamed_record);
    unlinked.sections.remove_item(item_id(12)).expect("remove");
    let latest = save(&storage, &renamed_record, unlinked);
    let before = dir.counts();
    assert_eq!(
        bounded(storage.restore_mass_template_revision(
            created.template.revision(),
            latest.template.revision()
        )),
        Err(gone)
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_save_stamps_the_template_with_the_time_of_its_newest_revision() {
    let dir = TempDir::new("edited-at");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    // Stored times have millisecond precision.
    thread::sleep(Duration::from_millis(5));
    let saved = save(&storage, &created, renamed(&created, "Lord's Day"));
    let history = bounded(storage.mass_template_history(created.template.id())).expect("history");
    assert_eq!(
        history.last().and_then(|entry| entry.created_at),
        Some(saved.edited_at)
    );
    assert_eq!(saved.created_at, created.created_at);
    assert_ne!(saved.edited_at, saved.created_at);
    close(storage);
}

#[test]
fn a_damaged_template_was_last_edited_when_its_current_revision_was_saved() {
    let dir = TempDir::new("damaged-time");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let saved = save(&storage, &created, renamed(&created, "Lord's Day"));
    close(storage);
    // The clock was once set ahead.
    tamper(
        &dir,
        "UPDATE mass_template_revision SET created_at = '2999-01-01T00:00:00.000Z' WHERE id = ?1",
        created.template.revision().to_string(),
    );
    rewrite(&dir, saved.template.revision(), |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });

    let storage = open(&dir);
    let list = bounded(storage.mass_templates()).expect("list");
    assert_eq!(list.damaged[0].edited_at, Some(saved.edited_at));
    close(storage);
}

#[test]
fn restoring_the_current_content_still_writes_a_revision_as_themes_do() {
    let dir = TempDir::new("restore-same");
    let storage = open(&dir);
    let created = create(&storage, "Sunday", 10);
    let revision = created.template.revision();
    let restored =
        bounded(storage.restore_mass_template_revision(revision, revision)).expect("restore");
    assert_eq!(content(&restored), content(&created));
    assert_eq!(dir.counts(), (1, 2));
    close(storage);
}

#[test]
fn an_archived_template_keeps_its_name() {
    let dir = TempDir::new("archived-name");
    let storage = open(&dir);
    let sunday = create(&storage, "Sunday", 10);
    bounded(storage.archive_mass_template(sunday.template.id())).expect("archive");
    assert_eq!(
        bounded(storage.create_mass_template(draft("sunday", "English", 20))),
        Err(refused(MassTemplateError::DuplicateName))
    );
    close(storage);
}

#[test]
fn a_language_with_only_an_archived_template_gives_the_next_one_no_fallback_role() {
    let dir = TempDir::new("archived-language");
    let storage = open(&dir);
    let sunday = create(&storage, "Sunday", 10);
    bounded(storage.archive_mass_template(sunday.template.id())).expect("archive");
    let weekday = create(&storage, "Weekday", 20);
    assert!(!weekday.template.is_fallback());
    assert_eq!(fallbacks(&storage), vec![]);
    close(storage);
}

#[test]
fn an_archived_arrangement_a_template_links_cannot_be_deleted_even_when_the_template_is_damaged() {
    let dir = TempDir::new("blocked");
    let storage = open(&dir);
    let linked = arrangement(&storage);
    let new = MassTemplateDraft::new("Sunday", "English", linking(10, linked.id));
    let created = bounded(storage.create_mass_template(new)).expect("create");
    bounded(storage.archive_arrangement(linked.id)).expect("archive");
    let blocked = |storage: &Storage| {
        let facts =
            bounded(storage.deletion_facts(RecordRef::Arrangement(linked.id))).expect("facts");
        assert_eq!(
            bounded(storage.delete_arrangement(linked.id, facts.head)),
            Err(StorageError::DeletionBlocked {
                references: vec![DurableReference::Other {
                    kind: "Mass template",
                    id: EntityId::parse(&created.template.id().to_string()).expect("id"),
                }],
                children: Vec::new(),
            })
        );
    };
    blocked(&storage);
    close(storage);
    rewrite(&dir, created.template.revision(), |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });

    let storage = open(&dir);
    assert!(bounded(storage.mass_template(created.template.id())).is_err());
    blocked(&storage);
    close(storage);
}

#[test]
fn a_title_that_spells_a_link_or_identity_pair_is_only_a_title() {
    let dir = TempDir::new("spelled");
    let storage = open(&dir);
    let linked = arrangement(&storage);
    let title = format!("\"arrangement\":\"{}\" \"id\":\"{}\"", linked.id, uuid(31));
    let mut sections = simple(10);
    let item = TemplateItem::new(
        item_id(12),
        &title,
        Requirement::Always,
        TemplateItemKind::Hold,
    )
    .expect("item");
    sections.add_item(section_id(10), 1, item).expect("add");
    let new = MassTemplateDraft::new("Sunday", "English", sections);
    bounded(storage.create_mass_template(new)).expect("create");

    let facts = bounded(storage.deletion_facts(RecordRef::Arrangement(linked.id))).expect("facts");
    assert_eq!(facts.references, vec![]);
    // Item 31 is free although the title names it.
    create(&storage, "Weekday", 30);
    close(storage);
}

#[test]
fn awkward_names_the_library_accepts_survive_a_round_trip_and_a_reopen() {
    let dir = TempDir::new("awkward");
    let storage = open(&dir);
    let text = "Señor \"Niño\" \\ \u{0}\u{1}\u{7f}\u{2028}\t\nend";
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(10), text)]).expect("sections");
    let kind = TemplateItemKind::SongSlot {
        moment: text.to_owned(),
    };
    let item = TemplateItem::new(item_id(11), text, Requirement::Required, kind).expect("item");
    sections.add_item(section_id(10), 0, item).expect("add");
    let mut new = MassTemplateDraft::new(text, "English", sections);
    new.details.purpose = Some(text.to_owned());
    let created = bounded(storage.create_mass_template(new)).expect("create");
    assert_eq!(created.template.name(), text);
    close(storage);

    let storage = open(&dir);
    assert_eq!(
        bounded(storage.mass_template(created.template.id())),
        Ok(created)
    );
    close(storage);
}
