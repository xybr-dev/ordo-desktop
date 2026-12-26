//! The Mass Planner: one visit to one Mass (T3.8).
//!
//! [`Planner`] is a [`StructureEditor`], so autosave, Undo and leaving work as
//! they do for a template, and it owns the outline and the panes. The
//! page around it, its header and notices, belongs to the Masses index.

pub(in crate::masses) mod items;
mod save;
mod title;
mod view;

use std::{cell::Cell, rc::Rc, sync::Arc};

use domain::{
    identity::{MassItemId, MassPlanId, RevisionId},
    mass_planning::{CuePlace, MassPlanError, MassPlans, PlanItem},
    mass_sections::{MassSections, SectionError},
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, SharedString,
    Subscription, Window,
};
use storage::MassPlanContent;
use ui::overlay::OverlayHost;

use crate::{
    edit_session::{Edited, SaveState},
    mass_structure::{Change, Edit, Host, Outline},
    masses::{
        details::{MassDetails, SharedUndo},
        editing::{Draft, StructureEditor, Words},
        index::store::MassesStore,
        inspector::{Inspector, Moved, Scope},
        item_editors::{CueList, ItemEditors},
        readiness::ReadinessStore,
        theme_chooser::ThemeChooser,
    },
    songs::LibraryStore,
    three_panes::{PaneOwner, Panes, Side, Widths, pick_closes},
};

/// `DESIGN.md`'s narrowest list, editor and Inspector.
const WIDTHS: Widths = Widths {
    outline: 240.0,
    middle: 520.0,
    details: 300.0,
};
const WORDS: Words = Words {
    named: "a Mass",
    not_edits: "A Mass is saved as edits.",
    not_saved: "The Mass couldn\u{2019}t be saved.",
    changed_elsewhere: "This Mass was changed elsewhere. Nothing was overwritten, and your \
        latest changes aren\u{2019}t saved.",
    leaving_loses: "This Mass was changed elsewhere. Leaving now would lose your latest changes.",
    changed_since: "Nothing was undone: the Mass has changed since. Ctrl+Z takes back the latest \
        change.",
};

