//! The single owner of the parish Mass templates the list shows.
//!
//! [`TemplatesStore`] is a GPUI entity. It loads once the parish library is
//! open, runs one write at a time and reads everything again after each. What
//! it reads is rebuilt as a [`MassTemplates`], which holds the rules.

use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

use domain::{
    identity::{
        ArrangementId, GeneralPresentationId, HistorySessionId, MassTemplateId, ResponseEntryId,
        RevisionId,
    },
    mass_planning::{
        HydrateReserved, HydrateTemplate, MassTemplateDraft, MassTemplateError, MassTemplates,
    },
};
use gpui::{App, AppContext as _, Context, Entity, SharedString, Subscription, Task};
use storage::{
    MassTemplateContent, MassTemplateHistoryEntry, MassTemplateList, MassTemplateRecord,
    StorageError,
};

use super::super::shared::ask;
use crate::{
    songs::{LibraryState, LibraryStore, StorageSlot},
    themes::runtime::StoreFuture,
};

/// The names of the Library entries a template can link, so History can say what
/// a link was and is.
#[derive(Clone, Debug, Default)]
pub(crate) struct LinkNames {
    pub responses: HashMap<ResponseEntryId, String>,
    pub presentations: HashMap<GeneralPresentationId, String>,
}

/// Where the list reads and writes templates. Asking must not block.
pub(crate) trait TemplateSource {
    fn templates(&self) -> StoreFuture<MassTemplateList>;
    fn identities(&self) -> StoreFuture<Vec<HydrateReserved>>;
    fn create(&self, draft: MassTemplateDraft) -> StoreFuture<MassTemplateRecord>;
    fn save(
        &self,
        id: MassTemplateId,
        content: MassTemplateContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord>;
    fn choose_fallback(&self, id: MassTemplateId) -> StoreFuture<Option<MassTemplateId>>;
    fn archive(&self, id: MassTemplateId) -> StoreFuture<()>;
    fn unarchive(&self, id: MassTemplateId) -> StoreFuture<()>;
    fn history(&self, id: MassTemplateId) -> StoreFuture<Vec<MassTemplateHistoryEntry>>;
    fn link_names(&self) -> StoreFuture<LinkNames>;
    /// How many Mass plans were made from the template.
    fn plans_made(&self, id: MassTemplateId) -> StoreFuture<usize>;
    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord>;
}

/// A closed or never opened database lists no template and takes no write.
impl TemplateSource for StorageSlot {
    fn templates(&self) -> StoreFuture<MassTemplateList> {
        if !self.is_open() {
            return Box::pin(async {
                Ok(MassTemplateList {
                    templates: Vec::new(),
                    damaged: Vec::new(),
                })
            });
        }
        ask(self, |storage| storage.mass_templates())
    }

    fn identities(&self) -> StoreFuture<Vec<HydrateReserved>> {
        if !self.is_open() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        ask(self, |storage| storage.mass_template_identities())
    }

    fn create(&self, draft: MassTemplateDraft) -> StoreFuture<MassTemplateRecord> {
        ask(self, |storage| storage.create_mass_template(draft))
    }

