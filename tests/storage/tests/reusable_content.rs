//! T3.15b storage acceptance tests for Responses & Prayers and General
//! Presentations. Every await runs under a 10 s bound. Databases live in unique
//! temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    EntityId, ExchangeId, GeneralPresentationId, HistorySessionId, ManagedAssetId, MassItemId,
    MassSectionId, PresentationSlideId, ResponseEntryId, RevisionId, Timestamp,
};
use domain::mass_planning::{
    CelebrationDetails, EntryRevisions, Evaluation, HeaderChoice, Inclusion, ItemContent,
    LinkedEntry, MassTemplateDraft, Outcome, PlanDetails, PlanItem, PlanItemParts, Reason,
    Requirement, Schedule, TemplateItem, TemplateItemKind, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationSlide, Prompt, PromptSpeaker,
    ReferenceKind, Response, ResponseContent, ResponseSpeaker, ReusableContentError, SlideContent,
};
use domain::revisions::RevisionKind;
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    AssetUpload, CelebrationRecord, EntryLinked, EntryUses, GeneralPresentationContent,
    GeneralPresentationRecord, MassPlanContent, MassPlanRecord, MassTemplateContent,
    MassTemplateRecord, NewTheme, RecordKind, ResponseEntryContent, ResponseEntryRecord,
    ShutdownOutcome, Storage, StorageConfig, StorageError,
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
            "ordo-reusable-tests-{tag}-{}-{}-{nanos}",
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

    /// Every entry, revision and image row, to show that nothing was written.
    fn counts(&self) -> [i64; 5] {
        [
            "response_entry",
            "response_entry_revision",
            "general_presentation",
            "general_presentation_revision",
            "general_presentation_revision_image",
        ]
        .map(|table| self.rows(table))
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

/// The bytes that make the identity `uuid(n)`.
fn id_bytes(n: u32) -> [u8; 16] {
    let hex = uuid(n).replace('-', "");
    std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
}

fn session(n: u32) -> HistorySessionId {
    uuid(n).parse().expect("id")
}

fn exchange_id(n: u32) -> ExchangeId {
    uuid(n).parse().expect("id")
}

fn slide_id(n: u32) -> PresentationSlideId {
    uuid(n).parse().expect("id")
}

fn section_id(n: u32) -> MassSectionId {
    uuid(n).parse().expect("id")
}

fn item_id(n: u32) -> MassItemId {
    uuid(n).parse().expect("id")
}

fn response(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Own("Greeting".to_owned()),
        exchanges: vec![
            Exchange {
                id: exchange_id(1),
                prompt: Some(Prompt {
                    speaker: PromptSpeaker::Priest,
                    text: "The Lord be with you.".into(),
                }),
                response: Response {
                    speaker: ResponseSpeaker::All,
                    text: text.to_owned(),
                },
            },
            Exchange {
                id: exchange_id(2),
                prompt: None,
                response: Response {
                    speaker: ResponseSpeaker::Choir,
                    text: "Amen.\n\nAmen.".to_owned(),
                },
            },
        ],
    }
}

fn prayer(name: &str) -> ResponseEntryContent {
    ResponseEntryContent {
        name: name.to_owned(),
        content: response("And with your spirit."),
    }
}

fn text_slide(n: u32, body: &str) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: Some("Notices".to_owned()),
            body: body.to_owned(),
            footer: None,
        },
    }
}

fn image_slide(n: u32, image: Option<ManagedAssetId>) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: Some(12),
        content: SlideContent::Image {
            image,
            header: None,
            caption: Some("Fiesta".to_owned()),
            description: Some("The church".to_owned()),
        },
    }
}

fn notices(name: &str, slides: Vec<PresentationSlide>) -> GeneralPresentationContent {
    GeneralPresentationContent {
        name: name.to_owned(),
        content: PresentationContent {
            purpose: Some("Before Mass".to_owned()),
            slides,
            ..PresentationContent::default()
        },
    }
}

fn create_prayer(storage: &Storage, name: &str) -> ResponseEntryRecord {
    bounded(storage.create_response_entry(prayer(name))).expect("create")
}

fn create_notices(
    storage: &Storage,
    name: &str,
    slides: Vec<PresentationSlide>,
) -> GeneralPresentationRecord {
    bounded(storage.create_general_presentation(notices(name, slides))).expect("create")
}

/// A stored image, made as a Theme makes its picture.
fn image(storage: &Storage, name: &str) -> ManagedAssetId {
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

/// Removes an image's row and every reference to it behind storage's back.
fn lose_image(dir: &TempDir, id: ManagedAssetId) {
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    for sql in [
        "DELETE FROM general_presentation_revision_image WHERE asset_id = ?1",
        "DELETE FROM managed_asset WHERE id = ?1",
    ] {
        conn.execute(sql, params![id.to_string()]).expect("delete");
    }
}

/// The images the rows of one revision name.
fn image_rows(dir: &TempDir, revision: RevisionId) -> Vec<String> {
    let conn = dir.db();
    let mut statement = conn
        .prepare(
            "SELECT asset_id FROM general_presentation_revision_image \
             WHERE revision_id = ?1 ORDER BY asset_id",
        )
        .expect("prepare");
    statement
        .query_map(params![revision.to_string()], |row| row.get(0))
        .expect("query")
        .map(|row| row.expect("row"))
        .collect()
}

fn sorted(ids: &[ManagedAssetId]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    ids.sort();
    ids
}

fn stored_text(dir: &TempDir, table: &str, revision: RevisionId) -> String {
    dir.db()
        .query_row(
            &format!("SELECT content FROM {table} WHERE id = ?1"),
            params![revision.to_string()],
            |row| row.get(0),
        )
        .expect("content")
}

/// Rewrites one revision's stored text, keeping its hash true so that only the
/// content check can refuse it.
fn rewrite(dir: &TempDir, table: &str, revision: RevisionId, change: impl Fn(&str) -> String) {
    let text = stored_text(dir, table, revision);
    let changed = change(&text);
    assert_ne!(changed, text, "the change must alter the document");
    let hash: String = Sha256::digest(changed.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    dir.db()
        .execute(
            &format!("UPDATE {table} SET content = ?2, content_sha256 = ?3 WHERE id = ?1"),
            params![revision.to_string(), changed, hash],
        )
        .expect("rewrite");
}

/// Damages one revision's text without touching its hash.
fn damage(dir: &TempDir, table: &str, revision: RevisionId) {
    let changed = dir
        .db()
        .execute(
            &format!("UPDATE {table} SET content = content || ' ' WHERE id = ?1"),
            params![revision.to_string()],
        )
        .expect("damage");
    assert_eq!(changed, 1);
}

fn linked_item(n: u32, kind: TemplateItemKind) -> TemplateItem {
    // A prayer is always included; a presentation never is by rule.
    let requirement = match kind {
        TemplateItemKind::ResponsePrayer { .. } => Requirement::Always,
        _ => Requirement::Optional,
    };
    TemplateItem::new(item_id(n), "Linked", requirement, kind).expect("item")
}

fn prayer_link(entry: ResponseEntryId) -> TemplateItemKind {
    TemplateItemKind::ResponsePrayer { entry }
}

fn notices_link(entry: GeneralPresentationId) -> TemplateItemKind {
    TemplateItemKind::GeneralPresentation { entry }
}

/// One section, `n`, holding one item of `kind`.
fn template_sections(n: u32, kind: TemplateItemKind) -> MassSections<TemplateItem> {
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(n), "Gathering")]).expect("sections");
    sections
        .add_item(section_id(n), 0, linked_item(n + 1, kind))
        .expect("item");
    sections
}

/// The binding a plan item of `kind` needs: the entry's current revision, or
/// any revision when the entry cannot be read.
fn bindings(storage: &Storage, kind: &TemplateItemKind) -> EntryRevisions {
    let any = || uuid(998).parse::<RevisionId>().expect("id");
    let (entry, revision) = match *kind {
        TemplateItemKind::ResponsePrayer { entry } => (
            LinkedEntry::Response(entry),
            bounded(storage.response_entry(entry))
                .map_or_else(|_| any(), |record| record.entry.revision()),
        ),
        TemplateItemKind::GeneralPresentation { entry } => (
            LinkedEntry::Presentation(entry),
            bounded(storage.general_presentation(entry))
                .map_or_else(|_| any(), |record| record.entry.revision()),
        ),
        _ => return EntryRevisions::new(),
    };
    [(entry, revision)].into()
}

