//! The template's own details: what the list says of it, the headers its
//! plans start with, the fallback role and the check against a Celebration.

use gpui::{
    AnyElement, Context, Div, ParentElement, SharedString, Styled, Window, div, prelude::*,
};
use ui::{
    assets::icon,
    primitives::{Availability, button::Button, selection::Select},
};

use super::{
    TemplateEditor,
    fields::Text,
    item_pane::choose,
    panes::{TextRow, toggled},
    samples::{DAYS, SAMPLES, SEASONS},
};
use crate::{
    masses::templates::cards::{day_label, season_label},
    songs::arrangement_details::{chip, chip_row},
    three_panes::{Look, PaneOwner},
};

/// The chooser's first row, which closes the check.
const EVERY_ITEM: &str = "Show every item";

impl TemplateEditor {
    pub(super) fn details_pane(
        &mut self,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = |which, selector, label, placeholder| TextRow {
            which,
            selector,
            label,
            placeholder,
        };
        let name = text(Text::Name, "details-name", "Name", "");
        let name = self.text_row(name, look, window, cx);
        let language = look
            .stack()
            .child(look.label("Language"))
            .child(div().child(self.language))
            .child(look.meta("Fixed once created; duplicate to make another language."));
        let purpose = text(
            Text::Purpose,
            "details-purpose",
            "Purpose",
            "What this template is for",
        );
        let purpose = self.text_row(purpose, look, window, cx);
        let recommend = self.recommend(look, cx);
        let response = text(
            Text::ResponseHeader,
            "details-response-header",
            "Response header",
            "Optional",
        );
        let response = self.text_row(response, look, window, cx);
        let psalm = text(
            Text::PsalmHeader,
            "details-psalm-header",
            "Psalm header",
            "Optional",
        );
        let psalm = self.text_row(psalm, look, window, cx);
        let headers =
            look.stack().child(response).child(psalm).child(look.meta(
                "What plans made from this template project over a response, in its language.",
            ));
        let fallback = self.fallback(look, cx);
        let check = self.check_chooser(look, window, cx);
        // A pane that is fixed has a heading; a slideover is named already.
        let heading = (!look.slid).then(|| look.strong("Template"));
        look.column()
            .children(heading)
            .child(name)
            .child(language)
            .child(purpose)
            .child(recommend)
            .child(headers)
            .child(fallback)
            .child(check)
    }

    fn recommend(&mut self, look: Look, cx: &mut Context<Self>) -> Div {
        let details = self.draft.session.read(cx).content().details.clone();
        let days = DAYS.map(|day| {
            let editor = cx.weak_entity();
            let label = day_label(day);
            let on = details.days.contains(&day);
            let selector = format!("details-day-{label}");
            let id = SharedString::from(selector.clone());
            let button = chip(id, label.to_owned(), on, look.environment, move |_, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.change(
                        |content| content.details.days = toggled(&content.details.days, day),
                        cx,
                    );
                });
            });
            div().debug_selector(move || selector).child(button)
        });
        let seasons = SEASONS.map(|season| {
            let editor = cx.weak_entity();
            let label = season_label(season);
            let on = details.seasons.contains(&season);
            let selector = format!("details-season-{label}");
            let id = SharedString::from(selector.clone());
            let button = chip(id, label.to_owned(), on, look.environment, move |_, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.change(
                        |content| {
                            content.details.seasons = toggled(&content.details.seasons, season);
                        },
                        cx,
                    );
                });
            });
            div().debug_selector(move || selector).child(button)
        });
        let days = look
            .stack()
            .child(look.label("Recommend for"))
            .child(chip_row(look.environment).children(days));
        let seasons = chip_row(look.environment).children(seasons);
        let seasons = look.stack().child(seasons).child(look.meta(
            "Ranks this template when a Celebration matches. Never stops anyone choosing \
             another.",
        ));
        look.stack()
            .child(self.part("details-days", look, days, cx))
            .child(self.part("details-seasons", look, seasons, cx))
    }

    /// The role, given by the same action as in the list, apart from the
    /// content.
    fn fallback(&mut self, look: Look, cx: &mut Context<Self>) -> AnyElement {
        let is_fallback = self.store.upgrade().is_some_and(|store| {
            let templates = store.read(cx).templates();
            templates.template(self.id).is_ok_and(|t| t.is_fallback())
        });
        let language = self.language;
        let label = match is_fallback {
            true => format!("Fallback for {language}"),
            false => format!("Use as {language} fallback"),
        };
        let choose = self.choose_fallback.clone();
        let session = self.draft.session.clone();
        let mut button = Button::new("details-fallback-button", label, look.environment)
            .current(is_fallback)
            .on_surface(look.surface())
            .on_activate(move |window, cx| {
                // The name in the editor may not be saved yet.
                let name = session.read(cx).content().name.clone();
                choose(name, window, cx);
            });
        if is_fallback {
            // Unavailable, not Disabled, so the keyboard can stay on it.
            button = button
                .icon(icon::CHECK)
                .availability(Availability::unavailable(
                    "This template is already the fallback",
                ))
                .cue_hidden();
        }
        let selector = match is_fallback {
            true => "details-is-fallback",
            false => "details-use-fallback",
        };
        let content = look
            .stack()
            .child(
                div()
                    .debug_selector(move || selector.into())
                    .flex()
                    .child(button),
            )
            .child(look.meta("Used when no template fits better. One per language."));
        self.part("details-fallback", look, content, cx)
    }

    fn check_chooser(
        &mut self,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let names: Vec<String> = std::iter::once(EVERY_ITEM)
            .chain(SAMPLES.iter().map(|sample| sample.name))
            .map(str::to_owned)
            .collect();
        let state = self.check_choice.clone();
        let at = self.check.get().map_or(0, |at| at + 1);
        choose(&state, &names, Some(at), window, cx);
        let editor = cx.weak_entity();
        let select = Select::new(
            "details-check",
            "Check against a Celebration",
            &state,
            look.environment,
        )
        .on_surface(look.surface())
        .value_only()
        .fill_width()
        .on_select(move |chosen, _, cx| {
            let chosen = chosen.and_then(|at| at.checked_sub(1));
            let _ = editor.update(cx, |editor, cx| editor.set_check(chosen, cx));
        });
        let content = look
            .stack()
            .child(look.label("Check against a Celebration"))
            .child(
                div()
                    .debug_selector(|| "details-check-select".into())
                    .child(select),
            )
            .child(look.meta(
                "Marks in the outline what the rules would omit for that Celebration. Nothing \
                 is saved.",
            ));
        self.part("details-check", look, content, cx)
    }

    /// Tries the rules on a sample Celebration, or stops. Never an edit.
    pub(super) fn set_check(&mut self, sample: Option<usize>, cx: &mut Context<Self>) {
        self.check.set(sample);
        self.outline.update(cx, |_, cx| cx.notify());
        cx.notify();
    }
}
