//! The single owner of the parish Themes the Library lists.
//!
//! [`ThemesStore`] is a GPUI entity. It loads once the parish library is open,
//! runs one write at a time and reads the list again after each. Specimen frames
//! exist only while the page is shown. They are made one at a time, off the
//! GPUI thread, and kept for their revision.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use domain::{
    identity::{RevisionId, ThemeId},
    mass_planning::ThemeState,
    song_library::ArchiveState,
    themes::{ThemeFinding, ThemeSettings, ordo_black},
};
use gpui::{App, AppContext as _, AsyncApp, Context, Entity, SharedString, Subscription, Task};
use rendering::{Frame, ResolvedTheme, TemplateContent, TemplateKind};
use storage::{
    AssetUpload, MassPlanningList, NewTheme, StorageError, ThemeHistoryEntry, ThemeList,
    ThemeRecord,
};

use crate::{
    performance::hot_path::{self, HotPathKind},
    plate_images,
    songs::{LibraryState, LibraryStore, StorageSlot},
    themes::{
        compose, refresh,
        runtime::{StoreFuture, ThemeSource, resolve_record},
    },
};

/// Where the Library reads and writes Themes. Asking must not block.
pub(crate) trait ThemeLibrarySource: ThemeSource {
    fn themes(&self) -> StoreFuture<ThemeList>;
    fn create(&self, theme: NewTheme) -> StoreFuture<ThemeRecord>;
    fn rename(&self, id: ThemeId, name: String, from: RevisionId) -> StoreFuture<ThemeRecord>;
    /// Saves settings as a new revision; `StaleRevision` when `from` is no
    /// longer the latest. A new `picture` is stored with it and takes the place
    /// of the background's asset; otherwise a stored picture is kept.
    fn save(
        &self,
        id: ThemeId,
        settings: ThemeSettings,
        picture: Option<AssetUpload>,
        from: RevisionId,
    ) -> StoreFuture<ThemeRecord>;
    /// Saves an earlier revision again, under the same rule as a save.
    fn restore(&self, revision: RevisionId, from: RevisionId) -> StoreFuture<ThemeRecord>;
    /// How many Mass plans that can still be edited show each Theme, Ordo
    /// Black under its own identity. The parish default also counts the plans
    /// that have no Theme of their own.
    fn mass_plan_counts(&self) -> StoreFuture<PlanCounts>;
    /// A Theme's revisions, oldest first.
    fn history(&self, id: ThemeId) -> StoreFuture<Vec<ThemeHistoryEntry>>;
    fn set_default(&self, id: Option<ThemeId>) -> StoreFuture<()>;
    fn archive(&self, id: ThemeId) -> StoreFuture<()>;
    fn unarchive(&self, id: ThemeId) -> StoreFuture<()>;
}

/// Mass plans by the Theme they show. A Theme no plan shows is absent.
pub(crate) type PlanCounts = HashMap<ThemeId, usize>;

/// Counts the plans of `planning` that are not archived, by themselves or with
/// their Celebration.
fn plan_counts(themes: &ThemeList, planning: &MassPlanningList) -> PlanCounts {
    let readable = themes
        .themes
        .iter()
        .filter(|record| record.is_parish_default);
    let damaged = themes
        .damaged
        .iter()
        .filter(|theme| theme.is_parish_default);
    let parish_default = readable
        .map(|record| record.theme.id())
        .chain(damaged.map(|theme| theme.id))
        .next()
        .unwrap_or_else(|| ordo_black().id());
    let retired: HashSet<_> = planning
        .celebrations
        .celebrations
        .iter()
        .filter(|record| record.celebration.archive_state() != ArchiveState::Active)
        .map(|record| record.celebration.id())
        .collect();
    let editable = planning.plans.plans.iter().filter(|record| {
        record.plan.archive_state() == ArchiveState::Active
            && !retired.contains(&record.plan.celebration())
    });
    let mut counts = PlanCounts::new();
    for record in editable {
        let shown: HashSet<ThemeId> = record
            .plan
            .shown_themes(parish_default, |_| ThemeState::Available)
            .into_iter()
            .map(|(_, shown)| shown.theme)
            .collect();
        for theme in shown {
            *counts.entry(theme).or_default() += 1;
        }
    }
    counts
}

/// Asks the open database, or answers that there is none.
fn ask<T: 'static, F>(
    slot: &StorageSlot,
    ask: impl FnOnce(&storage::Storage) -> F,
) -> StoreFuture<T>
where
    F: Future<Output = Result<T, StorageError>> + 'static,
{
    hot_path::note(HotPathKind::WorkerSend);
    match slot.with(ask) {
        Some(answer) => Box::pin(answer),
        None => Box::pin(async { Err(StorageError::WorkerUnavailable) }),
    }
}

