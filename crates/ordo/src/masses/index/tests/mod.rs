//! Behaviour of Masses → Upcoming, History and Archive through the shell that
//! hosts them, over a real parish store. A thin source over that store stands
//! in for damage and failures.

mod actions;
mod copy;
mod defaults;
mod details;
mod forms;
mod inspector;
mod item_editors;
mod journey;
mod page;
mod parish_journey;
mod plan;
mod planner;
mod readiness;
mod shared_review;
mod structure;
mod theme_chooser;
mod theme_editor;
mod title_cue;

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{
        CelebrationId, ChoirId, HistorySessionId, ManagedAssetId, MassItemId, MassPlanId,
        MassSectionId, MassTemplateId, RevisionId, ThemeId,
    },
    mass_planning::{
        CelebrationDetails, LinkedEntry, LiturgicalColor, LocalContent, MassDefaults, MassPlans,
        MassTemplateDraft, MassTemplates, NewChoir, NewPlan, NewText, ParishDefaults, PlanRecord,
        ReadinessCause, Requirement, Schedule, TemplateItem, TemplateItemKind,
    },
    mass_sections::default_sections,
    song_library::ChoirDraft,
};
use gpui::{Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use storage::{
    CelebrationRecord, DamagedCelebration, DamagedMassPlan, DamagedResponseEntry, MadeInStep,
    MassPlanContent, MassPlanRecord, MassPlanReuse, MassPlanningList, PlanningRemoval, ReuseInto,
    ReusedMassPlans, StorageError, ThemeRecord,
};
use time::{Date, Month, OffsetDateTime};

use super::{
    Clock, Group, Key, MassesIndex, MassesSource, Tab,
    store::{Entries, PlanChoices, Read, State},
};
use crate::{
    BUILD_IDENTITY,
    masses::readiness::Answer,
    shell::ShellView,
    songs::{
        LibraryStore, StorageSlot,
        choirs::tests::{click, open_parish, present, temp_dir, wait},
        lyrics::tests::toasts,
        store::fresh_entity,
    },
    themes::runtime::{Picture, StoreFuture, ThemeSource},
};

pub(super) struct TestClock(Cell<OffsetDateTime>);

impl TestClock {
    pub fn set(&self, at: OffsetDateTime) {
        self.0.set(at);
    }
}

impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        self.0.get()
    }
}

pub(super) fn moment(month: u8, day: u8, hour: u8, minute: u8) -> OffsetDateTime {
    let month = Month::try_from(month).expect("month");
    let date = Date::from_calendar_date(2026, month, day).expect("date");
    date.with_hms(hour, minute, 0).expect("time").assume_utc()
}

/// The real store, with what a test arranges over it.
pub(super) struct Source {
    slot: StorageSlot,
    pub fail_reads: Cell<bool>,
    /// No Theme can be read by itself.
    pub fail_themes: Cell<bool>,
    /// The Parish defaults alone can't be read.
    pub fail_defaults: Cell<bool>,
    pub fail_writes: Cell<bool>,
    /// The Library's entries can't be read, or its responses are gone.
    pub fail_entries: Cell<bool>,
    pub lose_entries: Cell<bool>,
    /// The Library's responses are listed as damaged.
    pub damage_entries: Cell<bool>,
    /// An earlier revision of an entry can't be read.
    pub fail_revisions: Cell<bool>,
    /// Records listed as damaged.
    pub damaged: RefCell<Vec<PlanRecord>>,
    /// Damaged plans listed with no Celebration.
    pub orphans: RefCell<Vec<MassPlanId>>,
    /// While set, a read is not answered until its sender is dropped.
    hold_reads: RefCell<Option<async_channel::Receiver<()>>>,
    /// The same for the answer to a write.
    hold_writes: RefCell<Option<async_channel::Receiver<()>>>,
}

impl Source {
    pub fn hold(&self) -> async_channel::Sender<()> {
        let (open, shut) = async_channel::bounded(1);
        *self.hold_reads.borrow_mut() = Some(shut);
        open
    }

