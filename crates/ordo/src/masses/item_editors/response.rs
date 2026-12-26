//! The editor of a Response item: where its words come from, the header, its
//! exchanges and their Slides.

use std::collections::HashSet;

use domain::{
    identity::MassItemId,
    mass_planning::{LocalContent, PlanItem},
    pagination::SlideKind,
    projected_header::HeaderChoice,
    reusable_content::Exchange,
};
use gpui::{Context, Div, ParentElement, Window, prelude::*};

use super::{Planner, absent, exchange_rows::ExchangeList, source::Source};
use crate::{
    library::slides::{SlideKey, Slides, response_keys},
    masses::editing::StructureEditor as _,
    three_panes::Look,
};

impl Planner {
    pub(super) fn response_editor(
        &mut self,
        id: MassItemId,
        item: &PlanItem,
        header: &HeaderChoice,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (source, content) = self.source_part(id, item, look, cx);
        let content = match content {
            Some(LocalContent::Response(content)) => Some(content),
            _ => None,
        };
        let held = Source::of(item).unwrap_or_default();
        let own = held.content.is_some();
        let details = &self.draft().session.read(cx).content().details;
        let mass = details.response_header.as_deref();
        let (below, by_entry) = match &content {
            // Only of an entry followed is its header the Library's.
            Some(shown) => (
                shown.header.over(mass),
                !own && shown.header != HeaderChoice::Inherit,
            ),
            None => (mass, false),
        };
        let below = below.map(str::to_owned);
        let above = header.over(below.as_deref()).map(str::to_owned);
        let absent = absent(item);
        let said = absent.or(match &content {
            Some(shown)
                if shown
                    .exchanges
                    .iter()
                    .all(|held| held.response.text.trim().is_empty()) =>
            {
                Some("There is no response for the congregation to see yet.")
            }
            Some(_) => Some("The congregation sees only the responses; the prompts are for you."),
            None => (held.entry.is_none() && !own)
                .then_some("Nothing is chosen, so the congregation has nothing to see."),
        });
        let mut part = look.stack().child(source).children(said.map(|said| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        }));
        let place = absent.is_none().then_some(["each Slide", "the Slides"]);
        let chosen = self.header_part(id, header, (below, by_entry), place, look, window, cx);
        part = part.child(chosen);
        if let Some(content) = content {
            let editable = own && self.editable();
            let list = ExchangeList::Response(id);
            let rows = self.exchange_list(list, &content.exchanges, editable, look, window, cx);
            part = part.child(rows).child(self.response_slides(
                item,
                &content.exchanges,
                above,
                look,
                cx,
            ));
        }
        part
    }

    /// The Slides of each response, as a Mass shows them.
    fn response_slides(
        &mut self,
        item: &PlanItem,
        exchanges: &[Exchange],
        header: Option<String>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let keys = response_keys(exchanges, header.as_deref());
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        // While the Theme is read, what is on screen stays.
        if let Some(theme) = self.drawn_theme(item, cx) {
            let slides: fn(&mut Self) -> &mut Slides = |planner| &mut planner.editors.slides;
            let held = &mut self.editors.slides;
            held.request_in(SlideKind::Response, &wanted, theme, slides, cx);
        }
        let note = self.theme_note(look);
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
        look.stack()
            .child(look.label("Slides"))
            .children(note)
            .children(shown)
    }
}
