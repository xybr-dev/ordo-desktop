//! Behaviour of the readiness store over a real parish store. A thin source
//! over that store stands in for a busy store, a slow picture and damage.

use std::{
    cell::{Cell, RefCell},
    io::Write as _,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{
        ArrangementId, CelebrationId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId,
        RevisionId, SequenceCueId, ThemeId,
    },
    mass_planning::{
        CelebrationDetails, ChosenSong, CueContent, CuePlace, ItemContent, MassPlans, NewChoir,
        NewPlan, NewText, ParishDefaults, PlanItem, ReadinessCause, ReadinessState, Schedule,
        SequenceCue, SongContent, ThemeProblem, TitleAppearance, TitleCue, UnavailableReason,
    },
    private_text::PrivateText,
    reusable_content::SlideContent,
    themes::{Background, DegradedCause, FocalPoint, Rgb, ThemeSettings, ordo_black},
};
use gpui::{AppContext as _, Entity, TestAppContext};
use storage::{
    AssetReport, AssetUpload, DamagedMassPlan, DamagedTheme, MassPlanContent, NewArrangement,
    NewSection, NewSong, NewTheme, StorageError, ThemeRecord,
};

use super::{
    Answer, RETRY, ReadinessEvent, ReadinessStore,
    load::{Failure, Loading, ReadinessSource, Records},
};
use crate::{
    songs::{
        StorageSlot, choirs::tests::open_parish, choirs::tests::temp_dir, store::fresh_entity,
    },
    themes::runtime::StoreFuture,
};

/// What a test arranges over the real store.
#[derive(Default)]
struct Arranged {
    /// Reading the records answers that the store is busy.
    busy_records: Cell<bool>,
    /// While set, a read is made and then held until a message arrives.
    hold_read: RefCell<Option<async_channel::Receiver<()>>>,
    /// How many reads have been made.
    read: Cell<u32>,
    /// Reading the records fails for good.
    broken_records: Cell<bool>,
    /// How often the records were asked for.
    loads: Cell<u32>,
    /// What every picture answers instead of its stored bytes.
    picture: RefCell<Option<Result<Vec<u8>, StorageError>>>,
    /// What checking the files answers: `Ok` finds every picture asked for
    /// missing.
    verify: RefCell<Option<Result<(), StorageError>>>,
    asked: RefCell<Vec<ManagedAssetId>>,
    /// Holds each picture until a message arrives.
    gate: RefCell<Option<async_channel::Receiver<()>>>,
    damaged_plan: Cell<Option<MassPlanId>>,
    damaged_theme: Cell<Option<ThemeId>>,
}

struct Source {
    slot: StorageSlot,
    arranged: Rc<Arranged>,
}

fn damage(records: &mut Records, arranged: &Arranged) {
    if let Some(id) = arranged.damaged_plan.get() {
        let plans = &mut records.planning.plans;
        plans.plans.retain(|record| record.plan.id() != id);
        plans.damaged.push(DamagedMassPlan {
            id,
            celebration: None,
            archived: false,
            error: StorageError::Busy,
            edited_at: None,
        });
    }
    if let Some(id) = arranged.damaged_theme.get() {
        records
            .themes
            .themes
            .retain(|record| record.theme.id() != id);
        records.themes.damaged.push(DamagedTheme {
            id,
            error: StorageError::Busy,
            is_parish_default: false,
            archived: false,
        });
    }
}