    pub fn hold_writes(&self) -> async_channel::Sender<()> {
        let (open, shut) = async_channel::bounded(1);
        *self.hold_writes.borrow_mut() = Some(shut);
        open
    }

    /// Asks for `write` unless writes are to fail: asking is what starts it.
    fn write<T: 'static>(
        &self,
        write: impl FnOnce(&StorageSlot) -> StoreFuture<T>,
    ) -> StoreFuture<T> {
        let asked = (!self.fail_writes.get()).then(|| write(&self.slot));
        let gate = self.hold_writes.borrow().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            match asked {
                Some(asked) => asked.await,
                None => Err(StorageError::Busy),
            }
        })
    }
}

fn damage(list: &mut MassPlanningList, record: PlanRecord) {
    let celebrations = &mut list.celebrations;
    let plans = &mut list.plans;
    let broken = |id: MassPlanId, record: &storage::MassPlanRecord| DamagedMassPlan {
        id,
        celebration: Some(record.plan.celebration()),
        archived: record.plan.archive_state().is_archived(),
        error: StorageError::Busy,
        edited_at: None,
    };
    if let PlanRecord::Celebration(id) = record {
        let found = celebrations.celebrations.iter();
        for found in found.filter(|found| found.celebration.id() == id) {
            celebrations.damaged.push(DamagedCelebration {
                id,
                error: StorageError::Busy,
                archived: found.celebration.archive_state().is_archived(),
                edited_at: None,
            });
        }
        celebrations
            .celebrations
            .retain(|found| found.celebration.id() != id);
    }
    let hit = |found: &storage::MassPlanRecord| match record {
        PlanRecord::Celebration(id) => found.plan.celebration() == id,
        PlanRecord::Plan(id) => found.plan.id() == id,
    };
    for found in plans.plans.iter().filter(|found| hit(found)) {
        plans.damaged.push(broken(found.plan.id(), found));
    }
    plans.plans.retain(|found| !hit(found));
}

impl ThemeSource for Source {
    fn default_theme(&self) -> StoreFuture<Option<ThemeRecord>> {
        self.slot.default_theme()
    }

    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Picture> {
        self.slot.picture(asset)
    }
}

impl MassesSource for Source {
    fn theme(&self, id: ThemeId) -> StoreFuture<ThemeRecord> {
        if self.fail_themes.get() {
            return Box::pin(async { Err(StorageError::Busy) });
        }
        self.slot.theme(id)
    }

    fn asset_bytes(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        self.slot.asset_bytes(asset)
    }