/// A closed or never opened database lists no Theme and takes no write.
impl ThemeLibrarySource for StorageSlot {
    fn themes(&self) -> StoreFuture<ThemeList> {
        if !self.is_open() {
            return Box::pin(async {
                Ok(ThemeList {
                    themes: Vec::new(),
                    damaged: Vec::new(),
                })
            });
        }
        ask(self, |storage| storage.themes())
    }

    fn create(&self, theme: NewTheme) -> StoreFuture<ThemeRecord> {
        ask(self, |storage| storage.create_theme(theme))
    }

    fn rename(&self, id: ThemeId, name: String, from: RevisionId) -> StoreFuture<ThemeRecord> {
        ask(self, |storage| storage.rename_theme(id, name, from))
    }

    fn save(
        &self,
        id: ThemeId,
        settings: ThemeSettings,
        picture: Option<AssetUpload>,
        from: RevisionId,
    ) -> StoreFuture<ThemeRecord> {
        ask(self, |storage| {
            storage.save_theme(id, settings, picture, from)
        })
    }

    fn restore(&self, revision: RevisionId, from: RevisionId) -> StoreFuture<ThemeRecord> {
        ask(self, |storage| {
            storage.restore_theme_revision(revision, from)
        })
    }

    fn mass_plan_counts(&self) -> StoreFuture<PlanCounts> {
        if !self.is_open() {
            return Box::pin(async { Ok(PlanCounts::new()) });
        }
        let slot = self.clone();
        Box::pin(async move {
            let themes = ask(&slot, |storage| storage.themes()).await?;
            let planning = ask(&slot, |storage| storage.mass_planning()).await?;
            Ok(plan_counts(&themes, &planning))
        })
    }

    fn history(&self, id: ThemeId) -> StoreFuture<Vec<ThemeHistoryEntry>> {
        ask(self, |storage| storage.theme_history(id))
    }

    fn set_default(&self, id: Option<ThemeId>) -> StoreFuture<()> {
        ask(self, |storage| storage.set_default_theme(id))
    }

    fn archive(&self, id: ThemeId) -> StoreFuture<()> {
        ask(self, |storage| storage.archive_theme(id))
    }

    fn unarchive(&self, id: ThemeId) -> StoreFuture<()> {
        ask(self, |storage| storage.unarchive_theme(id))
    }
}

/// Where the Theme list is in its life.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ThemesState {
    Loading,
    Ready,
    /// The list could not be read; the message says why.
    Unavailable(SharedString),
}

/// What a card's specimen is drawn from.
#[derive(Clone, Default)]
pub(crate) struct Specimen {
    /// `None` while it is being made, or when the slide cannot be composed.
    pub frame: Option<Arc<Frame>>,
    pub degraded: bool,
}

struct Slide {
    /// The revision the specimen shows; `None` once it has to be made again.
    revision: Option<RevisionId>,
    specimen: Specimen,
    /// Set when the picture could not be read, so the next list tries again.
    unread: bool,
}

/// The specimen being made now.
struct Making {
    id: Option<ThemeId>,
    revision: RevisionId,
    /// Dropping it cancels the work.
    _task: Task<()>,
}

/// The one write the Library can ask for.
pub(crate) enum ThemeWrite {
    Create(Box<NewTheme>),
    Rename(ThemeId, String, RevisionId),
    /// The editor's **Save**, with any new picture, from the revision it
    /// started from.
    Save(ThemeId, Box<ThemeSettings>, Option<AssetUpload>, RevisionId),
    /// Undo of a save: the revision to bring back, and the one now.
    Restore(RevisionId, RevisionId),
    SetDefault(Option<ThemeId>),
    Archive(ThemeId),
    Unarchive(ThemeId),
}

/// The refusal while another write is in flight.
pub(crate) const BUSY: &str = "Ordo is still saving the last change.";
const NOT_READY: &str = "The parish library is not open yet";
/// The refusal of a write from a revision that is no longer the latest.
pub(in crate::themes) const STALE: &str = "This Theme changed in the meantime. Try again.";
/// The refusal of a write to an archived Theme.
pub(in crate::themes) const ARCHIVED: &str = "Restore it first.";
const UNREADABLE: &str = "The parish Themes couldn\u{2019}t be read.";

