//! T3.6b Celebration and Mass plan storage acceptance tests. Every await runs
//! under a 10 s bound. Databases live in unique temporary directories.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    ArrangementId, ChoirId, EntityId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId,
    MassSectionId, MassTemplateId, RevisionId, ThemeId, Timestamp,
};
use domain::mass_planning::{
    CelebrationDetails, ChosenSong, ConditionalRule, EntryRevisions, EntrySource, Evaluation,
    HeaderChoice, HydrateCelebration, HydratePlan, Inclusion, ItemContent, LinkedEntry,
    LiturgicalColor, LiturgicalDay, MassPlanError, MassPlans, Outcome, Override, PlanDetails,
    PlanItem, PlanItemParts, PlanRecord, PsalmContent, ReadingContent, ReadingRole, Reason,
    Requirement, RuleMode, Schedule, Season, SongContent, TemplateProvenance, ThemeOwner,
    TitleAppearance, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft, SectionError};
use domain::reusable_content::{LiturgicalRole, PresentationContent, ResponseContent};
use domain::revisions::RevisionKind;
use domain::song_library::{DurableReference, RecordRef};
use domain::themes::{Background, FocalPoint, Overlay, Rgb, ordo_black};
use futures_lite::future::block_on;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use storage::{
    ArrangementRecord, AssetUpload, CelebrationRecord, GeneralPresentationContent, MassPlanContent,
    MassPlanRecord, NewArrangement, NewChoir, NewSection, NewSong, NewTheme, RecordKind,
    ResponseEntryContent, ShutdownOutcome, Storage, StorageConfig, StorageError, ThemeRecord,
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
            "ordo-plans-tests-{tag}-{}-{}-{nanos}",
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

    /// Every plan and Celebration row and revision.
    fn counts(&self) -> [i64; 4] {
        [
            "celebration",
            "celebration_revision",
            "mass_plan",
            "mass_plan_revision",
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

fn section_id(n: u32) -> MassSectionId {
    uuid(n).parse().expect("id")
}

fn item_id(n: u32) -> MassItemId {
    uuid(n).parse().expect("id")
}

fn session(n: u32) -> HistorySessionId {
    uuid(n).parse().expect("id")
}

fn entity(text: impl ToString) -> EntityId {
    EntityId::parse(&text.to_string()).expect("id")
}

fn date(text: &str) -> CivilDate {
    CivilDate::parse(text).expect("date")
}

fn schedule(day: &str) -> Schedule {
    Schedule {
        date: date(day),
        time: CivilTime::new(9, 30).expect("time"),
        anticipated: false,
    }
}

fn christmas() -> CelebrationDetails {
    CelebrationDetails {
        date: date("2026-12-25"),
        title: "Christmas".to_owned(),
        season: Some(Season::Christmas),
        color: Some(LiturgicalColor::White),
        day: Some(LiturgicalDay::Solemnity),
        tags: vec!["Fiesta".to_owned(), "Youth".to_owned()],
    }
}

fn celebrate(storage: &Storage, title: &str) -> CelebrationRecord {
    let details = CelebrationDetails::new(date("2026-12-25"), title);
    bounded(storage.create_celebration(details)).expect("celebration")
}

fn unconditional() -> Inclusion {
    Inclusion::new(Evaluation {
        outcome: Outcome::Included,
        reason: Reason::Unconditional,
    })
}

fn built(
    n: u32,
    title: &str,
    requirement: Requirement,
    inclusion: Inclusion,
    theme: Option<ThemeId>,
    content: ItemContent,
) -> PlanItem {
    PlanItem::restore(PlanItemParts {
        id: item_id(n),
        title: title.into(),
        own_title: false,
        requirement,
        inclusion,
        theme,
        needs_review: false,
        content,
    })
    .expect("plan item")
}

fn song(moment: Option<&str>, arrangement: Option<ArrangementId>) -> ItemContent {
    ItemContent::Song(SongContent {
        moment: moment.map(str::to_owned),
        song: arrangement.map(ChosenSong::library),
        ..SongContent::default()
    })
}

fn reading(role: ReadingRole, reference: Option<&str>, text: Option<&str>) -> ItemContent {
    ItemContent::Reading {
        role: Some(role),
        own_exchanges: false,
        reading: ReadingContent {
            reference: reference.map(str::to_owned),
            text: text.map(Into::into),
            ..ReadingContent::default()
        },
    }
}

fn hold(n: u32) -> PlanItem {
    built(
        n,
        "Silence",
        Requirement::Always,
        unconditional(),
        None,
        ItemContent::Hold,
    )
}

/// One section, `n`, holding `items`.
fn sections_of(n: u32, items: Vec<PlanItem>) -> MassSections<PlanItem> {
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(n), "Gathering")]).expect("sections");
    for (index, item) in items.into_iter().enumerate() {
        sections.add_item(section_id(n), index, item).expect("add");
    }
    sections
}

/// A plan of one Hold, in section `n`.
fn simple(n: u32) -> MassPlanContent {
    MassPlanContent {
        schedule: schedule("2026-12-25"),
        language: "English".to_owned(),
        details: PlanDetails::default(),
        template: None,
        title_cue: TitleCue::default(),
        sections: sections_of(n, vec![hold(n + 1)]),
        bindings: EntryRevisions::new(),
    }
}

fn create(storage: &Storage, celebration: &CelebrationRecord, n: u32) -> MassPlanRecord {
    bounded(storage.create_mass_plan(celebration.celebration.id(), simple(n))).expect("plan")
}

fn content(record: &MassPlanRecord) -> MassPlanContent {
    MassPlanContent::from(&record.plan)
}

fn noted(record: &MassPlanRecord, notes: &str) -> MassPlanContent {
    let mut changed = content(record);
    changed.details.notes = Some(notes.to_owned());
    changed
}

fn save(storage: &Storage, from: &MassPlanRecord, content: MassPlanContent) -> MassPlanRecord {
    bounded(storage.save_mass_plan(from.plan.id(), content, session(900), from.plan.revision()))
        .expect("save")
}