impl ReadinessSource for Source {
    fn load(&self) -> Loading {
        let read = self.slot.load();
        let arranged = self.arranged.clone();
        arranged.loads.set(arranged.loads.get() + 1);
        Box::pin(async move {
            if arranged.busy_records.get() {
                return Err(StorageError::Busy.into());
            }
            if arranged.broken_records.get() {
                return Err(Failure {
                    message: "the records break a rule".to_owned(),
                    passing: false,
                });
            }
            let mut records = read.await?;
            damage(&mut records, &arranged);
            arranged.read.set(arranged.read.get() + 1);
            let gate = arranged.hold_read.borrow().clone();
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            Ok(records)
        })
    }

    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        self.arranged.asked.borrow_mut().push(asset);
        let gate = self.arranged.gate.borrow().clone();
        let answer = self.arranged.picture.borrow().clone();
        let stored = self.slot.clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            match answer {
                Some(answer) => answer,
                None => ReadinessSource::picture(&stored, asset).await,
            }
        })
    }

    fn verify(&self) -> StoreFuture<AssetReport> {
        let answer = self.arranged.verify.borrow().clone();
        let missing = self.arranged.asked.borrow().clone();
        let stored = self.slot.clone();
        Box::pin(async move {
            match answer {
                Some(answer) => answer.map(|()| AssetReport {
                    checked: missing.len(),
                    missing,
                    corrupt: Vec::new(),
                }),
                None => ReadinessSource::verify(&stored).await,
            }
        })
    }
}

/// What storage says of a file that is absent or changed.
fn unsound() -> StorageError {
    StorageError::AssetIntegrity {
        id: ManagedAssetId::from_entity(fresh_entity()),
    }
}

struct Parish<'a> {
    cx: &'a mut TestAppContext,
    slot: StorageSlot,
    arranged: Rc<Arranged>,
    store: Entity<ReadinessStore>,
    dir: PathBuf,
}

impl Drop for Parish<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn parish<'a>(cx: &'a mut TestAppContext, tag: &str) -> Parish<'a> {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, _) = open_parish(cx, &dir);
    let arranged = Rc::new(Arranged::default());
    let source = Rc::new(Source {
        slot: slot.clone(),
        arranged: arranged.clone(),
    });
    let store = cx.new(|_| ReadinessStore::new(source));
    Parish {
        cx,
        slot,
        arranged,
        store,
        dir,
    }
}

/// A text Slide saying `body`.
fn slide(body: &str) -> CueContent {
    CueContent::Slide(SlideContent::Text {
        header: None,
        body: body.to_owned(),
        footer: None,
    })
}

fn sequence(bodies: &[&str]) -> ItemContent {
    ItemContent::CustomSequence(
        bodies
            .iter()
            .map(|body| SequenceCue {
                id: SequenceCueId::from_entity(fresh_entity()),
                content: slide(body),
            })
            .collect(),
    )
}

