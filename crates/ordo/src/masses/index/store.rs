//! The single owner of the Celebrations and Mass plans the lists show.
//!
//! [`MassesStore`] is a GPUI entity. It loads once the parish library is open,
//! runs one write at a time and reads everything again after each. Both lists
//! come from one read, rebuilt as a [`MassPlans`], which holds the rules.

use std::{cell::RefCell, collections::BTreeMap, future::Future, pin::Pin, rc::Rc};

use domain::{
    identity::{CelebrationId, HistorySessionId, ManagedAssetId, MassPlanId, RevisionId, ThemeId},
    mass_planning::{
        CelebrationDetails, EntryRevisions, Finding, HydrateCelebration, HydratePlan, LinkedEntry,
        LocalContent, MassDefaults, MassPlanError, MassPlans, MassTemplates, PlanRecord,
    },
    song_library::ArchiveState,
};
use gpui::{App, AppContext as _, Context, Entity, SharedString, Subscription, Task};
use storage::{
    CelebrationList, CelebrationRecord, GeneralPresentationList, MadeInStep, MassPlanContent,
    MassPlanList, MassPlanRecord, MassPlanReuse, MassPlanningList, PlanningRemoval,
    ResponseEntryList, ReuseInto, ReusedMassPlans, StorageError, ThemeRecord,
};

use super::{
    super::{shared::ask, templates},
    model::{self, Listing},
};
use crate::{
    songs::{LibraryState, LibraryStore, StorageSlot},
    themes::runtime::{StoreFuture, ThemeSource},
};

/// A read that needs more than one storage answer.
pub(crate) type Read<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// What **Add Mass** offers and builds a plan from.
#[derive(Default)]
pub(crate) struct PlanChoices {
    pub templates: MassTemplates,
    /// The current revision of every entry a template can link.
    pub latest: EntryRevisions,
}

/// Both lists of Library entries a Mass item can link.
pub(in crate::masses) type Entries = (ResponseEntryList, GeneralPresentationList);