fn arrangement(storage: &Storage, choirs: Vec<ChoirId>) -> ArrangementRecord {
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
        choirs,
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

fn choir(storage: &Storage) -> ChoirId {
    bounded(storage.create_choir(NewChoir {
        name: "Koro".to_owned(),
        short_label: None,
        languages: Vec::new(),
        notes: None,
    }))
    .expect("choir")
    .id
}

fn pictured_theme(storage: &Storage) -> ThemeRecord {
    let unstored: ManagedAssetId = uuid(999).parse().expect("id");
    let settings = ordo_black().settings().with_background(picture(unstored));
    bounded(storage.create_theme(NewTheme {
        name: "Pictured".to_owned(),
        settings,
        background: Some(AssetUpload {
            media_type: "image/png".to_owned(),
            bytes: vec![1, 2, 3],
        }),
    }))
    .expect("theme")
}

fn picture(asset: ManagedAssetId) -> Background {
    Background::Image {
        asset,
        focal: FocalPoint::new(30, 70).expect("focal"),
        overlay: None,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    }
}

/// The records a plan can name, all stored.
struct Named {
    arrangement: ArrangementId,
    choir: ChoirId,
    theme: ThemeId,
    asset: ManagedAssetId,
}

fn named(storage: &Storage) -> Named {
    let choir = choir(storage);
    let theme = pictured_theme(storage);
    Named {
        arrangement: arrangement(storage, Vec::new()).id,
        choir,
        theme: theme.theme.id(),
        asset: theme.background.expect("asset").id,
    }
}

const TEMPLATE: u32 = 730;

/// Content using every filling, header, outcome, reason and override.
fn every_value(named: &Named) -> MassPlanContent {
    let rule = |mode, days: &[LiturgicalDay], seasons: &[Season]| {
        ConditionalRule::new(mode, days.iter().copied(), seasons.iter().copied()).expect("rule")
    };
    // A conditional item's result comes from its own rule.
    let conditional = |n, title: &str, rule: ConditionalRule, day, season, content, choice| {
        let context = domain::mass_planning::CelebrationContext { day, season };
        let mut inclusion = Inclusion::new(rule.evaluate(context));
        inclusion.set_override(choice);
        let requirement = Requirement::Conditional(rule);
        built(n, title, requirement, inclusion, None, content)
    };
    let psalm = ItemContent::Psalm {
        header: HeaderChoice::Own("Tugon".to_owned()),
        psalm: PsalmContent {
            reference: Some("Ps 98".to_owned()),
            refrain: Some("Sing".to_owned()),
            ..PsalmContent::default()
        },
    };
    let prayer = ItemContent::Response {
        header: HeaderChoice::Hide,
        chosen: true,
        source: EntrySource::Linked(uuid(701).parse().expect("id")),
    };
    let only_sunday = rule(RuleMode::IncludeOnlyOn, &[LiturgicalDay::Sunday], &[]);
    let not_lent = rule(RuleMode::OmitOn, &[], &[Season::Lent]);
    let all_but = rule(
        RuleMode::OmitOn,
        &[
            LiturgicalDay::Solemnity,
            LiturgicalDay::Feast,
            LiturgicalDay::Weekday,
        ],
        &[
            Season::Advent,
            Season::Christmas,
            Season::OrdinaryTime,
            Season::Easter,
        ],
    );
    let marked = PlanItem::restore(PlanItemParts {
        needs_review: true,
        ..conditional(
            102,
            "Psalm",
            only_sunday.clone(),
            Some(LiturgicalDay::Sunday),
            None,
            psalm,
            Some(Override::Omit),
        )
        .parts()
        .clone()
    })
    .expect("marked item");
    let items = vec![
        built(
            101,
            "Entrance",
            Requirement::Required,
            unconditional(),
            Some(ordo_black().id()),
            song(Some("Entrance"), Some(named.arrangement)),
        ),
        marked,
        conditional(
            103,
            "Second Reading",
            only_sunday.clone(),
            None,
            None,
            reading(ReadingRole::SecondReading, Some("Heb 1"), None),
            Some(Override::Include),
        ),
        conditional(
            104,
            "Sequence",
            only_sunday,
            Some(LiturgicalDay::Weekday),
            None,
            reading(ReadingRole::GospelAcclamation, None, Some("Alleluia")),
            None,
        ),
        conditional(
            105,
            "Gloria",
            not_lent,
            None,
            Some(Season::Lent),
            song(None, Some(named.arrangement)),
            None,
        ),
        built(
            106,
            "Creed",
            Requirement::Always,
            unconditional(),
            Some(named.theme),
            prayer,
        ),
        hold(107),
        built(
            108,
            "First Reading",
            Requirement::Optional,
            unconditional(),
            None,
            reading(ReadingRole::FirstReading, None, None),
        ),
        built(
            109,
            "Gospel",
            Requirement::Required,
            unconditional(),
            None,
            reading(ReadingRole::Gospel, None, None),
        ),
        conditional(
            110,
            "Notices",
            all_but,
            Some(LiturgicalDay::Sunday),
            Some(Season::Lent),
            ItemContent::GeneralPresentation {
                context: None,
                source: EntrySource::Linked(uuid(702).parse().expect("id")),
            },
            None,
        ),
    ];
    let mut sections = MassSections::new(vec![
        SectionDraft::new(section_id(1), "Word"),
        SectionDraft::new(section_id(2), "Empty"),
    ])
    .expect("sections");
    for (index, item) in items.into_iter().enumerate() {
        sections.add_item(section_id(1), index, item).expect("add");
    }
    MassPlanContent {
        schedule: Schedule {
            date: date("2026-12-24"),
            time: CivilTime::new(18, 0).expect("time"),
            anticipated: true,
        },
        language: "Tagalog".to_owned(),
        details: PlanDetails {
            choir: Some(named.choir),
            presider: Some("Fr. Jose".to_owned()),
            location: Some("Chapel".to_owned()),
            notes: Some("Bring candles".to_owned()),
            theme: Some(named.theme),
            response_header: Some("R.".to_owned()),
            psalm_header: Some("Salmo".to_owned()),
        },
        template: Some(TemplateProvenance {
            template: uuid(TEMPLATE).parse().expect("id"),
            revision: uuid(TEMPLATE + 1).parse().expect("id"),
        }),
        title_cue: TitleCue {
            enabled: false,
            title: Some("Pasko".to_owned()),
            appearance: TitleAppearance::Background(picture(named.asset)),
        },
        bindings: [
            (
                LinkedEntry::Response(uuid(701).parse().expect("id")),
                uuid(703).parse().expect("id"),
            ),
            (
                LinkedEntry::Presentation(uuid(702).parse().expect("id")),
                uuid(704).parse().expect("id"),
            ),
        ]
        .into(),
        sections,
    }
}

/// `ARRANGEMENT`, `CHOIR`, `THEME`, `BLACK` and `ASSET` stand for identities
/// drawn by the store.
const PLAN_LITERAL: &str = concat!(
    r#"{"schema_version":1,"schedule":{"date":"2026-12-24","time":"18:00","anticipated":true},"#,
    r#""language":"Tagalog","details":{"choir":"CHOIR","presider":"Fr. Jose","#,
    r#""location":"Chapel","notes":"Bring candles","theme":"THEME","#,
    r#""response_header":"R.","psalm_header":"Salmo"},"#,
    r#""template":{"source":"00000000-0000-4000-8000-000000000730","#,
    r#""revision":"00000000-0000-4000-8000-000000000731"},"#,
    r##""title_cue":{"enabled":false,"title":"Pasko","appearance":{"background":{"image":{"##,
    r##""asset":"ASSET","focal":{"x":30,"y":70},"overlay":null,"fallback":"#010203"}}}},"##,
    r#""bindings":[{"entry":{"response":"00000000-0000-4000-8000-000000000701"},"#,
    r#""revision":"00000000-0000-4000-8000-000000000703"},"#,
    r#"{"entry":{"presentation":"00000000-0000-4000-8000-000000000702"},"#,
    r#""revision":"00000000-0000-4000-8000-000000000704"}],"#,
    r#""sections":[{"id":"00000000-0000-4000-8000-000000000001","label":"Word","items":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000101","title":"Entrance","own_title":false,"#,
    r#""requirement":"required","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":"BLACK","needs_review":false,"#,
    r#""content":{"song":{"moment":"Entrance","arrangement":"ARRANGEMENT","#,
    r#""identification":{"shown":true,"title":null,"credits":null},"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000102","title":"Psalm","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"included","#,
    r#""reason":{"matched":{"day":"sunday","season":null}},"operator":"omit"},"#,
    r#""theme":null,"needs_review":true,"#,
    r#""content":{"psalm":{"header":{"own":"Tugon"},"reference":"Ps 98","refrain":"Sing","#,
    r#""verses":[],"projected":false}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000103","title":"Second Reading","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"unresolved","#,
    r#""reason":{"missing":{"day":true,"season":false}},"operator":"include"},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"second_reading","own_exchanges":false,"#,
    r#""title":null,"reference":"Heb 1","text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000104","title":"Sequence","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"omitted","reason":"not_matched","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"gospel_acclamation","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":"Alleluia","#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000105","title":"Gloria","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"omit_on","days":[],"seasons":["lent"]}},"#,
    r#""inclusion":{"outcome":"omitted","#,
    r#""reason":{"matched":{"day":null,"season":"lent"}},"operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"song":{"moment":null,"arrangement":"ARRANGEMENT","#,
    r#""identification":{"shown":true,"title":null,"credits":null},"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000106","title":"Creed","own_title":false,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":"THEME","needs_review":false,"#,
    r#""content":{"response_prayer":{"entry":"00000000-0000-4000-8000-000000000701","#,
    r#""header":"hide","chosen":true,"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000107","title":"Silence","own_title":false,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"content":"hold"},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000108","title":"First Reading","own_title":false,"#,
    r#""requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"first_reading","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000109","title":"Gospel","own_title":false,"#,
    r#""requirement":"required","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"gospel","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000110","title":"Notices","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"omit_on","#,
    r#""days":["solemnity","feast","weekday"],"#,
    r#""seasons":["advent","christmas","ordinary_time","easter"]}},"#,
    r#""inclusion":{"outcome":"included","reason":"not_matched","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"general_presentation":{"entry":"00000000-0000-4000-8000-000000000702","#,
    r#""context":null,"local":null}}}]},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000002","label":"Empty","items":[]}]}"#,
);

const CELEBRATION_LITERAL: &str = concat!(
    r#"{"schema_version":1,"date":"2026-12-25","title":"Christmas","season":"christmas","#,
    r#""color":"white","day":"solemnity","tags":["Fiesta","Youth"]}"#,
);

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

/// Runs `sql` with `id` bound to `?1`, past the schema's own checks.
fn tamper(dir: &TempDir, sql: &str, id: String) {
    let conn = dir.db();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON; PRAGMA foreign_keys = OFF")
        .expect("pragma");
    assert_eq!(conn.execute(sql, params![id]).expect("tamper"), 1);
}

/// Stores the two entries `every_value` links, as `uuid(701)` and `uuid(702)`.
fn linked_entries(dir: &TempDir) {
    let bytes = |n: u32| {
        let hex = uuid(n).replace('-', "");
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
    };
    // The second and fourth identities are the entries' revisions.
    let ids = vec![bytes(701), bytes(703), bytes(702), bytes(704)];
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
fn a_fresh_parish_has_no_celebration_or_plan() {
    let dir = TempDir::new("fresh");
    let storage = open(&dir);
    let celebrations = bounded(storage.celebrations()).expect("celebrations");
    assert_eq!(
        (celebrations.celebrations, celebrations.damaged),
        (vec![], vec![])
    );
    let plans = bounded(storage.mass_plans()).expect("plans");
    assert_eq!(
        (plans.plans, plans.damaged, plans.reserved),
        (vec![], vec![], vec![])
    );
    close(storage);
}

#[test]
fn every_value_survives_a_round_trip_and_a_reopen_as_the_pinned_document() {
    let dir = TempDir::new("round-trip");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = bounded(storage.create_celebration(christmas())).expect("celebration");
    assert_eq!(celebration.celebration.details(), &christmas());
    assert_eq!(celebration.created_at, celebration.edited_at);
    assert_eq!(
        stored_text(
            &dir,
            "celebration_revision",
            celebration.celebration.revision()
        ),
        CELEBRATION_LITERAL
    );
    let named = named(&storage);
    let values = every_value(&named);
    let mut given = values.clone();
    given.language = "tagalog".to_owned();
    let id = celebration.celebration.id();
    let created = bounded(storage.create_mass_plan(id, given)).expect("create");
    assert_eq!(content(&created), values);
    assert_eq!(created.plan.celebration(), id);
    let pinned = PLAN_LITERAL
        .replace("ARRANGEMENT", &named.arrangement.to_string())
        .replace("CHOIR", &named.choir.to_string())
        .replace("THEME", &named.theme.to_string())
        .replace("BLACK", &ordo_black().id().to_string())
        .replace("ASSET", &named.asset.to_string());
    assert_eq!(
        stored_text(&dir, "mass_plan_revision", created.plan.revision()),
        pinned
    );
    close(storage);

    let storage = open(&dir);
    assert_eq!(bounded(storage.celebration(id)), Ok(celebration.clone()));
    assert_eq!(
        bounded(storage.mass_plan(created.plan.id())),
        Ok(created.clone())
    );
    assert_eq!(
        bounded(storage.celebrations())
            .expect("celebrations")
            .celebrations,
        vec![celebration]
    );
    assert_eq!(
        bounded(storage.mass_plans()).expect("plans").plans,
        vec![created]
    );
    close(storage);
}

#[test]
fn every_color_season_day_and_title_appearance_is_stored_by_its_own_name() {
    use LiturgicalColor::{Black, Gold, Green, Red, Rose, Violet, White};
    use LiturgicalDay::{Feast, Solemnity, Sunday, Weekday};
    use Season::{Advent, Christmas, Easter, Lent, OrdinaryTime};
    let dir = TempDir::new("names");
    let storage = open(&dir);
    let colors = [
        (White, "white"),
        (Red, "red"),
        (Green, "green"),
        (Violet, "violet"),
        (Rose, "rose"),
        (Black, "black"),
        (Gold, "gold"),
    ];
    let seasons = [
        (Advent, "advent"),
        (Christmas, "christmas"),
        (OrdinaryTime, "ordinary_time"),
        (Lent, "lent"),
        (Easter, "easter"),
    ];
    let days = [
        (Sunday, "sunday"),
        (Solemnity, "solemnity"),
        (Feast, "feast"),
        (Weekday, "weekday"),
    ];
    for (index, (color, color_name)) in colors.into_iter().enumerate() {
        let (season, season_name) = seasons[index % seasons.len()];
        let (day, day_name) = days[index % days.len()];
        let mut details = christmas();
        (details.color, details.season, details.day) = (Some(color), Some(season), Some(day));
        let stored = bounded(storage.create_celebration(details.clone())).expect("create");
        assert_eq!(stored.celebration.details(), &details);
        let text = stored_text(&dir, "celebration_revision", stored.celebration.revision());
        for name in [color_name, season_name, day_name] {
            assert!(text.contains(&format!("\"{name}\"")), "{name} in {text}");
        }
    }

    let celebration = celebrate(&storage, "Sunday");
    let theme = pictured_theme(&storage).theme.id();
    for (n, appearance, stored) in [
        (10, TitleAppearance::Inherit, "\"appearance\":\"inherit\""),
        (
            20,
            TitleAppearance::Theme(theme),
            "\"appearance\":{\"theme\":",
        ),
    ] {
        let mut plan = simple(n);
        plan.title_cue.appearance = appearance.clone();
        let id = celebration.celebration.id();
        let record = bounded(storage.create_mass_plan(id, plan)).expect("create");
        assert_eq!(record.plan.title_cue().appearance, appearance);
        let text = stored_text(&dir, "mass_plan_revision", record.plan.revision());
        assert!(text.contains(stored), "{text}");
    }
    close(storage);
}

#[test]
fn a_save_adds_an_edit_revision_of_its_session_and_unchanged_content_adds_none() {
    let dir = TempDir::new("save");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let details = celebration.celebration.details().clone();
    let revision = celebration.celebration.revision();
    let unchanged = bounded(storage.save_celebration(id, details.clone(), session(1), revision));
    assert_eq!(unchanged, Ok(celebration.clone()));
    let created = create(&storage, &celebration, 10);
    let mut spelled = content(&created);
    spelled.language = "english".to_owned();
    assert_eq!(save(&storage, &created, spelled), created);
    assert_eq!(dir.counts(), [1, 1, 1, 1]);

    let saved = save(&storage, &created, noted(&created, "One"));
    let mut renamed = details;
    renamed.title = "Lord's Day".to_owned();
    bounded(storage.save_celebration(id, renamed.clone(), session(901), revision)).expect("save");

    let history = bounded(storage.mass_plan_history(created.plan.id())).expect("history");
    let states: Vec<_> = history
        .iter()
        .map(|entry| {
            let revision = entry.revision.as_ref().expect("readable");
            assert_eq!(entry.created_at, Some(revision.created_at));
            (entry.id, revision.parent, revision.kind, revision.session)
        })
        .collect();
    let (first, second) = (created.plan.revision(), saved.plan.revision());
    assert_eq!(
        states,
        vec![
            (first, None, RevisionKind::Creation, None),
            (second, Some(first), RevisionKind::Edit, Some(session(900))),
        ]
    );
    let history = bounded(storage.celebration_history(id)).expect("history");
    assert_eq!(history.len(), 2);
    let last = history[1].revision.as_ref().expect("readable");
    assert_eq!(
        (&last.content, last.parent, last.session),
        (&renamed, Some(revision), Some(session(901)))
    );
    close(storage);
}

#[test]
fn a_new_language_and_a_mass_theme_with_its_removed_override_are_each_saved_as_one_revision() {
    let dir = TempDir::new("language-theme");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let mut first = simple(10);
    let mut themed = hold(11).parts().clone();
    themed.theme = Some(ordo_black().id());
    first.sections = sections_of(10, vec![PlanItem::restore(themed).expect("item")]);
    let plan =
        bounded(storage.create_mass_plan(celebration.celebration.id(), first)).expect("plan");
    let id = plan.plan.id();
    let mut plans = MassPlans::hydrate(
        vec![HydrateCelebration::from(&celebration.celebration)],
        vec![HydratePlan::from(&plan.plan)],
        Vec::new(),
    )
    .expect("library");
    let theme = pictured_theme(&storage).theme.id();
    let next = |n: u32| uuid(n).parse::<RevisionId>().expect("id");
    let revisions = dir.rows("mass_plan_revision");

    plans
        .change_language(id, next(1), "Cebuano")
        .expect("language");
    let changed = MassPlanContent::from(plans.plan(id).expect("plan"));
    let saved = save(&storage, &plan, changed.clone());
    assert_eq!(content(&saved), changed);
    assert_eq!(saved.plan.language(), "Cebuano");
    assert_eq!(dir.rows("mass_plan_revision"), revisions + 1);

    let inherit = [ThemeOwner::Item(item_id(11))];
    plans
        .set_mass_theme(id, next(2), Some(theme), &inherit)
        .expect("theme");
    let changed = MassPlanContent::from(plans.plan(id).expect("plan"));
    save(&storage, &saved, changed.clone());
    assert_eq!(dir.rows("mass_plan_revision"), revisions + 2);
    close(storage);
    let storage = open(&dir);
    assert_eq!(
        content(&bounded(storage.mass_plan(id)).expect("plan")),
        changed
    );
    close(storage);
}

#[test]
fn a_write_from_a_stale_revision_conflicts_and_a_restore_always_writes() {
    let dir = TempDir::new("stale");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let old_celebration = celebration.celebration.revision();
    let mut renamed = celebration.celebration.details().clone();
    renamed.title = "Lord's Day".to_owned();
    let changed =
        bounded(storage.save_celebration(id, renamed.clone(), session(1), old_celebration))
            .expect("save");
    let created = create(&storage, &celebration, 10);
    let saved = save(&storage, &created, noted(&created, "One"));
    let (plan, old, latest) = (
        created.plan.id(),
        created.plan.revision(),
        saved.plan.revision(),
    );

    let before = dir.counts();
    let conflict = |entity_latest| StorageError::StaleRevision { entity_latest };
    assert_eq!(
        bounded(storage.save_mass_plan(plan, noted(&created, "Two"), session(1), old)),
        Err(conflict(latest))
    );
    assert_eq!(
        bounded(storage.restore_mass_plan_revision(old, old)),
        Err(conflict(latest))
    );
    let head = changed.celebration.revision();
    assert_eq!(
        bounded(storage.save_celebration(id, renamed, session(1), old_celebration)),
        Err(conflict(head))
    );
    assert_eq!(
        bounded(storage.restore_celebration_revision(old_celebration, old_celebration)),
        Err(conflict(head))
    );
    assert_eq!(dir.counts(), before);

    let restored = bounded(storage.restore_mass_plan_revision(old, latest)).expect("restore");
    assert_eq!(content(&restored), content(&created));
    let at = restored.plan.revision();
    let again = bounded(storage.restore_mass_plan_revision(at, at)).expect("restore same");
    let history = bounded(storage.mass_plan_history(plan)).expect("history");
    assert_eq!(history.len(), 4);
    let last = history[3].revision.as_ref().expect("readable");
    assert_eq!(history[3].id, again.plan.revision());
    assert_eq!(
        (last.kind, last.restored_from, last.session),
        (RevisionKind::Restoration, Some(at), None)
    );
    let restored = bounded(storage.restore_celebration_revision(old_celebration, head))
        .expect("restore celebration");
    assert_eq!(
        restored.celebration.details(),
        celebration.celebration.details()
    );
    close(storage);
}

#[test]
fn saving_a_celebration_leaves_every_plan_row_and_revision_byte_identical() {
    let dir = TempDir::new("untouched");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Christmas");
    create(&storage, &celebration, 10);
    create(&storage, &celebration, 20);
    let rows = |dir: &TempDir| -> Vec<String> {
        let conn = dir.db();
        let mut statement = conn
            .prepare(
                "SELECT quote(id) || quote(celebration_id) || quote(created_at) FROM mass_plan \
                 UNION ALL SELECT quote(id) || quote(plan_id) || quote(parent_id) || quote(kind) \
                 || quote(session_id) || quote(content) || quote(content_sha256) \
                 || quote(created_at) FROM mass_plan_revision",
            )
            .expect("prepare");
        let rows = statement.query_map([], |row| row.get(0)).expect("query");
        rows.map(|row| row.expect("row")).collect()
    };
    let before = rows(&dir);
    let mut moved = celebration.celebration.details().clone();
    moved.date = date("2027-01-03");
    let saved = bounded(storage.save_celebration(
        celebration.celebration.id(),
        moved,
        session(1),
        celebration.celebration.revision(),
    ))
    .expect("save");
    assert_eq!(rows(&dir), before);

    // A plan whose schedule no longer fits is not damaged and stays editable.
    let list = bounded(storage.mass_plans()).expect("plans");
    assert_eq!((list.plans.len(), list.damaged.len()), (2, 0));
    assert_eq!(saved.celebration.details().date, date("2027-01-03"));
    save(
        &storage,
        &list.plans[0],
        noted(&list.plans[0], "Still here"),
    );
    close(storage);
}

#[test]
fn a_write_the_rules_refuse_leaves_nothing() {
    let dir = TempDir::new("refused");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let first = create(&storage, &celebration, 10);
    let second = create(&storage, &celebration, 20);
    let before = dir.counts();
    let refused = |error| Err(StorageError::MassPlanRefused(error));
    let blank = CelebrationDetails::new(date("2026-12-25"), " ");
    assert_eq!(
        bounded(storage.create_celebration(blank)),
        Err(StorageError::MassPlanRefused(MassPlanError::BlankTitle))
    );
    let mut unlisted = simple(30);
    unlisted.language = "Klingon".to_owned();
    assert_eq!(
        bounded(storage.create_mass_plan(id, unlisted)),
        refused(MassPlanError::UnlistedLanguage("Klingon".to_owned()))
    );
    let mut blank = simple(30);
    blank.details.notes = Some(" ".to_owned());
    assert!(bounded(storage.create_mass_plan(id, blank)).is_err());
    let taken = MassPlanError::Section(SectionError::DuplicateSection(section_id(10)));
    assert_eq!(
        bounded(storage.create_mass_plan(id, simple(10))),
        refused(taken.clone())
    );
    let mut borrowed = content(&second);
    borrowed.sections = simple(10).sections;
    assert_eq!(
        bounded(storage.save_mass_plan(
            second.plan.id(),
            borrowed,
            session(1),
            second.plan.revision()
        )),
        refused(taken)
    );
    assert_eq!(
        bounded(storage.create_mass_plan(uuid(555).parse().expect("id"), simple(30))),
        Err(StorageError::MissingReference {
            kind: RecordKind::Celebration,
            id: entity(uuid(555)),
        })
    );
    assert_eq!(dir.counts(), before);
    assert_eq!(bounded(storage.mass_plan(first.plan.id())), Ok(first));
    let unknown: MassPlanId = uuid(999).parse().expect("id");
    assert_eq!(
        bounded(storage.mass_plan(unknown)),
        Err(StorageError::NotFound {
            kind: RecordKind::MassPlan,
            id: entity(unknown)
        })
    );
    close(storage);
}

fn missing(kind: RecordKind, id: impl ToString) -> StorageError {
    StorageError::MissingReference {
        kind,
        id: entity(id),
    }
}

/// Content naming one record that is not stored, and the refusal it earns.
fn dangling(n: u32) -> Vec<(MassPlanContent, StorageError)> {
    let gone = uuid(600);
    let mut choir = simple(n);
    choir.details.choir = Some(gone.parse().expect("id"));
    let mut theme = simple(n);
    theme.details.theme = Some(gone.parse().expect("id"));
    let mut cue = simple(n);
    cue.title_cue.appearance = TitleAppearance::Theme(gone.parse().expect("id"));
    let mut image = simple(n);
    image.title_cue.appearance = TitleAppearance::Background(picture(gone.parse().expect("id")));
    let filled = built(
        n + 1,
        "Entrance",
        Requirement::Required,
        unconditional(),
        None,
        song(Some("Entrance"), Some(gone.parse().expect("id"))),
    );
    let mut song_slot = simple(n);
    song_slot.sections = sections_of(n, vec![filled]);
    let themed = built(
        n + 1,
        "Silence",
        Requirement::Always,
        unconditional(),
        Some(gone.parse().expect("id")),
        ItemContent::Hold,
    );
    let mut item_theme = simple(n);
    item_theme.sections = sections_of(n, vec![themed]);
    let fixed = built(
        n + 1,
        "Gloria",
        Requirement::Required,
        unconditional(),
        None,
        song(None, Some(gone.parse().expect("id"))),
    );
    let mut fixed_song = simple(n);
    fixed_song.sections = sections_of(n, vec![fixed]);
    vec![
        (item_theme, missing(RecordKind::Theme, &gone)),
        (fixed_song, missing(RecordKind::Arrangement, &gone)),
        (choir, missing(RecordKind::Choir, &gone)),
        (theme, missing(RecordKind::Theme, &gone)),
        (cue, missing(RecordKind::Theme, &gone)),
        (image, missing(RecordKind::ManagedAsset, &gone)),
        (song_slot, missing(RecordKind::Arrangement, &gone)),
    ]
}

#[test]
fn a_new_link_to_a_record_that_does_not_exist_is_refused_and_writes_nothing() {
    let dir = TempDir::new("dangling");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let plan = create(&storage, &celebration, 10);
    let before = dir.counts();
    for (content, error) in dangling(30) {
        let id = celebration.celebration.id();
        assert_eq!(bounded(storage.create_mass_plan(id, content)), Err(error));
    }
    for (content, error) in dangling(10) {
        let (id, revision) = (plan.plan.id(), plan.plan.revision());
        assert_eq!(
            bounded(storage.save_mass_plan(id, content, session(1), revision)),
            Err(error)
        );
    }
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_link_already_current_may_stay_but_restoring_it_anew_is_refused() {
    let dir = TempDir::new("lost");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let linked = choir(&storage);
    let mut values = simple(10);
    values.details.choir = Some(linked);
    let id = celebration.celebration.id();
    let created = bounded(storage.create_mass_plan(id, values)).expect("create");
    close(storage);
    tamper(&dir, "DELETE FROM choir WHERE id = ?1", linked.to_string());

    let storage = open(&dir);
    let kept = save(&storage, &created, noted(&created, "Kept"));
    let mut unlinked = content(&kept);
    unlinked.details.choir = None;
    let latest = save(&storage, &kept, unlinked);
    let before = dir.counts();
    assert_eq!(
        bounded(
            storage.restore_mass_plan_revision(created.plan.revision(), latest.plan.revision())
        ),
        Err(missing(RecordKind::Choir, linked))
    );
    assert_eq!(dir.counts(), before);
    close(storage);
}

#[test]
fn a_write_that_fails_midway_keeps_the_old_state() {
    let dir = TempDir::new("midway");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let plan = create(&storage, &celebration, 10);
    let before = dir.counts();
    let injected = StorageError::Sqlite("injected write failure".to_owned());
    let arm = |step| bounded(storage.inject_write_failure(step)).expect("arm");
    for step in [1, 2] {
        arm(step);
        assert_eq!(
            bounded(storage.create_celebration(christmas())),
            Err(injected.clone()),
            "step {step}"
        );
        arm(step);
        assert_eq!(
            bounded(storage.create_mass_plan(celebration.celebration.id(), simple(30))),
            Err(injected.clone()),
            "step {step}"
        );
    }
    // The third write is the first identity row.
    let identities = dir.rows("mass_plan_identity");
    arm(3);
    assert_eq!(
        bounded(storage.create_mass_plan(celebration.celebration.id(), simple(30))),
        Err(injected.clone())
    );
    assert_eq!(dir.rows("mass_plan_identity"), identities);
    arm(1);
    assert_eq!(
        bounded(storage.save_mass_plan(
            plan.plan.id(),
            noted(&plan, "Other"),
            session(1),
            plan.plan.revision()
        )),
        Err(injected.clone())
    );
    arm(1);
    assert_eq!(
        bounded(storage.save_celebration(
            celebration.celebration.id(),
            christmas(),
            session(1),
            celebration.celebration.revision()
        )),
        Err(injected)
    );
    assert_eq!(dir.counts(), before);
    assert_eq!(bounded(storage.mass_plan(plan.plan.id())), Ok(plan));
    close(storage);
}

/// Damages one plan and checks that it alone is reported.
fn assert_plan_damage(tag: &str, damage: impl Fn(&TempDir, &MassPlanRecord)) {
    let dir = TempDir::new(tag);
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let bad = create(&storage, &celebration, 10);
    let good = create(&storage, &celebration, 20);
    close(storage);
    damage(&dir, &bad);

    let storage = open(&dir);
    let error = StorageError::RevisionIntegrity {
        id: bad.plan.revision(),
    };
    let list = bounded(storage.mass_plans()).expect("list");
    assert_eq!(list.plans, vec![good], "{tag}");
    assert_eq!(list.damaged.len(), 1, "{tag}");
    assert_eq!(list.damaged[0].id, bad.plan.id());
    assert_eq!(
        list.damaged[0].celebration,
        Some(celebration.celebration.id())
    );
    assert_eq!(list.damaged[0].error, error, "{tag}");
    assert_eq!(
        bounded(storage.mass_plan(bad.plan.id())),
        Err(error),
        "{tag}"
    );
    close(storage);
}

#[test]
fn a_plan_document_this_build_would_not_write_is_damage_of_that_plan_alone() {
    let cases = [
        ("field", "\"sections\":", "\"glow\":1,\"sections\":"),
        ("version", "\"schema_version\":1", "\"schema_version\":2"),
        ("enum", "\"inherit\"", "\"maybe\""),
        ("date", "2026-12-25", "2026-13-25"),
        ("time", "09:30", "29:30"),
        ("language", "\"English\"", "\"english\""),
        ("notes", "\"notes\":null", "\"notes\":\" \""),
        // An item without a rule cannot have been omitted by one.
        (
            "result",
            "\"outcome\":\"included\"",
            "\"outcome\":\"omitted\"",
        ),
        (
            "content",
            "\"content\":\"hold\"",
            "\"content\":{\"custom_sequence\":[{\"wait\":{\"label\":\" \"}}]}",
        ),
        ("space", "{\"schema_version\"", "{ \"schema_version\""),
    ];
    for (tag, from, to) in cases {
        assert_plan_damage(tag, |dir, bad| {
            rewrite(dir, "mass_plan_revision", bad.plan.revision(), |text| {
                text.replacen(from, to, 1)
            });
        });
    }
    assert_plan_damage("utf8", |dir, bad| {
        tamper(
            dir,
            "UPDATE mass_plan_revision SET content = CAST(X'ff' AS TEXT) WHERE id = ?1",
            bad.plan.revision().to_string(),
        );
    });
    assert_plan_damage("title-asset", |dir, bad| {
        tamper(
            dir,
            "UPDATE mass_plan_revision SET title_asset_id = '00000000-0000-4000-8000-000000000999' \
             WHERE id = ?1",
            bad.plan.revision().to_string(),
        );
    });
    assert_plan_damage("row", |dir, bad| {
        tamper(
            dir,
            "UPDATE mass_plan SET created_at = CAST(X'ff' AS TEXT) WHERE id = ?1",
            bad.plan.id().to_string(),
        );
    });
}

#[test]
fn a_damaged_celebration_damages_only_its_own_plans_until_an_earlier_revision_returns() {
    let cases = [
        ("field", "\"tags\":", "\"glow\":1,\"tags\":"),
        ("version", "\"schema_version\":1", "\"schema_version\":2"),
        ("title", "\"Lord's Day\"", "\" \""),
        ("color", "\"color\":null", "\"color\":\"pink\""),
    ];
    for (tag, from, to) in cases {
        let dir = TempDir::new(tag);
        let storage = open(&dir);
        let bad = celebrate(&storage, "Sunday");
        let good = celebrate(&storage, "Feast");
        let id = bad.celebration.id();
        let mut renamed = bad.celebration.details().clone();
        renamed.title = "Lord's Day".to_owned();
        let first = bad.celebration.revision();
        let saved =
            bounded(storage.save_celebration(id, renamed, session(1), first)).expect("save");
        let lost = create(&storage, &bad, 10);
        let kept = create(&storage, &good, 20);
        close(storage);
        let head = saved.celebration.revision();
        rewrite(&dir, "celebration_revision", head, |text| {
            text.replacen(from, to, 1)
        });

        let storage = open(&dir);
        let error = StorageError::RevisionIntegrity { id: head };
        let celebrations = bounded(storage.celebrations()).expect("celebrations");
        assert_eq!(celebrations.celebrations, vec![good], "{tag}");
        assert_eq!(celebrations.damaged[0].id, id);
        assert_eq!(celebrations.damaged[0].error, error);
        assert_eq!(celebrations.damaged[0].edited_at, Some(saved.edited_at));
        let plans = bounded(storage.mass_plans()).expect("plans");
        assert_eq!(plans.plans, vec![kept], "{tag}");
        assert_eq!(plans.damaged[0].id, lost.plan.id());
        assert_eq!(plans.damaged[0].error, error);
        assert_eq!(
            bounded(storage.create_mass_plan(id, simple(30))),
            Err(error.clone())
        );
        let history = bounded(storage.celebration_history(id)).expect("history");
        assert_eq!(history[1].revision, Err(error));
        // A plan's own history does not need its Celebration.
        let history = bounded(storage.mass_plan_history(lost.plan.id())).expect("plan history");
        let readable = history[0].revision.as_ref().expect("readable");
        assert_eq!(readable.content, content(&lost));
        bounded(storage.restore_celebration_revision(first, head)).expect("restore");
        assert_eq!(bounded(storage.mass_plan(lost.plan.id())), Ok(lost));
        close(storage);
    }
}

#[test]
fn a_damaged_latest_plan_revision_keeps_its_place_and_an_earlier_one_recovers_it() {
    let dir = TempDir::new("recover");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let created = create(&storage, &celebration, 10);
    let saved = save(&storage, &created, noted(&created, "One"));
    close(storage);
    let latest = saved.plan.revision();
    rewrite(&dir, "mass_plan_revision", latest, |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });

    let storage = open(&dir);
    let error = StorageError::RevisionIntegrity { id: latest };
    let history = bounded(storage.mass_plan_history(created.plan.id())).expect("history");
    assert!(history[0].revision.is_ok());
    assert_eq!(history[1].revision, Err(error.clone()));
    let list = bounded(storage.mass_plans()).expect("list");
    assert_eq!(list.damaged[0].edited_at, history[1].created_at);
    assert_eq!(
        bounded(storage.restore_mass_plan_revision(latest, latest)),
        Err(error)
    );
    let restored = bounded(storage.restore_mass_plan_revision(created.plan.revision(), latest))
        .expect("restore");
    assert_eq!(content(&restored), content(&created));
    close(storage);
}

#[test]
fn a_fork_a_loop_or_another_records_parent_is_reported_as_damage() {
    for (tag, links) in [
        ("loop", [(51, 52), (52, 51)]),
        ("fork", [(51, 0), (52, 60)]),
        ("foreign", [(51, 1), (52, 51)]),
    ] {
        let dir = TempDir::new(tag);
        let storage = open(&dir);
        let celebration = celebrate(&storage, "Sunday");
        let created = create(&storage, &celebration, 10);
        let other = create(&storage, &celebration, 20);
        close(storage);

        let conn = dir.db();
        if tag == "foreign" {
            // The schema itself keeps a chain inside its own plan.
            conn.execute_batch("PRAGMA foreign_keys = ON")
                .expect("pragma");
            let refused = conn.execute(
                "UPDATE mass_plan_revision SET kind = 'edit', parent_id = ?2, \
                 session_id = ?3 WHERE id = ?1",
                params![
                    created.plan.revision().to_string(),
                    other.plan.revision().to_string(),
                    uuid(900)
                ],
            );
            assert!(refused.is_err(), "{refused:?}");
        }
        conn.execute_batch("PRAGMA foreign_keys = OFF")
            .expect("pragma");
        for (revision, parent) in links {
            // 0 stands for the plan's root and 1 for another plan's.
            let parent = match parent {
                0 => created.plan.revision().to_string(),
                1 => other.plan.revision().to_string(),
                n => uuid(n),
            };
            conn.execute(
                "INSERT INTO mass_plan_revision (id, plan_id, parent_id, kind, session_id, \
                 content, content_sha256, created_at) \
                 SELECT ?1, plan_id, ?2, 'edit', ?4, content, content_sha256, created_at \
                 FROM mass_plan_revision WHERE id = ?3",
                params![
                    uuid(revision),
                    parent,
                    created.plan.revision().to_string(),
                    uuid(900)
                ],
            )
            .expect("insert");
        }
        drop(conn);

        let storage = open(&dir);
        let history = bounded(storage.mass_plan_history(created.plan.id()));
        assert!(
            matches!(history, Err(StorageError::RevisionIntegrity { .. })),
            "{tag}: {history:?}"
        );
        // A detached loop leaves one head, so only the history shows it.
        if tag == "fork" {
            let list = bounded(storage.mass_plans()).expect("list");
            assert_eq!(list.plans, vec![other], "{tag}");
        }
        close(storage);
    }
}

#[test]
fn a_current_plan_is_a_use_that_blocks_deleting_its_arrangement_and_song() {
    let dir = TempDir::new("uses");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let named = named(&storage);
    let linked = bounded(storage.arrangement(named.arrangement)).expect("arrangement");
    let id = celebration.celebration.id();
    let created = bounded(storage.create_mass_plan(id, every_value(&named))).expect("create");
    let used = vec![DurableReference::MassPlan(entity(created.plan.id()))];
    let uses = |target| bounded(storage.deletion_facts(target)).map(|facts| facts.references);
    let targets = [
        RecordRef::Arrangement(named.arrangement),
        RecordRef::Song(linked.song),
    ];
    for target in targets {
        assert_eq!(uses(target), Ok(used.clone()));
    }
    // Only the current revision counts.
    let mut unlinked = content(&created);
    let mut sections = unlinked.sections.clone();
    for item in [101, 105] {
        sections.remove_item(item_id(item)).expect("remove");
    }
    unlinked.sections = sections;
    let saved = save(&storage, &created, unlinked);
    for target in targets {
        assert_eq!(uses(target), Ok(vec![]));
    }
    let restored =
        bounded(storage.restore_mass_plan_revision(created.plan.revision(), saved.plan.revision()))
            .expect("restore");

    bounded(storage.archive_arrangement(named.arrangement)).expect("archive");
    let blocked = |storage: &Storage| {
        let target = RecordRef::Arrangement(named.arrangement);
        let facts = bounded(storage.deletion_facts(target)).expect("facts");
        assert_eq!(
            bounded(storage.delete_arrangement(named.arrangement, facts.head)),
            Err(StorageError::DeletionBlocked {
                references: used.clone(),
                children: Vec::new(),
            })
        );
    };
    blocked(&storage);
    close(storage);
    rewrite(
        &dir,
        "mass_plan_revision",
        restored.plan.revision(),
        |text| text.replacen("\"schema_version\":1", "\"schema_version\":2", 1),
    );
    let storage = open(&dir);
    assert!(bounded(storage.mass_plan(restored.plan.id())).is_err());
    blocked(&storage);
    close(storage);
}

#[test]
fn a_reading_that_spells_a_link_or_identity_pair_is_only_a_reading() {
    let dir = TempDir::new("spelled");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let linked = arrangement(&storage, Vec::new());
    let spelled = format!(
        "\"arrangement\":\"{}\" \"id\":\"{}\" \"theme\":\"{}\" \"source\":\"{}\"",
        linked.id,
        uuid(31),
        uuid(720),
        uuid(TEMPLATE)
    );
    let reading = built(
        11,
        "Gospel",
        Requirement::Required,
        unconditional(),
        None,
        reading(ReadingRole::Gospel, None, Some(&spelled)),
    );
    let mut values = simple(10);
    values.sections = sections_of(10, vec![reading]);
    let id = celebration.celebration.id();
    bounded(storage.create_mass_plan(id, values)).expect("create");

    let facts = bounded(storage.deletion_facts(RecordRef::Arrangement(linked.id))).expect("facts");
    assert_eq!(facts.references, vec![]);
    let theme: ThemeId = uuid(720).parse().expect("id");
    assert_eq!(bounded(storage.mass_plans_using_theme(theme)), Ok(0));
    let template: MassTemplateId = uuid(TEMPLATE).parse().expect("id");
    assert_eq!(bounded(storage.mass_plans_from_template(template)), Ok(0));
    // Item 31 is free although the reading names it.
    create(&storage, &celebration, 30);
    close(storage);
}

#[test]
fn each_plan_counts_once_for_a_theme_and_for_its_source_template() {
    let dir = TempDir::new("counts");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let named = named(&storage);
    let id = celebration.celebration.id();
    // Mass Theme and an item both name it.
    let first = bounded(storage.create_mass_plan(id, every_value(&named))).expect("create");
    let mut by_cue = simple(10);
    by_cue.title_cue.appearance = TitleAppearance::Theme(named.theme);
    by_cue.template = every_value(&named).template;
    bounded(storage.create_mass_plan(id, by_cue)).expect("create");
    create(&storage, &celebration, 20);
    let template: MassTemplateId = uuid(TEMPLATE).parse().expect("id");
    assert_eq!(bounded(storage.mass_plans_using_theme(named.theme)), Ok(2));
    assert_eq!(bounded(storage.mass_plans_from_template(template)), Ok(2));

    let mut plain = content(&first);
    plain.details.theme = None;
    plain.template = None;
    let mut sections = plain.sections.clone();
    sections.remove_item(item_id(106)).expect("remove");
    plain.sections = sections;
    let gone = LinkedEntry::Response(uuid(701).parse().expect("id"));
    plain.bindings.remove(&gone);
    save(&storage, &first, plain);
    assert_eq!(bounded(storage.mass_plans_using_theme(named.theme)), Ok(1));
    assert_eq!(bounded(storage.mass_plans_from_template(template)), Ok(1));
    close(storage);
}

#[test]
fn removed_items_and_damaged_plans_keep_their_identities_after_reopening() {
    let dir = TempDir::new("reserved");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let edited = create(&storage, &celebration, 10);
    let mut replaced = content(&edited);
    replaced.sections = simple(50).sections;
    save(&storage, &edited, replaced);
    let damaged = create(&storage, &celebration, 20);
    close(storage);
    rewrite(
        &dir,
        "mass_plan_revision",
        damaged.plan.revision(),
        |text| text.replacen("\"schema_version\":1", "\"schema_version\":2", 1),
    );

    let storage = open(&dir);
    let list = bounded(storage.mass_plans()).expect("list");
    let of = |plan: MassPlanId| {
        let entry = list.reserved.iter().find(|entry| entry.plan == plan);
        let entry = entry.expect("reserved");
        (entry.sections.clone(), entry.items.clone())
    };
    assert_eq!(
        of(edited.plan.id()),
        (
            vec![section_id(10), section_id(50)],
            vec![item_id(11), item_id(51)]
        )
    );
    assert_eq!(
        of(damaged.plan.id()),
        (vec![section_id(20)], vec![item_id(21)])
    );
    for n in [10, 20] {
        let error = MassPlanError::Section(SectionError::DuplicateSection(section_id(n)));
        assert_eq!(
            bounded(storage.create_mass_plan(celebration.celebration.id(), simple(n))),
            Err(StorageError::MassPlanRefused(error))
        );
    }
    close(storage);
}

#[test]
fn a_stored_library_hydrates_equal_to_the_library_that_was_saved() {
    let dir = TempDir::new("hydrate");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = bounded(storage.create_celebration(christmas())).expect("celebration");
    let named = named(&storage);
    let id = celebration.celebration.id();
    let first = bounded(storage.create_mass_plan(id, every_value(&named))).expect("create");
    let second = create(&storage, &celebration, 10);
    let mut replaced = content(&second);
    replaced.sections = simple(50).sections;
    let second = save(&storage, &second, replaced);
    close(storage);

    let storage = open(&dir);
    let celebrations = bounded(storage.celebrations()).expect("celebrations");
    let plans = bounded(storage.mass_plans()).expect("plans");
    let hydrate = |celebrations: &[CelebrationRecord], plans: &[MassPlanRecord], reserved| {
        MassPlans::hydrate(
            celebrations
                .iter()
                .map(|record| HydrateCelebration::from(&record.celebration))
                .collect(),
            plans
                .iter()
                .map(|record| HydratePlan::from(&record.plan))
                .collect(),
            reserved,
        )
        .expect("hydrate")
    };
    let loaded = hydrate(
        &celebrations.celebrations,
        &plans.plans,
        plans.reserved.clone(),
    );
    let saved = hydrate(&[celebration], &[first, second], plans.reserved);
    assert_eq!(loaded, saved);
    assert_eq!(loaded.plans().count(), 2);
    close(storage);
}

#[test]
fn a_picture_a_title_cue_names_in_any_revision_cannot_lose_its_row() {
    let dir = TempDir::new("image");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let theme = pictured_theme(&storage);
    let asset = theme.background.expect("asset").id;
    let mut values = simple(10);
    values.title_cue.appearance = TitleAppearance::Background(picture(asset));
    let id = celebration.celebration.id();
    let created = bounded(storage.create_mass_plan(id, values)).expect("create");
    let mut plain = content(&created);
    plain.title_cue.appearance = TitleAppearance::Inherit;
    save(&storage, &created, plain);
    close(storage);

    let conn = dir.db();
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    // Only the plan's revision holds it once the Theme's rows are gone.
    conn.execute_batch("DELETE FROM theme_revision; DELETE FROM theme")
        .expect("theme");
    let removed = conn.execute(
        "DELETE FROM managed_asset WHERE id = ?1",
        params![asset.to_string()],
    );
    assert!(removed.is_err(), "{removed:?}");
}

/// The library the lists of a reopened store make.
fn assert_hydrates(storage: &Storage) {
    let celebrations = bounded(storage.celebrations()).expect("celebrations");
    let list = bounded(storage.mass_plans()).expect("plans");
    let damaged = celebrations.damaged.len();
    assert_eq!(damaged, 0);
    MassPlans::hydrate(
        celebrations
            .celebrations
            .iter()
            .map(|record| HydrateCelebration::from(&record.celebration))
            .collect(),
        list.plans
            .iter()
            .map(|record| HydratePlan::from(&record.plan))
            .collect(),
        list.reserved,
    )
    .expect("hydrate");
}

#[test]
fn a_row_holding_another_plans_text_damages_only_that_plan_and_the_lists_still_hydrate() {
    for hashed in [true, false] {
        let dir = TempDir::new("borrowed-text");
        let storage = open(&dir);
        let celebration = celebrate(&storage, "Sunday");
        let other = create(&storage, &celebration, 20);
        let first = create(&storage, &celebration, 10);
        let bad = save(&storage, &first, noted(&first, "One"));
        close(storage);
        let text = stored_text(&dir, "mass_plan_revision", other.plan.revision());
        let latest = bad.plan.revision();
        if hashed {
            rewrite(&dir, "mass_plan_revision", latest, |_| text.clone());
        } else {
            tamper(
                &dir,
                &format!("UPDATE mass_plan_revision SET content = '{text}' WHERE id = ?1"),
                latest.to_string(),
            );
        }

        let storage = open(&dir);
        let error = StorageError::RevisionIntegrity { id: latest };
        let list = bounded(storage.mass_plans()).expect("list");
        assert_eq!(list.plans, vec![other], "{hashed}");
        assert_eq!(list.damaged.len(), 1, "{hashed}");
        assert_eq!(list.damaged[0].error, error, "{hashed}");
        assert_eq!(bounded(storage.mass_plan(bad.plan.id())), Err(error));
        assert_hydrates(&storage);
        let restored = bounded(storage.restore_mass_plan_revision(first.plan.revision(), latest))
            .expect("restore");
        assert_eq!(content(&restored), content(&first));
        assert_hydrates(&storage);
        close(storage);
    }
}

#[test]
fn a_plan_whose_celebration_row_is_missing_is_damaged_and_hides_no_other() {
    let dir = TempDir::new("orphan");
    let storage = open(&dir);
    let gone = celebrate(&storage, "Sunday");
    let kept = celebrate(&storage, "Feast");
    let lost = create(&storage, &gone, 10);
    let good = create(&storage, &kept, 20);
    close(storage);
    tamper(
        &dir,
        "DELETE FROM celebration WHERE id = ?1",
        gone.celebration.id().to_string(),
    );

    let storage = open(&dir);
    let error = StorageError::RevisionIntegrity {
        id: lost.plan.revision(),
    };
    let list = bounded(storage.mass_plans()).expect("list");
    assert_eq!(list.plans, vec![good]);
    assert_eq!(list.damaged.len(), 1);
    assert_eq!(list.damaged[0].id, lost.plan.id());
    assert_eq!(list.damaged[0].celebration, Some(gone.celebration.id()));
    assert_eq!(list.damaged[0].error, error);
    assert_eq!(bounded(storage.mass_plan(lost.plan.id())), Err(error));
    close(storage);
}

#[test]
fn a_celebration_with_one_damaged_revision_is_repaired_by_saving_over_it() {
    let dir = TempDir::new("repair");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let plan = create(&storage, &celebration, 10);
    close(storage);
    let id = celebration.celebration.id();
    let head = celebration.celebration.revision();
    rewrite(&dir, "celebration_revision", head, |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });

    let storage = open(&dir);
    let details = celebration.celebration.details().clone();
    let wrong: RevisionId = uuid(999).parse().expect("id");
    assert_eq!(
        bounded(storage.save_celebration(id, details.clone(), session(1), wrong)),
        Err(StorageError::StaleRevision {
            entity_latest: head
        })
    );
    let saved =
        bounded(storage.save_celebration(id, details.clone(), session(1), head)).expect("repair");
    assert_eq!(saved.celebration.details(), &details);
    assert_ne!(saved.celebration.revision(), head);
    assert_eq!(bounded(storage.mass_plan(plan.plan.id())), Ok(plan));
    close(storage);
}

#[test]
fn a_plan_revision_is_restored_after_its_celebration_moved_to_another_date() {
    let dir = TempDir::new("moved");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Christmas");
    let created = create(&storage, &celebration, 10);
    let saved = save(&storage, &created, noted(&created, "One"));
    let mut moved = celebration.celebration.details().clone();
    moved.date = date("2027-01-03");
    bounded(storage.save_celebration(
        celebration.celebration.id(),
        moved,
        session(1),
        celebration.celebration.revision(),
    ))
    .expect("move");

    let restored =
        bounded(storage.restore_mass_plan_revision(created.plan.revision(), saved.plan.revision()))
            .expect("restore");
    assert_eq!(content(&restored), content(&created));
    close(storage);
}

#[test]
fn line_breaks_other_scripts_and_an_overlaid_picture_survive_a_reopen() {
    let dir = TempDir::new("text");
    let storage = open(&dir);
    let mut details = christmas();
    details.title = "Pasko ng Pagsilang \u{2014} Niño".to_owned();
    let celebration = bounded(storage.create_celebration(details)).expect("celebration");
    let asset = pictured_theme(&storage).background.expect("asset").id;
    let text = "Unang linya\nIkalawa\r\n\t\"Ὡσαννά\" \\ 聖 \u{1F54A}";
    let mut values = simple(10);
    values.details.notes = Some(text.to_owned());
    values.details.presider = Some("P. Peña".to_owned());
    values.title_cue.title = Some(text.to_owned());
    values.title_cue.appearance = TitleAppearance::Background(Background::Image {
        asset,
        focal: FocalPoint::new(0, 100).expect("focal"),
        overlay: Some(Overlay::new(Rgb { r: 9, g: 8, b: 7 }, 40).expect("overlay")),
        fallback: Rgb { r: 1, g: 2, b: 3 },
    });
    let id = celebration.celebration.id();
    let created = bounded(storage.create_mass_plan(id, values.clone())).expect("create");
    assert_eq!(content(&created), values);
    close(storage);

    let storage = open(&dir);
    assert_eq!(bounded(storage.celebration(id)), Ok(celebration));
    assert_eq!(bounded(storage.mass_plan(created.plan.id())), Ok(created));
    close(storage);
}

/// Every row a delete could remove, by table.
fn every_row(dir: &TempDir) -> [i64; 5] {
    let [celebrations, celebration_revisions, plans, plan_revisions] = dir.counts();
    [
        celebrations,
        celebration_revisions,
        plans,
        plan_revisions,
        dir.rows("mass_plan_identity"),
    ]
}

fn archived(kind: RecordKind) -> StorageError {
    StorageError::Archived { kind }
}

fn state_of(storage: &Storage, id: MassPlanId) -> bool {
    let record = bounded(storage.mass_plan(id)).expect("plan");
    record.plan.archive_state().is_archived()
}

#[test]
fn archive_state_survives_a_reopen_writes_no_revision_and_never_happens_twice() {
    let dir = TempDir::new("archive-state");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    let other = create(&storage, &celebration, 20);
    let before = every_row(&dir);

    assert_eq!(
        bounded(storage.unarchive_mass_plan(plan.plan.id())),
        Err(StorageError::NotArchived {
            kind: RecordKind::MassPlan
        })
    );
    assert_eq!(
        bounded(storage.unarchive_celebration(id)),
        Err(StorageError::NotArchived {
            kind: RecordKind::Celebration
        })
    );
    bounded(storage.archive_mass_plan(plan.plan.id())).expect("plan");
    bounded(storage.archive_celebration(id)).expect("celebration");
    assert_eq!(
        bounded(storage.archive_mass_plan(plan.plan.id())),
        Err(StorageError::AlreadyArchived {
            kind: RecordKind::MassPlan
        })
    );
    assert_eq!(
        bounded(storage.archive_celebration(id)),
        Err(StorageError::AlreadyArchived {
            kind: RecordKind::Celebration
        })
    );
    close(storage);

    let storage = open(&dir);
    assert_eq!(every_row(&dir), before);
    let record = bounded(storage.celebration(id)).expect("celebration");
    assert!(record.celebration.archive_state().is_archived());
    assert!(state_of(&storage, plan.plan.id()));
    assert!(!state_of(&storage, other.plan.id()));
    assert_hydrates(&storage);

    // Restoring the Celebration leaves the plan archived on its own.
    bounded(storage.unarchive_celebration(id)).expect("restore");
    assert!(state_of(&storage, plan.plan.id()));
    assert!(!state_of(&storage, other.plan.id()));
    bounded(storage.unarchive_mass_plan(plan.plan.id())).expect("restore");
    assert_eq!(bounded(storage.mass_plan(plan.plan.id())), Ok(plan));
    assert_eq!(bounded(storage.celebration(id)), Ok(celebration));
    close(storage);
}

#[test]
fn an_archived_plan_or_celebration_refuses_every_write_and_writes_nothing() {
    let dir = TempDir::new("archive-refuses");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    let saved = save(&storage, &plan, noted(&plan, "Second"));
    let (first, latest) = (plan.plan.revision(), saved.plan.revision());
    let save_plan = |notes| {
        let content = noted(&saved, notes);
        bounded(storage.save_mass_plan(saved.plan.id(), content, session(1), latest))
    };
    let restore_plan = || bounded(storage.restore_mass_plan_revision(first, latest));

    bounded(storage.archive_mass_plan(plan.plan.id())).expect("archive");
    let before = every_row(&dir);
    let plan_refused = Err(archived(RecordKind::MassPlan));
    assert_eq!(save_plan("Third"), plan_refused);
    // Unchanged content is refused too.
    assert_eq!(save_plan("Second"), plan_refused);
    assert_eq!(restore_plan(), plan_refused);
    assert_eq!(every_row(&dir), before);

    // The Celebration stays editable, and changes no plan.
    let archived_plan = bounded(storage.mass_plan(plan.plan.id())).expect("plan");
    let revision = celebration.celebration.revision();
    let edited = bounded(storage.save_celebration(id, christmas(), session(1), revision))
        .expect("edit the Celebration");
    assert_eq!(
        bounded(storage.mass_plan(plan.plan.id())),
        Ok(archived_plan)
    );

    bounded(storage.unarchive_mass_plan(plan.plan.id())).expect("restore");
    bounded(storage.archive_celebration(id)).expect("archive");
    let before = every_row(&dir);
    let refused = archived(RecordKind::Celebration);
    assert_eq!(save_plan("Third"), Err(refused.clone()));
    assert_eq!(restore_plan(), Err(refused.clone()));
    assert_eq!(
        bounded(storage.create_mass_plan(id, simple(30))),
        Err(refused.clone())
    );
    let revision = edited.celebration.revision();
    let mut renamed = christmas();
    renamed.title = "Other".to_owned();
    assert_eq!(
        bounded(storage.save_celebration(id, renamed, session(1), revision)),
        Err(refused.clone())
    );
    let first = celebration.celebration.revision();
    assert_eq!(
        bounded(storage.restore_celebration_revision(first, revision)),
        Err(refused)
    );
    assert_eq!(every_row(&dir), before);
    close(storage);
}

#[test]
fn an_active_record_or_a_celebration_with_plans_cannot_be_deleted() {
    let dir = TempDir::new("delete-refused");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    let before = every_row(&dir);
    assert_eq!(
        bounded(storage.delete_mass_plan(plan.plan.id())),
        Err(StorageError::NotArchived {
            kind: RecordKind::MassPlan
        })
    );
    assert_eq!(
        bounded(storage.delete_celebration(id)),
        Err(StorageError::NotArchived {
            kind: RecordKind::Celebration
        })
    );
    bounded(storage.archive_celebration(id)).expect("archive");
    assert_eq!(
        bounded(storage.delete_celebration(id)),
        Err(StorageError::MassPlanRefused(
            MassPlanError::CelebrationHasPlans(id)
        ))
    );
    assert_eq!(every_row(&dir), before);
    let missing_plan: MassPlanId = uuid(999).parse().expect("id");
    assert_eq!(
        bounded(storage.delete_mass_plan(missing_plan)),
        Err(StorageError::NotFound {
            kind: RecordKind::MassPlan,
            id: entity(missing_plan)
        })
    );
    close(storage);
}

#[test]
fn a_delete_that_fails_midway_leaves_everything() {
    let dir = TempDir::new("delete-midway");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    bounded(storage.archive_celebration(id)).expect("archive");
    let injected = StorageError::Sqlite("injected write failure".to_owned());
    let arm = |step| bounded(storage.inject_write_failure(step)).expect("arm");
    let before = every_row(&dir);
    for step in [1, 2, 3, 4, 5] {
        arm(step);
        assert_eq!(
            bounded(storage.delete_mass_plan(plan.plan.id())),
            Err(injected.clone()),
            "step {step}"
        );
        assert_eq!(every_row(&dir), before, "step {step}");
    }
    bounded(storage.delete_mass_plan(plan.plan.id())).expect("delete");
    let before = every_row(&dir);
    for step in [1, 2] {
        arm(step);
        assert_eq!(
            bounded(storage.delete_celebration(id)),
            Err(injected.clone()),
            "step {step}"
        );
        assert_eq!(every_row(&dir), before, "step {step}");
    }
    bounded(storage.delete_celebration(id)).expect("delete");
    assert_eq!(every_row(&dir), [0; 5]);
    close(storage);
}

#[test]
fn deleting_a_plan_takes_its_own_rows_and_nothing_it_names() {
    let dir = TempDir::new("delete-one");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let named = named(&storage);
    let gone = bounded(storage.create_mass_plan(id, every_value(&named))).expect("plan");
    let gone_saved = save(&storage, &gone, noted(&gone, "Second"));
    let kept = create(&storage, &celebration, 10);
    let template: MassTemplateId = uuid(TEMPLATE).parse().expect("id");
    let removal = |record| bounded(storage.planning_removal(record)).map(|r| r.revisions);
    assert_eq!(removal(PlanRecord::Plan(gone.plan.id())), Ok(2));
    assert_eq!(removal(PlanRecord::Celebration(id)), Ok(1));
    let held = ["managed_asset", "arrangement", "song", "choir", "theme"];
    let held_before = held.map(|table| dir.rows(table));

    // An archived plan still counts as a use.
    bounded(storage.archive_mass_plan(gone.plan.id())).expect("archive");
    assert_eq!(bounded(storage.mass_plans_using_theme(named.theme)), Ok(1));
    assert_eq!(bounded(storage.mass_plans_from_template(template)), Ok(1));
    let target = RecordRef::Arrangement(named.arrangement);
    let uses = || bounded(storage.deletion_facts(target)).map(|facts| facts.references);
    assert_eq!(
        uses(),
        Ok(vec![DurableReference::MassPlan(entity(gone.plan.id()))])
    );

    bounded(storage.delete_mass_plan(gone.plan.id())).expect("delete");
    assert_eq!(bounded(storage.mass_plans_using_theme(named.theme)), Ok(0));
    assert_eq!(bounded(storage.mass_plans_from_template(template)), Ok(0));
    assert_eq!(uses(), Ok(vec![]));
    assert_eq!(held.map(|table| dir.rows(table)), held_before);
    assert_eq!(
        removal(PlanRecord::Plan(gone_saved.plan.id())),
        Err(StorageError::NotFound {
            kind: RecordKind::MassPlan,
            id: entity(gone.plan.id())
        })
    );
    let list = bounded(storage.mass_plans()).expect("list");
    assert_eq!(list.plans, std::slice::from_ref(&kept));
    let reserved: Vec<_> = list.reserved.iter().map(|entry| entry.plan).collect();
    assert_eq!(reserved, [kept.plan.id()]);
    // Only the kept plan's identities are still taken.
    bounded(storage.create_mass_plan(id, every_value(&named))).expect("free again");
    let taken = MassPlanError::Section(SectionError::DuplicateSection(section_id(10)));
    assert_eq!(
        bounded(storage.create_mass_plan(id, simple(10))),
        Err(StorageError::MassPlanRefused(taken))
    );
    close(storage);
}

#[test]
fn a_damaged_plan_and_celebration_are_archived_restored_and_deleted_like_any_other() {
    let dir = TempDir::new("delete-damaged");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    close(storage);
    let damage = |text: &str| text.replacen("\"schema_version\":1", "\"schema_version\":2", 1);
    rewrite(&dir, "mass_plan_revision", plan.plan.revision(), damage);
    rewrite(
        &dir,
        "celebration_revision",
        celebration.celebration.revision(),
        damage,
    );

    let storage = open(&dir);
    let flags = || {
        let celebrations = bounded(storage.celebrations()).expect("celebrations");
        let plans = bounded(storage.mass_plans()).expect("plans");
        (
            celebrations
                .damaged
                .iter()
                .map(|d| d.archived)
                .collect::<Vec<_>>(),
            plans.damaged.iter().map(|d| d.archived).collect::<Vec<_>>(),
        )
    };
    assert_eq!(flags(), (vec![false], vec![false]));
    bounded(storage.archive_mass_plan(plan.plan.id())).expect("plan");
    bounded(storage.archive_celebration(id)).expect("celebration");
    assert_eq!(flags(), (vec![true], vec![true]));
    bounded(storage.unarchive_mass_plan(plan.plan.id())).expect("plan");
    bounded(storage.unarchive_celebration(id)).expect("celebration");
    assert_eq!(flags(), (vec![false], vec![false]));

    // Through its Celebration alone.
    bounded(storage.archive_celebration(id)).expect("celebration");
    bounded(storage.delete_mass_plan(plan.plan.id())).expect("plan");
    bounded(storage.delete_celebration(id)).expect("celebration");
    assert_eq!(every_row(&dir), [0; 5]);
    close(storage);
}

/// Turns the database back into a version 12 one, rows kept.
fn downgrade_to_12(dir: &TempDir) {
    dir.db()
        .execute_batch(
            "ALTER TABLE celebration DROP COLUMN archived_at; \
             ALTER TABLE mass_plan DROP COLUMN archived_at; \
             DROP TABLE mass_plan_revision_image; \
             DROP TABLE parish_regular_presider; DROP TABLE parish_default_location; \
             DROP TABLE mass_plan_revision_origin; \
             DELETE FROM ordo_migrations WHERE id >= 13; PRAGMA user_version = 12",
        )
        .expect("downgrade");
}

#[test]
fn a_damaged_row_in_a_version_12_parish_does_not_stop_the_upgrade() {
    let dir = TempDir::new("upgrade-damaged");
    let storage = open(&dir);
    let damaged = celebrate(&storage, "Damaged");
    let healthy = celebrate(&storage, "Healthy");
    let bad_plan = create(&storage, &healthy, 10);
    let good_plan = create(&storage, &healthy, 20);
    close(storage);
    downgrade_to_12(&dir);
    tamper(
        &dir,
        "UPDATE celebration SET created_at = 'yesterday' WHERE id = ?1",
        damaged.celebration.id().to_string(),
    );
    tamper(
        &dir,
        "UPDATE mass_plan SET created_at = 'yesterday' WHERE id = ?1",
        bad_plan.plan.id().to_string(),
    );

    let storage = open(&dir);
    let celebrations = bounded(storage.celebrations()).expect("celebrations");
    assert_eq!(celebrations.celebrations, std::slice::from_ref(&healthy));
    let ids: Vec<_> = celebrations.damaged.iter().map(|d| d.id).collect();
    assert_eq!(ids, [damaged.celebration.id()]);
    let plans = bounded(storage.mass_plans()).expect("plans");
    assert_eq!(plans.plans, std::slice::from_ref(&good_plan));
    let ids: Vec<_> = plans.damaged.iter().map(|d| d.id).collect();
    assert_eq!(ids, [bad_plan.plan.id()]);
    close(storage);
}

#[test]
fn an_unreadable_archive_time_damages_only_its_record_and_can_be_restored() {
    let dir = TempDir::new("archive-unreadable");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let plan = create(&storage, &celebration, 10);
    let other = create(&storage, &celebration, 20);
    close(storage);
    tamper(
        &dir,
        "UPDATE mass_plan SET archived_at = 'yesterday' WHERE id = ?1",
        plan.plan.id().to_string(),
    );
    let storage = open(&dir);
    let list = bounded(storage.mass_plans()).expect("plans");
    assert_eq!(list.plans, std::slice::from_ref(&other));
    assert_eq!(
        list.damaged.iter().map(|d| d.archived).collect::<Vec<_>>(),
        [true]
    );
    bounded(storage.unarchive_mass_plan(plan.plan.id())).expect("restore");
    assert_eq!(bounded(storage.mass_plan(plan.plan.id())), Ok(plan));
    close(storage);
}

#[test]
fn deleting_an_emptied_celebration_leaves_every_other_one_untouched() {
    let dir = TempDir::new("delete-neighbour");
    let storage = open(&dir);
    let gone = celebrate(&storage, "Gone");
    let kept = celebrate(&storage, "Kept");
    let gone_plan = create(&storage, &gone, 10);
    let kept_plan = create(&storage, &kept, 20);
    let (gone_id, kept_id) = (gone.celebration.id(), kept.celebration.id());
    let history = bounded(storage.celebration_history(kept_id)).expect("history");
    bounded(storage.archive_celebration(gone_id)).expect("archive");
    bounded(storage.delete_mass_plan(gone_plan.plan.id())).expect("plan");
    bounded(storage.delete_celebration(gone_id)).expect("celebration");
    assert_eq!(every_row(&dir), [1, 1, 1, 1, 2]);
    assert_eq!(bounded(storage.celebration(kept_id)), Ok(kept));
    assert_eq!(bounded(storage.celebration_history(kept_id)), Ok(history));
    assert_eq!(
        bounded(storage.mass_plan(kept_plan.plan.id())),
        Ok(kept_plan)
    );
    close(storage);
}

#[test]
fn a_plan_whose_celebration_row_is_missing_can_be_archived_and_deleted() {
    let dir = TempDir::new("delete-orphan");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    close(storage);
    for sql in [
        "DELETE FROM celebration_revision WHERE celebration_id = ?1",
        "DELETE FROM celebration WHERE id = ?1",
    ] {
        tamper(&dir, sql, id.to_string());
    }
    let storage = open(&dir);
    bounded(storage.archive_mass_plan(plan.plan.id())).expect("archive");
    bounded(storage.delete_mass_plan(plan.plan.id())).expect("delete");
    assert_eq!(every_row(&dir), [0; 5]);
    close(storage);
}

#[test]
fn an_archived_celebration_whose_only_plan_is_damaged_cannot_be_deleted() {
    let dir = TempDir::new("delete-hidden-plan");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let id = celebration.celebration.id();
    let plan = create(&storage, &celebration, 10);
    close(storage);
    rewrite(&dir, "mass_plan_revision", plan.plan.revision(), |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });
    let storage = open(&dir);
    bounded(storage.archive_celebration(id)).expect("archive");
    let before = every_row(&dir);
    assert_eq!(
        bounded(storage.delete_celebration(id)),
        Err(StorageError::MassPlanRefused(
            MassPlanError::CelebrationHasPlans(id)
        ))
    );
    assert_eq!(every_row(&dir), before);
    close(storage);
}