impl Parish<'_> {
    fn wait_for<T>(
        &mut self,
        ask: impl FnOnce(&storage::Storage) -> T,
    ) -> <T as std::future::Future>::Output
    where
        T: std::future::Future + 'static,
    {
        let asked = self.slot.with(ask).expect("open");
        self.cx.foreground_executor().block_test(asked)
    }

    /// A stored plan of one item, without a title Cue.
    fn plan(&mut self, content: ItemContent, theme: Option<ThemeId>) -> MassPlanId {
        let date = CivilDate::parse("2026-11-01").expect("date");
        let details = CelebrationDetails::new(date, "All Saints");
        let record = self
            .wait_for(|storage| storage.create_celebration(details))
            .expect("Celebration");
        let celebration: CelebrationId = record.celebration.id();
        let mut plans = MassPlans::new();
        let revision = record.celebration.revision();
        let details = record.celebration.details().clone();
        plans
            .create_celebration(celebration, revision, details)
            .expect("Celebration");
        let id = MassPlanId::from_entity(fresh_entity());
        let new = NewPlan {
            id,
            revision: RevisionId::from_entity(fresh_entity()),
            schedule: Schedule {
                date,
                time: CivilTime::parse("08:00").expect("time"),
                anticipated: false,
            },
            choir: NewChoir::Set(None),
            presider: NewText::Set(None),
            location: NewText::Set(None),
        };
        let defaults = ParishDefaults::default();
        plans
            .create_empty(celebration, new, "Cebuano", &defaults, fresh_entity)
            .expect("plan");
        let fresh = || RevisionId::from_entity(fresh_entity());
        let cue = TitleCue {
            enabled: false,
            title: None,
            appearance: TitleAppearance::Inherit,
        };
        plans.set_title_cue(id, fresh(), cue).expect("title");
        let item = MassItemId::from_entity(fresh_entity());
        let section = plans.plan(id).expect("plan").sections().sections()[0].id();
        plans
            .edit_sections(id, fresh(), &Default::default(), |sections| {
                let title = PrivateText::from("Item");
                let added = PlanItem::added(item, title, content).expect("item");
                sections.add_item(section, 0, added)
            })
            .expect("item");
        if theme.is_some() {
            plans
                .set_item_theme(id, fresh(), item, theme)
                .expect("Theme");
        }
        let mut stored = MassPlanContent::from(plans.plan(id).expect("plan"));
        stored.template = None;
        let record = self
            .wait_for(|storage| storage.create_mass_plan(celebration, stored))
            .expect("stored");
        record.plan.id()
    }

    /// Saves other words over the plan's one sequence.
    fn rewrite(&mut self, plan: MassPlanId, body: &str) {
        let record = self
            .wait_for(|storage| storage.mass_plan(plan))
            .expect("plan");
        let parent = record.plan.revision();
        let mut content = MassPlanContent::from(&record.plan);
        let section = content.sections.sections()[0].id();
        let old = content.sections.sections()[0].items()[0].id();
        content.sections.remove_item(old).expect("removed");
        let id = MassItemId::from_entity(fresh_entity());
        let item = PlanItem::added(id, PrivateText::from("Item"), sequence(&[body])).expect("item");
        content.sections.add_item(section, 0, item).expect("added");
        let session = HistorySessionId::from_entity(fresh_entity());
        self.wait_for(|storage| storage.save_mass_plan(plan, content, session, parent))
            .expect("saved");
    }

    fn theme(&mut self, settings: ThemeSettings, picture: bool) -> ThemeRecord {
        let background = picture.then(|| AssetUpload {
            bytes: png(),
            media_type: "image/png".to_owned(),
        });
        let theme = NewTheme {
            name: "Feast".to_owned(),
            settings,
            background,
        };
        self.wait_for(|storage| storage.create_theme(theme))
            .expect("Theme")
    }

    fn request(&mut self, plans: &[MassPlanId]) {
        self.store
            .update(self.cx, |store, cx| store.request(plans, cx));
    }

    fn refresh(&mut self) {
        self.store.update(self.cx, |store, cx| store.refresh(cx));
    }

    fn present(&mut self, presenting: bool) {
        self.store
            .update(self.cx, |store, cx| store.set_presenting(presenting, cx));
    }

    /// Lets the store and storage threads catch up until `done`.
    fn until(&mut self, mut done: impl FnMut(&ReadinessStore) -> bool) {
        for _ in 0..1000 {
            self.cx.run_until_parked();
            if self.store.read_with(self.cx, |store, _| done(store)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the condition never became true");
    }

    /// Waits for the store to have nothing left to do.
    fn rest(&mut self) {
        self.until(|store| !store.running);
    }

    fn drawn(&self) -> Vec<MassPlanId> {
        self.store
            .read_with(self.cx, |store, _| store.drawn.clone())
    }

    fn state(&self, plan: MassPlanId) -> Option<ReadinessState> {
        self.store.read_with(self.cx, |store, _| state(store, plan))
    }

    fn causes(&self, plan: MassPlanId) -> Vec<ReadinessCause> {
        self.store.read_with(self.cx, |store, _| {
            let Some(Answer::Known { readiness, .. }) = store.answer(plan) else {
                return Vec::new();
            };
            readiness.findings.iter().map(|found| found.cause).collect()
        })
    }

    fn missing(&self, plan: MassPlanId) -> Vec<(CuePlace, String)> {
        self.store.read_with(self.cx, |store, _| {
            let Some(Answer::Known { missing, .. }) = store.answer(plan) else {
                return Vec::new();
            };
            missing.clone().into_iter().collect()
        })
    }

    /// Asks for one plan and waits until nothing is left to do.
    fn measure(&mut self, plan: MassPlanId) {
        self.request(&[plan]);
        self.until(|store| !store.running && store.answer(plan).is_some());
    }
}

fn state(store: &ReadinessStore, plan: MassPlanId) -> Option<ReadinessState> {
    match store.answer(plan)? {
        Answer::Known { readiness, .. } => readiness.state(),
        Answer::Unreadable => None,
    }
}

fn png() -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(1920, 1080, image::Rgba([0, 0, 0, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("png");
    bytes.into_inner()
}

/// Ordo Black's settings over a background picture.
fn over_a_picture() -> ThemeSettings {
    ordo_black().settings().with_background(Background::Image {
        asset: ManagedAssetId::from_entity(fresh_entity()),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb::BLACK,
    })
}

#[gpui::test]
fn a_plan_is_unknown_until_it_is_measured_and_then_ready(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "ready");
    let plan = parish.plan(sequence(&["Amen"]), None);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = heard.clone();
    let _heard = parish.cx.update(|cx| {
        cx.subscribe(&parish.store, move |_, event: &ReadinessEvent, _| {
            let ReadinessEvent::Changed(plan) = *event;
            seen.borrow_mut().push(plan);
        })
    });

    parish.request(&[]);
    parish.until(|store| !store.running && store.answer(plan).is_some());
    assert_eq!(parish.state(plan), None, "nothing was measured");
    assert!(parish.drawn().is_empty());

    parish.measure(plan);
    assert_eq!(parish.state(plan), Some(ReadinessState::Ready));
    assert_eq!(*heard.borrow(), [plan, plan], "each change is told once");
}

#[gpui::test]
fn a_slide_that_does_not_fit_and_a_character_no_font_has_are_found(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "fit");
    // One word wider than the Slide, which no dividing helps.
    let long = "a".repeat(400);
    let plan = parish.plan(sequence(&[&long, "\u{271D} Amen"]), None);

    parish.measure(plan);

    let causes = parish.causes(plan);
    assert!(causes.contains(&ReadinessCause::DoesNotFit));
    assert!(causes.contains(&ReadinessCause::MissingCharacters));
    let missing: Vec<String> = parish.missing(plan).into_iter().map(|(_, c)| c).collect();
    assert_eq!(missing, ["\u{271D}"]);
}

#[gpui::test]
fn long_prose_is_divided_as_it_is_shown_and_so_fits(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "prose");
    let long = "Alleluia sa Dios sa kahitas-an\n".repeat(30);
    let plan = parish.plan(sequence(&[&long]), None);

    parish.measure(plan);

    assert_eq!(parish.state(plan), Some(ReadinessState::Ready));
}