/// What the page knows of the Mass and the panes don't.
pub(crate) struct Facts {
    /// Label and value, for the Inspector of a section.
    pub details: Vec<(&'static str, String)>,
    /// Whether it, or its Celebration, is archived.
    pub archived: bool,
    pub past: bool,
}

/// The working copy and its outline, from one stored state of the plan.
struct Visit {
    draft: Draft<MassPlanContent>,
    outline: Entity<Outline<PlanItem>>,
    _observers: [Subscription; 2],
}

pub(crate) struct Planner {
    plan: MassPlanId,
    store: Entity<MassesStore>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    visit: Visit,
    facts: Facts,
    /// Whether this visit may edit the Mass even though it is past: it was not
    /// past at some moment of the visit, or the operator said so.
    unlocked: bool,
    panes: Panes,
    /// The window the panes were last drawn in, to close a slideover from
    /// where there is none at hand.
    window: Option<AnyWindowHandle>,
    /// The item as it was before the rename being typed.
    renaming: Option<PlanItem>,
    /// What the middle pane keeps to edit the selected item.
    pub(in crate::masses) editors: ItemEditors,
    /// The same for the title Cue.
    title_field: title::TitleField,
    /// Whether that field takes the keyboard once it is drawn.
    title_wanted: bool,
    /// How the list of the selected item's Cues is shown.
    pub(in crate::masses) cue_list: CueList,
    /// The right pane of a selected item or title Cue.
    pub(in crate::masses) inspector: Entity<Inspector>,
    /// What is known of the records, for the names of the Themes.
    pub(in crate::masses) readiness: Entity<ReadinessStore>,
    /// The header's Theme button.
    pub(in crate::masses) theme_focus: FocusHandle,
    /// The Mass Theme chooser, while it is up.
    pub(in crate::masses) theme_chooser: Option<Entity<ThemeChooser>>,
    /// The header's Mass details button.
    pub(in crate::masses) details_button_focus: FocusHandle,
    /// The title in the page's header, which opens Mass details too.
    pub(in crate::masses) details_title_focus: FocusHandle,
    /// The last change to the Celebration made from this page.
    pub(in crate::masses) shared_change: SharedUndo,
    /// Mass details, while they are up.
    pub(in crate::masses) details_slideover: Option<Entity<MassDetails>>,
    /// The plan last made for the Inspector, and the content it was made from.
    inspected: Option<(MassPlanContent, Arc<MassPlans>)>,
    /// The details are one Tab stop; the arrows walk them.
    details_focus: FocusHandle,
    detail: usize,
    /// The detail last scrolled into view.
    revealed: Rc<Cell<Option<usize>>>,
    _follow: [Subscription; 3],
    _released: Subscription,
}

impl Planner {
    /// `None` when the plan can't be read.
    pub(in crate::masses) fn new(
        plan: MassPlanId,
        store: Entity<MassesStore>,
        library: Entity<LibraryStore>,
        readiness: Entity<ReadinessStore>,
        overlays: OverlayHost,
        facts: Facts,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let (content, revision) = stored(plan, &store, cx)?;
        Some(cx.new(|cx| {
            let visit = visit(plan, &store, content, revision, cx);
            let follow = cx.observe(&store, |planner: &mut Self, _, cx| {
                planner.follow(cx);
                // A Celebration changed elsewhere changes the findings.
                planner.inspect(cx);
            });
            let panes = Panes::new("plan", "Inspector", WIDTHS, overlays.clone(), cx);
            let released = cx.on_release(|planner: &mut Self, cx| planner.editors.release(cx));
            let inspector = cx.new(|cx| Inspector::new(readiness.clone(), overlays.clone(), cx));
            let inspected = cx.observe(&inspector, |_, _, cx| cx.notify());
            let moved = cx.subscribe(&inspector, |planner: &mut Self, _, _: &Moved, cx| {
                planner.cue_moved(cx);
            });
            let mut planner = Self {
                plan,
                store,
                library,
                overlays,
                visit,
                unlocked: false,
                facts,
                panes,
                window: None,
                renaming: None,
                editors: ItemEditors::default(),
                cue_list: CueList::new(cx),
                title_field: title::TitleField::default(),
                title_wanted: false,
                inspector,
                readiness,
                theme_focus: cx.focus_handle().tab_stop(true),
                theme_chooser: None,
                details_button_focus: cx.focus_handle().tab_stop(true),
                details_title_focus: cx.focus_handle().tab_stop(true),
                shared_change: SharedUndo::default(),
                details_slideover: None,
                inspected: None,
                details_focus: cx.focus_handle().tab_stop(true),
                detail: 0,
                // Focus by the pointer leaves the scroll where it is.
                revealed: Rc::new(Cell::new(Some(0))),
                _follow: [follow, inspected, moved],
                _released: released,
            };
            planner.inspect(cx);
            planner
        }))
    }