    fn list(&self) -> StoreFuture<MassPlanningList> {
        let list = self.slot.list();
        let damaged = self.damaged.borrow().clone();
        let failed = self.fail_reads.get();
        let orphans = self.orphans.borrow().clone();
        let gate = self.hold_reads.borrow().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            if failed {
                return Err(StorageError::Busy);
            }
            let mut list = list.await?;
            for record in damaged {
                damage(&mut list, record);
            }
            let orphaned = list.plans.damaged.iter_mut();
            for plan in orphaned.filter(|plan| orphans.contains(&plan.id)) {
                plan.celebration = None;
            }
            Ok(list)
        })
    }

    fn defaults(&self) -> StoreFuture<MassDefaults> {
        if self.fail_defaults.get() {
            return Box::pin(async { Err(StorageError::Busy) });
        }
        self.slot.defaults()
    }

    fn archive(&self, record: PlanRecord) -> StoreFuture<()> {
        self.write(|slot| slot.archive(record))
    }

    fn unarchive(&self, record: PlanRecord) -> StoreFuture<()> {
        self.write(|slot| slot.unarchive(record))
    }

    fn delete(&self, record: PlanRecord) -> StoreFuture<()> {
        self.write(|slot| slot.delete(record))
    }

    fn removal(&self, record: PlanRecord) -> StoreFuture<PlanningRemoval> {
        self.slot.removal(record)
    }

    fn choices(&self) -> Read<PlanChoices> {
        self.slot.choices()
    }

    fn entries(&self) -> Read<Entries> {
        if self.fail_entries.get() {
            return Box::pin(async { Err("busy".to_owned()) });
        }
        let read = self.slot.entries();
        let lose = self.lose_entries.get();
        let damage = self.damage_entries.get();
        Box::pin(async move {
            let (mut responses, presentations) = read.await?;
            if lose {
                responses.entries.clear();
            }
            if damage {
                let damaged = responses
                    .entries
                    .drain(..)
                    .map(|record| DamagedResponseEntry {
                        id: record.entry.id(),
                        error: StorageError::Busy,
                        is_archived: record.archived_at.is_some(),
                        edited_at: None,
                    });
                responses.damaged.extend(damaged);
            }
            Ok((responses, presentations))
        })
    }

    fn revision(&self, entry: LinkedEntry, revision: RevisionId) -> Read<LocalContent> {
        if self.fail_revisions.get() {
            return Box::pin(async { Err("busy".to_owned()) });
        }
        self.slot.revision(entry, revision)
    }

    fn create_celebration(&self, details: CelebrationDetails) -> StoreFuture<CelebrationRecord> {
        self.write(|slot| slot.create_celebration(details))
    }

    fn save_celebration(
        &self,
        id: CelebrationId,
        details: CelebrationDetails,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<CelebrationRecord> {
        self.write(|slot| slot.save_celebration(id, details, session, expected))
    }

    fn add_plan(
        &self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> StoreFuture<(MassPlanRecord, MadeInStep)> {
        self.write(|slot| slot.add_plan(celebration, content))
    }

    fn undo_adding(&self, made: MadeInStep) -> StoreFuture<()> {
        self.write(|slot| slot.undo_adding(made))
    }

    fn save_plan(
        &self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassPlanRecord> {
        self.write(|slot| slot.save_plan(id, content, session, expected))
    }

    fn reuse(&self, into: ReuseInto, plans: Vec<MassPlanReuse>) -> StoreFuture<ReusedMassPlans> {
        self.write(|slot| slot.reuse(into, plans))
    }
}

/// A parish store being filled before the shell opens on it.
pub(super) struct Parish<'a> {
    cx: &'a mut TestAppContext,
    pub slot: StorageSlot,
    library: Entity<LibraryStore>,
}

/// What a test says about one plan.
pub(super) struct Planned {
    pub time: &'static str,
    pub language: &'static str,
    pub choir: Option<ChoirId>,
    pub presider: Option<&'static str>,
    pub location: Option<&'static str>,
    pub anticipated: bool,
    /// Made with an empty required Song slot, which is one finding.
    pub unfilled: bool,
}

pub(super) fn at(time: &'static str) -> Planned {
    Planned {
        time,
        language: "Cebuano",
        choir: None,
        presider: None,
        location: None,
        anticipated: false,
        unfilled: false,
    }
}

fn template() -> MassTemplates {
    let ids = std::array::from_fn(|_| MassSectionId::from_entity(fresh_entity()));
    let mut sections = default_sections::<TemplateItem>(ids).expect("sections");
    let kind = TemplateItemKind::SongSlot {
        moment: "Entrance".to_owned(),
    };
    let id = MassItemId::from_entity(fresh_entity());
    let item = TemplateItem::new(id, "Entrance Song", Requirement::Required, kind).expect("item");
    sections.add_item(ids[0], 0, item).expect("added");
    let mut templates = MassTemplates::new();
    let draft = MassTemplateDraft::new("Sunday", "Cebuano", sections);
    let id = MassTemplateId::from_entity(fresh_entity());
    let revision = RevisionId::from_entity(fresh_entity());
    templates.create(id, revision, draft).expect("template");
    templates
}

impl Parish<'_> {
    pub fn choir(&mut self, name: &str) -> ChoirId {
        let draft = ChoirDraft::named(name);
        let made = self
            .library
            .update(self.cx, |store, cx| store.create_choir(draft, cx));
        self.cx
            .foreground_executor()
            .block_test(made)
            .expect("choir")
    }

    pub fn celebration(&mut self, title: &str, date: &str) -> CelebrationRecord {
        let date = CivilDate::parse(date).expect("date");
        let mut details = CelebrationDetails::new(date, title);
        details.color = Some(LiturgicalColor::White);
        let made = self
            .slot
            .with(|storage| storage.create_celebration(details))
            .expect("open");
        self.cx
            .foreground_executor()
            .block_test(made)
            .expect("celebration")
    }

    pub fn plan(&mut self, of: &CelebrationRecord, planned: Planned) -> MassPlanId {
        let celebration = &of.celebration;
        let id = celebration.id();
        let mut plans = MassPlans::new();
        plans
            .create_celebration(id, celebration.revision(), celebration.details().clone())
            .expect("celebration");
        let date = celebration.details().date;
        let schedule = Schedule {
            date: match planned.anticipated {
                true => date.previous().expect("the evening before"),
                false => date,
            },
            time: CivilTime::parse(planned.time).expect("time"),
            anticipated: planned.anticipated,
        };
        let text = |text: Option<&str>| NewText::Set(text.map(str::to_owned));
        let new = NewPlan {
            id: MassPlanId::from_entity(fresh_entity()),
            revision: RevisionId::from_entity(fresh_entity()),
            schedule,
            choir: NewChoir::Set(planned.choir),
            presider: text(planned.presider),
            location: text(planned.location),
        };
        let defaults = ParishDefaults::default();
        let templates = template();
        let made = match planned.unfilled {
            true => {
                let template = templates.templates().next().expect("template");
                let latest = Default::default();
                plans.create_from_template(id, new, template, &defaults, &latest, fresh_entity)
            }
            false => plans.create_empty(id, new, planned.language, &defaults, fresh_entity),
        };
        let mut content = MassPlanContent::from(made.expect("plan"));
        // The template is not stored, so the plan does not name it.
        content.template = None;
        let made = self
            .slot
            .with(|storage| storage.create_mass_plan(id, content))
            .expect("open");
        let record = self.cx.foreground_executor().block_test(made);
        record.expect("stored plan").plan.id()
    }

    /// Does one write behind the lists' back.
    pub fn archive(&mut self, record: PlanRecord) {
        let done = self.slot.archive(record);
        self.cx
            .foreground_executor()
            .block_test(done)
            .expect("archived");
    }
}