fn plan_content(storage: &Storage, n: u32, kind: TemplateItemKind) -> MassPlanContent {
    let bindings = bindings(storage, &kind);
    let inclusion = Inclusion::new(Evaluation {
        outcome: Outcome::Included,
        reason: Reason::Unconditional,
    });
    let linked = linked_item(n + 1, kind);
    let item = PlanItem::restore(PlanItemParts {
        id: linked.id(),
        title: linked.title().into(),
        own_title: false,
        requirement: linked.requirement().clone(),
        inclusion,
        theme: None,
        needs_review: false,
        content: ItemContent::from(linked.kind()),
    })
    .expect("plan item");
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(n), "Gathering")]).expect("sections");
    sections.add_item(section_id(n), 0, item).expect("add");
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

fn celebrate(storage: &Storage) -> CelebrationRecord {
    let date = CivilDate::parse("2026-12-25").expect("date");
    bounded(storage.create_celebration(CelebrationDetails::new(date, "Christmas")))
        .expect("celebration")
}

fn template(storage: &Storage, name: &str, n: u32, kind: TemplateItemKind) -> MassTemplateRecord {
    let draft = MassTemplateDraft::new(name, "English", template_sections(n, kind));
    bounded(storage.create_mass_template(draft)).expect("template")
}

fn save_template(
    storage: &Storage,
    from: &MassTemplateRecord,
    n: u32,
    kind: TemplateItemKind,
) -> Result<MassTemplateRecord, StorageError> {
    let mut content = MassTemplateContent::from(&from.template);
    content.sections = template_sections(n, kind);
    let base = from.template.revision();
    bounded(storage.save_mass_template(from.template.id(), content, session(900), base))
}

fn plan(
    storage: &Storage,
    celebration: &CelebrationRecord,
    n: u32,
    kind: TemplateItemKind,
) -> MassPlanRecord {
    let id = celebration.celebration.id();
    bounded(storage.create_mass_plan(id, plan_content(storage, n, kind))).expect("plan")
}

fn save_plan(
    storage: &Storage,
    from: &MassPlanRecord,
    n: u32,
    kind: TemplateItemKind,
) -> Result<MassPlanRecord, StorageError> {
    let base = from.plan.revision();
    let content = plan_content(storage, n, kind);
    bounded(storage.save_mass_plan(from.plan.id(), content, session(900), base))
}

fn missing(kind: RecordKind, id: impl ToString) -> StorageError {
    StorageError::MissingReference {
        kind,
        id: EntityId::parse(&id.to_string()).expect("id"),
    }
}

fn archived(kind: RecordKind) -> StorageError {
    StorageError::Archived { kind }
}

fn referenced(kinds: &[ReferenceKind]) -> StorageError {
    StorageError::ReusableContentRefused(ReusableContentError::Referenced(kinds.to_vec()))
}

#[test]
fn a_fresh_parish_has_no_entry() {
    let dir = TempDir::new("fresh");
    let storage = open(&dir);
    let prayers = bounded(storage.response_entries()).expect("list");
    assert_eq!((prayers.entries, prayers.damaged), (vec![], vec![]));
    let slides = bounded(storage.general_presentations()).expect("list");
    assert_eq!((slides.entries, slides.damaged), (vec![], vec![]));
    close(storage);
}

#[test]
fn a_response_survives_a_reopen_as_the_pinned_document() {
    let dir = TempDir::new("response-round-trip");
    let storage = open(&dir);
    let created = create_prayer(&storage, "  Greeting  ");
    assert_eq!(created.entry.name(), "Greeting");
    assert_eq!(created.entry.content(), &response("And with your spirit."));
    assert_eq!(created.created_at, created.edited_at);
    assert_eq!(created.archived_at, None);
    let pinned = concat!(
        r#"{"schema_version":1,"name":"Greeting","role":"greeting","language":"English","#,
        r#""header":{"own":"Greeting"},"exchanges":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000001","#,
        r#""prompt":{"speaker":"priest","text":"The Lord be with you."},"#,
        r#""response":{"speaker":"all","text":"And with your spirit."}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000002","prompt":null,"#,
        r#""response":{"speaker":"choir","text":"Amen.\n\nAmen."}}]}"#,
    );
    let revision = created.entry.revision();
    assert_eq!(
        stored_text(&dir, "response_entry_revision", revision),
        pinned
    );
    close(storage);

    let storage = open(&dir);
    let id = created.entry.id();
    assert_eq!(bounded(storage.response_entry(id)), Ok(created.clone()));
    let list = bounded(storage.response_entries()).expect("list");
    assert_eq!(list.entries, vec![created]);
    let (owner, stored) = bounded(storage.response_entry_revision(revision)).expect("revision");
    assert_eq!(owner, id);
    assert_eq!(stored.content.content, response("And with your spirit."));
    close(storage);
}

#[test]
fn a_presentation_survives_a_reopen_as_the_pinned_document() {
    let dir = TempDir::new("presentation-round-trip");
    let storage = open(&dir);
    let asset = image(&storage, "Fiesta");
    let slides = vec![
        text_slide(1, "Welcome"),
        image_slide(2, Some(asset)),
        image_slide(3, None),
    ];
    let created = create_notices(&storage, "Notices", slides.clone());
    assert_eq!(created.entry.content().slides, slides);
    let pinned = concat!(
        r#"{"schema_version":1,"name":"Notices","purpose":"Before Mass","#,
        r#""auto_play_seconds":8,"slides":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000001","auto_play_seconds":null,"#,
        r#""content":{"text":{"header":"Notices","body":"Welcome","footer":null}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000002","auto_play_seconds":12,"#,
        r#""content":{"image":{"asset":"ASSET","header":null,"caption":"Fiesta","#,
        r#""description":"The church"}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000003","auto_play_seconds":12,"#,
        r#""content":{"image":{"asset":null,"header":null,"caption":"Fiesta","#,
        r#""description":"The church"}}}]}"#,
    )
    .replace("ASSET", &asset.to_string());
    let table = "general_presentation_revision";
    assert_eq!(stored_text(&dir, table, created.entry.revision()), pinned);
    close(storage);

    let storage = open(&dir);
    let list = bounded(storage.general_presentations()).expect("list");
    assert_eq!(list.entries, vec![created]);
    close(storage);
}

#[test]
fn a_save_and_a_rename_add_edit_revisions_and_unchanged_content_adds_none() {
    let dir = TempDir::new("save");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let id = created.entry.id();
    let first = created.entry.revision();

    let same = bounded(storage.save_response_entry(
        id,
        response("And with your spirit."),
        session(1),
        first,
    ));
    assert_eq!(same, Ok(created.clone()));
    let same =
        bounded(storage.rename_response_entry(id, " Greeting ".to_owned(), session(1), first));
    assert_eq!(same, Ok(created));

    let saved = bounded(storage.save_response_entry(id, response("Amen."), session(1), first))
        .expect("save");
    assert_eq!(saved.entry.content(), &response("Amen."));
    assert_eq!(saved.entry.name(), "Greeting");
    let second = saved.entry.revision();
    let renamed =
        bounded(storage.rename_response_entry(id, "Welcome".to_owned(), session(2), second))
            .expect("rename");
    assert_eq!(renamed.entry.name(), "Welcome");
    assert_eq!(renamed.entry.content(), &response("Amen."));

    let history = bounded(storage.response_entry_history(id)).expect("history");
    let steps: Vec<_> = history
        .iter()
        .map(|entry| {
            let revision = entry.revision.as_ref().expect("readable");
            (revision.kind, revision.parent, revision.session)
        })
        .collect();
    assert_eq!(
        steps,
        vec![
            (RevisionKind::Creation, None, None),
            (RevisionKind::Edit, Some(first), Some(session(1))),
            (RevisionKind::Edit, Some(second), Some(session(2))),
        ]
    );

    let slides = create_notices(&storage, "Notices", vec![text_slide(1, "One")]);
    let (id, base) = (slides.entry.id(), slides.entry.revision());
    let content = notices("", vec![text_slide(1, "One")]).content;
    let same = bounded(storage.save_general_presentation(id, content, session(3), base));
    assert_eq!(same, Ok(slides));
    let content = notices("", vec![text_slide(1, "Two")]).content;
    let saved =
        bounded(storage.save_general_presentation(id, content, session(3), base)).expect("save");
    let base = saved.entry.revision();
    let renamed =
        bounded(storage.rename_general_presentation(id, "Fiesta".to_owned(), session(3), base))
            .expect("rename");
    assert_eq!(renamed.entry.name(), "Fiesta");
    let history = bounded(storage.general_presentation_history(id)).expect("history");
    assert_eq!(history.len(), 3);
    close(storage);
}

