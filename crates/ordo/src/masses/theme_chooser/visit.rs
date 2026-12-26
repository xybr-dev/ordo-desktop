//! The way from the chooser to the Theme Editor and back (T3.11b, Decisions 95,
//! 96 and 102). What is staged waits in a [`ThemeVisit`], which the Masses page
//! holds while the editor is open. Nothing of it is applied on the way.

use std::sync::Arc;

use domain::{
    identity::{MassItemId, MassPlanId, ThemeId},
    mass_planning::{CuePlace, MassPlans},
    themes::ordo_black,
};
use gpui::{App, Context, Entity, EventEmitter, Window};

use super::{Own, Pick, TITLE, ThemeChooser, is_archived, unapplied};
use crate::{
    masses::{editing::StructureEditor as _, planner::Planner, readiness::Snapshot},
    three_panes::PaneOwner as _,
};

/// A chooser that was left for the Theme Editor, to be put up again.
#[derive(Clone)]
pub(crate) struct ThemeVisit {
    plan: MassPlanId,
    /// The Theme opened in the editor; `None` is Ordo Black.
    theme: Option<ThemeId>,
    picked: Option<Pick>,
    inherit: Vec<Own>,
    /// The plan as it was, to name what changed meanwhile.
    plans: Option<Arc<MassPlans>>,
    /// The item that was selected in the planner, or else whether the title was.
    from: Option<MassItemId>,
    on_title: bool,
    /// The Cue of the Inspector, and that of the preview.
    cue: Option<(CuePlace, usize)>,
    previewed: Option<(CuePlace, usize)>,
    /// The records read before the return, which may lack what was saved.
    before: Option<Arc<Snapshot>>,
    /// Whether the picked Theme is a copy made in the editor.
    copied: bool,
}

/// The operator asked for the Theme Editor on the Theme staged in the chooser.
pub(in crate::masses) struct EditTheme(pub Entity<ThemeChooser>);

impl EventEmitter<EditTheme> for Planner {}

impl ThemeVisit {
    /// The Theme to open; `None` is Ordo Black.
    pub(crate) fn theme(&self) -> Option<ThemeId> {
        self.theme
    }

    pub(in crate::masses) fn plan(&self) -> MassPlanId {
        self.plan
    }

    /// What is staged and would be lost, if anything.
    pub(in crate::masses) fn unsaved(&self) -> Option<String> {
        let owners: Vec<_> = self.inherit.iter().map(|(owner, _)| *owner).collect();
        unapplied(self.picked, &owners)
    }

    pub(in crate::masses) fn drop_staged(&mut self) {
        self.picked = None;
        self.inherit.clear();
    }

    /// Notes the Theme the editor was left on. Another one than was opened is a
    /// copy made there, which is staged (Decision 102).
    pub(in crate::masses) fn left_on(&mut self, theme: Option<ThemeId>) {
        if theme.is_some() && theme != self.theme {
            self.picked = Some(Pick(theme));
            self.copied = true;
        }
    }

    /// Takes `before` as out of date.
    pub(in crate::masses) fn read_after(&mut self, before: Option<Arc<Snapshot>>) {
        self.before = before;
    }

    /// Puts the new planner where the old one was.
    pub(in crate::masses) fn restore(&self, planner: &Entity<Planner>, cx: &mut App) {
        planner.update(cx, |planner, cx| {
            planner.stand_again(self.from, self.on_title, self.cue, cx);
        });
    }
}

/// What **Edit selected theme** does with the staged Theme.
pub(super) enum Way {
    Edit,
    /// Ordo Black is shown, and can be duplicated there.
    View,
    /// It can't be opened, and why.
    Closed(&'static str),
}

impl ThemeChooser {
    /// Puts the chooser of `planner` up as it was left in `visit`.
    pub(in crate::masses) fn resume(
        planner: &Entity<Planner>,
        visit: ThemeVisit,
        window: &mut Window,
        cx: &mut App,
    ) {
        let chooser = Self::put_up(planner, |chooser, _, _| chooser.take(visit), window, cx);
        chooser.update(cx, |chooser, cx| chooser.follow(window, cx));
    }

    fn take(&mut self, visit: ThemeVisit) {
        self.from = visit.from;
        self.plans = visit.plans;
        self.picked = visit.picked;
        self.inherit = visit.inherit;
        self.copied = visit.copied;
        self.resuming = visit.previewed;
        self.outdated = visit.before;
        self.returned = true;
    }

    /// Whether the records are still those from before the return. What is
    /// staged is not compared with them, since they lack a Theme made since.
    pub(super) fn waits_for_records(&mut self, cx: &App) -> bool {
        let Some(outdated) = &self.outdated else {
            return false;
        };
        let read = self.readiness.read(cx).snapshot();
        let waits = read.is_none_or(|read| Arc::ptr_eq(&read, outdated));
        if !waits {
            self.outdated = None;
        }
        waits
    }

    /// Puts the keyboard back on the button that opened the editor, once.
    pub(super) fn focus_after_return(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.returned) {
            return;
        }
        let opens = matches!(self.way_to_editor(cx), Some(Way::Edit | Way::View));
        if opens && self.overlays.top(cx).as_deref() == Some(TITLE) {
            self.edit_focus.focus(window, cx);
        }
    }

    /// The Theme the staged choice comes to; `None` until the Themes are read.
    fn chosen(&self) -> Option<ThemeId> {
        let snapshot = self.snapshot.as_ref()?;
        Some(self.staged_theme().unwrap_or(snapshot.parish_default))
    }

    /// `None` when nothing is offered: the Themes are not read, or the Mass
    /// can't be edited.
    pub(super) fn way_to_editor(&self, cx: &App) -> Option<Way> {
        let editable = self.planner.upgrade()?.read(cx).editable();
        let (chosen, snapshot) = self
            .chosen()
            .filter(|_| editable)
            .zip(self.snapshot.as_ref())?;
        Some(if chosen == ordo_black().id() {
            Way::View
        } else if snapshot.drawn_theme(chosen).id() != chosen {
            Way::Closed("This Theme can\u{2019}t be read, so it can\u{2019}t be edited.")
        } else if is_archived(snapshot, chosen) {
            Way::Closed("This Theme is archived. Restore it in Themes to edit it.")
        } else {
            Way::Edit
        })
    }

    /// Asks for the Theme Editor on the staged Theme. The chooser closes only
    /// when the editor takes the page's place.
    pub(super) fn edit_theme(&mut self, cx: &mut Context<Self>) {
        let opens = matches!(self.way_to_editor(cx), Some(Way::Edit | Way::View));
        let Some(planner) = self.planner.upgrade().filter(|_| opens && !self.closed) else {
            return;
        };
        let chooser = cx.entity();
        planner.update(cx, |_, cx| cx.emit(EditTheme(chooser)));
    }

    /// The chooser as it is now, to be put up again after the Theme Editor.
    pub(crate) fn visit(&self, cx: &App) -> Option<ThemeVisit> {
        let (planner, chosen) = self.planner.upgrade().zip(self.chosen())?;
        let held = planner.read(cx);
        Some(ThemeVisit {
            plan: self.plan,
            theme: (chosen != ordo_black().id()).then_some(chosen),
            picked: self.picked,
            inherit: self.inherit.clone(),
            plans: self.plans.clone(),
            from: self.from,
            on_title: held.outline().read(cx).lead_selected(),
            cue: held.inspector.read(cx).stood(),
            previewed: self.preview.read(cx).stood(),
            before: None,
            copied: false,
        })
    }
}