    /// Hands the Inspector the selected row and the plan as it is held, and
    /// tells the outline what that plan says of its rows.
    fn inspect(&mut self, cx: &mut Context<Self>) {
        let outline = self.visit.outline.read(cx);
        let title = outline.lead_selected().then_some(Scope::Title);
        let scope = outline.selected().map(Scope::Item).or(title);
        let records = self.store.read(cx).records();
        let content = self.visit.draft.session.read(cx).content();
        let celebration = |plans: &MassPlans| -> Option<RevisionId> {
            let celebration = plans.plan(self.plan).ok()?.celebration();
            Some(plans.celebration(celebration).ok()?.revision())
        };
        let held = self.inspected.as_ref().is_some_and(|(of, plans)| {
            of == content && celebration(plans) == celebration(&records.plans)
        });
        if held && self.inspector.read(cx).scope() == scope {
            return;
        }
        // The plan already made serves another row of the same content.
        if !held {
            self.inspected = save::working(records, self.plan, content)
                .map(|plans| (content.clone(), Arc::new(plans)));
            let lead = title::lead(&content.title_cue);
            let attention = self.inspected.as_ref();
            let attention = attention.map(|(_, plans)| items::needing_attention(plans, self.plan));
            self.visit.outline.update(cx, |outline, cx| {
                outline.set_lead(lead, cx);
                outline.set_attention(attention.unwrap_or_default(), cx);
            });
        }
        let plans = self.inspected.as_ref().map(|(_, plans)| plans.clone());
        let plan = self.plan;
        self.inspector.update(cx, |inspector, cx| {
            inspector.show(plan, scope.zip(plans), cx);
        });
    }

    /// Takes what the page knows now. A past Mass becomes read-only only when
    /// it was past all along.
    pub(crate) fn set_facts(&mut self, facts: Facts, cx: &mut Context<Self>) {
        self.facts = facts;
        self.open_facts(cx);
    }

    /// Applies what the page knows to the outline.
    pub(crate) fn open_facts(&mut self, cx: &mut Context<Self>) {
        self.unlocked |= !self.facts.past;
        let read_only = !self.editable();
        self.visit
            .outline
            .update(cx, |outline, cx| outline.set_read_only(read_only, cx));
    }

    /// Whether the Mass is past and still read-only for that reason alone.
    pub(crate) fn locked_as_past(&self) -> bool {
        self.facts.past && !self.facts.archived && !self.unlocked
    }

    /// **Edit past plan** (Decision 37).
    pub(crate) fn unlock(&mut self, cx: &mut Context<Self>) {
        self.unlocked = true;
        cx.notify();
    }

    /// Whether the outline row of `id` holds the keyboard.
    #[cfg(test)]
    pub(in crate::masses) fn row_focused(
        &self,
        id: domain::identity::EntityId,
        window: &Window,
        cx: &App,
    ) -> bool {
        self.visit.outline.read(cx).is_focused(id, window)
    }

    /// Shows a state of the plan that someone else saved, when nothing of this
    /// visit would be lost.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.save_state(cx) == SaveState::Saved
            && let Some((content, revision)) = stored(self.plan, &self.store, cx)
            && !self.visit.draft.knows(revision)
        {
            self.take(content, revision, cx);
        }
        cx.notify();
    }

