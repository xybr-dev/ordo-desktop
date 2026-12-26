//! The Celebration title Cue: its row above the first section and its editor.
//! It is not a Mass item, so it is never moved, renamed or removed.

use domain::mass_planning::TitleCue;
use gpui::{Context, Div, ParentElement, Window, div, prelude::*};
use ui::{assets::icon, primitives::field::Field};

use super::Planner;
use crate::{
    library::{
        binding::{Input, InputSlot, TextHost, Texts},
        rows::focus_once_drawn,
    },
    mass_structure::Lead,
    masses::editing::{RETRY_BEFORE_CHOICE, StructureEditor},
    songs::arrangement_details::{chip, chip_row},
    three_panes::{Look, PaneOwner},
};

const NAME: &str = "Celebration title";
const SWITCH: &str = "Show the Celebration title before Mass";

/// The one text of the title Cue.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) struct TitleSlot;

impl InputSlot for TitleSlot {
    fn is_line(self) -> bool {
        true
    }
}

/// The field of the Cue's own title, for one visit.
pub(super) type TitleField = Texts<TitleSlot, ()>;

/// How the Cue's row reads in the outline.
pub(super) fn lead(cue: &TitleCue) -> Lead {
    Lead {
        title: NAME.into(),
        icon: icon::FILE_TEXT,
        off: !cue.enabled,
    }
}

impl Planner {
    /// The switch and the own title of the Cue, or what they hold when the
    /// Mass is read-only.
    pub(super) fn title_pane(
        &mut self,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let content = self.draft().session.read(cx).content();
        let cue = content.title_cue.clone();
        let celebrated = self.celebration_title(cx);
        // Only a Cue that is shown can stay up.
        let waiting = cue.enabled.then(|| {
            let line = look.meta("It can also stay up while people wait for Mass to begin.");
            div().debug_selector(|| "title-waits".into()).child(line)
        });
        let column = look.column().child(look.strong(NAME));
        if !self.editable() {
            let (word, shown) = match cue.enabled {
                true => ("on", "Shown before Mass."),
                false => ("off", "Not shown before Mass."),
            };
            let shown = div()
                .debug_selector(move || format!("title-read-shown-{word}"))
                .child(shown);
            let title = cue.title.unwrap_or(celebrated);
            let selector = format!("title-read-{title}");
            let title = div().debug_selector(move || selector).child(title);
            return column
                .child(shown)
                .child(look.stack().child(look.label("Title")).child(title))
                .children(waiting);
        }
        let on = cue.enabled;
        let planner = cx.weak_entity();
        let switch = chip(
            "title-shown",
            SWITCH.to_owned(),
            on,
            look.environment,
            move |_, cx| {
                let _ = planner.update(cx, |planner, cx| planner.show_title(!on, cx));
            },
        );
        let selector = match on {
            true => "title-shown-on",
            false => "title-shown-off",
        };
        let switch = div().debug_selector(move || selector.into()).child(switch);
        let switch = self.part(
            "title-shown",
            look,
            chip_row(look.environment).child(switch),
            cx,
        );
        let stored = cue.title.unwrap_or_default();
        let (input, _) = self.title_field.bind(TitleSlot, stored, window, cx);
        if std::mem::take(&mut self.title_wanted)
            && let Some(input) = self.title_field.input(TitleSlot)
        {
            focus_once_drawn(input, window, cx);
        }
        let field = match input {
            Input::Line(state) => Some(
                Field::new("title-own", "Its own title", &state, look.environment)
                    .placeholder(celebrated)
                    .fill()
                    .joins_pasted_lines()
                    .on_surface(look.surface()),
            ),
            Input::Area(_) => None,
        };
        let field = div()
            .children(field)
            .child(look.meta("Leave it empty to show the Celebration’s title."));
        let field = self.part("title-own", look, field, cx);
        column.child(switch).child(field).children(waiting)
    }

    /// Gives the keyboard to the Cue's own title.
    pub(in crate::masses) fn focus_title(&mut self) {
        self.title_wanted = true;
    }

    /// The title of the Mass's Celebration.
    fn celebration_title(&self, cx: &Context<Self>) -> String {
        let plans = &self.store.read(cx).records().plans;
        let plan = plans.plan(self.plan).ok();
        let celebration = plan.and_then(|plan| plans.celebration(plan.celebration()).ok());
        celebration.map_or_else(String::new, |found| found.details().title.clone())
    }

    /// The content with the Cue changed by `change`, when that changes anything.
    fn with_title_cue(
        &self,
        change: impl FnOnce(&mut TitleCue),
        cx: &Context<Self>,
    ) -> Option<storage::MassPlanContent> {
        if !self.editable() {
            return None;
        }
        let content = self.draft().session.read(cx).content().clone();
        let mut cue = content.title_cue.clone();
        change(&mut cue);
        self.named(
            &content,
            |plans, plan, next| plans.set_title_cue(plan, next, cue),
            cx,
        )
        .filter(|next| *next != content)
    }

    /// The switch, saved at once as its own step of Undo.
    fn show_title(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(next) = self.with_title_cue(|cue| cue.enabled = on, cx) {
            self.commit(next, RETRY_BEFORE_CHOICE, cx);
        }
    }

    /// The input of the own title, once drawn.
    #[cfg(test)]
    pub(in crate::masses) fn title_input(&self) -> Option<Input> {
        self.title_field.input(TitleSlot)
    }
}

impl TextHost<TitleSlot> for Planner {
    /// Stored as it is typed, in its typing session's step of Undo. A blank
    /// title is none, which shows the Celebration's.
    fn text_changed(&mut self, slot: TitleSlot, cx: &mut Context<Self>) {
        let Some(input) = self.title_field.input(slot) else {
            return;
        };
        let typed = input.value(cx).to_string();
        let title = (!typed.trim().is_empty()).then_some(typed);
        if let Some(next) = self.with_title_cue(|cue| cue.title = title, cx) {
            self.draft().session.clone().update(cx, |session, cx| {
                session.text_edited(|content| *content = next, cx);
            });
        }
        // The input keeps what was typed, however it was stored.
        let content = self.draft().session.read(cx).content();
        let stored = content.title_cue.title.clone().unwrap_or_default();
        self.title_field.wrote(slot, Some(stored));
        cx.notify();
    }

    fn text_left(&mut self, slot: TitleSlot, cx: &mut Context<Self>) {
        // Only spaces are no title, so the field is left empty again.
        let input = self.title_field.input(slot);
        if input.is_some_and(|input| input.value(cx).trim().is_empty()) {
            self.title_field.wrote(slot, None);
        }
        self.flush(cx);
        cx.notify();
    }
}