#[test]
fn a_write_from_a_stale_revision_conflicts_and_a_restore_always_writes() {
    let dir = TempDir::new("stale");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let id = created.entry.id();
    let first = created.entry.revision();
    let saved = bounded(storage.save_response_entry(id, response("Amen."), session(1), first))
        .expect("save");
    let latest = saved.entry.revision();
    let before = dir.counts();
    let conflict = Err(StorageError::StaleRevision {
        entity_latest: latest,
    });

    let save = storage.save_response_entry(id, response("No."), session(2), first);
    assert_eq!(bounded(save), conflict);
    let rename = storage.rename_response_entry(id, "Other".to_owned(), session(2), first);
    assert_eq!(bounded(rename), conflict);
    let restore = storage.restore_response_entry_revision(first, first);
    assert_eq!(bounded(restore), conflict);
    assert_eq!(dir.counts(), before);

    // Restoring what is already current still writes a revision.
    let restored =
        bounded(storage.restore_response_entry_revision(latest, latest)).expect("restore");
    assert_eq!(restored.entry.content(), saved.entry.content());
    let history = bounded(storage.response_entry_history(id)).expect("history");
    let last = history.last().expect("head").revision.as_ref().expect("ok");
    assert_eq!(last.kind, RevisionKind::Restoration);
    assert_eq!(last.restored_from, Some(latest));
    assert_eq!(history.len(), 3);
    close(storage);
}

#[test]
fn what_the_rules_refuse_is_refused_and_writes_nothing() {
    let dir = TempDir::new("rules");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let (id, base) = (created.entry.id(), created.entry.revision());
    let before = dir.counts();
    let refused = |error| Err(StorageError::ReusableContentRefused(error));

    let blank = storage.create_response_entry(prayer("  "));
    assert_eq!(bounded(blank), refused(ReusableContentError::BlankName));
    let blank = storage.rename_response_entry(id, " ".to_owned(), session(1), base);
    assert_eq!(bounded(blank), refused(ReusableContentError::BlankName));
    let mut twice = response("Amen.");
    twice.exchanges[1].id = exchange_id(1);
    let twice = storage.save_response_entry(id, twice, session(1), base);
    assert_eq!(
        bounded(twice),
        refused(ReusableContentError::DuplicateExchange(exchange_id(1)))
    );
    let mut instant = notices("Notices", Vec::new());
    instant.content.auto_play_seconds = 0;
    assert_eq!(
        bounded(storage.create_general_presentation(instant)),
        Err(StorageError::ReusableContentRefused(
            ReusableContentError::ZeroAutoPlay
        ))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn an_archived_entry_refuses_save_rename_and_restore_until_it_returns() {
    let dir = TempDir::new("archive");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let (id, base) = (created.entry.id(), created.entry.revision());
    let kind = RecordKind::ResponseEntry;

    assert_eq!(
        bounded(storage.delete_response_entry(id)),
        Err(StorageError::NotArchived { kind })
    );
    assert_eq!(
        bounded(storage.unarchive_response_entry(id)),
        Err(StorageError::NotArchived { kind })
    );
    bounded(storage.archive_response_entry(id)).expect("archive");
    assert_eq!(
        bounded(storage.archive_response_entry(id)),
        Err(StorageError::AlreadyArchived { kind })
    );
    let before = dir.counts();
    let save = storage.save_response_entry(id, response("Amen."), session(1), base);
    assert_eq!(bounded(save), Err(archived(kind)));
    let rename = storage.rename_response_entry(id, "Other".to_owned(), session(1), base);
    assert_eq!(bounded(rename), Err(archived(kind)));
    let restore = storage.restore_response_entry_revision(base, base);
    assert_eq!(bounded(restore), Err(archived(kind)));
    assert_eq!(dir.counts(), before);

    let list = bounded(storage.response_entries()).expect("list");
    assert!(list.entries[0].archived_at.is_some());
    assert!(list.entries[0].entry.archive_state().is_archived());
    bounded(storage.unarchive_response_entry(id)).expect("unarchive");
    assert_eq!(bounded(storage.response_entry(id)), Ok(created));
    close(storage);
}

#[test]
fn a_missing_entry_and_a_revision_of_the_other_kind_are_not_found() {
    let dir = TempDir::new("not-found");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let id: ResponseEntryId = uuid(500).parse().expect("id");
    let not_found = StorageError::NotFound {
        kind: RecordKind::ResponseEntry,
        id: id.entity(),
    };
    assert_eq!(bounded(storage.response_entry(id)), Err(not_found.clone()));
    assert_eq!(
        bounded(storage.delete_response_entry(id)),
        Err(not_found.clone())
    );
    assert_eq!(bounded(storage.response_entry_uses(id)), Err(not_found));
    let other = created.entry.revision();
    assert_eq!(
        bounded(storage.restore_general_presentation_revision(other, other)),
        Err(StorageError::NotFound {
            kind: RecordKind::Revision,
            id: other.entity(),
        })
    );
    close(storage);
}

#[test]
fn uses_count_each_plan_and_template_that_links_an_entry_now() {
    let dir = TempDir::new("uses");
    let storage = open(&dir);
    let prayer = create_prayer(&storage, "Greeting").entry.id();
    let other = create_prayer(&storage, "Other").entry.id();
    let slides = create_notices(&storage, "Notices", Vec::new()).entry.id();
    let celebration = celebrate(&storage);
    let first = plan(&storage, &celebration, 10, prayer_link(prayer));
    plan(&storage, &celebration, 20, prayer_link(prayer));
    let sunday = template(&storage, "Sunday", 30, prayer_link(prayer));
    template(&storage, "Feast", 40, notices_link(slides));
    let uses = |mass_plans, mass_templates| {
        Ok(EntryUses {
            mass_plans,
            mass_templates,
        })
    };

    assert_eq!(bounded(storage.response_entry_uses(prayer)), uses(2, 1));
    assert_eq!(
        bounded(storage.general_presentation_uses(slides)),
        uses(0, 1)
    );
    assert_eq!(bounded(storage.response_entry_uses(other)), uses(0, 0));

    save_plan(&storage, &first, 10, prayer_link(other)).expect("save");
    save_template(&storage, &sunday, 30, prayer_link(other)).expect("save");
    assert_eq!(bounded(storage.response_entry_uses(prayer)), uses(1, 0));
    assert_eq!(bounded(storage.response_entry_uses(other)), uses(1, 1));
    close(storage);
}

#[test]
fn a_new_link_to_an_entry_that_does_not_exist_is_refused_and_writes_nothing() {
    let dir = TempDir::new("no-entry");
    let storage = open(&dir);
    let gone: ResponseEntryId = uuid(701).parse().expect("id");
    let lost: GeneralPresentationId = uuid(702).parse().expect("id");
    let kept = create_prayer(&storage, "Greeting").entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, prayer_link(kept));
    let sunday = template(&storage, "Sunday", 20, prayer_link(kept));
    let revisions = || {
        (
            dir.rows("mass_plan_revision"),
            dir.rows("mass_template_revision"),
        )
    };
    let before = revisions();

    for (link, error) in [
        (prayer_link(gone), missing(RecordKind::ResponseEntry, gone)),
        (
            notices_link(lost),
            missing(RecordKind::GeneralPresentation, lost),
        ),
    ] {
        let id = celebration.celebration.id();
        let new_plan = storage.create_mass_plan(id, plan_content(&storage, 30, link.clone()));
        assert_eq!(bounded(new_plan), Err(error.clone()));
        let draft = MassTemplateDraft::new("New", "English", template_sections(40, link.clone()));
        let new_template = storage.create_mass_template(draft);
        assert_eq!(bounded(new_template), Err(error.clone()));
        assert_eq!(
            save_plan(&storage, &planned, 10, link.clone()),
            Err(error.clone())
        );
        assert_eq!(save_template(&storage, &sunday, 20, link), Err(error));
    }
    assert_eq!(revisions(), before);
    close(storage);
}

#[test]
fn a_link_already_current_may_stay_but_restoring_it_anew_is_refused() {
    let dir = TempDir::new("held-link");
    let storage = open(&dir);
    let gone = create_prayer(&storage, "Gone").entry.id();
    let kept = create_prayer(&storage, "Kept").entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, prayer_link(gone));
    let sunday = template(&storage, "Sunday", 20, prayer_link(gone));
    close(storage);
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    conn.execute(
        "DELETE FROM response_entry WHERE id = ?1",
        params![gone.to_string()],
    )
    .expect("delete");
    drop(conn);

    let storage = open(&dir);
    let mut noted = plan_content(&storage, 10, prayer_link(gone));
    noted.bindings = planned.plan.bindings().clone();
    noted.details.notes = Some("Same link".to_owned());
    let base = planned.plan.revision();
    let held = bounded(storage.save_mass_plan(planned.plan.id(), noted, session(1), base))
        .expect("held link");
    let mut renamed = MassTemplateContent::from(&sunday.template);
    renamed.name = "Renamed".to_owned();
    let base = sunday.template.revision();
    let held_template =
        bounded(storage.save_mass_template(sunday.template.id(), renamed, session(1), base))
            .expect("held link");

    let replaced = save_plan(&storage, &held, 10, prayer_link(kept)).expect("replace");
    let replaced_template =
        save_template(&storage, &held_template, 20, prayer_link(kept)).expect("replace");
    let error = missing(RecordKind::ResponseEntry, gone);
    let restore =
        storage.restore_mass_plan_revision(planned.plan.revision(), replaced.plan.revision());
    assert_eq!(bounded(restore), Err(error.clone()));
    let restore = storage.restore_mass_template_revision(
        sunday.template.revision(),
        replaced_template.template.revision(),
    );
    assert_eq!(bounded(restore), Err(error));
    close(storage);
}

