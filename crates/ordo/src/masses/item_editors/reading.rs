//! The editor of a Reading: what is said before it, its title, reference,
//! acclamation and passage, whether the congregation is shown the passage, and
//! what is said after it, in the order they are presented.

use domain::{
    identity::MassItemId,
    mass_planning::{CuePart, ItemContent, ReadingContent},
    private_text::PrivateText,
    reusable_content::Response,
};
use gpui::{AnyElement, App, Context, Div, ParentElement, Window, prelude::*};

use super::{Planner, Slot, exchange_rows::ExchangeList, shown};
use crate::{
    masses::editing::StructureEditor as _,
    three_panes::{Look, PaneOwner as _},
};

/// One typed text of a Reading.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) enum ReadingText {
    Title,
    Reference,
    Acclamation,
    Passage,
}

impl ReadingText {
    pub(super) fn is_line(self) -> bool {
        matches!(self, Self::Title | Self::Reference)
    }

    pub(super) fn read(self, reading: &ReadingContent) -> String {
        let found = match self {
            Self::Title => reading.title.as_deref(),
            Self::Reference => reading.reference.as_deref(),
            Self::Acclamation => reading.acclamation.as_ref().map(|said| said.text.as_str()),
            Self::Passage => reading.text.as_ref().map(PrivateText::for_operator),
        };
        found.unwrap_or_default().to_owned()
    }

    /// Puts what was typed, exactly, into `reading`. A blank text is dropped by
    /// the domain.
    fn write(self, reading: &mut ReadingContent, typed: &str) {
        match self {
            Self::Title => reading.title = Some(typed.to_owned()),
            Self::Reference => reading.reference = Some(typed.to_owned()),
            Self::Acclamation => {
                let said = reading.acclamation.take();
                reading.acclamation = Some(Response {
                    speaker: said.map(|said| said.speaker).unwrap_or_default(),
                    text: typed.to_owned(),
                });
            }
            Self::Passage => reading.text = Some(PrivateText::from(typed)),
        }
    }
}

impl Planner {
    pub(super) fn reading(&self, id: MassItemId, cx: &App) -> Option<ReadingContent> {
        let content = self.draft().session.read(cx).content();
        match content.sections.item(id)?.content() {
            ItemContent::Reading { reading, .. } => Some(reading.clone()),
            _ => None,
        }
    }

    pub(super) fn reading_typed(
        &mut self,
        id: MassItemId,
        text: ReadingText,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(mut reading) = self.reading(id, cx) else {
            return;
        };
        text.write(&mut reading, typed);
        self.type_in(
            move |plans, plan, next| plans.set_reading(plan, next, id, reading),
            cx,
        );
    }

    /// One action on the Reading of `id`.
    fn change_reading(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut ReadingContent),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut reading) = self.reading(id, cx) else {
            return false;
        };
        apply(&mut reading);
        self.act(
            move |plans, plan, next| plans.set_reading(plan, next, id, reading),
            cx,
        )
    }

    pub(super) fn reading_editor(
        &mut self,
        id: MassItemId,
        reading: &ReadingContent,
        absent: Option<&'static str>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let editable = self.editable();
        let (list, held) = (ExchangeList::Opening(id), &reading.exchanges.opening);
        let opening = self.exchange_list(list, held, editable, look, window, cx);
        let lines = [
            (
                ReadingText::Title,
                "reading-title",
                "Proclamation title (projected)",
            ),
            (
                ReadingText::Reference,
                "reading-reference",
                "Reference (projected)",
            ),
            (
                ReadingText::Acclamation,
                "reading-acclamation",
                "Acclamation (projected)",
            ),
        ];
        let [title, reference, acclamation] = lines.map(|(text, key, label)| {
            self.reading_text(id, text, reading, (key, label), look, window, cx)
        });
        let label = if reading.projected {
            "Passage (projected)"
        } else {
            "Passage (operator only)"
        };
        let passage = self.reading_text(
            id,
            ReadingText::Passage,
            reading,
            ("reading-passage", label),
            look,
            window,
            cx,
        );
        let project = self.projection(id, reading, absent, look, cx);
        let (list, held) = (ExchangeList::Closing(id), &reading.exchanges.closing);
        let closing = self.exchange_list(list, held, editable, look, window, cx);
        look.column()
            .child(opening)
            .child(title)
            .child(reference)
            .child(
                look.stack().child(acclamation).child(
                    look.meta("What the congregation says between the title and the passage."),
                ),
            )
            .child(
                look.stack()
                    .child(passage)
                    .child(look.meta("Blank lines divide the passage into Slides.")),
            )
            .child(project)
            .child(closing)
    }

    /// One text of the Reading, with its selector and label.
    #[allow(clippy::too_many_arguments, reason = "one input's place and frame")]
    fn reading_text(
        &mut self,
        id: MassItemId,
        text: ReadingText,
        reading: &ReadingContent,
        (key, label): (&'static str, &'static str),
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stored = text.read(reading);
        if !self.editable() {
            return shown(label, stored, look).into_any_element();
        }
        let slot = Slot::Reading(id, text);
        self.input(slot, stored, key.into(), label.to_owned(), look, window, cx)
    }

    /// **Project the reading**, and what the congregation then sees.
    fn projection(
        &mut self,
        id: MassItemId,
        reading: &ReadingContent,
        absent: Option<&'static str>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let projected = reading.projected;
        let said = match (absent, reading.projected_passage()) {
            (Some(absent), _) => absent.to_owned(),
            (None, Some(_)) => {
                let listed = self.inspector.read(cx).slides_of(id, CuePart::Passage);
                match listed {
                    Some(1) => "The congregation sees the passage, as 1 Slide.".to_owned(),
                    Some(count) => format!("The congregation sees the passage, as {count} Slides."),
                    None => "The congregation sees the passage.".to_owned(),
                }
            }
            (None, None) if projected => "There is no passage to project yet.".to_owned(),
            (None, None) => match (&reading.title, &reading.reference) {
                (Some(_), _) => "The congregation sees only the title while the passage is read.",
                (None, Some(_)) => {
                    "The congregation sees only the reference while the passage is read."
                }
                (None, None) => {
                    "Nothing can be shown while the passage is read: add a title or a reference."
                }
            }
            .to_owned(),
        };
        let selector = format!("reading-shows-{said}");
        let mut part = look.stack();
        if self.editable() {
            let flip = move |planner: &mut Self, cx: &mut Context<Self>| {
                planner.change_reading(id, |reading| reading.projected = !projected, cx);
            };
            let label = "Project the reading";
            part =
                part.child(self.project_chip("reading-project", label, projected, look, flip, cx));
        }
        let part = part.child(look.meta(said).debug_selector(move || selector));
        self.part("reading-projection", look, part, cx)
    }
}