    /// Takes the stored plan again, dropping what could not be saved.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some((content, revision)) = stored(self.plan, &self.store, cx) {
            self.take(content, revision, cx);
        }
    }

    fn take(&mut self, content: MassPlanContent, revision: RevisionId, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        self.renaming = None;
        self.editors.release(cx);
        self.editors = ItemEditors::default();
        self.title_field = title::TitleField::default();
        // The new outline has been told nothing yet.
        self.inspected = None;
        let outline = self.visit.outline.read(cx);
        let selected = outline.selected();
        let titled = outline.lead_selected();
        let lead = titled.then(|| title::lead(&content.title_cue));
        self.visit = visit(self.plan, &self.store, content, revision, cx);
        let read_only = !self.editable();
        self.visit.outline.update(cx, |outline, cx| {
            outline.set_read_only(read_only, cx);
            if let Some(item) = selected {
                outline.keep_selected(item);
            }
            if let Some(lead) = lead {
                outline.keep_lead(lead, cx);
            }
        });
        self.inspect(cx);
        cx.notify();
    }

    /// The working copy after one named operation on this plan, or `None` when
    /// the domain refuses it.
    pub(in crate::masses) fn named(
        &self,
        content: &MassPlanContent,
        operation: impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        let (records, plan) = (self.store.read(cx).records(), self.plan);
        save::named(records, plan, content, |library, next| {
            operation(library, plan, next)
        })
    }

    /// Renames an item as its name is typed, as a rename in the outline does.
    /// Answers why a text is no name; the item then keeps what it was called
    /// before this typing session.
    pub(in crate::masses) fn name_typed(
        &mut self,
        id: MassItemId,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        let item = self
            .visit
            .draft
            .session
            .read(cx)
            .content()
            .sections
            .item(id)?;
        let (next, reason) = match items::retitle(item, typed) {
            Ok(next) => (Some(next), None),
            Err(reason) => {
                let before = self.renaming.clone().filter(|before| before.id() == id);
                (before, Some(reason))
            }
        };
        if let Some(next) = next {
            self.apply(Change::Typing(Edit::ReplaceItem(next)), cx);
        }
        reason
    }

    /// Selects `item`, as when coming back to it.
    pub(in crate::masses) fn select_item(&mut self, item: MassItemId, cx: &mut Context<Self>) {
        self.visit
            .outline
            .update(cx, |outline, cx| outline.select_item(item, cx));
    }

    /// Selects `item`, and the Cue `was` that was selected when it was left.
    pub(in crate::masses) fn come_back(
        &mut self,
        item: MassItemId,
        was: Option<(CuePlace, usize)>,
        cx: &mut Context<Self>,
    ) {
        self.select_item(item, cx);
        // Its walk is asked for now, so that it can start where it was.
        self.inspect(cx);
        if let Some(was) = was {
            self.inspector
                .update(cx, |inspector, _| inspector.resume(was));
        }
    }

    /// The same after the Theme Editor, when `item`, or else the title row, was
    /// selected. The keyboard stays where it is, for the chooser to take. The
    /// Mass could be edited then, so a Mass that became past still can be.
    pub(in crate::masses) fn stand_again(
        &mut self,
        item: Option<MassItemId>,
        on_title: bool,
        was: Option<(CuePlace, usize)>,
        cx: &mut Context<Self>,
    ) {
        self.unlock(cx);
        self.open_facts(cx);
        let content = self.visit.draft.session.read(cx).content();
        let lead = on_title.then(|| title::lead(&content.title_cue));
        let there = self.visit.outline.update(cx, |outline, cx| {
            if let Some(item) = item {
                outline.keep_selected(item);
            }
            if let Some(lead) = lead {
                outline.keep_lead(lead, cx);
            }
            item.is_some() && outline.selected() == item
        });
        self.inspect(cx);
        if let Some(was) = was.filter(|_| there) {
            self.inspector
                .update(cx, |inspector, _| inspector.resume(was));
        }
    }

    pub(in crate::masses) fn plan(&self) -> MassPlanId {
        self.plan
    }

    /// The plan as it is held, unsaved edits and all, beside its Celebration.
    pub(in crate::masses) fn held(&self) -> Option<&Arc<MassPlans>> {
        self.inspected.as_ref().map(|(_, plans)| plans)
    }

    /// Where the Library's entries are read.
    pub(in crate::masses) fn store(&self) -> &Entity<MassesStore> {
        &self.store
    }

    /// The Song Library.
    pub(in crate::masses) fn library(&self) -> &Entity<LibraryStore> {
        &self.library
    }

    /// Takes the keyboard to the first field of a new item.
    fn adopt(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        // In one pane the item was added from the slideover over its editor.
        if !self.is_fixed(Side::Outline) {
            self.close_side(window, cx);
        }
        self.editors.focus_first(id);
        cx.notify();
    }

    /// Ends the visit. `discard` drops what could not be saved.
    pub(crate) fn leave(&mut self, discard: bool, cx: &mut Context<Self>) {
        // A slideover does not outlive its page.
        if let Some(window) = self.window {
            let planner = cx.entity();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    planner.update(cx, |planner, cx| planner.close_side(window, cx));
                    let chooser = planner.read(cx).theme_chooser.clone();
                    if let Some(chooser) = chooser {
                        ThemeChooser::close(&chooser, window, cx);
                    }
                    let details = planner.read(cx).details_slideover.clone();
                    if let Some(details) = details {
                        MassDetails::close(&details, window, cx);
                    }
                });
            });
        }
        self.end(discard, cx);
    }
}