#[test]
fn an_entry_only_an_old_plan_revision_links_cannot_be_deleted() {
    let dir = TempDir::new("old-plan");
    let storage = open(&dir);
    let old = create_prayer(&storage, "Old").entry.id();
    let new = create_prayer(&storage, "New").entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, prayer_link(old));
    save_plan(&storage, &planned, 10, prayer_link(new)).expect("save");
    bounded(storage.archive_response_entry(old)).expect("archive");
    let before = dir.counts();

    assert_eq!(
        bounded(storage.delete_response_entry(old)),
        Err(referenced(&[ReferenceKind::MassPlan]))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn what_links_a_response_in_any_revision_is_named_before_it_is_deleted() {
    let dir = TempDir::new("references");
    let storage = open(&dir);
    let old = create_prayer(&storage, "Old").entry.id();
    let new = create_prayer(&storage, "New").entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, prayer_link(old));
    save_plan(&storage, &planned, 10, prayer_link(new)).expect("save");

    assert_eq!(
        bounded(storage.response_entry_references(old)),
        Ok(vec![ReferenceKind::MassPlan])
    );
    let unlinked = create_prayer(&storage, "Unlinked").entry.id();
    assert_eq!(
        bounded(storage.response_entry_references(unlinked)),
        Ok(Vec::new())
    );
    let linked = |mass_plans, ever| EntryLinked {
        now: EntryUses {
            mass_plans,
            mass_templates: 0,
        },
        ever,
    };
    assert_eq!(
        bounded(storage.response_entries_linked(vec![old, new, unlinked])),
        Ok(vec![linked(0, true), linked(1, true), linked(0, false)])
    );
    close(storage);
}

#[test]
fn a_presentation_linked_only_by_an_old_plan_revision_is_named_as_referenced() {
    let dir = TempDir::new("presentation-references");
    let storage = open(&dir);
    let old = create_notices(&storage, "Old", vec![text_slide(1, "Welcome")])
        .entry
        .id();
    let new = create_notices(&storage, "New", vec![text_slide(2, "Welcome")])
        .entry
        .id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, notices_link(old));
    save_plan(&storage, &planned, 10, notices_link(new)).expect("save");

    assert_eq!(
        bounded(storage.general_presentation_references(old)),
        Ok(vec![ReferenceKind::MassPlan])
    );
    assert_eq!(
        bounded(storage.general_presentation_references(new)),
        Ok(vec![ReferenceKind::MassPlan])
    );
    close(storage);
}

#[test]
fn presentations_say_in_their_order_whether_they_are_or_ever_were_linked() {
    let dir = TempDir::new("presentations-linked");
    let storage = open(&dir);
    let old = create_notices(&storage, "Old", vec![text_slide(1, "Welcome")])
        .entry
        .id();
    let new = create_notices(&storage, "New", vec![text_slide(2, "Welcome")])
        .entry
        .id();
    let unlinked = create_notices(&storage, "Unlinked", Vec::new()).entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, notices_link(old));
    save_plan(&storage, &planned, 10, notices_link(new)).expect("save");

    let linked = |mass_plans, ever| EntryLinked {
        now: EntryUses {
            mass_plans,
            mass_templates: 0,
        },
        ever,
    };
    assert_eq!(
        bounded(storage.general_presentations_linked(vec![old, new, unlinked])),
        Ok(vec![linked(0, true), linked(1, true), linked(0, false)])
    );
    close(storage);
}

#[test]
fn a_link_in_a_revision_that_no_longer_decodes_still_blocks_deletion() {
    let dir = TempDir::new("damaged-link");
    let storage = open(&dir);
    let prayer = create_prayer(&storage, "Greeting").entry.id();
    let slides = create_notices(&storage, "Notices", Vec::new()).entry.id();
    let celebration = celebrate(&storage);
    let planned = plan(&storage, &celebration, 10, prayer_link(prayer));
    let sunday = template(&storage, "Sunday", 20, notices_link(slides));
    bounded(storage.archive_response_entry(prayer)).expect("archive");
    bounded(storage.archive_general_presentation(slides)).expect("archive");
    close(storage);
    damage(&dir, "mass_plan_revision", planned.plan.revision());
    damage(&dir, "mass_template_revision", sunday.template.revision());

    let storage = open(&dir);
    assert_eq!(
        bounded(storage.delete_response_entry(prayer)),
        Err(referenced(&[ReferenceKind::MassPlan]))
    );
    assert_eq!(
        bounded(storage.delete_general_presentation(slides)),
        Err(referenced(&[ReferenceKind::MassTemplate]))
    );
    close(storage);
}

#[test]
fn entries_of_different_kinds_with_the_same_identity_text_are_told_apart() {
    let dir = TempDir::new("same-id");
    let now = Timestamp::from_millis(1_800_000_000_000);
    // The second copy of the identity is the presentation's.
    let ids = vec![id_bytes(5), id_bytes(6), id_bytes(5)];
    let storage = Storage::spawn_with_sources(StorageConfig::in_directory(&dir.0), ids, now);
    let prayer = create_prayer(&storage, "Greeting").entry.id();
    let slides = create_notices(&storage, "Notices", Vec::new()).entry.id();
    assert_eq!(prayer.to_string(), slides.to_string());
    let celebration = celebrate(&storage);
    plan(&storage, &celebration, 10, prayer_link(prayer));
    let none = Ok(EntryUses {
        mass_plans: 0,
        mass_templates: 0,
    });
    assert_eq!(bounded(storage.general_presentation_uses(slides)), none);

    bounded(storage.archive_general_presentation(slides)).expect("archive");
    bounded(storage.delete_general_presentation(slides)).expect("delete");

    assert!(bounded(storage.response_entry(prayer)).is_ok());
    bounded(storage.archive_response_entry(prayer)).expect("archive");
    assert_eq!(
        bounded(storage.delete_response_entry(prayer)),
        Err(referenced(&[ReferenceKind::MassPlan]))
    );
    close(storage);
}

#[test]
fn deletion_removes_an_entrys_own_rows_and_keeps_its_images() {
    let dir = TempDir::new("delete");
    let storage = open(&dir);
    let asset = image(&storage, "Fiesta");
    let slides = vec![image_slide(1, Some(asset))];
    let doomed = create_notices(&storage, "Doomed", slides.clone());
    let kept = create_notices(&storage, "Kept", slides);
    let id = doomed.entry.id();
    bounded(
        storage.restore_general_presentation_revision(
            doomed.entry.revision(),
            doomed.entry.revision(),
        ),
    )
    .expect("restore");
    let prayer = create_prayer(&storage, "Greeting").entry.id();
    bounded(storage.archive_general_presentation(id)).expect("archive");
    bounded(storage.archive_response_entry(prayer)).expect("archive");
    assert_eq!(dir.counts(), [1, 1, 2, 3, 3]);

    bounded(storage.delete_general_presentation(id)).expect("delete");
    bounded(storage.delete_response_entry(prayer)).expect("delete");

    assert_eq!(dir.counts(), [0, 0, 1, 1, 1]);
    assert_eq!(image_rows(&dir, kept.entry.revision()), sorted(&[asset]));
    assert_eq!(dir.rows("managed_asset"), 1);
    close(storage);
}