#[gpui::test]
fn the_same_words_are_drawn_once_and_edited_words_again(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "once");
    let first = parish.plan(sequence(&["Amen", "Amen"]), None);
    let second = parish.plan(sequence(&["Amen"]), None);

    parish.measure(first);
    parish.measure(second);
    assert_eq!(parish.drawn(), [first]);
    assert_eq!(parish.state(second), Some(ReadinessState::Ready));

    parish.rewrite(second, "\u{271D}");
    parish.refresh();
    parish.until(|store| state(store, second) == Some(ReadinessState::ReadyWithWarnings));
    assert_eq!(parish.drawn(), [first, second]);
}

#[gpui::test]
fn a_new_theme_revision_is_measured_again_with_its_own_contrast(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "revision");
    let black = ordo_black().settings().clone();
    let record = parish.theme(black.clone(), false);
    let plan = parish.plan(sequence(&["Amen"]), Some(record.theme.id()));
    parish.measure(plan);
    assert_eq!(parish.state(plan), Some(ReadinessState::Ready));

    let pale = black.with_background(Background::Solid(black.text()));
    let (id, parent) = (record.theme.id(), record.theme.revision());
    parish
        .wait_for(|storage| storage.save_theme(id, pale, None, parent))
        .expect("saved");
    parish.refresh();
    parish.until(|store| state(store, plan) == Some(ReadinessState::ReadyWithWarnings));

    assert_eq!(parish.drawn(), [plan, plan]);
    assert!(matches!(
        parish.causes(plan)[..],
        [ReadinessCause::Theme {
            problem: ThemeProblem::LowContrast(_),
            ..
        }]
    ));
}