/// What the operator is told when storage refuses or fails.
fn copy(error: &StorageError) -> &'static str {
    match error {
        StorageError::ParishDefaultTheme => {
            "It\u{2019}s the parish default. Set another Theme as the parish default first."
        }
        StorageError::StaleRevision { .. } => STALE,
        StorageError::AlreadyArchived { .. } => "It\u{2019}s already archived.",
        StorageError::NotArchived { .. } => "It isn\u{2019}t archived.",
        StorageError::Archived { .. } => ARCHIVED,
        StorageError::RevisionIntegrity { .. } => "This Theme can\u{2019}t be read.",
        _ => "The change couldn\u{2019}t be written to the parish database.",
    }
}

/// The content of every card's specimen (Decision 284: a Lyrics slide).
pub(crate) fn specimen_content() -> TemplateContent {
    TemplateContent {
        kind: TemplateKind::Lyrics,
        header: Some("Bersikulo 1".to_owned()),
        body: "Daygon ta ang Ginoo\nsa tanang kasingkasing".to_owned(),
        footer: None,
        image: None,
    }
}

pub(crate) struct ThemesStore {
    source: Rc<dyn ThemeLibrarySource>,
    library: Entity<LibraryStore>,
    state: ThemesState,
    list: ThemeList,
    busy: bool,
    load: Option<Task<()>>,
    /// `None` until the Mass plans are first counted.
    counts: Option<PlanCounts>,
    /// The count asked for when the page is shown again.
    counting: Option<Task<()>>,
    /// Specimens by Theme; `None` is Ordo Black.
    slides: HashMap<Option<ThemeId>, Slide>,
    making: Option<Making>,
    /// `None` while the page is not shown; else whether archived cards are.
    shown: Option<bool>,
    _follow: Subscription,
}

impl ThemesStore {
    /// A store over `source` that loads once `library` has opened the
    /// database.
    pub(crate) fn new(
        source: Rc<dyn ThemeLibrarySource>,
        library: &Entity<LibraryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let follow = cx.observe(library, |this, library, cx| {
            let state = library.read(cx).state().clone();
            this.follow(&state, cx);
        });
        let mut store = Self {
            source,
            library: library.clone(),
            state: ThemesState::Loading,
            list: ThemeList {
                themes: Vec::new(),
                damaged: Vec::new(),
            },
            busy: false,
            load: None,
            counts: None,
            counting: None,
            slides: HashMap::new(),
            making: None,
            shown: None,
            _follow: follow,
        };
        let state = library.read(cx).state().clone();
        store.follow(&state, cx);
        store
    }

    fn follow(&mut self, library: &LibraryState, cx: &mut Context<Self>) {
        match library {
            LibraryState::Loading => {}
            LibraryState::Unavailable(message) => {
                self.state = ThemesState::Unavailable(message.clone());
                cx.notify();
            }
            LibraryState::Ready => {
                if self.state != ThemesState::Ready && self.load.is_none() {
                    self.reload(cx);
                }
            }
        }
    }

