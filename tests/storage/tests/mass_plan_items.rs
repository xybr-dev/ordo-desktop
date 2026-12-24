//! T3.9a storage acceptance tests for what each kind of Mass item holds.
//! Databases live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    ArrangementId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId, MassSectionId,
    PresentationSlideId, RevisionId,
};
use domain::mass_planning::{
    CelebrationDetails, ChosenSong, CueContent, EntryRevisions, EntrySource, HeaderChoice,
    Identification, ItemContent, LinkedEntry, PlanDetails, PlanItem, PlanItemParts, PsalmContent,
    PsalmVerse, ReadingContent, ReadingExchanges, ReadingRole, Schedule, SequenceCue, SongContent,
    SongCopy, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft as MassSectionDraft};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationSlide, Prompt, PromptSpeaker,
    ReferenceKind, Response, ResponseContent, ResponseSpeaker, ReusableContentError, SlideContent,
};
use domain::revisions::RevisionEntity;
use domain::song_library::{
    ArrangementLyrics, DurableReference, OccurrenceDraft, RecordRef, SectionDraft,
};
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    ArrangementRecord, AssetUpload, GeneralPresentationContent, MassPlanContent, MassPlanRecord,
    NewArrangement, NewSection, NewSong, NewTheme, RecordKind, ResponseEntryContent,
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