#[test]
fn a_damaged_entry_is_listed_apart_and_can_be_archived_and_deleted() {
    let dir = TempDir::new("damaged-delete");
    let storage = open(&dir);
    let bad = create_prayer(&storage, "Bad");
    let good = create_prayer(&storage, "Good");
    let asset = image(&storage, "Fiesta");
    let slides = create_notices(&storage, "Bad", vec![image_slide(1, Some(asset))]);
    close(storage);
    damage(&dir, "response_entry_revision", bad.entry.revision());
    damage(
        &dir,
        "general_presentation_revision",
        slides.entry.revision(),
    );

    let storage = open(&dir);
    let error = StorageError::RevisionIntegrity {
        id: bad.entry.revision(),
    };
    let list = bounded(storage.response_entries()).expect("list");
    assert_eq!(list.entries, vec![good]);
    assert_eq!(list.damaged.len(), 1);
    assert_eq!(list.damaged[0].id, bad.entry.id());
    assert_eq!(list.damaged[0].error, error);
    assert_eq!(list.damaged[0].edited_at, Some(bad.edited_at));
    assert_eq!(bounded(storage.response_entry(bad.entry.id())), Err(error));
    let presentations = bounded(storage.general_presentations()).expect("list");
    assert_eq!(presentations.damaged.len(), 1);

    bounded(storage.archive_response_entry(bad.entry.id())).expect("archive");
    let list = bounded(storage.response_entries()).expect("list");
    assert!(list.damaged[0].is_archived);
    bounded(storage.delete_response_entry(bad.entry.id())).expect("delete");
    bounded(storage.archive_general_presentation(slides.entry.id())).expect("archive");
    bounded(storage.delete_general_presentation(slides.entry.id())).expect("delete");
    assert_eq!(dir.counts(), [1, 1, 0, 0, 0]);
    close(storage);
}

#[test]
fn a_document_this_build_would_not_write_is_damage_of_that_entry_alone() {
    type Change = fn(&str) -> String;
    let cases: [(&str, Change); 5] = [
        ("version", |text| {
            text.replace("\"schema_version\":1", "\"schema_version\":2")
        }),
        ("field", |text| {
            text.replace("\"name\":", "\"extra\":1,\"name\":")
        }),
        ("space", |text| format!("{text} ")),
        ("blank-name", |text| {
            text.replace("\"name\":\"Bad\"", "\"name\":\" \"")
        }),
        ("untrimmed", |text| {
            text.replace("\"name\":\"Bad\"", "\"name\":\" Bad\"")
        }),
    ];
    for (tag, change) in cases {
        let dir = TempDir::new(tag);
        let storage = open(&dir);
        let bad = create_prayer(&storage, "Bad");
        let good = create_prayer(&storage, "Good");
        let slides = create_notices(&storage, "Bad", Vec::new());
        close(storage);
        rewrite(
            &dir,
            "response_entry_revision",
            bad.entry.revision(),
            change,
        );
        let table = "general_presentation_revision";
        rewrite(&dir, table, slides.entry.revision(), change);

        let storage = open(&dir);
        let list = bounded(storage.response_entries()).expect("list");
        assert_eq!(list.entries, vec![good], "{tag}");
        assert_eq!(list.damaged.len(), 1, "{tag}");
        let list = bounded(storage.general_presentations()).expect("list");
        assert_eq!(list.damaged.len(), 1, "{tag}");
        close(storage);
    }
}

#[test]
fn a_damaged_revision_keeps_its_place_and_an_earlier_one_recovers_the_entry() {
    let dir = TempDir::new("recover");
    let storage = open(&dir);
    let created = create_prayer(&storage, "Greeting");
    let id = created.entry.id();
    let first = created.entry.revision();
    let second = bounded(storage.save_response_entry(id, response("Two."), session(1), first))
        .expect("save")
        .entry
        .revision();
    let third = bounded(storage.save_response_entry(id, response("Three."), session(1), second))
        .expect("save")
        .entry
        .revision();
    close(storage);
    damage(&dir, "response_entry_revision", second);

    let storage = open(&dir);
    assert!(bounded(storage.response_entry(id)).is_ok(), "middle damage");
    let history = bounded(storage.response_entry_history(id)).expect("history");
    assert_eq!(history.len(), 3);
    assert_eq!(
        history[1].revision,
        Err(StorageError::RevisionIntegrity { id: second })
    );
    let restore = storage.restore_response_entry_revision(second, third);
    assert_eq!(
        bounded(restore),
        Err(StorageError::RevisionIntegrity { id: second })
    );
    close(storage);
    damage(&dir, "response_entry_revision", third);

    let storage = open(&dir);
    let save = storage.save_response_entry(id, response("Four."), session(2), third);
    assert_eq!(
        bounded(save),
        Err(StorageError::RevisionIntegrity { id: third })
    );
    let restored = bounded(storage.restore_response_entry_revision(first, third)).expect("restore");
    assert_eq!(restored.entry.content(), created.entry.content());
    close(storage);
}

