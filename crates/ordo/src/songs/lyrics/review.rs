//! What the Lyrics task says and does about a section's place in the
//! Sequence: Add to Sequence and the section row's status.
//!
//! Add to Sequence is one structural edit of the shared session. The domain
//! decides where the occurrence goes.

use domain::identity::SectionId;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, WeakEntity,
    Window, div, px, rgb, svg,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{button::Button, record::Marker},
    tokens,
};

use super::{editor::ArrangementEditor, fit::DOES_NOT_FIT};

/// The quiet action that puts an unused section into the Sequence.
pub const ADD_TO_SEQUENCE: &str = "Add to Sequence";

/// The status of a section with no lyrics.
pub const EMPTY: &str = "Empty";

/// The status a section row shows under its meta line: "Empty" for a section
/// with no lyrics, "Doesn't fit" for one with a slide that does not fit.
pub fn row_status(lyrics: &str, does_not_fit: bool) -> Option<&'static str> {
    if lyrics.trim().is_empty() {
        Some(EMPTY)
    } else if does_not_fit {
        Some(DOES_NOT_FIT)
    } else {
        None
    }
}

impl ArrangementEditor {
    /// Adds an occurrence of an unused section with the shared insertion rule
    /// (after the selected occurrence, else at the end), selects it, and opens
    /// the Sequence tab. Does nothing for a section already in the Sequence
    /// or when the editor is read-only.
    pub fn add_to_sequence(&mut self, section: SectionId, cx: &mut Context<Self>) {
        let Some(before) = self.content(cx) else {
            return;
        };
        if self.is_read_only() || before.occurrences_of(section) != 0 {
            return;
        }
        self.add_occurrence(section, true, cx);
        let grew = self
            .content(cx)
            .is_some_and(|now| now.sequence.len() > before.sequence.len());
        if grew {
            self.show_sequence_tab(cx);
        }
    }
}

/// The quiet Add to Sequence beside the section's name.
pub(super) fn add_to_sequence_button(
    weak: &WeakEntity<ArrangementEditor>,
    section: SectionId,
    name: &str,
    surface: u32,
    environment: UiEnvironment,
) -> AnyElement {
    let weak = weak.clone();
    div()
        .debug_selector(|| "arrangement-add-to-sequence".into())
        .flex_none()
        .child(
            Button::new("arrangement-add-to-sequence", ADD_TO_SEQUENCE, environment)
                .name(format!("Add to Sequence: {name}"))
                .icon(icon::LIST_PLUS)
                .quiet()
                .on_surface(surface)
                .on_activate(move |_: &mut Window, cx: &mut App| {
                    let _ = weak.update(cx, |editor, cx| editor.add_to_sequence(section, cx));
                }),
        )
        .into_any_element()
}

/// A section row's status line: plain meta for Empty, a diamond in the warning
/// colour for "Doesn't fit".
pub(super) fn status_line(
    status: &'static str,
    at: usize,
    environment: UiEnvironment,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let marked = match status {
        DOES_NOT_FIT => Some((Marker::Diamond, palette.warning)),
        _ => None,
    };
    let color = marked.map_or(palette.text_muted, |(_, color)| color);
    div()
        .debug_selector(move || format!("arrangement-section-status-{at}"))
        .flex()
        .items_center()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(color))
        .children(marked.map(|(marker, color)| {
            svg()
                .flex_none()
                .size(px(scale.apply(10.0)))
                .text_color(rgb(color))
                .data(marker.svg().as_bytes())
        }))
        .child(
            div()
                .debug_selector(move || format!("status-{at}-{status}"))
                .child(status),
        )
        .into_any_element()
}