#[gpui::test]
fn a_missing_a_corrupt_and_a_busy_picture_are_three_things(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "picture");
    let record = parish.theme(over_a_picture(), true);
    let theme = record.theme.id();
    let plan = parish.plan(sequence(&["Amen"]), Some(theme));
    let problem = |cause| ReadinessCause::Theme {
        theme,
        problem: ThemeProblem::Picture(cause),
    };

    *parish.arranged.picture.borrow_mut() = Some(Err(StorageError::Busy));
    parish.measure(plan);
    assert_eq!(parish.state(plan), None, "busy is unknown");
    assert!(parish.causes(plan).is_empty());

    // Asked again by itself. A check of the files that fails says nothing.
    *parish.arranged.picture.borrow_mut() = Some(Err(unsound()));
    *parish.arranged.verify.borrow_mut() = Some(Err(StorageError::Busy));
    parish.cx.executor().advance_clock(RETRY);
    parish.rest();
    assert_eq!(parish.state(plan), None);

    *parish.arranged.verify.borrow_mut() = Some(Ok(()));
    parish.cx.executor().advance_clock(RETRY * 2);
    parish.until(|store| state(store, plan) == Some(ReadinessState::ReadyWithWarnings));
    assert_eq!(parish.causes(plan), [problem(DegradedCause::Missing)]);

    *parish.arranged.picture.borrow_mut() = Some(Ok(b"not a picture".to_vec()));
    parish.refresh();
    parish.until(|store| {
        matches!(store.answer(plan), Some(Answer::Known { readiness, .. })
            if readiness.findings.iter().any(|found| found.cause == problem(DegradedCause::Corrupt)))
    });

    *parish.arranged.picture.borrow_mut() = None;
    parish.refresh();
    parish.until(|store| state(store, plan) == Some(ReadinessState::Ready));

    // A picture that could be used is not asked for again after a save.
    *parish.arranged.picture.borrow_mut() = Some(Err(unsound()));
    parish.refresh();
    parish.rest();
    assert_eq!(parish.state(plan), Some(ReadinessState::Ready));

    // One found lost when other words are drawn over it is reported.
    let other = parish.plan(sequence(&["Aleluya"]), Some(theme));
    parish.refresh();
    parish.measure(other);
    assert_eq!(parish.causes(other), [problem(DegradedCause::Missing)]);
}

#[gpui::test]
fn a_busy_store_is_asked_again_less_often_and_nothing_old_stays(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "busy");
    let plan = parish.plan(sequence(&["Amen"]), None);
    parish.measure(plan);

    parish.arranged.busy_records.set(true);
    parish.refresh();
    parish.rest();
    parish
        .store
        .read_with(parish.cx, |store, _| assert!(store.answer(plan).is_none()));
    let loads = parish.arranged.loads.get();
    for expected in [1, 1, 2] {
        parish.cx.executor().advance_clock(RETRY);
        parish.rest();
        assert_eq!(parish.arranged.loads.get(), loads + expected);
    }

    parish.arranged.busy_records.set(false);
    parish.cx.executor().advance_clock(RETRY * 4);
    parish.until(|store| state(store, plan) == Some(ReadinessState::Ready));
}