#[test]
fn a_new_image_that_does_not_exist_is_refused_and_writes_nothing() {
    let dir = TempDir::new("no-image");
    let storage = open(&dir);
    let gone: ManagedAssetId = uuid(600).parse().expect("id");
    let created = create_notices(&storage, "Notices", Vec::new());
    let (id, base) = (created.entry.id(), created.entry.revision());
    let before = dir.counts();
    let error = missing(RecordKind::ManagedAsset, gone);
    let slides = vec![image_slide(1, Some(gone))];

    let new = storage.create_general_presentation(notices("New", slides.clone()));
    assert_eq!(bounded(new), Err(error.clone()));
    let content = notices("", slides).content;
    let save = storage.save_general_presentation(id, content, session(1), base);
    assert_eq!(bounded(save), Err(error));
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn the_image_rows_match_the_stored_content_after_create_save_and_restore() {
    let dir = TempDir::new("image-rows");
    let storage = open(&dir);
    let one = image(&storage, "One");
    let two = image(&storage, "Two");
    // The same image on two Slides is one row.
    let slides = vec![image_slide(1, Some(one)), image_slide(2, Some(one))];
    let created = create_notices(&storage, "Notices", slides);
    let (id, first) = (created.entry.id(), created.entry.revision());
    assert_eq!(image_rows(&dir, first), sorted(&[one]));

    let content = notices(
        "",
        vec![image_slide(1, Some(one)), image_slide(2, Some(two))],
    )
    .content;
    let saved =
        bounded(storage.save_general_presentation(id, content, session(1), first)).expect("save");
    let second = saved.entry.revision();
    assert_eq!(image_rows(&dir, second), sorted(&[one, two]));

    let restored =
        bounded(storage.restore_general_presentation_revision(first, second)).expect("restore");
    assert_eq!(image_rows(&dir, restored.entry.revision()), sorted(&[one]));
    assert_eq!(dir.rows("general_presentation_revision_image"), 4);
    close(storage);

    // The rows keep every image any revision names.
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM theme_revision; DELETE FROM theme")
        .expect("themes");
    let removed = conn.execute(
        "DELETE FROM managed_asset WHERE id = ?1",
        params![two.to_string()],
    );
    assert!(removed.is_err(), "{removed:?}");
}

#[test]
fn restoring_a_revision_whose_image_is_gone_is_refused_unless_it_is_still_named() {
    let dir = TempDir::new("gone-image");
    let storage = open(&dir);
    let gone = image(&storage, "Gone");
    let created = create_notices(&storage, "Notices", vec![image_slide(1, Some(gone))]);
    let (id, first) = (created.entry.id(), created.entry.revision());
    close(storage);
    lose_image(&dir, gone);

    // Still named by the current revision, so it may stay.
    let storage = open(&dir);
    let renamed =
        bounded(storage.rename_general_presentation(id, "Renamed".to_owned(), session(1), first))
            .expect("rename");
    let restored =
        bounded(storage.restore_general_presentation_revision(first, renamed.entry.revision()))
            .expect("restore");
    assert_eq!(
        image_rows(&dir, restored.entry.revision()),
        Vec::<String>::new()
    );

    let content = notices("", vec![text_slide(1, "No image")]).content;
    let replaced = bounded(storage.save_general_presentation(
        id,
        content,
        session(1),
        restored.entry.revision(),
    ))
    .expect("replace");
    let before = dir.counts();
    let restore = storage.restore_general_presentation_revision(first, replaced.entry.revision());
    assert_eq!(
        bounded(restore),
        Err(missing(RecordKind::ManagedAsset, gone))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_write_that_fails_midway_keeps_the_old_state() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    let asset = image(&storage, "Fiesta");
    let slides = create_notices(&storage, "Notices", vec![image_slide(1, Some(asset))]);
    let (id, base) = (slides.entry.id(), slides.entry.revision());
    bounded(storage.archive_general_presentation(id)).expect("archive");
    let before = dir.counts();
    let injected = StorageError::Sqlite("injected write failure".to_owned());
    let arm = |step| bounded(storage.inject_write_failure(step)).expect("arm");
    // Image rows, revisions, then the entry.
    for step in [1, 2, 3] {
        arm(step);
        let delete = storage.delete_general_presentation(id);
        assert_eq!(bounded(delete), Err(injected.clone()), "step {step}");
        assert_eq!(dir.counts(), before, "step {step}");
    }
    bounded(storage.unarchive_general_presentation(id)).expect("unarchive");
    // The entry, its revision, then its image row.
    for step in [1, 2, 3] {
        arm(step);
        let new = notices("New", vec![image_slide(1, Some(asset))]);
        let create = storage.create_general_presentation(new);
        assert_eq!(bounded(create), Err(injected.clone()), "step {step}");
        assert_eq!(dir.counts(), before, "step {step}");
    }
    for step in [1, 2] {
        arm(step);
        let rename = storage.rename_general_presentation(id, "Other".to_owned(), session(1), base);
        assert_eq!(bounded(rename), Err(injected.clone()), "step {step}");
        assert_eq!(dir.counts(), before, "step {step}");
    }
    assert_eq!(bounded(storage.general_presentation(id)), Ok(slides));
    close(storage);
}

/// Storage whose clock moves on by one second after every reading.
fn open_ticking(dir: &TempDir) -> Storage {
    let config = StorageConfig::in_directory(&dir.0);
    let start = Timestamp::from_millis(1_800_000_000_000);
    let storage = Storage::spawn_with_stepping_clock(config, Vec::new(), start, 1_000);
    bounded(storage.ready()).expect("storage ready");
    storage
}

#[test]
fn an_entry_only_an_old_template_revision_links_cannot_be_deleted() {
    let dir = TempDir::new("old-template");
    let storage = open(&dir);
    let prayer = create_prayer(&storage, "Old").entry.id();
    let slides = create_notices(&storage, "Old", Vec::new()).entry.id();
    let other = create_prayer(&storage, "New").entry.id();
    let first = template(&storage, "Sunday", 10, prayer_link(prayer));
    let second = template(&storage, "Feast", 20, notices_link(slides));
    save_template(&storage, &first, 10, prayer_link(other)).expect("save");
    save_template(&storage, &second, 20, prayer_link(other)).expect("save");
    bounded(storage.archive_response_entry(prayer)).expect("archive");
    bounded(storage.archive_general_presentation(slides)).expect("archive");
    let before = dir.counts();

    assert_eq!(
        bounded(storage.delete_response_entry(prayer)),
        Err(referenced(&[ReferenceKind::MassTemplate]))
    );
    assert_eq!(
        bounded(storage.delete_general_presentation(slides)),
        Err(referenced(&[ReferenceKind::MassTemplate]))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_refused_delete_names_plans_and_then_templates() {
    let dir = TempDir::new("both-kinds-link");
    let storage = open(&dir);
    let prayer = create_prayer(&storage, "Greeting").entry.id();
    let slides = create_notices(&storage, "Notices", Vec::new()).entry.id();
    let celebration = celebrate(&storage);
    template(&storage, "Sunday", 10, prayer_link(prayer));
    template(&storage, "Feast", 20, notices_link(slides));
    plan(&storage, &celebration, 30, prayer_link(prayer));
    plan(&storage, &celebration, 40, notices_link(slides));
    bounded(storage.archive_response_entry(prayer)).expect("archive");
    bounded(storage.archive_general_presentation(slides)).expect("archive");
    let both = [ReferenceKind::MassPlan, ReferenceKind::MassTemplate];

    assert_eq!(
        bounded(storage.delete_response_entry(prayer)),
        Err(referenced(&both))
    );
    assert_eq!(
        bounded(storage.delete_general_presentation(slides)),
        Err(referenced(&both))
    );
    close(storage);
}

#[test]
fn every_response_value_survives_a_reopen_under_its_pinned_name() {
    let exchange = |n, asks: Option<PromptSpeaker>, answers| Exchange {
        id: exchange_id(n),
        prompt: asks.map(|speaker| Prompt {
            speaker,
            text: "P".into(),
        }),
        response: Response {
            speaker: answers,
            text: "R".to_owned(),
        },
    };
    let speakers = vec![
        exchange(1, Some(PromptSpeaker::Priest), ResponseSpeaker::All),
        exchange(2, Some(PromptSpeaker::Deacon), ResponseSpeaker::Choir),
        exchange(3, Some(PromptSpeaker::Lector), ResponseSpeaker::Cantor),
        exchange(4, Some(PromptSpeaker::Cantor), ResponseSpeaker::All),
        exchange(5, Some(PromptSpeaker::Commentator), ResponseSpeaker::All),
        exchange(6, None, ResponseSpeaker::All),
    ];
    let stored_speakers = [
        (1, r#"{"speaker":"priest","text":"P"}"#, "all"),
        (2, r#"{"speaker":"deacon","text":"P"}"#, "choir"),
        (3, r#"{"speaker":"lector","text":"P"}"#, "cantor"),
        (4, r#"{"speaker":"cantor","text":"P"}"#, "all"),
        (5, r#"{"speaker":"commentator","text":"P"}"#, "all"),
        (6, "null", "all"),
    ]
    .map(|(n, prompt, answers)| {
        format!(
            r#"{{"id":"{}","prompt":{prompt},"response":{{"speaker":"{answers}","text":"R"}}}}"#,
            uuid(n)
        )
    })
    .join(",");
    let own = HeaderChoice::Own("H".to_owned());
    let cases = [
        (
            LiturgicalRole::Greeting,
            "greeting",
            HeaderChoice::Inherit,
            r#""inherit""#,
        ),
        (
            LiturgicalRole::PenitentialAct,
            "penitential_act",
            HeaderChoice::Hide,
            r#""hide""#,
        ),
        (
            LiturgicalRole::MemorialAcclamation,
            "memorial_acclamation",
            own,
            r#"{"own":"H"}"#,
        ),
        (
            LiturgicalRole::LordsPrayer,
            "lords_prayer",
            HeaderChoice::Inherit,
            r#""inherit""#,
        ),
        (
            LiturgicalRole::LambOfGod,
            "lamb_of_god",
            HeaderChoice::Inherit,
            r#""inherit""#,
        ),
        (
            LiturgicalRole::Dismissal,
            "dismissal",
            HeaderChoice::Inherit,
            r#""inherit""#,
        ),
        (
            LiturgicalRole::Other,
            "other",
            HeaderChoice::Inherit,
            r#""inherit""#,
        ),
    ];
    let dir = TempDir::new("every-response-value");
    let storage = open(&dir);
    let mut created = Vec::new();
    for (role, role_name, header, header_text) in cases {
        let content = ResponseContent {
            role,
            language: "English".to_owned(),
            header,
            exchanges: speakers.clone(),
        };
        let state = ResponseEntryContent {
            name: role_name.to_owned(),
            content: content.clone(),
        };
        let record = bounded(storage.create_response_entry(state)).expect("create");
        let pinned = format!(
            r#"{{"schema_version":1,"name":"{role_name}","role":"{role_name}","language":"English","header":{header_text},"exchanges":[{stored_speakers}]}}"#
        );
        let revision = record.entry.revision();
        assert_eq!(
            stored_text(&dir, "response_entry_revision", revision),
            pinned
        );
        created.push((record, content));
    }
    close(storage);

    let storage = open(&dir);
    for (record, content) in created {
        let read = bounded(storage.response_entry(record.entry.id())).expect("read");
        assert_eq!(read.entry.content(), &content);
        assert_eq!(read, record);
    }
    close(storage);
}

#[test]
fn every_presentation_value_survives_a_reopen_as_its_pinned_document() {
    let dir = TempDir::new("every-slide-value");
    let storage = open(&dir);
    let asset = image(&storage, "Fiesta");
    let text = |n, header: Option<&str>, footer: Option<&str>| PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: header.map(str::to_owned),
            body: "B".to_owned(),
            footer: footer.map(str::to_owned),
        },
    };
    let pictured = |n, seconds, image, words: Option<[&str; 3]>| PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: seconds,
        content: SlideContent::Image {
            image,
            header: words.map(|words| words[0].to_owned()),
            caption: words.map(|words| words[1].to_owned()),
            description: words.map(|words| words[2].to_owned()),
        },
    };
    let content = PresentationContent {
        purpose: None,
        auto_play_seconds: 30,
        slides: vec![
            text(1, Some("H"), Some("F")),
            text(2, None, None),
            pictured(3, Some(u32::MAX), Some(asset), Some(["H", "C", "D"])),
            pictured(4, None, None, None),
        ],
    };
    let state = GeneralPresentationContent {
        name: "Every".to_owned(),
        content: content.clone(),
    };
    let created = bounded(storage.create_general_presentation(state)).expect("create");
    let pinned = concat!(
        r#"{"schema_version":1,"name":"Every","purpose":null,"auto_play_seconds":30,"slides":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000001","auto_play_seconds":null,"#,
        r#""content":{"text":{"header":"H","body":"B","footer":"F"}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000002","auto_play_seconds":null,"#,
        r#""content":{"text":{"header":null,"body":"B","footer":null}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000003","auto_play_seconds":4294967295,"#,
        r#""content":{"image":{"asset":"ASSET","header":"H","caption":"C","description":"D"}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000004","auto_play_seconds":null,"#,
        r#""content":{"image":{"asset":null,"header":null,"caption":null,"#,
        r#""description":null}}}]}"#,
    )
    .replace("ASSET", &asset.to_string());
    let table = "general_presentation_revision";
    assert_eq!(stored_text(&dir, table, created.entry.revision()), pinned);
    close(storage);

    let storage = open(&dir);
    let read = bounded(storage.general_presentation(created.entry.id())).expect("read");
    assert_eq!(read.entry.content(), &content);
    assert_eq!(read, created);
    close(storage);
}

#[test]
fn an_archived_presentation_refuses_save_rename_and_restore_until_it_returns() {
    let dir = TempDir::new("archive-presentation");
    let storage = open(&dir);
    let created = create_notices(&storage, "Notices", vec![text_slide(1, "One")]);
    let (id, base) = (created.entry.id(), created.entry.revision());
    let kind = RecordKind::GeneralPresentation;

    assert_eq!(
        bounded(storage.delete_general_presentation(id)),
        Err(StorageError::NotArchived { kind })
    );
    assert_eq!(
        bounded(storage.unarchive_general_presentation(id)),
        Err(StorageError::NotArchived { kind })
    );
    bounded(storage.archive_general_presentation(id)).expect("archive");
    assert_eq!(
        bounded(storage.archive_general_presentation(id)),
        Err(StorageError::AlreadyArchived { kind })
    );
    let before = dir.counts();
    let content = notices("", vec![text_slide(1, "Two")]).content;
    let save = storage.save_general_presentation(id, content, session(1), base);
    assert_eq!(bounded(save), Err(archived(kind)));
    let rename = storage.rename_general_presentation(id, "Other".to_owned(), session(1), base);
    assert_eq!(bounded(rename), Err(archived(kind)));
    let restore = storage.restore_general_presentation_revision(base, base);
    assert_eq!(bounded(restore), Err(archived(kind)));
    assert_eq!(dir.counts(), before);

    let list = bounded(storage.general_presentations()).expect("list");
    assert!(list.entries[0].archived_at.is_some());
    assert!(list.entries[0].entry.archive_state().is_archived());
    let read = bounded(storage.general_presentation(id)).expect("read");
    assert!(read.entry.archive_state().is_archived());
    bounded(storage.unarchive_general_presentation(id)).expect("unarchive");
    assert_eq!(bounded(storage.general_presentation(id)), Ok(created));
    close(storage);
}

#[test]
fn the_last_edited_time_follows_each_new_revision_and_creation_time_stays() {
    let dir = TempDir::new("times");
    let storage = open_ticking(&dir);
    let created = create_prayer(&storage, "Greeting");
    let (id, first) = (created.entry.id(), created.entry.revision());
    let saved = bounded(storage.save_response_entry(id, response("Amen."), session(1), first))
        .expect("save");
    let rename =
        storage.rename_response_entry(id, "Other".to_owned(), session(1), saved.entry.revision());
    let renamed = bounded(rename).expect("rename");
    let restore = storage.restore_response_entry_revision(first, renamed.entry.revision());
    let restored = bounded(restore).expect("restore");

    let mut latest = created.edited_at;
    for record in [saved, renamed, restored] {
        assert_eq!(record.created_at, created.created_at);
        assert!(record.edited_at.millis() > latest.millis());
        latest = record.edited_at;
        let revision = record.entry.revision();
        let (_, stored) = bounded(storage.response_entry_revision(revision)).expect("revision");
        assert_eq!(record.edited_at, stored.created_at);
    }
    let list = bounded(storage.response_entries()).expect("list");
    assert_eq!(list.entries[0].edited_at, latest);
    close(storage);
}

#[test]
fn restoring_a_revision_brings_back_its_name() {
    let dir = TempDir::new("restore-name");
    let storage = open(&dir);
    let prayer = create_prayer(&storage, "First");
    let (id, first) = (prayer.entry.id(), prayer.entry.revision());
    let renamed =
        bounded(storage.rename_response_entry(id, "Second".to_owned(), session(1), first))
            .expect("rename");
    let restore = storage.restore_response_entry_revision(first, renamed.entry.revision());
    assert_eq!(bounded(restore).expect("restore").entry.name(), "First");

    let slides = create_notices(&storage, "First", Vec::new());
    let (id, first) = (slides.entry.id(), slides.entry.revision());
    let renamed =
        bounded(storage.rename_general_presentation(id, "Second".to_owned(), session(1), first))
            .expect("rename");
    let restore = storage.restore_general_presentation_revision(first, renamed.entry.revision());
    assert_eq!(bounded(restore).expect("restore").entry.name(), "First");
    close(storage);
}

#[test]
fn a_damaged_current_revision_does_not_let_a_missing_image_back() {
    let dir = TempDir::new("damaged-gone-image");
    let storage = open(&dir);
    let gone = image(&storage, "Gone");
    let created = create_notices(&storage, "Notices", vec![image_slide(1, Some(gone))]);
    let (id, first) = (created.entry.id(), created.entry.revision());
    let content = notices("", vec![text_slide(1, "No image")]).content;
    let current = bounded(storage.save_general_presentation(id, content, session(1), first))
        .expect("save")
        .entry
        .revision();
    close(storage);
    lose_image(&dir, gone);
    damage(&dir, "general_presentation_revision", current);

    let storage = open(&dir);
    let before = dir.counts();
    let restore = storage.restore_general_presentation_revision(first, current);
    assert_eq!(
        bounded(restore),
        Err(missing(RecordKind::ManagedAsset, gone))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn an_archived_plan_still_uses_its_entries_and_a_deleted_one_does_not() {
    let dir = TempDir::new("plan-delete-uses");
    let storage = open(&dir);
    let celebration = celebrate(&storage);
    let response = create_prayer(&storage, "Creed").entry.id();
    let notices = create_notices(&storage, "Notices", Vec::new()).entry.id();
    let first = plan(&storage, &celebration, 10, prayer_link(response));
    let second = plan(&storage, &celebration, 20, notices_link(notices));
    bounded(storage.archive_mass_plan(first.plan.id())).expect("first");
    bounded(storage.archive_mass_plan(second.plan.id())).expect("second");
    bounded(storage.archive_response_entry(response)).expect("response");
    bounded(storage.archive_general_presentation(notices)).expect("notices");

    let uses = || {
        let response = bounded(storage.response_entry_uses(response)).expect("uses");
        let notices = bounded(storage.general_presentation_uses(notices)).expect("uses");
        (response.mass_plans, notices.mass_plans)
    };
    assert_eq!(uses(), (1, 1));
    let refused = Err(referenced(&[ReferenceKind::MassPlan]));
    assert_eq!(bounded(storage.delete_response_entry(response)), refused);
    assert_eq!(
        bounded(storage.delete_general_presentation(notices)),
        refused
    );

    bounded(storage.delete_mass_plan(first.plan.id())).expect("first");
    bounded(storage.delete_mass_plan(second.plan.id())).expect("second");
    assert_eq!(uses(), (0, 0));
    bounded(storage.delete_response_entry(response)).expect("response");
    bounded(storage.delete_general_presentation(notices)).expect("notices");
    close(storage);
}

fn asset_file(dir: &TempDir, id: ManagedAssetId) -> Option<Vec<u8>> {
    fs::read(dir.0.join("assets").join(id.to_string())).ok()
}

/// Files in `assets/`, not counting its own subdirectories.
fn asset_files(dir: &TempDir) -> usize {
    fs::read_dir(dir.0.join("assets"))
        .expect("read assets")
        .filter(|entry| entry.as_ref().expect("entry").path().is_file())
        .count()
}

/// Everything a refused picture must leave as it was.
fn stored(dir: &TempDir) -> ([i64; 5], i64, usize) {
    (dir.counts(), dir.rows("managed_asset"), asset_files(dir))
}

fn upload(bytes: &[u8]) -> AssetUpload {
    AssetUpload {
        media_type: "image/png".to_owned(),
        bytes: bytes.to_vec(),
    }
}

/// Saves `from`'s content with `bytes` as the picture of Slide `slide`.
fn picture(
    storage: &Storage,
    from: &GeneralPresentationRecord,
    slide: u32,
    bytes: &[u8],
) -> Result<GeneralPresentationRecord, StorageError> {
    bounded(storage.save_general_presentation_picture(
        from.entry.id(),
        from.entry.content().clone(),
        slide_id(slide),
        upload(bytes),
        session(1),
        from.entry.revision(),
    ))
}

fn image_of(record: &GeneralPresentationRecord) -> ManagedAssetId {
    match record.entry.content().slides[0].content {
        SlideContent::Image {
            image: Some(image), ..
        } => image,
        ref other => panic!("no picture: {other:?}"),
    }
}

#[test]
fn a_picture_is_stored_with_the_content_it_is_saved_with() {
    let dir = TempDir::new("picture");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, None)]);
    let mut content = created.entry.content().clone();
    content.purpose = Some("After Mass".to_owned());

    let saved = bounded(storage.save_general_presentation_picture(
        created.entry.id(),
        content,
        slide_id(1),
        upload(b"church"),
        session(1),
        created.entry.revision(),
    ))
    .expect("save");

    let image = image_of(&saved);
    assert_eq!(saved.entry.content().purpose.as_deref(), Some("After Mass"));
    assert_eq!(asset_file(&dir, image), Some(b"church".to_vec()));
    assert_eq!(image_rows(&dir, saved.entry.revision()), sorted(&[image]));
    assert_eq!(
        bounded(storage.general_presentation(saved.entry.id())),
        Ok(saved)
    );
    close(storage);
}

#[test]
fn a_picture_for_an_entry_that_changed_or_is_archived_writes_nothing() {
    let dir = TempDir::new("picture-stale");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, None)]);
    let id = created.entry.id();
    let renamed = bounded(storage.rename_general_presentation(
        id,
        "Parish fiesta".to_owned(),
        session(1),
        created.entry.revision(),
    ))
    .expect("rename");
    let before = stored(&dir);

    assert_eq!(
        picture(&storage, &created, 1, b"church"),
        Err(StorageError::StaleRevision {
            entity_latest: renamed.entry.revision()
        })
    );
    bounded(storage.archive_general_presentation(id)).expect("archive");
    assert_eq!(
        picture(&storage, &renamed, 1, b"church"),
        Err(archived(RecordKind::GeneralPresentation))
    );

    assert_eq!(stored(&dir), before);
    close(storage);
}

#[test]
fn a_picture_for_a_slide_that_cannot_show_it_writes_nothing() {
    let dir = TempDir::new("picture-slide");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![text_slide(1, "Welcome")]);
    let before = stored(&dir);

    for (slide, reason) in [(1, "not an image Slide"), (2, "not in the content")] {
        assert_eq!(
            picture(&storage, &created, slide, b"church"),
            Err(StorageError::InvalidInput {
                field: "slide",
                reason
            })
        );
    }

    assert_eq!(stored(&dir), before);
    close(storage);
}

#[test]
fn a_refused_picture_file_writes_nothing() {
    let dir = TempDir::new("picture-refused");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, None)]);
    let before = stored(&dir);

    for (bytes, media_type, field, reason) in [
        (&b""[..], "image/png", "picture", "empty"),
        (&b"moving"[..], "image/gif", "media_type", "unsupported"),
    ] {
        let save = storage.save_general_presentation_picture(
            created.entry.id(),
            created.entry.content().clone(),
            slide_id(1),
            AssetUpload {
                media_type: media_type.to_owned(),
                bytes: bytes.to_vec(),
            },
            session(1),
            created.entry.revision(),
        );
        assert_eq!(
            bounded(save),
            Err(StorageError::InvalidInput { field, reason })
        );
    }

    assert_eq!(stored(&dir), before);
    close(storage);
}