/// A Song with one Arrangement, and the Arrangement's revision.
fn arrangement(storage: &Storage, title: &str) -> (ArrangementRecord, RevisionId) {
    let song = bounded(storage.create_song(NewSong {
        title: title.to_owned(),
        aliases: Vec::new(),
        original_attribution: None,
        provenance: None,
        rights_notes: None,
        liturgical_moments: Vec::new(),
        occasions: Vec::new(),
    }))
    .expect("song");
    let created = bounded(storage.create_arrangement(NewArrangement {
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
    .expect("arrangement");
    let entity = RevisionEntity::Arrangement(created.id);
    let revision = bounded(storage.latest_revision(entity)).expect("revision");
    (created, revision)
}

fn copy(base: RevisionId, lyrics: &str) -> SongCopy {
    SongCopy {
        base,
        lyrics: ArrangementLyrics {
            sections: vec![SectionDraft::labeled(
                uuid(41).parse().expect("id"),
                "Verse",
                lyrics,
            )],
            sequence: vec![
                OccurrenceDraft::new(uuid(42).parse().expect("id"), uuid(41).parse().expect("id")),
                OccurrenceDraft::new(uuid(43).parse().expect("id"), uuid(41).parse().expect("id")),
            ],
        },
    }
}

fn song(arrangement: ArrangementId, copy: Option<SongCopy>) -> ItemContent {
    ItemContent::Song(SongContent {
        song: Some(ChosenSong::Library { arrangement, copy }),
        ..SongContent::default()
    })
}

fn words(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Inherit,
        exchanges: vec![exchange(50, None, text)],
    }
}

fn exchange(n: u32, prompt: Option<&str>, text: &str) -> Exchange {
    Exchange {
        id: uuid(n).parse().expect("id"),
        prompt: prompt.map(asked),
        response: said(text),
    }
}

fn asked(text: &str) -> Prompt {
    Prompt {
        speaker: PromptSpeaker::Lector,
        text: text.into(),
    }
}

fn said(text: &str) -> Response {
    Response {
        speaker: ResponseSpeaker::All,
        text: text.to_owned(),
    }
}

fn slide(content: SlideContent) -> PresentationContent {
    PresentationContent {
        slides: vec![PresentationSlide {
            id: uuid(60).parse::<PresentationSlideId>().expect("id"),
            auto_play_seconds: None,
            content,
        }],
        ..PresentationContent::default()
    }
}

fn picture(image: ManagedAssetId) -> PresentationContent {
    slide(SlideContent::Image {
        image: Some(image),
        header: None,
        caption: None,
        description: None,
    })
}

fn body(text: &str) -> SlideContent {
    SlideContent::Text {
        header: None,
        body: text.to_owned(),
        footer: None,
    }
}

fn notices(content: PresentationContent) -> ItemContent {
    ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(content),
    }
}

/// A plan with one added item for each content, numbered from 1.
fn plan_of(contents: Vec<ItemContent>) -> MassPlanContent {
    let items = contents.into_iter().zip(1..).map(|(content, n)| {
        PlanItem::added(item_id(n), format!("Item {n}").into(), content).expect("item")
    });
    plan_in(10, items.collect())
}

/// A plan of section `n` holding `items`.
fn plan_in(n: u32, items: Vec<PlanItem>) -> MassPlanContent {
    let section: MassSectionId = uuid(n).parse().expect("id");
    let draft = MassSectionDraft::new(section, "Gathering");
    let mut sections = MassSections::new(vec![draft]).expect("sections");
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
        bindings: EntryRevisions::new(),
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

fn missing_revision(revision: RevisionId) -> StorageError {
    StorageError::MissingReference {
        kind: RecordKind::Revision,
        id: revision.entity(),
    }
}

fn verse(n: u32, text: &str) -> PsalmVerse {
    PsalmVerse {
        id: uuid(n).parse().expect("id"),
        text: text.into(),
    }
}

fn cue(n: u32, content: CueContent) -> SequenceCue {
    SequenceCue {
        id: uuid(n).parse().expect("id"),
        content,
    }
}

/// Every kind of item with all it can hold, besides links to entries.
fn every_kind(arrangement: ArrangementId, base: RevisionId) -> Vec<ItemContent> {
    vec![
        ItemContent::Song(SongContent {
            moment: Some("Entrance".to_owned()),
            identification: Identification {
                shown: false,
                title: Some("For today".to_owned()),
                credits: Some("Choir".to_owned()),
            },
            song: Some(ChosenSong::Library {
                arrangement,
                copy: Some(copy(base, "One\n\nTwo")),
            }),
        }),
        ItemContent::Reading {
            role: Some(ReadingRole::Gospel),
            own_exchanges: true,
            reading: ReadingContent {
                title: Some("The holy Gospel".to_owned()),
                reference: Some("Lk 2".to_owned()),
                text: Some("In those days".into()),
                projected: true,
                acclamation: Some(said("Alleluia")),
                exchanges: ReadingExchanges {
                    opening: vec![exchange(51, Some("The Lord be with you"), "And with")],
                    closing: vec![exchange(52, None, "Praise to you")],
                },
            },
        },
        ItemContent::Psalm {
            header: HeaderChoice::Own("Psalm 98".to_owned()),
            psalm: PsalmContent {
                reference: Some("Ps 98".to_owned()),
                refrain: Some("All the ends of the earth".to_owned()),
                verses: vec![verse(71, "Sing"), verse(72, "")],
                projected: true,
            },
        },
        ItemContent::Response {
            header: HeaderChoice::Hide,
            chosen: false,
            source: EntrySource::Own(words("Amen")),
        },
        ItemContent::GeneralPresentation {
            context: Some("After Communion".into()),
            source: EntrySource::Own(slide(body("Bake sale"))),
        },
        ItemContent::Hold,
        ItemContent::Blackout,
        ItemContent::CustomSequence(vec![
            cue(
                81,
                CueContent::Response {
                    header: HeaderChoice::Inherit,
                    response: said("Amen"),
                },
            ),
            cue(82, CueContent::Slide(body("Light"))),
            cue(83, CueContent::Prompt(asked("Please stand"))),
            cue(
                84,
                CueContent::Wait {
                    label: Some("Procession".into()),
                },
            ),
            cue(85, CueContent::Hold { label: None }),
            cue(86, CueContent::Blackout { label: None }),
        ]),
    ]
}

/// Each kind with nothing chosen or written yet.
fn empty_kinds() -> Vec<ItemContent> {
    vec![
        ItemContent::Song(SongContent::default()),
        ItemContent::Reading {
            role: None,
            own_exchanges: false,
            reading: ReadingContent::default(),
        },
        ItemContent::Psalm {
            header: HeaderChoice::Inherit,
            psalm: PsalmContent::default(),
        },
        ItemContent::Response {
            header: HeaderChoice::Inherit,
            chosen: false,
            source: EntrySource::Unset,
        },
        ItemContent::GeneralPresentation {
            context: None,
            source: EntrySource::Unset,
        },
        ItemContent::Hold,
        ItemContent::Blackout,
        ItemContent::CustomSequence(Vec::new()),
    ]
}

/// The content of each item in `every_kind`, where `ARRANGEMENT` and `BASE`
/// stand for identities drawn by the store.
const EVERY_KIND: [&str; 8] = [
    concat!(
        r#""content":{"song":{"moment":"Entrance","arrangement":"ARRANGEMENT","#,
        r#""identification":{"shown":false,"title":"For today","credits":"Choir"},"#,
        r#""local":{"base":"BASE","sections":[{"id":"00000000-0000-4000-8000-000000000041","#,
        r#""label":"Verse","lyrics":"One\n\nTwo"}],"#,
        r#""sequence":[{"id":"00000000-0000-4000-8000-000000000042","#,
        r#""section":"00000000-0000-4000-8000-000000000041"},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000043","#,
        r#""section":"00000000-0000-4000-8000-000000000041"}]}}}}"#,
    ),
    concat!(
        r#""content":{"reading":{"role":"gospel","own_exchanges":true,"#,
        r#""title":"The holy Gospel","#,
        r#""reference":"Lk 2","text":"In those days","projected":true,"#,
        r#""acclamation":{"speaker":"all","text":"Alleluia"},"#,
        r#""opening":[{"id":"00000000-0000-4000-8000-000000000051","#,
        r#""prompt":{"speaker":"lector","text":"The Lord be with you"},"#,
        r#""response":{"speaker":"all","text":"And with"}}],"#,
        r#""closing":[{"id":"00000000-0000-4000-8000-000000000052","prompt":null,"#,
        r#""response":{"speaker":"all","text":"Praise to you"}}]}}}"#,
    ),
    concat!(
        r#""content":{"psalm":{"header":{"own":"Psalm 98"},"reference":"Ps 98","#,
        r#""refrain":"All the ends of the earth","verses":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000071","text":"Sing"},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000072","text":""}],"projected":true}}}"#,
    ),
    concat!(
        r#""content":{"response_prayer":{"entry":null,"header":"hide","chosen":false,"#,
        r#""local":{"base":null,"content":{"role":"greeting","language":"English","#,
        r#""header":"inherit","exchanges":[{"id":"00000000-0000-4000-8000-000000000050","#,
        r#""prompt":null,"response":{"speaker":"all","text":"Amen"}}]}}}}}"#,
    ),
    concat!(
        r#""content":{"general_presentation":{"entry":null,"context":"After Communion","#,
        r#""local":{"base":null,"content":{"purpose":null,"auto_play_seconds":8,"slides":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000060","auto_play_seconds":null,"#,
        r#""content":{"text":{"header":null,"body":"Bake sale","footer":null}}}]}}}}}"#,
    ),
    r#""content":"hold"}"#,
    concat!(
        r#"{"id":"00000000-0000-4000-8000-000000000007","title":"Item 7","own_title":true,"#,
        r#""requirement":"always","#,
        r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
        r#""theme":null,"needs_review":false,"content":"blackout"}"#,
    ),
    concat!(
        r#"{"id":"00000000-0000-4000-8000-000000000008","title":"Item 8","own_title":true,"#,
        r#""requirement":"always","#,
        r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
        r#""theme":null,"needs_review":false,"content":{"custom_sequence":["#,
        r#"{"id":"00000000-0000-4000-8000-000000000081","content":{"response":{"#,
        r#""header":"inherit","response":{"speaker":"all","text":"Amen"}}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000082","content":{"slide":{"#,
        r#""text":{"header":null,"body":"Light","footer":null}}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000083","content":{"prompt":{"#,
        r#""speaker":"lector","text":"Please stand"}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000084","content":{"wait":{"#,
        r#""label":"Procession"}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000085","content":{"hold":{"label":null}}},"#,
        r#"{"id":"00000000-0000-4000-8000-000000000086","content":{"blackout":{"#,
        r#""label":null}}}]}}"#,
    ),
];

#[test]
fn every_kind_of_item_is_created_changed_and_read_back_as_the_pinned_document() {
    let dir = TempDir::new("kinds");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let empty = plan_of(empty_kinds());
    let created = create(&storage, empty.clone()).expect("create");
    assert_eq!(MassPlanContent::from(&created.plan), empty);
    let full = plan_of(every_kind(sung.id, base));
    let saved = save(&storage, &created, full.clone()).expect("save");
    close(storage);

    let storage = open(&dir);
    let stored = read(&storage, created.plan.id());
    assert_eq!(stored, saved);
    assert_eq!(MassPlanContent::from(&stored.plan), full);
    let text = dir.content_of(stored.plan.revision());
    for pinned in EVERY_KIND {
        let pinned = pinned
            .replace("ARRANGEMENT", &sung.id.to_string())
            .replace("BASE", &base.to_string());
        assert!(text.contains(&pinned), "{pinned}\n{text}");
    }

    // Saving the earlier content back undoes the change.
    let undone = save(&storage, &stored, empty.clone()).expect("undo");
    assert_eq!(MassPlanContent::from(&undone.plan), empty);
    let again = restore(&storage, &stored, &undone).expect("restore");
    assert_eq!(MassPlanContent::from(&again.plan), full);
    close(storage);
}

#[test]
fn a_song_copy_needs_its_arrangement_and_one_of_that_arrangements_revisions() {
    let dir = TempDir::new("base");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let (_, other) = arrangement(&storage, "Sanctus");
    let unknown: RevisionId = uuid(700).parse().expect("id");
    let copied = |base| plan_of(vec![song(sung.id, Some(copy(base, "Mine")))]);
    for wrong in [other, unknown] {
        assert_eq!(
            create(&storage, copied(wrong)),
            Err(missing_revision(wrong))
        );
    }
    let gone: ArrangementId = uuid(701).parse().expect("id");
    assert_eq!(
        create(
            &storage,
            plan_of(vec![song(gone, Some(copy(base, "Mine")))])
        ),
        Err(StorageError::MissingReference {
            kind: RecordKind::Arrangement,
            id: gone.entity(),
        })
    );
    let linked = plan_of(vec![song(sung.id, None)]);
    let created = create(&storage, linked).expect("create");
    for wrong in [other, unknown] {
        assert_eq!(
            save(&storage, &created, copied(wrong)),
            Err(missing_revision(wrong))
        );
    }
    assert_eq!(read(&storage, created.plan.id()), created);
    let changed = plan_of(vec![song(sung.id, Some(copy(base, "Mine")))]);
    save(&storage, &created, changed).expect("copy");
    close(storage);
}

#[test]
fn a_plan_that_holds_a_song_base_already_is_saved_when_that_revision_is_gone() {
    let dir = TempDir::new("lost-base");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let mine = |lyrics| plan_of(vec![song(sung.id, Some(copy(base, lyrics)))]);
    let created = create(&storage, mine("Mine")).expect("create");
    close(storage);
    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = OFF")
        .expect("pragma");
    let gone = conn.execute(
        "DELETE FROM edit_revision WHERE id = ?1",
        params![base.to_string()],
    );
    assert_eq!(gone, Ok(1));
    drop(conn);

    let storage = open(&dir);
    let saved = save(&storage, &created, mine("Mine again")).expect("save");
    assert_eq!(MassPlanContent::from(&saved.plan), mine("Mine again"));
    // A copy that is new to a plan still needs the revision.
    let other = plan_in(
        20,
        vec![
            PlanItem::added(
                item_id(21),
                "Song".into(),
                song(sung.id, Some(copy(base, "Mine"))),
            )
            .expect("item"),
        ],
    );
    assert_eq!(create(&storage, other), Err(missing_revision(base)));
    close(storage);
}

/// A Song written for one Mass only.
fn own_song() -> ItemContent {
    let written: RevisionId = uuid(999).parse().expect("id");
    ItemContent::Song(SongContent {
        identification: Identification {
            title: Some("New Song".to_owned()),
            ..Identification::default()
        },
        song: Some(ChosenSong::Own(copy(written, "Ours").lyrics)),
        ..SongContent::default()
    })
}

#[test]
fn a_song_written_for_this_mass_only_is_stored_without_arrangement_or_base() {
    let dir = TempDir::new("own-song");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let content = plan_of(vec![own_song()]);
    let created = create(&storage, content.clone()).expect("create");
    let good = create(&storage, plan_in(20, Vec::new())).expect("create");
    // It is no use of any Arrangement.
    let target = RecordRef::Arrangement(sung.id);
    let facts = bounded(storage.deletion_facts(target)).expect("facts");
    assert_eq!(facts.references, vec![]);
    close(storage);

    let storage = open(&dir);
    let stored = read(&storage, created.plan.id());
    assert_eq!(MassPlanContent::from(&stored.plan), content);
    close(storage);
    let pinned = concat!(
        r#""content":{"song":{"moment":null,"arrangement":null,"#,
        r#""identification":{"shown":true,"title":"New Song","credits":null},"#,
        r#""local":{"base":null,"sections":[{"id":"00000000-0000-4000-8000-000000000041","#,
        r#""label":"Verse","lyrics":"Ours"}],"#,
    );
    let text = dir.content_of(created.plan.revision());
    assert!(text.contains(pinned), "{pinned}\n{text}");

    let arrangement = format!("\"arrangement\":\"{}\"", sung.id);
    let based = format!("\"local\":{{\"base\":\"{base}\"");
    assert_damage(
        &dir,
        &created,
        &good,
        &[
            // Lyrics without a base beside an Arrangement, and with a base
            // beside none.
            ("\"arrangement\":null", &arrangement),
            ("\"local\":{\"base\":null", &based),
            ("\"moment\":null", "\"moment\":\" \""),
        ],
    );
}

#[test]
fn the_arrangement_of_a_song_copy_stays_in_use_and_may_be_archived() {
    let dir = TempDir::new("copy-use");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let mine = plan_of(vec![song(sung.id, Some(copy(base, "Mine")))]);
    let created = create(&storage, mine).expect("create");
    let used = vec![DurableReference::MassPlan(created.plan.id().entity())];
    for target in [RecordRef::Arrangement(sung.id), RecordRef::Song(sung.song)] {
        let facts = bounded(storage.deletion_facts(target)).expect("facts");
        assert_eq!(facts.references, used);
    }

    bounded(storage.archive_arrangement(sung.id)).expect("archive");
    let target = RecordRef::Arrangement(sung.id);
    let facts = bounded(storage.deletion_facts(target)).expect("facts");
    assert_eq!(
        bounded(storage.delete_arrangement(sung.id, facts.head)),
        Err(StorageError::DeletionBlocked {
            references: used,
            children: Vec::new(),
        })
    );
    // The copy is still read and edited.
    assert_eq!(read(&storage, created.plan.id()), created);
    let edited = plan_of(vec![song(sung.id, Some(copy(base, "Mine again")))]);
    let saved = save(&storage, &created, edited.clone()).expect("edit");
    assert_eq!(MassPlanContent::from(&saved.plan), edited);
    close(storage);
}

#[test]
fn an_old_revision_whose_copied_arrangement_was_deleted_cannot_be_restored() {
    let dir = TempDir::new("deleted-copy");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let mine = plan_of(vec![song(sung.id, Some(copy(base, "Mine")))]);
    let created = create(&storage, mine).expect("create");
    let emptied = plan_of(vec![ItemContent::Song(SongContent::default())]);
    let saved = save(&storage, &created, emptied).expect("empty");
    // Only the current revision keeps an Arrangement.
    bounded(storage.archive_arrangement(sung.id)).expect("archive");
    let target = RecordRef::Arrangement(sung.id);
    let facts = bounded(storage.deletion_facts(target)).expect("facts");
    assert_eq!(facts.references, vec![]);
    bounded(storage.delete_arrangement(sung.id, facts.head)).expect("delete");
    assert_eq!(
        restore(&storage, &created, &saved),
        Err(StorageError::MissingReference {
            kind: RecordKind::Arrangement,
            id: sung.id.entity(),
        })
    );
    assert_eq!(read(&storage, created.plan.id()), saved);
    close(storage);
}

#[test]
fn a_theme_is_counted_for_an_item_of_any_kind() {
    let dir = TempDir::new("theme");
    let storage = open(&dir);
    let background = Background::Solid(Rgb { r: 1, g: 2, b: 3 });
    let theme = bounded(storage.create_theme(NewTheme {
        name: "Plain".to_owned(),
        settings: ordo_black().settings().with_background(background),
        background: None,
    }))
    .expect("theme")
    .theme
    .id();
    for (content, plans) in empty_kinds().into_iter().zip(1..) {
        let item = PlanItem::added(item_id(1000 + plans), "Themed".into(), content).expect("item");
        let themed = PlanItem::restore(PlanItemParts {
            theme: Some(theme),
            ..item.parts().clone()
        })
        .expect("themed");
        let content = plan_in(2000 + plans, vec![themed]);
        create(&storage, content).expect("create");
        let expected = usize::try_from(plans).expect("few");
        assert_eq!(bounded(storage.mass_plans_using_theme(theme)), Ok(expected));
    }
    close(storage);
}

#[test]
fn an_entry_that_only_an_old_revision_of_an_item_links_cannot_be_deleted() {
    let dir = TempDir::new("old-entry");
    let storage = open(&dir);
    let prayer = bounded(storage.create_response_entry(ResponseEntryContent {
        name: "Greeting".to_owned(),
        content: words("one"),
    }))
    .expect("response")
    .entry;
    let slides = bounded(
        storage.create_general_presentation(GeneralPresentationContent {
            name: "Notices".to_owned(),
            content: slide(body("one")),
        }),
    )
    .expect("presentation")
    .entry;
    let header = || HeaderChoice::Inherit;
    let context = || Some("Slowly".into());
    let mut linked = plan_of(vec![
        ItemContent::Response {
            header: header(),
            chosen: true,
            source: EntrySource::Linked(prayer.id()),
        },
        ItemContent::GeneralPresentation {
            context: context(),
            source: EntrySource::Changed {
                entry: slides.id(),
                base: slides.revision(),
                content: slide(body("mine")),
            },
        },
    ]);
    let bound = LinkedEntry::Response(prayer.id());
    linked.bindings.insert(bound, prayer.revision());
    let created = create(&storage, linked).expect("create");
    // Now each item has content for this Mass only.
    let own = plan_of(vec![
        ItemContent::Response {
            header: header(),
            chosen: false,
            source: EntrySource::Own(words("mine")),
        },
        ItemContent::GeneralPresentation {
            context: context(),
            source: EntrySource::Own(slide(body("mine"))),
        },
    ]);
    save(&storage, &created, own).expect("own");

    let referenced = StorageError::ReusableContentRefused(ReusableContentError::Referenced(vec![
        ReferenceKind::MassPlan,
    ]));
    let uses = bounded(storage.response_entry_uses(prayer.id())).expect("uses");
    assert_eq!(uses.mass_plans, 0);
    bounded(storage.archive_response_entry(prayer.id())).expect("archive");
    assert_eq!(
        bounded(storage.delete_response_entry(prayer.id())),
        Err(referenced.clone())
    );
    bounded(storage.archive_general_presentation(slides.id())).expect("archive");
    assert_eq!(
        bounded(storage.delete_general_presentation(slides.id())),
        Err(referenced)
    );
    close(storage);
}

#[test]
fn pictures_of_content_for_this_mass_only_are_checked_and_kept() {
    let dir = TempDir::new("own-pictures");
    let storage = open(&dir);
    let image = upload(&storage, "image");
    let absent: ManagedAssetId = uuid(998).parse().expect("id");
    assert_eq!(
        create(&storage, plan_of(vec![notices(picture(absent))])),
        Err(StorageError::MissingReference {
            kind: RecordKind::ManagedAsset,
            id: absent.entity(),
        })
    );
    let created = create(&storage, plan_of(vec![notices(picture(image))])).expect("create");
    let kept: String = dir
        .db()
        .query_row(
            "SELECT asset_id FROM mass_plan_revision_image WHERE revision_id = ?1",
            params![created.plan.revision().to_string()],
            |row| row.get(0),
        )
        .expect("one picture");
    assert_eq!(kept, image.to_string());
    close(storage);
}

/// Rewrites one revision's stored text, keeping its hash true so that only the
/// content check can refuse it.
fn rewrite(dir: &TempDir, revision: RevisionId, from: &str, to: &str) {
    let text = dir.content_of(revision);
    let changed = text.replacen(from, to, 1);
    assert_ne!(changed, text, "the change must alter the document");
    let hash: String = Sha256::digest(changed.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    dir.db()
        .execute(
            "UPDATE mass_plan_revision SET content = ?2, content_sha256 = ?3 WHERE id = ?1",
            params![revision.to_string(), changed, hash],
        )
        .expect("rewrite");
}

/// Checks that each change to the text of `bad` makes that plan damaged and
/// leaves `good` readable. The storage must be closed.
fn assert_damage(
    dir: &TempDir,
    bad: &MassPlanRecord,
    good: &MassPlanRecord,
    cases: &[(&str, &str)],
) {
    let revision = bad.plan.revision();
    let whole = dir.content_of(revision);
    for (from, to) in cases {
        rewrite(dir, revision, from, to);
        let storage = open(dir);
        let list = bounded(storage.mass_plans()).expect("list");
        assert_eq!(list.plans, vec![good.clone()], "{from}");
        assert_eq!(list.damaged.len(), 1, "{from}");
        assert_eq!(
            list.damaged[0].error,
            StorageError::RevisionIntegrity { id: revision },
            "{from}"
        );
        close(storage);
        let changed = dir.content_of(revision);
        rewrite(dir, revision, &changed, &whole);
    }
    let storage = open(dir);
    assert_eq!(&read(&storage, bad.plan.id()), bad);
    close(storage);
}

#[test]
fn item_content_this_build_would_not_write_is_damage_of_its_plan_alone() {
    let dir = TempDir::new("damage");
    let storage = open(&dir);
    let (sung, base) = arrangement(&storage, "Gloria");
    let bad = create(&storage, plan_of(every_kind(sung.id, base))).expect("create");
    let good = create(&storage, plan_in(20, Vec::new())).expect("create");
    close(storage);
    let arrangement = format!("\"arrangement\":\"{}\"", sung.id);
    let from_base = format!("\"base\":\"{base}\"");
    let based = format!("\"local\":{{\"base\":\"{base}\"");
    let linked = format!("\"response_prayer\":{{\"entry\":\"{base}\"");
    let cases = [
        // A copy of no Arrangement.
        (arrangement.as_str(), "\"arrangement\":null"),
        // Lyrics without a base beside an Arrangement.
        (from_base.as_str(), "\"base\":null"),
        // Two verses or two Cues under one identity.
        ("-000000000072\"", "-000000000071\""),
        ("-000000000082\"", "-000000000081\""),
        // An entry the operator chose where there is none.
        ("\"chosen\":false", "\"chosen\":true"),
        ("\"moment\":\"Entrance\"", "\"moment\":\" \""),
        // A base without an entry, and an entry without a base.
        ("\"local\":{\"base\":null", based.as_str()),
        ("\"response_prayer\":{\"entry\":null", linked.as_str()),
        // The Psalm is its own kind.
        ("\"role\":\"gospel\"", "\"role\":\"responsorial_psalm\""),
        // A blank text is stored as absent.
        ("\"title\":\"For today\"", "\"title\":\" \""),
        ("\"text\":\"In those days\"", "\"text\":\"\""),
        // Content of another kind, and a field no kind has.
        ("\"content\":\"blackout\"", "\"content\":\"song\""),
        ("\"shown\":false", "\"shown\":false,\"glow\":1"),
        // A sequence that places an unknown section.
        (
            "\"section\":\"00000000-0000-4000-8000-000000000041\"",
            "\"section\":\"00000000-0000-4000-8000-000000000049\"",
        ),
        // An image in a Custom sequence.
        (
            "\"text\":{\"header\":null,\"body\":\"Light\",\"footer\":null}",
            "\"image\":{\"asset\":null,\"header\":null,\"caption\":null,\"description\":null}",
        ),
    ];
    assert_damage(&dir, &bad, &good, &cases);
}