#[gpui::test]
fn records_that_cannot_be_read_at_all_are_not_asked_for_again(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "broken");
    parish.arranged.broken_records.set(true);

    parish.refresh();
    parish.rest();
    parish.cx.executor().advance_clock(RETRY * 100);
    parish.rest();

    assert_eq!(parish.arranged.loads.get(), 1);
}

#[gpui::test]
fn what_cannot_be_read_is_never_ready(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "damaged");
    let record = parish.theme(ordo_black().settings().clone(), false);
    let theme = record.theme.id();
    let themed = parish.plan(sequence(&["Amen"]), Some(theme));
    let lost = parish.plan(sequence(&["Amen"]), None);
    parish.arranged.damaged_theme.set(Some(theme));
    parish.arranged.damaged_plan.set(Some(lost));

    parish.measure(themed);

    assert_eq!(
        parish.causes(themed),
        [ReadinessCause::Theme {
            theme,
            problem: ThemeProblem::Unreadable,
        }]
    );
    parish.store.read_with(parish.cx, |store, _| {
        assert_eq!(store.answer(lost), Some(&Answer::Unreadable));
    });
}

#[gpui::test]
fn the_plan_asked_for_last_is_measured_first(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "order");
    let first = parish.plan(sequence(&["Una"]), None);
    let second = parish.plan(sequence(&["Ikaduha"]), None);
    let third = parish.plan(sequence(&["Ikatulo"]), None);

    parish.present(true);
    parish.request(&[first, second]);
    parish.request(&[third, first]);
    parish.present(false);
    parish.until(|store| !store.running && store.drawn.len() >= 2);

    assert_eq!(parish.drawn(), [third, first]);
}

#[gpui::test]
fn a_presenter_cancels_the_check_and_nothing_is_measured_while_it_is_open(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "presenter");
    let record = parish.theme(over_a_picture(), true);
    let plan = parish.plan(sequence(&["Amen"]), Some(record.theme.id()));
    let (open, gate) = async_channel::bounded(1);
    *parish.arranged.gate.borrow_mut() = Some(gate);

    parish.request(&[plan]);
    parish.until(|store| store.answer(plan).is_some());
    parish.present(true);
    open.close();
    parish.request(&[plan]);
    parish.refresh();
    parish.cx.run_until_parked();

    assert!(parish.drawn().is_empty());
    assert_eq!(parish.state(plan), None);

    parish.present(false);
    parish.until(|store| state(store, plan) == Some(ReadinessState::Ready));
}

#[gpui::test]
fn a_library_song_is_measured_and_its_archived_arrangement_is_a_warning(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "song");
    let song = NewSong {
        title: "Dalaygon".to_owned(),
        aliases: Vec::new(),
        original_attribution: None,
        provenance: None,
        rights_notes: None,
        liturgical_moments: Vec::new(),
        occasions: Vec::new(),
    };
    let song = parish
        .wait_for(|storage| storage.create_song(song))
        .expect("Song");
    let arrangement = NewArrangement {
        song: song.id,
        title: None,
        languages: vec!["Cebuano".to_owned()],
        choirs: Vec::new(),
        rendition_attribution: None,
        occasions: Vec::new(),
        notes: None,
        sections: vec![NewSection {
            label: None,
            lyrics: "Alleluia".to_owned(),
        }],
        sequence: vec![0],
    };
    let arrangement: ArrangementId = parish
        .wait_for(|storage| storage.create_arrangement(arrangement))
        .expect("Arrangement")
        .id;
    let content = ItemContent::Song(SongContent {
        song: Some(ChosenSong::library(arrangement)),
        ..SongContent::default()
    });
    let plan = parish.plan(content, None);
    parish
        .wait_for(|storage| storage.archive_arrangement(arrangement))
        .expect("archived");

    parish.measure(plan);

    assert_eq!(parish.state(plan), Some(ReadinessState::ReadyWithWarnings));
    let causes = parish.causes(plan);
    assert!(matches!(causes[..], [ReadinessCause::ArchivedSource(_)]));
    assert!(!causes.contains(&ReadinessCause::Unavailable(
        UnavailableReason::MissingFromLibrary
    )));
}