#[test]
fn a_picture_save_that_fails_after_its_file_is_written_leaves_neither_file_nor_row() {
    let dir = TempDir::new("picture-unknown-image");
    let storage = open(&dir);
    let created = create_notices(
        &storage,
        "Fiesta",
        vec![image_slide(1, None), image_slide(2, None)],
    );
    let before = stored(&dir);
    let mut content = created.entry.content().clone();
    content.slides[1] = image_slide(2, Some(uuid(999).parse().expect("id")));

    let failed = bounded(storage.save_general_presentation_picture(
        created.entry.id(),
        content,
        slide_id(1),
        upload(b"church"),
        session(1),
        created.entry.revision(),
    ));

    assert!(failed.is_err(), "{failed:?}");
    assert_eq!(stored(&dir), before);
    close(storage);
}

#[test]
fn a_picture_save_that_fails_midway_leaves_no_row_and_no_file() {
    let dir = TempDir::new("picture-midway");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, None)]);
    let before = stored(&dir);

    // The asset row, the revision row, then the row of its image.
    for step in [1, 2, 3] {
        bounded(storage.inject_write_failure(step)).expect("arm");
        assert_eq!(
            picture(&storage, &created, 1, b"church"),
            Err(StorageError::Sqlite("injected write failure".to_owned())),
            "step {step}"
        );
        assert_eq!(stored(&dir), before, "step {step}");
    }
    bounded(storage.inject_asset_write_failure()).expect("arm");
    let failed = picture(&storage, &created, 1, b"church");
    assert!(
        matches!(failed, Err(StorageError::AssetWrite(_))),
        "{failed:?}"
    );

    assert_eq!(stored(&dir), before);
    assert_eq!(
        bounded(storage.general_presentation(created.entry.id())),
        Ok(created)
    );
    close(storage);
}