#[test]
fn a_song_stays_in_use_while_its_plan_is_archived_and_is_free_once_it_is_deleted() {
    let dir = TempDir::new("delete-song-use");
    linked_entries(&dir);
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    let named = named(&storage);
    let linked = bounded(storage.arrangement(named.arrangement)).expect("arrangement");
    let id = celebration.celebration.id();
    let plan = bounded(storage.create_mass_plan(id, every_value(&named))).expect("plan");
    bounded(storage.archive_mass_plan(plan.plan.id())).expect("archive");
    bounded(storage.archive_song(linked.song)).expect("song");
    let target = RecordRef::Song(linked.song);
    let facts = bounded(storage.deletion_facts(target)).expect("facts");
    let used = vec![DurableReference::MassPlan(entity(plan.plan.id()))];
    assert_eq!(facts.references, used);
    assert_eq!(
        bounded(storage.delete_song(linked.song, facts.head)),
        Err(StorageError::DeletionBlocked {
            references: used,
            children: vec![named.arrangement],
        })
    );
    bounded(storage.delete_mass_plan(plan.plan.id())).expect("delete");
    let facts = bounded(storage.deletion_facts(target)).expect("facts");
    assert_eq!(facts.references, vec![]);
    assert_eq!(
        bounded(storage.delete_song(linked.song, facts.head)),
        Err(StorageError::DeletionBlocked {
            references: Vec::new(),
            children: vec![named.arrangement],
        })
    );
    close(storage);
}

#[test]
fn celebrations_and_plans_are_read_together_damaged_ones_included() {
    let dir = TempDir::new("together");
    let storage = open(&dir);
    let celebration = celebrate(&storage, "Sunday");
    create(&storage, &celebration, 10);
    let bad = create(&storage, &celebration, 20);
    close(storage);
    rewrite(&dir, "mass_plan_revision", bad.plan.revision(), |text| {
        text.replacen("\"schema_version\":1", "\"schema_version\":2", 1)
    });
    let storage = open(&dir);
    let both = bounded(storage.mass_planning()).expect("both");
    assert_eq!(Ok(both.celebrations), bounded(storage.celebrations()));
    assert_eq!(both.plans.damaged.len(), 1);
    assert_eq!(Ok(both.plans), bounded(storage.mass_plans()));
    close(storage);
}