    fn save(
        &self,
        id: MassTemplateId,
        content: MassTemplateContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord> {
        ask(self, |storage| {
            storage.save_mass_template(id, content, session, expected)
        })
    }

    fn choose_fallback(&self, id: MassTemplateId) -> StoreFuture<Option<MassTemplateId>> {
        ask(self, |storage| storage.choose_fallback_mass_template(id))
    }

    fn archive(&self, id: MassTemplateId) -> StoreFuture<()> {
        ask(self, |storage| storage.archive_mass_template(id))
    }

    fn unarchive(&self, id: MassTemplateId) -> StoreFuture<()> {
        ask(self, |storage| storage.unarchive_mass_template(id))
    }

    fn history(&self, id: MassTemplateId) -> StoreFuture<Vec<MassTemplateHistoryEntry>> {
        ask(self, |storage| storage.mass_template_history(id))
    }

    fn link_names(&self) -> StoreFuture<LinkNames> {
        if !self.is_open() {
            return Box::pin(async { Ok(LinkNames::default()) });
        }
        let responses = ask(self, |storage| storage.response_entries());
        let presentations = ask(self, |storage| storage.general_presentations());
        Box::pin(async move {
            let responses = responses.await?.entries.into_iter();
            let presentations = presentations.await?.entries.into_iter();
            Ok(LinkNames {
                responses: responses
                    .map(|record| (record.entry.id(), record.entry.name().to_owned()))
                    .collect(),
                presentations: presentations
                    .map(|record| (record.entry.id(), record.entry.name().to_owned()))
                    .collect(),
            })
        })
    }

    fn plans_made(&self, id: MassTemplateId) -> StoreFuture<usize> {
        ask(self, |storage| storage.mass_plans_from_template(id))
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord> {
        ask(self, |storage| {
            storage.restore_mass_template_revision(revision, expected)
        })
    }
}

/// Where the template list is in its life.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TemplatesState {
    Loading,
    Ready,
    /// The templates could not be read; the message says why.
    Unavailable(SharedString),
}

/// The one write the list can ask for.
pub(crate) enum TemplateWrite {
    Create(Box<MassTemplateDraft>),
    ChooseFallback(MassTemplateId),
    Archive(MassTemplateId),
    Unarchive(MassTemplateId),
    /// Takes back the archiving of a fallback: unarchive, then give the role.
    UnarchiveAsFallback(MassTemplateId),
    /// Saves an earlier revision's content as a new one over `expected`.
    Restore {
        id: MassTemplateId,
        revision: RevisionId,
        expected: RevisionId,
    },
}

impl TemplateWrite {
    /// The stored template the write changes; a create has none yet.
    pub(crate) fn target(&self) -> Option<MassTemplateId> {
        match self {
            Self::Create(_) => None,
            Self::ChooseFallback(id)
            | Self::Archive(id)
            | Self::Unarchive(id)
            | Self::UnarchiveAsFallback(id)
            | Self::Restore { id, .. } => Some(*id),
        }
    }
}

/// What a write did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Written {
    /// The template a create made.
    pub created: Option<MassTemplateId>,
    /// Who held the fallback role before it was given to another.
    pub previous: Option<MassTemplateId>,
    /// Why an unarchived template did not get its fallback role back.
    pub role_refused: Option<SharedString>,
    /// The revision a restore wrote.
    pub revision: Option<RevisionId>,
}

/// The refusal while another write is in flight.
pub(crate) const BUSY: &str = "Ordo is still saving the last change.";
const NOT_READY: &str = "The parish library is not open yet";
const UNREADABLE: &str = "The Mass templates couldn\u{2019}t be read.";
/// The refusal of a restore whose head moved.
pub(crate) const RESTORE_STALE: &str = "The template changed since History was opened. Nothing \
                                        was changed. Close History and open it again.";

/// What the operator is told when storage refuses or fails.
fn copy(error: &StorageError) -> &'static str {
    match error {
        StorageError::MassTemplateRefused(MassTemplateError::DuplicateName) => {
            "Another template already has that name."
        }
        StorageError::AlreadyArchived { .. } => "It\u{2019}s already archived.",
        StorageError::NotArchived { .. } => "It isn\u{2019}t archived.",
        StorageError::Archived { .. } => "Restore it first.",
        StorageError::RevisionIntegrity { .. } => "This template can\u{2019}t be read.",
        StorageError::MissingReference { .. } => {
            "It links something that is no longer in the Library."
        }
        StorageError::NotFound { .. } => "It\u{2019}s no longer in the parish library.",
        _ => "The change couldn\u{2019}t be written to the parish database.",
    }
}

fn refusal(error: StorageError) -> SharedString {
    eprintln!("a Mass template write failed: {error}");
    copy(&error).into()
}