#[gpui::test]
fn a_plan_of_forty_slides_is_measured(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "forty");
    let bodies: Vec<String> = (0..40)
        .map(|at| format!("Slide {at}\nAlleluia sa Dios sa kahitas-an\nug kalinaw sa yuta"))
        .collect();
    let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let plan = parish.plan(sequence(&bodies), None);

    let started = Instant::now();
    parish.measure(plan);
    let taken = started.elapsed();

    assert_eq!(parish.drawn().len(), 40);
    // Written past the test harness, so that the run's log shows it.
    let _ = writeln!(std::io::stderr(), "readiness of 40 Slides took {taken:?}");
}

#[gpui::test]
fn a_theme_saved_while_a_plan_is_ready_leaves_it_unknown_at_once(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "forgotten");
    let black = ordo_black().settings().clone();
    let record = parish.theme(black.clone(), false);
    let plan = parish.plan(sequence(&["Amen"]), Some(record.theme.id()));
    parish.measure(plan);
    assert_eq!(parish.state(plan), Some(ReadinessState::Ready));

    let pale = black.with_background(Background::Solid(black.text()));
    let (id, parent) = (record.theme.id(), record.theme.revision());
    parish
        .wait_for(|storage| storage.save_theme(id, pale, None, parent))
        .expect("saved");
    parish.refresh();

    assert_eq!(parish.state(plan), None, "the old answer is gone");
}

#[gpui::test]
fn a_save_during_a_read_is_read_again_before_anything_is_said(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "during");
    let plan = parish.plan(sequence(&["Amen"]), None);
    parish.measure(plan);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let seen = heard.clone();
    let _heard = parish.cx.update(|cx| {
        cx.subscribe(&parish.store, move |store, event: &ReadinessEvent, cx| {
            let ReadinessEvent::Changed(plan) = *event;
            seen.borrow_mut().push(state(store.read(cx), plan));
        })
    });
    let (open, gate) = async_channel::bounded(1);
    *parish.arranged.hold_read.borrow_mut() = Some(gate);
    let read = parish.arranged.read.get();
    parish.refresh();
    let arranged = parish.arranged.clone();
    parish.until(|_| arranged.read.get() > read);

    parish.rewrite(plan, "\u{271D}");
    parish.refresh();
    open.close();
    parish.until(|store| state(store, plan) == Some(ReadinessState::ReadyWithWarnings));
    parish.cx.run_until_parked();

    let heard = heard.borrow();
    assert!(
        !heard.contains(&Some(ReadinessState::Ready)),
        "the older read was published: {heard:?}"
    );
}

#[gpui::test]
fn what_cannot_be_read_is_given_up_until_something_is_saved(cx: &mut TestAppContext) {
    let mut parish = parish(cx, "given-up");
    let record = parish.theme(over_a_picture(), true);
    let plan = parish.plan(sequence(&["Amen"]), Some(record.theme.id()));
    *parish.arranged.picture.borrow_mut() = Some(Err(StorageError::InvalidInput {
        field: "picture",
        reason: "refused by the test",
    }));
    parish.measure(plan);
    parish.rest();
    let gave_up = |parish: &mut Parish<'_>| {
        parish
            .store
            .read_with(parish.cx, |store, _| store.gave_up(plan))
    };
    assert_eq!(parish.state(plan), None);
    assert!(gave_up(&mut parish));

    *parish.arranged.picture.borrow_mut() = None;
    parish.refresh();
    assert!(!gave_up(&mut parish), "a save is another try");

    parish.rest();
    parish.arranged.broken_records.set(true);
    parish.refresh();
    parish.rest();
    assert!(gave_up(&mut parish));
}
