//! The editor of a Response item: where its words come from, the header, its
//! exchanges and their Slides.

use std::collections::HashSet;

use domain::{
    identity::MassItemId,
    mass_planning::{ItemContent, LocalContent},
    pagination::{SlideKind, slide_body, slides},
    projected_header::HeaderChoice,
    reusable_content::Exchange,
};
use gpui::{Context, Div, ParentElement, Window, prelude::*};

use super::{Planner, exchange_rows::ExchangeList, psalm::header_shown, source::Source};
use crate::{library::slides::SlideKey, masses::editing::StructureEditor as _, three_panes::Look};

impl Planner {
    #[allow(clippy::too_many_arguments, reason = "one editor's content and frame")]
    pub(super) fn response_editor(
        &mut self,
        id: MassItemId,
        item: &ItemContent,
        header: &HeaderChoice,
        absent: Option<&'static str>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (source, content) = self.source_part(id, item, look, cx);
        let content = match content {
            Some(LocalContent::Response(content)) => Some(content),
            _ => None,
        };
        let details = &self.draft().session.read(cx).content().details;
        let mass = details.response_header.as_deref();
        let (below, by_entry) = match &content {
            Some(held) => (
                header_shown(&held.header, mass),
                held.header != HeaderChoice::Inherit,
            ),
            None => (mass, false),
        };
        let below = below.map(str::to_owned);
        let above = header_shown(header, below.as_deref()).map(str::to_owned);
        let (unset, own) = match Source::of(item) {
            Some(Source::Unset) => (true, false),
            held => (false, held.is_some_and(|held| held.held().is_some())),
        };
        let said = absent.or(match &content {
            Some(_) => Some("The congregation sees only the responses; the prompts are for you."),
            None => unset.then_some("Nothing is chosen, so the congregation has nothing to see."),
        });
        let mut part = look.stack().child(source).children(said.map(|said| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        }));
        part = part.child(self.header_part(id, header, (below, by_entry), look, window, cx));
        if let Some(content) = content {
            let editable = own && self.editable();
            let list = ExchangeList::Response(id);
            let rows = self.exchange_list(list, &content.exchanges, editable, look, window, cx);
            part =
                part.child(rows)
                    .child(self.response_slides(&content.exchanges, above, look, cx));
        }
        part
    }

    /// The Slides of each response, as a Mass shows them.
    fn response_slides(
        &mut self,
        exchanges: &[Exchange],
        header: Option<String>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let keys: Vec<Vec<SlideKey>> = exchanges
            .iter()
            .map(|held| {
                let text = &held.response.text;
                let each = slides(text);
                let keys = each.iter().map(|slide| SlideKey {
                    header: header.clone(),
                    body: slide_body(text, slide),
                    footer: None,
                    picture: None,
                });
                keys.collect()
            })
            .collect();
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        self.editors.slides.request(
            SlideKind::Response,
            &wanted,
            |planner: &mut Self| &mut planner.editors.slides,
            cx,
        );
        let shown = keys.iter().enumerate().map(|(at, keys)| {
            let number = at + 1;
            self.editors.slides.pictures(
                number,
                keys,
                "No response yet.",
                move |slide| format!("Slide {slide} of exchange {number}"),
                None,
                look.environment,
            )
        });
        look.stack().child(look.label("Slides")).children(shown)
    }
}