/// Why storage did not restore a version.
fn restore_refusal(error: StorageError) -> SharedString {
    eprintln!("a Mass template was not restored: {error}");
    match error {
        StorageError::MassTemplateRefused(MassTemplateError::DuplicateName) => {
            "Another template now has the name this version had. Rename that template first."
        }
        StorageError::Archived { .. } => {
            "The template is archived. Restore it from the list first."
        }
        StorageError::StaleRevision { .. } => RESTORE_STALE,
        StorageError::MissingReference { .. } => {
            "This version links something that is no longer in the Library."
        }
        StorageError::RevisionIntegrity { .. } => "This version can\u{2019}t be read.",
        ref other => copy(other),
    }
    .into()
}

fn empty_list() -> MassTemplateList {
    MassTemplateList {
        templates: Vec::new(),
        damaged: Vec::new(),
    }
}

/// Reads the list and rebuilds the library from it, all or nothing.
pub(crate) async fn read(
    source: &dyn TemplateSource,
) -> Result<(MassTemplateList, MassTemplates), String> {
    let list = source.templates().await.map_err(|e| e.to_string())?;
    let reserved = source.identities().await.map_err(|e| e.to_string())?;
    let stored = list
        .templates
        .iter()
        .map(|record| HydrateTemplate::from(&record.template))
        .collect();
    let library = MassTemplates::hydrate(stored, reserved).map_err(|e| e.to_string())?;
    Ok((list, library))
}

pub(crate) struct TemplatesStore {
    source: Rc<dyn TemplateSource>,
    library: Entity<LibraryStore>,
    state: TemplatesState,
    list: MassTemplateList,
    templates: MassTemplates,
    busy: bool,
    load: Option<Task<()>>,
    _follow: Subscription,
}