/// Where the lists read and write. Asking must not block. It is also a
/// [`ThemeSource`], to draw a Mass in its Theme.
pub(crate) trait MassesSource: ThemeSource {
    /// One Theme of the Parish.
    fn theme(&self, id: ThemeId) -> StoreFuture<ThemeRecord>;
    /// The verified bytes of one stored picture.
    fn asset_bytes(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>>;
    fn list(&self) -> StoreFuture<MassPlanningList>;
    /// The Parish's Regular Presiders and Default Mass location.
    fn defaults(&self) -> StoreFuture<MassDefaults>;
    fn archive(&self, record: PlanRecord) -> StoreFuture<()>;
    fn unarchive(&self, record: PlanRecord) -> StoreFuture<()>;
    fn delete(&self, record: PlanRecord) -> StoreFuture<()>;
    fn removal(&self, record: PlanRecord) -> StoreFuture<PlanningRemoval>;
    fn choices(&self) -> Read<PlanChoices>;
    /// Every response and General Presentation of the Library.
    fn entries(&self) -> Read<Entries>;
    /// What one revision of an entry held.
    fn revision(&self, entry: LinkedEntry, revision: RevisionId) -> Read<LocalContent>;
    fn create_celebration(&self, details: CelebrationDetails) -> StoreFuture<CelebrationRecord>;
    fn save_celebration(
        &self,
        id: CelebrationId,
        details: CelebrationDetails,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<CelebrationRecord>;
    fn add_plan(
        &self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> StoreFuture<(MassPlanRecord, MadeInStep)>;
    fn undo_adding(&self, made: MadeInStep) -> StoreFuture<()>;
    /// Saves a plan's content over `expected`, as an edit of `session`.
    fn save_plan(
        &self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassPlanRecord>;
    fn reuse(&self, into: ReuseInto, plans: Vec<MassPlanReuse>) -> StoreFuture<ReusedMassPlans>;
}

fn empty_list() -> MassPlanningList {
    MassPlanningList {
        celebrations: CelebrationList {
            celebrations: Vec::new(),
            damaged: Vec::new(),
        },
        plans: MassPlanList {
            plans: Vec::new(),
            damaged: Vec::new(),
            reserved: Vec::new(),
        },
    }
}

/// A closed or never opened database lists nothing and takes no write.
impl MassesSource for StorageSlot {
    fn theme(&self, id: ThemeId) -> StoreFuture<ThemeRecord> {
        ask(self, move |storage| storage.theme(id))
    }

    fn asset_bytes(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        ask(self, move |storage| storage.read_asset(asset))
    }

    fn list(&self) -> StoreFuture<MassPlanningList> {
        if !self.is_open() {
            return Box::pin(async { Ok(empty_list()) });
        }
        ask(self, |storage| storage.mass_planning())
    }

    fn defaults(&self) -> StoreFuture<MassDefaults> {
        if !self.is_open() {
            return Box::pin(async { Ok(MassDefaults::default()) });
        }
        ask(self, |storage| storage.mass_defaults())
    }

    fn archive(&self, record: PlanRecord) -> StoreFuture<()> {
        match record {
            PlanRecord::Celebration(id) => ask(self, |storage| storage.archive_celebration(id)),
            PlanRecord::Plan(id) => ask(self, |storage| storage.archive_mass_plan(id)),
        }
    }

    fn unarchive(&self, record: PlanRecord) -> StoreFuture<()> {
        match record {
            PlanRecord::Celebration(id) => ask(self, |storage| storage.unarchive_celebration(id)),
            PlanRecord::Plan(id) => ask(self, |storage| storage.unarchive_mass_plan(id)),
        }
    }

    fn delete(&self, record: PlanRecord) -> StoreFuture<()> {
        match record {
            PlanRecord::Celebration(id) => ask(self, |storage| storage.delete_celebration(id)),
            PlanRecord::Plan(id) => ask(self, |storage| storage.delete_mass_plan(id)),
        }
    }

    fn removal(&self, record: PlanRecord) -> StoreFuture<PlanningRemoval> {
        ask(self, |storage| storage.planning_removal(record))
    }

    fn choices(&self) -> Read<PlanChoices> {
        if !self.is_open() {
            return Box::pin(async { Ok(PlanChoices::default()) });
        }
        let slot = self.clone();
        let responses = ask(self, |storage| storage.response_entries());
        let presentations = ask(self, |storage| storage.general_presentations());
        Box::pin(async move {
            let (_, templates) = templates::store::read(&slot).await?;
            let responses = responses.await.map_err(|e| e.to_string())?;
            let presentations = presentations.await.map_err(|e| e.to_string())?;
            let responses = responses.entries.iter().map(|record| {
                let entry = LinkedEntry::Response(record.entry.id());
                (entry, record.entry.revision())
            });
            let presentations = presentations.entries.iter().map(|record| {
                let entry = LinkedEntry::Presentation(record.entry.id());
                (entry, record.entry.revision())
            });
            Ok(PlanChoices {
                templates,
                latest: responses.chain(presentations).collect(),
            })
        })
    }

    fn entries(&self) -> Read<Entries> {
        let responses = ask(self, |storage| storage.response_entries());
        let presentations = ask(self, |storage| storage.general_presentations());
        Box::pin(async move {
            let responses = responses.await.map_err(|e| e.to_string())?;
            let presentations = presentations.await.map_err(|e| e.to_string())?;
            Ok((responses, presentations))
        })
    }

    fn revision(&self, entry: LinkedEntry, revision: RevisionId) -> Read<LocalContent> {
        match entry {
            LinkedEntry::Response(_) => {
                let asked = ask(self, move |storage| {
                    storage.response_entry_revision(revision)
                });
                Box::pin(async move {
                    let (_, found) = asked.await.map_err(|e| e.to_string())?;
                    Ok(LocalContent::Response(found.content.content))
                })
            }
            LinkedEntry::Presentation(_) => {
                let asked = ask(self, move |storage| {
                    storage.general_presentation_revision(revision)
                });
                Box::pin(async move {
                    let (_, found) = asked.await.map_err(|e| e.to_string())?;
                    Ok(LocalContent::Presentation(found.content.content))
                })
            }
        }
    }

    fn create_celebration(&self, details: CelebrationDetails) -> StoreFuture<CelebrationRecord> {
        ask(self, |storage| storage.create_celebration(details))
    }

    fn save_celebration(
        &self,
        id: CelebrationId,
        details: CelebrationDetails,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<CelebrationRecord> {
        ask(self, |storage| {
            storage.save_celebration(id, details, session, expected)
        })
    }

    fn add_plan(
        &self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> StoreFuture<(MassPlanRecord, MadeInStep)> {
        ask(self, |storage| storage.add_mass_plan(celebration, content))
    }

    fn undo_adding(&self, made: MadeInStep) -> StoreFuture<()> {
        ask(self, |storage| storage.undo_making_mass_plans(made))
    }

    fn save_plan(
        &self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassPlanRecord> {
        ask(self, |storage| {
            storage.save_mass_plan(id, content, session, expected)
        })
    }

    fn reuse(&self, into: ReuseInto, plans: Vec<MassPlanReuse>) -> StoreFuture<ReusedMassPlans> {
        ask(self, |storage| storage.reuse_mass_plans(into, plans))
    }
}

/// Where the lists are in their life.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum State {
    Loading,
    Ready,
    /// The records could not be read; the message says why.
    Unavailable(SharedString),
}

/// What tells whether a record is still as an action left it.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Stamp {
    Read(RevisionId, ArchiveState),
    /// A damaged record tells only whether it is archived.
    Damaged(bool),
}

/// What each active Mass of a Celebration has to check.
pub(super) type Flags = Vec<(MassPlanId, Vec<Finding>)>;

/// What was read at one moment.
pub(in crate::masses) struct Records {
    /// Every record, the damaged ones listed apart.
    pub list: MassPlanningList,
    /// The readable ones with the rules that span them.
    pub plans: MassPlans,
    /// `None` when the Parish defaults couldn't be read.
    pub defaults: Option<MassDefaults>,
    /// What the lists last worked out from these.
    pub(super) listed: RefCell<Option<Rc<Listing>>>,
}

impl Records {
    fn new() -> Self {
        Self {
            list: empty_list(),
            plans: MassPlans::new(),
            defaults: Some(MassDefaults::default()),
            listed: RefCell::default(),
        }
    }

    pub(super) fn flags(&self, celebration: CelebrationId) -> Flags {
        let plans = self.plans.plans_of(celebration);
        plans
            .filter(|plan| !plan.archive_state().is_archived())
            .map(|plan| {
                let found = self.plans.findings(plan.id()).unwrap_or_default();
                (plan.id(), found)
            })
            .collect()
    }

    /// Whether `record` is a plan whose Celebration is archived.
    pub(in crate::masses) fn held(&self, record: PlanRecord) -> bool {
        let PlanRecord::Plan(id) = record else {
            return false;
        };
        let readable = self.plans.plan(id).ok().map(|plan| plan.celebration());
        let damaged = self.list.plans.damaged.iter().find(|plan| plan.id == id);
        let of = readable.or_else(|| damaged.and_then(|plan| plan.celebration));
        match of.and_then(|id| self.stamp(PlanRecord::Celebration(id))) {
            Some(Stamp::Read(_, state)) => state.is_archived(),
            Some(Stamp::Damaged(archived)) => archived,
            None => false,
        }
    }

    /// `None` once the record is gone.
    pub(super) fn stamp(&self, record: PlanRecord) -> Option<Stamp> {
        match record {
            PlanRecord::Celebration(id) => {
                let readable = self.plans.celebration(id).ok();
                let damaged = self.list.celebrations.damaged.iter();
                readable
                    .map(|found| Stamp::Read(found.revision(), found.archive_state()))
                    .or_else(|| {
                        let mut damaged = damaged.filter(|found| found.id == id);
                        damaged.next().map(|found| Stamp::Damaged(found.archived))
                    })
            }
            PlanRecord::Plan(id) => {
                let readable = self.plans.plan(id).ok();
                let damaged = self.list.plans.damaged.iter();
                readable
                    .map(|found| Stamp::Read(found.revision(), found.archive_state()))
                    .or_else(|| {
                        let mut damaged = damaged.filter(|found| found.id == id);
                        damaged.next().map(|found| Stamp::Damaged(found.archived))
                    })
            }
        }
    }
}

/// The one change to a record that needs nothing typed.
#[derive(Clone, Copy)]
pub(super) enum Write {
    Archive(PlanRecord),
    Restore(PlanRecord),
    Delete(PlanRecord),
}

impl Write {
    /// The record written to.
    pub(super) fn record(self) -> PlanRecord {
        match self {
            Self::Archive(record) | Self::Restore(record) | Self::Delete(record) => record,
        }
    }
}

/// The refusal of a write whose record is no longer as it was left.
const CHANGED: &str = "It has changed since.";
/// The refusal while another write is in flight.
const BUSY: &str = "Ordo is still saving the last change.";
pub(super) const UNREADABLE: &str = "The Celebrations and Mass plans couldn\u{2019}t be read.";

/// What the operator is told when storage refuses or fails.
fn copy(error: &StorageError) -> &'static str {
    match error {
        StorageError::AlreadyArchived { .. } => "It\u{2019}s already archived.",
        StorageError::NotArchived { .. } => "It isn\u{2019}t archived.",
        StorageError::Archived { .. } => "Restore it first.",
        StorageError::NotFound { .. } => "It\u{2019}s no longer in the parish database.",
        StorageError::StaleRevision { .. } => CHANGED,
        StorageError::MassPlanRefused(MassPlanError::CelebrationHasPlans(_)) => {
            "Delete its Masses first."
        }
        StorageError::MissingReference { .. } => {
            "It links something that is no longer in the Library."
        }
        _ => "The change couldn\u{2019}t be written to the parish database.",
    }
}

pub(super) fn refusal(error: StorageError) -> SharedString {
    eprintln!("a Mass planning write failed: {error}");
    match error {
        StorageError::MassPlanRefused(error)
            if !matches!(error, MassPlanError::CelebrationHasPlans(_)) =>
        {
            refused_plan(error)
        }
        error => copy(&error).into(),
    }
}

/// What stops a copy of something that is not as the operator saw it.
pub(super) fn changed_since(what: &str) -> SharedString {
    format!("{what} has changed since it was shown. Check it, then press the button again.").into()
}

/// Why plans could not be reused, naming the plan when one is at fault.
/// `names` is what sentences call each source.
pub(super) fn reuse_refusal(
    error: StorageError,
    names: &BTreeMap<MassPlanId, String>,
) -> SharedString {
    eprintln!("reusing Mass plans failed: {error}");
    let name = |id: &MassPlanId| {
        let name = names.get(id).map(String::as_str);
        model::capitalized(name.unwrap_or("one of the Masses"))
    };
    match error {
        StorageError::MassPlanRefused(MassPlanError::StaleSource(id)) => changed_since(&name(&id)),
        StorageError::MassPlanRefused(MassPlanError::ReuseSchedule { source, cause }) => {
            format!("{}: {cause}.", name(&source)).into()
        }
        StorageError::ReuseSource { plan, error } => {
            format!("{} can\u{2019}t be reused. {}", name(&plan), copy(&error)).into()
        }
        error => refusal(error),
    }
}

/// Why Undo of a step that made plans was refused.
pub(super) fn undo_refusal(error: StorageError) -> SharedString {
    eprintln!("undoing a Mass planning step failed: {error}");
    match error {
        StorageError::StaleRevision { .. } => "What was made has been changed since.".into(),
        StorageError::Archived { .. } => "What was made is archived now.".into(),
        StorageError::NotFound { .. } => "What was made is no longer all there.".into(),
        StorageError::MassPlanRefused(MassPlanError::CelebrationHasPlans(_)) => {
            "The new Celebration has another Mass now.".into()
        }
        error => copy(&error).into(),
    }
}

/// Why the domain refused a Celebration or plan, in the operator's words.
pub(super) fn refused_plan(error: MassPlanError) -> SharedString {
    match error {
        MassPlanError::Schedule(why) => format!("{}.", model::capitalized(&why.to_string())).into(),
        MassPlanError::Archived(_) => "Restore the Celebration first.".into(),
        MassPlanError::ArchivedTemplate(_) => "That template is archived. Choose another.".into(),
        MassPlanError::UnknownCelebration(_) => {
            "It\u{2019}s no longer in the parish database.".into()
        }
        MassPlanError::UnknownEntry { .. } => {
            "That template links a Library entry that can\u{2019}t be read. Choose another.".into()
        }
        error => {
            eprintln!("a Mass planning change was refused: {error}");
            "Ordo couldn\u{2019}t make that change.".into()
        }
    }
}

/// Reads both lists and rebuilds the library from them, all or nothing.
pub(super) async fn read(source: &dyn MassesSource) -> Result<Records, String> {
    let list = source.list().await.map_err(|e| e.to_string())?;
    let celebrations = list.celebrations.celebrations.iter();
    let plans = list.plans.plans.iter();
    let library = MassPlans::hydrate(
        celebrations
            .map(|record| HydrateCelebration::from(&record.celebration))
            .collect(),
        plans
            .map(|record| HydratePlan::from(&record.plan))
            .collect(),
        list.plans.reserved.clone(),
    )
    .map_err(|e| e.to_string())?;
    // A Mass can still be made without them.
    let defaults = source.defaults().await;
    let defaults = defaults
        .map_err(|error| eprintln!("the parish defaults couldn't be read: {error}"))
        .ok();
    Ok(Records {
        list,
        plans: library,
        defaults,
        listed: RefCell::default(),
    })
}

/// Runs `write`, unless `unchanged` names a record that has moved on.
async fn change(
    source: Rc<dyn MassesSource>,
    write: Write,
    unchanged: Option<(PlanRecord, Stamp)>,
) -> Result<(), SharedString> {
    if let Some((record, stamp)) = unchanged {
        let fresh = read(source.as_ref()).await.map_err(|_| UNREADABLE)?;
        if fresh.stamp(record) != Some(stamp) {
            return Err(CHANGED.into());
        }
    }
    let written = match write {
        Write::Archive(record) => source.archive(record).await,
        Write::Restore(record) => source.unarchive(record).await,
        Write::Delete(record) => source.delete(record).await,
    };
    written.map_err(refusal)
}

pub(in crate::masses) struct MassesStore {
    source: Rc<dyn MassesSource>,
    library: Entity<LibraryStore>,
    state: State,
    records: Records,
    /// How often the records have been read.
    reads: u64,
    busy: bool,
    load: Option<Task<()>>,
    _follow: Subscription,
}

impl MassesStore {
    /// A store over `source` that loads once `library` has opened the
    /// database.
    pub(super) fn new(
        source: Rc<dyn MassesSource>,
        library: &Entity<LibraryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let follow = cx.observe(library, |this, library, cx| {
            let state = library.read(cx).state().clone();
            this.follow(&state, cx);
            // Choir names come from the library.
            cx.notify();
        });
        let mut store = Self {
            source,
            library: library.clone(),
            state: State::Loading,
            records: Records::new(),
            reads: 0,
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
                self.state = State::Unavailable(message.clone());
            }
            LibraryState::Ready => {
                if self.state != State::Ready && self.load.is_none() {
                    self.reload(cx);
                }
            }
        }
    }

    /// Reads everything again.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let source = self.source.clone();
        if self.state != State::Ready {
            self.state = State::Loading;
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

    fn apply(&mut self, outcome: Result<Records, String>, cx: &mut Context<Self>) {
        match outcome {
            Ok(records) => {
                self.records = records;
                self.reads += 1;
                self.state = State::Ready;
            }
            Err(error) => {
                eprintln!("the Mass plans did not load: {error}");
                self.state = State::Unavailable(UNREADABLE.into());
            }
        }
        cx.notify();
    }

    pub(super) fn state(&self) -> &State {
        &self.state
    }

    /// Why no form can be opened over the lists yet.
    pub(super) fn blocked(&self) -> Option<SharedString> {
        match &self.state {
            State::Ready => None,
            State::Loading => Some("The Celebrations are still loading.".into()),
            State::Unavailable(message) => Some(message.clone()),
        }
    }

    /// Why the editor of this Celebration can't be opened now.
    pub(in crate::masses) fn not_editable(&self, id: CelebrationId) -> Option<SharedString> {
        let unread = self.records.plans.celebration(id).is_err();
        self.blocked()
            .or_else(|| unread.then(|| "This Celebration can\u{2019}t be read.".into()))
    }

    /// Whether reading again could help: not while there is no open database.
    pub(super) fn can_retry(&self, cx: &App) -> bool {
        *self.library.read(cx).state() == LibraryState::Ready
    }

    pub(in crate::masses) fn records(&self) -> &Records {
        &self.records
    }

    /// Saves a plan and reads everything again, and answers once the records
    /// show it, so that a page opened then is current. It does not wait for
    /// another write: the planner's session already saves one at a time.
    pub(in crate::masses) fn save_plan(
        &mut self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected: RevisionId,
        cx: &mut Context<Self>,
    ) -> Task<Result<RevisionId, StorageError>> {
        let saving = self.source.save_plan(id, content, session, expected);
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let saved = saving.await;
            let outcome = read(source.as_ref()).await;
            let _ = this.update(cx, |this, cx| {
                // A read still in flight would be older than this one.
                this.load = None;
                this.apply(outcome, cx);
            });
            saved.map(|record| record.plan.revision())
        })
    }

    pub(super) fn reads(&self) -> u64 {
        self.reads
    }

    /// Whether a write is in flight.
    pub(super) fn is_busy(&self) -> bool {
        self.busy
    }

    /// Runs `write` and reads everything again. The answer arrives after the
    /// new lists do. With `unchanged`, nothing is written unless the record
    /// is still that way when read just before.
    pub(super) fn write(
        &mut self,
        write: Write,
        unchanged: Option<(PlanRecord, Stamp)>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.submit(move |source| change(source, write, unchanged), cx)
    }

    /// Runs the one write in flight and reads everything again, whether it was
    /// taken or refused.
    pub(super) fn submit<T: Send + 'static, F>(
        &mut self,
        save: impl FnOnce(Rc<dyn MassesSource>) -> F + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, SharedString>>
    where
        F: Future<Output = Result<T, SharedString>> + 'static,
    {
        if self.busy {
            return Task::ready(Err(BUSY.into()));
        }
        // Nothing is written over records that could not be read.
        if self.state != State::Ready {
            return Task::ready(Err(UNREADABLE.into()));
        }
        self.busy = true;
        // A read already in flight would be older than this write.
        self.load = None;
        cx.notify();
        let source = self.source.clone();
        let (reply, answer) = async_channel::bounded(1);
        // Detached: a caller that goes away must not stop a write half way.
        cx.spawn(async move |this, cx| {
            let written = save(source.clone()).await;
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

    /// What **Add Mass** can offer.
    pub(super) fn choices(
        &self,
        cx: &mut Context<Self>,
    ) -> Task<Result<PlanChoices, SharedString>> {
        let asked = self.source.choices();
        cx.spawn(async move |_, _| {
            asked.await.map_err(|error| {
                eprintln!("the Mass templates did not load: {error}");
                "The Mass templates couldn\u{2019}t be read.".into()
            })
        })
    }

    pub(in crate::masses) fn entries(&self) -> Read<Entries> {
        self.source.entries()
    }

    /// Where Themes and the pictures of Slides are read.
    pub(in crate::masses) fn source(&self) -> Rc<dyn MassesSource> {
        self.source.clone()
    }

    pub(in crate::masses) fn revision(
        &self,
        entry: LinkedEntry,
        revision: RevisionId,
    ) -> Read<LocalContent> {
        self.source.revision(entry, revision)
    }

    /// How many revisions deleting `record` would remove.
    pub(super) fn removal(
        &self,
        record: PlanRecord,
        cx: &mut Context<Self>,
    ) -> Task<Result<usize, SharedString>> {
        let asked = self.source.removal(record);
        cx.spawn(async move |_, _| asked.await.map(|r| r.revisions).map_err(refusal))
    }
}
