//! The template's own details: what the list says of it, the headers its
//! plans start with and the fallback role.

use gpui::{
    AnyElement, Context, Div, ParentElement, SharedString, Styled, Window, div, prelude::*,
};
use ui::{
    assets::icon,
    primitives::{Availability, button::Button},
};

use super::{
    TemplateEditor,
    fields::Text,
    panes::{Look, TextRow},
    samples::{DAYS, SEASONS},
};
use crate::{
    masses::templates::cards::{day_label, season_label},
    songs::arrangement_details::{chip, chip_row},
};

/// Puts `value` in the set, or takes it out.
fn toggle<T: Ord>(named: &mut std::collections::BTreeSet<T>, value: T) {
    if !named.remove(&value) {
        named.insert(value);
    }
}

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
    }

    fn recommend(&mut self, look: Look, cx: &mut Context<Self>) -> Div {
        let details = self.session.read(cx).content().details.clone();
        let days = DAYS.map(|day| {
            let editor = cx.weak_entity();
            let label = day_label(day);
            let on = details.days.contains(&day);
            let selector = format!("details-day-{label}");
            let id = SharedString::from(selector.clone());
            let button = chip(id, label.to_owned(), on, look.environment, move |_, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.change(|content| toggle(&mut content.details.days, day), cx);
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
                    editor.change(|content| toggle(&mut content.details.seasons, season), cx);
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
        let mut button = Button::new("details-fallback-button", label, look.environment)
            .current(is_fallback)
            .on_surface(look.surface())
            .on_activate(move |window, cx| choose(window, cx));
        if is_fallback {
            button = button
                .icon(icon::CHECK)
                .availability(Availability::Disabled);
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
}
