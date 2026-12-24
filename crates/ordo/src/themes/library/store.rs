//! The single owner of the parish Themes the Library lists.
//!
//! [`ThemesStore`] is a GPUI entity. It loads once the parish library is open,
//! runs one write at a time and reads the list again after each. Each Theme's
//! specimen frame is made off the GPUI thread and kept for its revision.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use domain::{
    identity::{RevisionId, ThemeId},
    themes::{ThemeFinding, ordo_black},
};
use gpui::{App, AppContext as _, AsyncApp, Context, Entity, SharedString, Subscription, Task};
use rendering::{Frame, ResolvedTheme, TemplateContent, TemplateKind};
use storage::{NewTheme, StorageError, ThemeList, ThemeRecord};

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
    fn set_default(&self, id: Option<ThemeId>) -> StoreFuture<()>;
    fn archive(&self, id: ThemeId) -> StoreFuture<()>;
    fn unarchive(&self, id: ThemeId) -> StoreFuture<()>;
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
    revision: RevisionId,
    specimen: Specimen,
    /// Replacing or dropping it cancels the work for an older revision.
    _make: Task<()>,
}

/// The one write the Library can ask for.
pub(crate) enum ThemeWrite {
    Create(Box<NewTheme>),
    Rename(ThemeId, String, RevisionId),
    SetDefault(Option<ThemeId>),
    Archive(ThemeId),
    Unarchive(ThemeId),
}

/// The refusal while another write is in flight.
pub(crate) const BUSY: &str = "Ordo is still saving the last change.";
const NOT_READY: &str = "The parish library is not open yet";
const UNREADABLE: &str = "The parish Themes couldn\u{2019}t be read.";

/// What the operator is told when storage refuses or fails.
fn copy(error: &StorageError) -> &'static str {
    match error {
        StorageError::ParishDefaultTheme => {
            "It\u{2019}s the parish default. Set another Theme as the parish default first."
        }
        StorageError::StaleRevision { .. } => "This Theme changed in the meantime. Try again.",
        StorageError::AlreadyArchived { .. } => "It\u{2019}s already archived.",
        StorageError::NotArchived { .. } => "It isn\u{2019}t archived.",
        StorageError::Archived { .. } => "Restore it first.",
        StorageError::RevisionIntegrity { .. } => "This Theme can\u{2019}t be read.",
        _ => "The change couldn\u{2019}t be written to the parish database.",
    }
}

/// The content of every card's specimen (Decision 284: a Lyrics slide).
fn specimen_content() -> TemplateContent {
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
    /// Specimens by Theme; `None` is Ordo Black.
    slides: HashMap<Option<ThemeId>, Slide>,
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
            slides: HashMap::new(),
            _follow: follow,
        };
        store.sync_slides(cx);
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
            let _ = this.update(cx, |this, cx| {
                this.load = None;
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
                self.sync_slides(cx);
            }
            Err(error) => {
                eprintln!("the parish Themes did not load: {error}");
                self.state = ThemesState::Unavailable(UNREADABLE.into());
            }
        }
        cx.notify();
    }

    /// Makes the specimen of each Theme that has a new revision, and lets go
    /// of the ones for Themes that are gone.
    fn sync_slides(&mut self, cx: &mut Context<Self>) {
        let black = ordo_black().revision();
        let records = self.list.themes.iter();
        let wanted: Vec<(Option<ThemeId>, RevisionId, Option<ThemeRecord>)> =
            std::iter::once((None, black, None))
                .chain(records.map(|record| {
                    let theme = &record.theme;
                    (Some(theme.id()), theme.revision(), Some(record.clone()))
                }))
                .collect();
        self.slides
            .retain(|id, _| wanted.iter().any(|(wanted, ..)| wanted == id));
        for (id, revision, record) in wanted {
            if self.slides.get(&id).is_some_and(|s| s.revision == revision) {
                continue;
            }
            // The older picture stays up until the new one is made.
            let specimen = self
                .slides
                .get(&id)
                .map(|slide| slide.specimen.clone())
                .unwrap_or_default();
            let source = self.source.clone();
            let make = cx.spawn(async move |this, cx| {
                let specimen = make_specimen(source.as_ref(), record, cx).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(slide) = this.slides.get_mut(&id) {
                        slide.specimen = specimen;
                        cx.notify();
                        cx.defer(plate_images::release_dead);
                    }
                });
            });
            self.slides.insert(
                id,
                Slide {
                    revision,
                    specimen,
                    _make: make,
                },
            );
        }
        cx.defer(plate_images::release_dead);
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

    /// The specimen of a Theme; `None` names Ordo Black.
    pub(crate) fn specimen(&self, id: Option<ThemeId>) -> Specimen {
        self.slides
            .get(&id)
            .map(|slide| slide.specimen.clone())
            .unwrap_or_default()
    }

    /// How many Mass plans use a Theme. Mass plans arrive with T3.6.
    pub(crate) fn mass_plans_using(&self, _: Option<ThemeId>) -> usize {
        0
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
            let written = match write {
                ThemeWrite::Create(theme) => source
                    .create(*theme)
                    .await
                    .map(|record| Some(record.theme.id())),
                ThemeWrite::Rename(id, name, from) => {
                    source.rename(id, name, from).await.map(|_| None)
                }
                ThemeWrite::SetDefault(id) => source.set_default(id).await.map(|()| None),
                ThemeWrite::Archive(id) => source.archive(id).await.map(|()| None),
                ThemeWrite::Unarchive(id) => source.unarchive(id).await.map(|()| None),
            };
            let read = source.themes().await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.apply(read, cx);
                refresh(cx);
            });
            let written = written.map_err(|error| {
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
async fn make_specimen(
    source: &dyn ThemeLibrarySource,
    record: Option<ThemeRecord>,
    cx: &mut AsyncApp,
) -> Specimen {
    let (theme, degraded, image) = match record {
        None => (Arc::<ResolvedTheme>::default(), false, None),
        Some(record) => {
            let loaded = resolve_record(source, record, cx).await;
            let degraded = loaded
                .findings
                .iter()
                .any(|finding| matches!(finding, ThemeFinding::Degraded { .. }));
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
    Specimen {
        frame: frame.ok().map(Arc::new),
        degraded,
    }
}