    /// Reads the list again.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        self.state = match &self.state {
            ThemesState::Ready => ThemesState::Ready,
            _ => ThemesState::Loading,
        };
        self.load = Some(cx.spawn(async move |this, cx| {
            let read = source.themes().await;
            let counts = source.mass_plan_counts().await;
            let _ = this.update(cx, |this, cx| {
                this.load = None;
                this.counting = None;
                this.counted(counts);
                this.apply(read, cx);
            });
        }));
        cx.notify();
    }

    fn apply(&mut self, read: Result<ThemeList, StorageError>, cx: &mut Context<Self>) {
        match read {
            Ok(list) => {
                self.list = list;
                self.state = ThemesState::Ready;
                for slide in self.slides.values_mut().filter(|slide| slide.unread) {
                    slide.revision = None;
                }
                self.sync_slides(cx);
            }
            Err(error) => {
                eprintln!("the parish Themes did not load: {error}");
                self.state = ThemesState::Unavailable(UNREADABLE.into());
            }
        }
        cx.notify();
    }

    /// The page is on screen, with or without the archived cards.
    pub(crate) fn show(&mut self, archived: bool, cx: &mut Context<Self>) {
        if self.shown != Some(archived) {
            if self.shown.is_none() && self.state == ThemesState::Ready {
                self.recount(cx);
            }
            self.shown = Some(archived);
            self.sync_slides(cx);
        }
    }

    /// The page was left; its specimens are dropped.
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) {
        if self.shown.take().is_some() {
            self.sync_slides(cx);
        }
    }

    /// Drops the specimens no card shows and starts the next one a card lacks.
    fn sync_slides(&mut self, cx: &mut Context<Self>) {
        let wanted = self.wanted();
        self.slides
            .retain(|id, _| wanted.iter().any(|(wanted, ..)| wanted == id));
        let still_wanted = |making: &Making| {
            wanted
                .iter()
                .any(|(id, revision, _)| *id == making.id && *revision == making.revision)
        };
        if !self.making.as_ref().is_some_and(still_wanted) {
            let next = wanted.into_iter().find(|(id, revision, _)| {
                self.slides.get(id).and_then(|slide| slide.revision) != Some(*revision)
            });
            self.making = next.map(|(id, revision, record)| Making {
                id,
                revision,
                _task: self.make(id, revision, record, cx),
            });
        }
        cx.defer(plate_images::release_dead);
    }

    /// The specimens the page shows now, in card order.
    fn wanted(&self) -> Vec<(Option<ThemeId>, RevisionId, Option<ThemeRecord>)> {
        let Some(archived) = self.shown else {
            return Vec::new();
        };
        let records = self
            .list
            .themes
            .iter()
            .filter(|record| archived || record.archived_at.is_none());
        std::iter::once((None, ordo_black().revision(), None))
            .chain(records.map(|record| {
                let theme = &record.theme;
                (Some(theme.id()), theme.revision(), Some(record.clone()))
            }))
            .collect()
    }

    /// Makes one specimen. The older picture stays up until it is done.
    fn make(
        &self,
        id: Option<ThemeId>,
        revision: RevisionId,
        record: Option<ThemeRecord>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let (specimen, unread) = make_specimen(source.as_ref(), record, cx).await;
            let _ = this.update(cx, |this, cx| {
                let slide = Slide {
                    revision: Some(revision),
                    specimen,
                    unread,
                };
                this.slides.insert(id, slide);
                this.making = None;
                this.sync_slides(cx);
                cx.notify();
            });
        })
    }

    pub(crate) fn state(&self) -> &ThemesState {
        &self.state
    }

    /// Whether reading again could help: not while there is no open database
    /// to read, which would list no Theme at all.
    pub(crate) fn can_retry(&self, cx: &App) -> bool {
        *self.library.read(cx).state() == LibraryState::Ready
    }

    /// Every readable and damaged Theme, as last read.
    pub(crate) fn list(&self) -> &ThemeList {
        &self.list
    }

    /// The readable Theme `id`, as last read.
    pub(crate) fn record(&self, id: ThemeId) -> Option<&ThemeRecord> {
        self.list
            .themes
            .iter()
            .find(|record| record.theme.id() == id)
    }

    /// A Theme's History, and how many Mass plans use it now. A failure says
    /// nothing, so that History gives its own words.
    pub(in crate::themes) fn history(
        &self,
        id: ThemeId,
        cx: &mut Context<Self>,
    ) -> Task<Result<(Vec<ThemeHistoryEntry>, usize), SharedString>> {
        let source = self.source.clone();
        cx.spawn(async move |_, _| {
            let entries = source.history(id).await;
            let counts = source.mass_plan_counts().await;
            match (entries, counts) {
                (Ok(entries), Ok(counts)) => Ok((entries, counts.get(&id).copied().unwrap_or(0))),
                (Err(error), _) | (_, Err(error)) => {
                    eprintln!("a Theme's History was not read: {error}");
                    Err(SharedString::default())
                }
            }
        })
    }

    /// Where this store reads and writes.
    pub(crate) fn source(&self) -> Rc<dyn ThemeLibrarySource> {
        self.source.clone()
    }

    /// The specimen of a Theme; `None` names Ordo Black.
    pub(crate) fn specimen(&self, id: Option<ThemeId>) -> Specimen {
        self.slides
            .get(&id)
            .map(|slide| slide.specimen.clone())
            .unwrap_or_default()
    }

    /// Whether the picture up for a Theme is still the one from before its
    /// latest change, the new one being drawn.
    pub(crate) fn redrawing(&self, id: Option<ThemeId>) -> bool {
        let Some(record) = id.and_then(|id| self.record(id)) else {
            return false;
        };
        self.slides.get(&id).is_some_and(|slide| {
            slide.specimen.frame.is_some() && slide.revision != Some(record.theme.revision())
        })
    }

    /// How many Mass plans use a Theme, `None` naming Ordo Black; `None` back
    /// until they are counted.
    pub(crate) fn mass_plans_using(&self, id: Option<ThemeId>) -> Option<usize> {
        let id = id.unwrap_or_else(|| ordo_black().id());
        let counts = self.counts.as_ref()?;
        Some(counts.get(&id).copied().unwrap_or(0))
    }

    /// Keeps the last counts when they cannot be read again.
    fn counted(&mut self, counts: Result<PlanCounts, StorageError>) {
        match counts {
            Ok(counts) => self.counts = Some(counts),
            Err(error) => eprintln!("the Mass plans using the Themes were not read: {error}"),
        }
    }

    /// Counts again, for Mass plans changed on another page.
    fn recount(&mut self, cx: &mut Context<Self>) {
        let counted = self.source.mass_plan_counts();
        self.counting = Some(cx.spawn(async move |this, cx| {
            let counts = counted.await;
            let _ = this.update(cx, |this, cx| {
                this.counted(counts);
                cx.notify();
            });
        }));
    }

    /// Puts the record a write returned in the list, for a list that could not
    /// be read again.
    fn put(&mut self, saved: &ThemeRecord) {
        let id = saved.theme.id();
        for record in &mut self.list.themes {
            if record.theme.id() == id {
                *record = saved.clone();
            }
        }
    }

    /// Runs `write`, reads the list again and reloads the parish default. The
    /// answer is the Theme a create made, and arrives after the new list does.
    pub(crate) fn write(
        &mut self,
        write: ThemeWrite,
        cx: &mut Context<Self>,
    ) -> Task<Result<Option<ThemeId>, SharedString>> {
        if self.busy {
            return Task::ready(Err(BUSY.into()));
        }
        if self.state != ThemesState::Ready {
            return Task::ready(Err(NOT_READY.into()));
        }
        self.busy = true;
        // A read already in flight would be older than this write.
        self.load = None;
        cx.notify();
        let source = self.source.clone();
        let (reply, answer) = async_channel::bounded(1);
        // Detached: a caller that goes away must not stop a write half way.
        cx.spawn(async move |this, cx| {
            // The Theme made, and the record a save or restore returned.
            let written = match write {
                ThemeWrite::Create(theme) => source
                    .create(*theme)
                    .await
                    .map(|record| (Some(record.theme.id()), None)),
                ThemeWrite::Rename(id, name, from) => {
                    source.rename(id, name, from).await.map(|_| (None, None))
                }
                ThemeWrite::Save(id, settings, picture, from) => source
                    .save(id, *settings, picture, from)
                    .await
                    .map(|record| (None, Some(record))),
                ThemeWrite::Restore(revision, from) => source
                    .restore(revision, from)
                    .await
                    .map(|record| (None, Some(record))),
                ThemeWrite::SetDefault(id) => source.set_default(id).await.map(|()| (None, None)),
                ThemeWrite::Archive(id) => source.archive(id).await.map(|()| (None, None)),
                ThemeWrite::Unarchive(id) => source.unarchive(id).await.map(|()| (None, None)),
            };
            let read = source.themes().await;
            // A change of default moves the plans with no Theme of their own.
            let counts = source.mass_plan_counts().await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if read.is_err()
                    && let Ok((_, Some(saved))) = &written
                {
                    this.put(saved);
                }
                this.counting = None;
                this.counted(counts);
                this.apply(read, cx);
                refresh(cx);
            });
            let written = written.map(|(made, _)| made).map_err(|error| {
                eprintln!("a Theme write failed: {error}");
                SharedString::from(copy(&error))
            });
            let _ = reply.send(written).await;
        })
        .detach();
        cx.background_spawn(async move {
            let answered = answer.recv().await;
            answered.unwrap_or_else(|_| Err("The change was abandoned.".into()))
        })
    }
}

/// Resolves a record, or Ordo Black without one, and composes the specimen.
/// Also says whether the picture could not be read.
async fn make_specimen(
    source: &dyn ThemeLibrarySource,
    record: Option<ThemeRecord>,
    cx: &mut AsyncApp,
) -> (Specimen, bool) {
    let mut unread = false;
    let (theme, degraded, image) = match record {
        None => (Arc::<ResolvedTheme>::default(), false, None),
        Some(record) => {
            let loaded = resolve_record(source, record, cx).await;
            let degraded = loaded
                .findings
                .iter()
                .any(|finding| matches!(finding, ThemeFinding::Degraded { .. }));
            if let Some(error) = &loaded.unread {
                eprintln!("a parish Theme's picture could not be read: {error}");
                unread = true;
            }
            (loaded.theme, degraded, loaded.image)
        }
    };
    let composed = theme.clone();
    let frame = cx
        .background_spawn(async move { compose(&specimen_content(), &composed) })
        .await;
    if let (Some(plate), Some(image)) = (theme.plate(), image) {
        cx.update(|cx: &mut App| plate_images::adopt(plate, image, cx));
    }
    let specimen = Specimen {
        frame: frame.ok().map(Arc::new),
        degraded,
    };
    (specimen, unread)
}