#[test]
fn the_same_picture_chosen_twice_is_stored_twice_and_both_stay() {
    let dir = TempDir::new("picture-twice");
    let storage = open(&dir);
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, None)]);

    let first = picture(&storage, &created, 1, b"church").expect("first");
    let second = picture(&storage, &first, 1, b"church").expect("second");

    assert_ne!(first.entry.revision(), second.entry.revision());
    for image in [image_of(&first), image_of(&second)] {
        assert_eq!(asset_file(&dir, image), Some(b"church".to_vec()));
    }
    assert_eq!(dir.rows("managed_asset"), 2);
    close(storage);
}

#[test]
fn a_replaced_picture_stays_for_history_restore_duplicate_and_themes() {
    let dir = TempDir::new("picture-kept");
    let storage = open(&dir);
    let shared = image(&storage, "Easter");
    let created = create_notices(&storage, "Fiesta", vec![image_slide(1, Some(shared))]);
    let replaced = picture(&storage, &created, 1, b"church").expect("replace");
    let chosen = image_of(&replaced);
    let again = picture(&storage, &replaced, 1, b"altar").expect("replace again");

    let history = bounded(storage.general_presentation_history(again.entry.id())).expect("history");
    assert_eq!(history.len(), 3);
    assert_eq!(
        image_rows(&dir, replaced.entry.revision()),
        sorted(&[chosen])
    );
    let restored =
        bounded(storage.restore_general_presentation_revision(
            replaced.entry.revision(),
            again.entry.revision(),
        ))
        .expect("restore");
    assert_eq!(image_of(&restored), chosen);
    let copy = bounded(
        storage.create_general_presentation(GeneralPresentationContent {
            name: "Fiesta copy".to_owned(),
            content: restored.entry.content().clone(),
        }),
    )
    .expect("duplicate");
    assert_eq!(image_of(&copy), chosen);
    assert_eq!(asset_file(&dir, shared), Some(b"Easter".to_vec()));
    assert_eq!(asset_file(&dir, chosen), Some(b"church".to_vec()));
    close(storage);
}