/// The shell on Masses, over a parish.
pub(super) struct Opened<'a> {
    pub shell: Entity<ShellView>,
    pub vcx: &'a mut VisualTestContext,
    pub slot: StorageSlot,
    pub source: Rc<Source>,
    pub clock: Rc<TestClock>,
    dir: PathBuf,
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

pub(super) fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split_whitespace() {
        let keystroke = gpui::Keystroke::parse(key).expect("key");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    }
}

/// Opens the shell on a fresh parish that `seed` fills, today being Wednesday
/// 28 October 2026, without waiting for the lists.
pub(super) fn open_unread<'a, T>(
    cx: &'a mut TestAppContext,
    tag: &str,
    arrange: impl FnOnce(&Source),
    seed: impl FnOnce(&mut Parish<'_>) -> T,
) -> (Opened<'a>, T) {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    open_at(cx, dir, arrange, seed)
}

/// The same over the parish that is already in `dir`.
pub(super) fn open_at<'a, T>(
    cx: &'a mut TestAppContext,
    dir: PathBuf,
    arrange: impl FnOnce(&Source),
    seed: impl FnOnce(&mut Parish<'_>) -> T,
) -> (Opened<'a>, T) {
    cx.executor().allow_parking();
    let (slot, store) = open_parish(cx, &dir);
    let mut parish = Parish {
        cx: &mut *cx,
        slot: slot.clone(),
        library: store.clone(),
    };
    let seeded = seed(&mut parish);
    let source = Rc::new(Source {
        slot: slot.clone(),
        fail_reads: Cell::new(false),
        fail_themes: Cell::new(false),
        fail_defaults: Cell::new(false),
        fail_writes: Cell::new(false),
        fail_entries: Cell::new(false),
        lose_entries: Cell::new(false),
        damage_entries: Cell::new(false),
        fail_revisions: Cell::new(false),
        damaged: RefCell::default(),
        orphans: RefCell::default(),
        hold_reads: RefCell::default(),
        hold_writes: RefCell::default(),
    });
    arrange(&source);
    let clock = Rc::new(TestClock(Cell::new(moment(10, 28, 9, 0))));
    cx.update(crate::init_ui).expect("ui");
    let (shell, vcx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.set_masses(source.clone(), clock.clone(), window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    vcx.simulate_resize(size(px(1920.0), px(1080.0)));
    settle(vcx);
    let opened = Opened {
        shell,
        vcx,
        slot,
        source,
        clock,
        dir,
    };
    (opened, seeded)
}

pub(super) fn open<'a, T>(
    cx: &'a mut TestAppContext,
    tag: &str,
    seed: impl FnOnce(&mut Parish<'_>) -> T,
) -> (Opened<'a>, T) {
    let (mut opened, seeded) = open_unread(cx, tag, |_| {}, seed);
    opened.wait_ready();
    (opened, seeded)
}

impl Opened<'_> {
    pub fn masses(&mut self) -> Entity<MassesIndex> {
        self.shell
            .read_with(self.vcx, |shell, _| shell.masses().clone())
    }

    pub fn wait_ready(&mut self) {
        let masses = self.masses();
        wait(self.vcx, |cx| {
            masses.read_with(cx, |masses, cx| {
                *masses.store.read(cx).state() == State::Ready
            })
        });
        settle(self.vcx);
        self.wait_checked();
    }

    /// Waits until readiness has nothing left to work out.
    pub fn wait_checked(&mut self) {
        let store = self
            .shell
            .read_with(self.vcx, |shell, _| shell.readiness().clone());
        wait(self.vcx, |cx| {
            store.read_with(cx, |store, _| store.is_idle())
        });
        settle(self.vcx);
    }

    /// Why the plan of `key` is not ready, as far as it is known.
    pub fn causes(&mut self, key: Key) -> Vec<ReadinessCause> {
        let Key::Plan(plan) = key else {
            panic!("{key:?} is not a plan");
        };
        self.wait_checked();
        let store = self
            .shell
            .read_with(self.vcx, |shell, _| shell.readiness().clone());
        store.read_with(self.vcx, |store, _| match store.answer(plan) {
            Some(Answer::Known { readiness, .. }) => {
                readiness.findings.iter().map(|found| found.cause).collect()
            }
            other => panic!("readiness of the plan is {other:?}"),
        })
    }

    pub fn groups(&mut self, tab: Tab) -> Vec<Group> {
        let masses = self.masses();
        masses.read_with(self.vcx, |masses, cx| masses.groups(tab, cx))
    }

    pub fn titles(&mut self, tab: Tab) -> Vec<String> {
        let groups = self.groups(tab);
        groups.into_iter().map(|group| group.title).collect()
    }

    pub fn group(&mut self, tab: Tab, title: &str) -> Group {
        let groups = self.groups(tab);
        groups
            .into_iter()
            .find(|group| group.title == title)
            .unwrap_or_else(|| panic!("no group {title}"))
    }

    /// The plans listed under `title`, by their scheduled times.
    pub fn times(&mut self, tab: Tab, title: &str) -> Vec<String> {
        let rows = self.group(tab, title).rows;
        rows.into_iter().map(|row| row.time).collect()
    }

    /// Reads again, as after a change made to what the source lists.
    pub fn reload(&mut self) {
        let masses = self.masses();
        masses.update(self.vcx, |masses, cx| {
            masses.store.update(cx, |store, cx| store.reload(cx));
        });
        self.vcx.run_until_parked();
        settle(self.vcx);
    }

    /// The row that holds the keyboard, itself or in a control of its own.
    pub fn within(&mut self) -> Option<Key> {
        let masses = self.masses();
        self.vcx.update(|window, cx| {
            let mut rows = masses.read(cx).focus.iter();
            rows.find(|(_, handle)| handle.contains_focused(window, cx))
                .map(|(key, _)| *key)
        })
    }

    pub fn focused(&mut self) -> Option<Key> {
        let masses = self.masses();
        self.vcx.update(|window, cx| {
            let mut rows = masses.read(cx).focus.iter();
            rows.find(|(_, handle)| handle.is_focused(window))
                .map(|(key, _)| *key)
        })
    }

    pub fn tab(&mut self, at: usize) {
        click(self.vcx, format!("tab-{at}").leak());
        settle(self.vcx);
    }

    pub fn click(&mut self, selector: &str) {
        click(self.vcx, selector.to_owned().leak());
        settle(self.vcx);
    }

    pub fn present(&mut self, selector: &str) -> bool {
        present(self.vcx, selector.to_owned().leak())
    }

    pub fn press(&mut self, keys: &str) {
        press(self.vcx, keys);
        settle(self.vcx);
    }

    /// Chooses entry `at` of the menu of `name`.
    pub fn choose(&mut self, name: &str, at: usize) {
        self.click(&format!("button-More actions for {name}"));
        self.click(&format!("choice-{at}"));
    }

    pub fn toasts(&mut self) -> Vec<String> {
        toasts(&self.shell, self.vcx)
    }

    /// Waits for a write's own answer.
    pub fn wait_toast(&mut self, text: &str) {
        for _ in 0..200 {
            self.vcx.run_until_parked();
            if self.toasts().iter().any(|toast| toast == text) {
                settle(self.vcx);
                // Still there: a change of page did not take it back.
                assert!(self.toasts().iter().any(|toast| toast == text), "{text}");
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("no toast {text:?}, only {:?}", self.toasts());
    }

    pub fn close(self) {
        let dir = self.shut();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Closes the database and keeps the parish, to be opened again.
    pub fn shut(self) -> PathBuf {
        self.vcx
            .foreground_executor()
            .block_test(self.slot.shutdown());
        self.dir
    }
}

/// Keys of the two Celebrations and the plans of the first.
pub(super) struct Week {
    pub all_saints: CelebrationId,
    pub all_souls: CelebrationId,
    pub evening: MassPlanId,
    pub early: MassPlanId,
    pub late: MassPlanId,
}

/// What sentences call the Celebration of [`week`].
pub(super) const SAINTS: &str = "All Saints on Sun 1 Nov 2026";
/// And its Mass at 06:00.
pub(super) const EARLY: &str = "the 06:00 Mass of All Saints on Sun 1 Nov 2026";

/// All Saints with three Masses, All Souls with none, and one past Sunday.
pub(super) fn week(parish: &mut Parish<'_>) -> Week {
    let koro = parish.choir("Koro San Roque");
    let youth = parish.choir("Youth Choir");
    let all_saints = parish.celebration("All Saints", "2026-11-01");
    let all_souls = parish.celebration("All Souls", "2026-11-02");
    let past = parish.celebration("Thirtieth Sunday", "2026-10-25");
    let late = parish.plan(
        &all_saints,
        Planned {
            language: "English",
            choir: Some(youth),
            presider: Some("Fr. Jun Tabada"),
            location: Some("Chapel of San Isidro"),
            ..at("09:00")
        },
    );
    let early = parish.plan(
        &all_saints,
        Planned {
            unfilled: true,
            ..at("06:00")
        },
    );
    let evening = parish.plan(
        &all_saints,
        Planned {
            choir: Some(koro),
            presider: Some("Fr. Ramon Abellana"),
            anticipated: true,
            ..at("18:00")
        },
    );
    parish.plan(&past, at("07:00"));
    Week {
        all_saints: all_saints.celebration.id(),
        all_souls: all_souls.celebration.id(),
        evening,
        early,
        late,
    }
}