impl TemplatesStore {
    /// A store over `source` that loads once `library` has opened the
    /// database.
    pub(crate) fn new(
        source: Rc<dyn TemplateSource>,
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
            state: TemplatesState::Loading,
            list: empty_list(),
            templates: MassTemplates::new(),
            busy: false,
            load: None,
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
                self.state = TemplatesState::Unavailable(message.clone());
                cx.notify();
            }
            LibraryState::Ready => {
                if self.state != TemplatesState::Ready && self.load.is_none() {
                    self.reload(cx);
                }
            }
        }
    }

    /// Reads everything again.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        if self.state != TemplatesState::Ready {
            self.state = TemplatesState::Loading;
        }
        self.load = Some(cx.spawn(async move |this, cx| {
            let outcome = read(source.as_ref()).await;
            let _ = this.update(cx, |this, cx| {
                this.load = None;
                this.apply(outcome, cx);
            });
        }));
        cx.notify();
    }

    fn apply(
        &mut self,
        outcome: Result<(MassTemplateList, MassTemplates), String>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok((list, templates)) => {
                self.list = list;
                self.templates = templates;
                self.state = TemplatesState::Ready;
            }
            Err(error) => {
                eprintln!("the Mass templates did not load: {error}");
                self.state = TemplatesState::Unavailable(UNREADABLE.into());
            }
        }
        cx.notify();
    }

    pub(crate) fn state(&self) -> &TemplatesState {
        &self.state
    }

    /// Whether reading again could help: not while there is no open database.
    pub(crate) fn can_retry(&self, cx: &App) -> bool {
        *self.library.read(cx).state() == LibraryState::Ready
    }

    /// The moments the Song Library's Songs name, each once.
    pub(crate) fn song_moments(&self, cx: &App) -> Vec<String> {
        let songs = self.library.read(cx).library().songs();
        let named: BTreeSet<&str> = songs
            .flat_map(|song| song.liturgical_moments())
            .map(String::as_str)
            .collect();
        named.into_iter().map(str::to_owned).collect()
    }

    /// How many Mass plans were made from the template.
    pub(crate) fn plans_made(&self, id: MassTemplateId) -> StoreFuture<usize> {
        self.source.plans_made(id)
    }

    /// One template's revisions, oldest first, and the names of what they can
    /// link. Names that can't be read leave the History readable.
    pub(crate) fn history(
        &self,
        id: MassTemplateId,
        cx: &mut Context<Self>,
    ) -> Task<Result<(Vec<MassTemplateHistoryEntry>, LinkNames), SharedString>> {
        let read = self.source.history(id);
        let names = self.source.link_names();
        cx.spawn(async move |_, _| {
            let history = read.await.map_err(|error| {
                eprintln!("a Mass template's History did not load: {error}");
                SharedString::from(crate::history::COULDNT_OPEN)
            })?;
            let names = names.await.unwrap_or_else(|error| {
                eprintln!("the names of linked entries did not load: {error}");
                LinkNames::default()
            });
            Ok((history, names))
        })
    }

    /// An Arrangement's name in the Song Library.
    pub(crate) fn arrangement_label(&self, id: ArrangementId, cx: &App) -> Option<String> {
        self.library.read(cx).library().arrangement_label(id).ok()
    }

    /// Whether the list as last read holds `id` at `revision`.
    pub(crate) fn lists(&self, id: MassTemplateId, revision: RevisionId) -> bool {
        self.state == TemplatesState::Ready
            && self
                .list
                .templates
                .iter()
                .any(|record| record.template.id() == id && record.template.revision() == revision)
    }

    /// Every readable and damaged template, as last read.
    pub(crate) fn list(&self) -> &MassTemplateList {
        &self.list
    }

    /// The readable templates with the rules that span them.
    pub(crate) fn templates(&self) -> &MassTemplates {
        &self.templates
    }

    /// Saves the editor's content over `expected` and reads everything again.
    /// The answer is the new revision, after the list has it. The editor
    /// writes one at a time, so this does not take the list's turn.
    pub(crate) fn save(
        &mut self,
        id: MassTemplateId,
        content: MassTemplateContent,
        session: HistorySessionId,
        expected: RevisionId,
        cx: &mut Context<Self>,
    ) -> Task<Result<RevisionId, StorageError>> {
        // A read already in flight would be older than this write.
        self.load = None;
        let source = self.source.clone();
        let (reply, answer) = async_channel::bounded(1);
        // Detached: the write finishes whatever becomes of the editor.
        cx.spawn(async move |this, cx| {
            let saved = source.save(id, content, session, expected).await;
            let outcome = read(source.as_ref()).await;
            let _ = this.update(cx, |this, cx| this.apply(outcome, cx));
            let saved = saved.map(|record| record.template.revision());
            let _ = reply.send(saved).await;
        })
        .detach();
        cx.background_spawn(async move {
            let answered = answer.recv().await;
            answered.unwrap_or(Err(StorageError::WorkerUnavailable))
        })
    }

    /// Runs `write` and reads everything again. The answer arrives after the
    /// new list does.
    pub(crate) fn write(
        &mut self,
        write: TemplateWrite,
        cx: &mut Context<Self>,
    ) -> Task<Result<Written, SharedString>> {
        if self.busy {
            return Task::ready(Err(BUSY.into()));
        }
        if self.state != TemplatesState::Ready {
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
            let written = run(source.as_ref(), write).await;
            let outcome = read(source.as_ref()).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.apply(outcome, cx);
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

async fn run(source: &dyn TemplateSource, write: TemplateWrite) -> Result<Written, SharedString> {
    let mut written = Written::default();
    match write {
        TemplateWrite::Create(draft) => {
            let record = source.create(*draft).await.map_err(refusal)?;
            written.created = Some(record.template.id());
        }
        TemplateWrite::ChooseFallback(id) => {
            written.previous = source.choose_fallback(id).await.map_err(refusal)?;
        }
        TemplateWrite::Archive(id) => source.archive(id).await.map_err(refusal)?,
        TemplateWrite::Unarchive(id) => source.unarchive(id).await.map_err(refusal)?,
        TemplateWrite::Restore {
            revision, expected, ..
        } => {
            let record = source
                .restore(revision, expected)
                .await
                .map_err(restore_refusal)?;
            written.revision = Some(record.template.revision());
        }
        TemplateWrite::UnarchiveAsFallback(id) => {
            source.unarchive(id).await.map_err(refusal)?;
            written.role_refused = source.choose_fallback(id).await.map_err(refusal).err();
        }
    }
    Ok(written)
}