impl StructureEditor for Planner {
    type Content = MassPlanContent;

    const WORDS: &'static Words = &WORDS;

    fn draft(&self) -> &Draft<MassPlanContent> {
        &self.visit.draft
    }

    fn draft_mut(&mut self) -> &mut Draft<MassPlanContent> {
        &mut self.visit.draft
    }

    fn overlays(&self) -> &OverlayHost {
        &self.overlays
    }

    fn sections(content: &mut MassPlanContent) -> &mut MassSections<PlanItem> {
        &mut content.sections
    }

    fn edited(
        &self,
        content: MassPlanContent,
        edit: Edit<PlanItem>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        save::edited(self.store.read(cx).records(), self.plan, &content, edit)
    }

    /// Typing the old name back gives the item back as it was, its title still
    /// its template's if it was.
    fn typed(
        &mut self,
        mut content: MassPlanContent,
        edit: Edit<PlanItem>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        if let Edit::ReplaceItem(item) = &edit {
            if self.renaming.as_ref().map(PlanItem::id) != Some(item.id()) {
                self.renaming = content.sections.item(item.id()).cloned();
            }
            let before = self.renaming.as_ref()?;
            if before.title() == item.title() {
                let back: Result<(), SectionError> = content.sections.replace_item(before.clone());
                return back.ok().map(|()| content);
            }
        }
        self.edited(content, edit, cx)
    }

    fn settled(&mut self) {
        self.renaming = None;
    }

    fn editable(&self) -> bool {
        !self.facts.archived && self.unlocked
    }
}

/// The content and revision of the plan as last read.
fn stored(
    plan: MassPlanId,
    store: &Entity<MassesStore>,
    cx: &App,
) -> Option<(MassPlanContent, RevisionId)> {
    let found = store.read(cx).records().plans.plan(plan).ok()?;
    Some((MassPlanContent::from(found), found.revision()))
}

fn visit(
    plan: MassPlanId,
    store: &Entity<MassesStore>,
    content: MassPlanContent,
    revision: RevisionId,
    cx: &mut Context<Planner>,
) -> Visit {
    let draft = Draft::new(
        Edited::MassPlan(plan),
        content,
        revision,
        &WORDS,
        save::saving(store.downgrade(), plan),
        cx,
    );
    let session = draft.session.clone();
    let planner = cx.weak_entity();
    let read = session.clone();
    let host = Host {
        title: "Mass outline".into(),
        sections: Rc::new(move |cx: &App| read.read(cx).content().sections.clone()),
        describe: Rc::new(items::describe),
        retitle: Rc::new(items::retitle),
        additions: items::additions(),
        apply: Rc::new(move |change, cx| {
            planner
                .update(cx, |planner, cx| planner.apply(change, cx))
                .unwrap_or(false)
        }),
    };
    let picked = pick_closes(cx.weak_entity());
    let adopter = cx.weak_entity();
    let outline = cx.new(|cx| {
        let outline = Outline::new(host, cx).on_pick(picked);
        outline.on_add(move |id, window, cx| {
            let _ = adopter.update(cx, |planner, cx| planner.adopt(id, window, cx));
        })
    });
    let observers = [
        // The panes read the selection even while the outline isn't drawn.
        cx.observe(&session, |planner: &mut Planner, _, cx| {
            planner
                .visit
                .outline
                .update(cx, |outline, cx| outline.follow(cx));
            planner.follow(cx);
            planner.inspect(cx);
        }),
        cx.observe(&outline, |planner: &mut Planner, _, cx| {
            planner.inspect(cx);
            cx.notify();
        }),
    ];
    Visit {
        draft,
        outline,
        _observers: observers,
    }
}
