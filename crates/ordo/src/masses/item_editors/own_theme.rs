//! The Theme of the selected item, chosen in the Inspector (Decision 93): the
//! Mass Theme, or one of its own. A choice is stored on the item alone, and
//! following the Mass Theme copies nothing.

use std::sync::Arc;

use domain::{identity::ThemeId, mass_planning::PlanItem};
use gpui::{AnyElement, Context, ParentElement, Window, prelude::*, rgb};
use ui::primitives::selection::{Choice, SelectionState};

use super::Planner;
use crate::{
    masses::{editing::StructureEditor as _, readiness::Snapshot, theme_chooser},
    three_panes::Look,
};

/// The Themes offered, listed once for each read of the records.
#[derive(Default)]
pub(super) struct OwnTheme {
    /// The records and the item's own Theme they were listed for.
    of: Option<(Arc<Snapshot>, Option<ThemeId>)>,
    rows: Vec<(Option<ThemeId>, String)>,
    choices: Option<SelectionState>,
}

impl Planner {
    /// The choice of a Theme for `item` and what is to be known of the one that
    /// applies. In a Mass that is read-only it only says which that is.
    pub(in crate::masses) fn own_theme_part(
        &mut self,
        item: &PlanItem,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let snapshot = self.readiness.read(cx).snapshot()?;
        let own = item.theme();
        let content = self.draft().session.read(cx).content();
        let applies = own
            .or(content.details.theme)
            .unwrap_or(snapshot.parish_default);
        let name = theme_chooser::theme_name(&snapshot, applies);
        let said = match own {
            Some(_) => format!("Its own Theme: {name}"),
            None => format!("Follows the Mass Theme: {name}"),
        };
        let selector = format!("item-theme-{said}");
        let note = theme_chooser::trouble(&snapshot, applies).map(|note| {
            look.meta(note)
                .debug_selector(move || format!("item-theme-note-{note}"))
                .text_color(rgb(look.palette.warning))
        });
        let lines = look
            .stack()
            .child(look.meta(said).debug_selector(move || selector))
            .children(note);
        if !self.editable() {
            return Some(lines.into_any_element());
        }

        let held = &mut self.editors.own_theme;
        let same = held
            .of
            .as_ref()
            .is_some_and(|(of, listed)| Arc::ptr_eq(of, &snapshot) && *listed == own);
        if !same {
            held.rows = theme_chooser::item_choices(&snapshot, own);
            let names = held.rows.iter().map(|(_, name)| Choice::new(name.clone()));
            let names = names.collect();
            match &held.choices {
                Some(choices) => choices.set_choices(names, window, cx),
                None => held.choices = Some(SelectionState::new(names, None, cx)),
            }
            held.of = Some((snapshot, own));
        }
        let at = held.rows.iter().position(|(theme, _)| *theme == own)?;
        let choices = held.choices.clone()?;
        let id = item.id();
        let choose = move |planner: &mut Self, at: usize, cx: &mut Context<Self>| {
            let Some((theme, _)) = planner.editors.own_theme.rows.get(at).cloned() else {
                return;
            };
            planner.act(
                move |plans, plan, next| plans.set_item_theme(plan, next, id, theme),
                cx,
            );
        };
        let label = "Theme of this item".to_owned();
        let key = "item-theme".to_owned();
        let select = self.picker(key, label, &choices, at, look, choose, cx);
        Some(look.stack().child(select).child(lines).into_any_element())
    }
}
