//! The generated Cues of the selected item, listed under its editor. The rows
//! are those the Inspector walks, in its order, and the row that stands out is
//! the Cue it shows: neither is worked out or kept here.

use std::collections::HashSet;

use domain::{
    identity::{MassItemId, OccurrenceId},
    mass_planning::{CuePart, CuePlace},
    song_library::ArrangementLyrics,
};
use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, KeyDownEvent, ParentElement, Role,
    SharedString, Stateful, Styled, Window, canvas, div, prelude::*, px, rgb, rgba, svg,
};
use ui::{assets::icon, tokens};

use super::{Planner, song_words::section_names};
use crate::{
    masses::inspector::CueRow,
    three_panes::{Look, PaneOwner as _},
};

/// The border that rings the row the keyboard is on.
const RING: f32 = 1.0;
/// The width of the bar that marks the selected row beside its fill.
const SELECTED_BAR: f32 = 3.0;

/// How the list of Cues is shown, for one visit.
pub(in crate::masses) struct CueList {
    /// The list is one Tab stop; the arrows walk it.
    focus: FocusHandle,
    /// Whether the keyboard was on it when it was last drawn.
    held: bool,
    /// The item last listed.
    item: Option<MassItemId>,
    /// The occurrences whose Cues are hidden.
    closed: HashSet<OccurrenceId>,
    /// Whether the next frame scrolls to the selected row. It does so once, so
    /// that the operator can scroll away from it.
    reveal: bool,
}

impl CueList {
    pub(in crate::masses) fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            held: false,
            item: None,
            closed: HashSet::new(),
            reveal: false,
        }
    }

    #[cfg(test)]
    pub(in crate::masses) fn focus(&self) -> &FocusHandle {
        &self.focus
    }
}

/// How the selected line is drawn.
#[derive(Clone, Copy)]
struct Selected {
    /// The list has the keyboard.
    ring: bool,
    reveal: bool,
}

/// What each occurrence of a section is called, in the order they are sung.
pub(super) fn sung_names(lyrics: &ArrangementLyrics) -> Vec<(OccurrenceId, String)> {
    let names = section_names(lyrics);
    let sung = lyrics.sequence.iter().enumerate().map(|(at, placed)| {
        let mut sections = lyrics.sections.iter().zip(&names);
        let found = sections.find(|(section, _)| section.id == placed.section);
        let name = found.map_or("Missing section", |(_, name)| name.as_str());
        (placed.id, format!("{}. {name}", at + 1))
    });
    sung.collect()
}

impl Planner {
    /// Opens the occurrence that holds the Cue the walk went to, and scrolls to
    /// its row. The keyboard stays where it is.
    pub(in crate::masses) fn cue_moved(&mut self, cx: &mut Context<Self>) {
        if let Some(CuePlace::Item {
            part: CuePart::Occurrence(id),
            ..
        }) = self.inspector.read(cx).place()
        {
            self.cue_list.closed.remove(&id);
        }
        self.cue_list.reveal = true;
        cx.notify();
    }

    /// The Cues of `item`. Those of a Song stand under the occurrence they are
    /// sung in, which `sung` names.
    pub(super) fn cue_rows(
        &mut self,
        item: MassItemId,
        sung: &[(OccurrenceId, String)],
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.cue_list.item.replace(item) != Some(item) {
            self.cue_list.closed.clear();
        }
        let focus = self.cue_list.focus.clone();
        let focused = focus.is_focused(window);
        let held = std::mem::replace(&mut self.cue_list.held, focused);
        let arrived = focused && !held && window.last_input_was_keyboard();
        let reveal = std::mem::take(&mut self.cue_list.reveal) || arrived;

        let listed = self.inspector.read(cx).rows(item, cx);
        let said = match &listed {
            Err(why) => (*why).to_owned(),
            Ok((rows, at)) => format!("Selected {} of {}", at + 1, rows.len()),
        };
        let (rows, at) = listed.unwrap_or_default();
        let selected = Selected {
            ring: focused,
            reveal,
        };
        let holding = rows.get(at).and_then(CueRow::occurrence);
        let mut occurrences: Vec<OccurrenceId> = Vec::new();
        let mut lines: Vec<AnyElement> = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let occurrence = row.occurrence();
            let closed = occurrence.is_some_and(|id| self.cue_list.closed.contains(&id));
            if let Some(id) = occurrence.filter(|id| occurrences.last() != Some(id)) {
                occurrences.push(id);
                let mark = (closed && holding == Some(id)).then_some(selected);
                let line = self.occurrence_line(id, row.place, sung, mark, look, cx);
                lines.push(line);
            }
            if !closed {
                let mark = (index == at).then_some(selected);
                lines.push(self.cue_line(index + 1, row, mark, look, cx));
            }
        }

        let all = (!occurrences.is_empty()).then(|| self.open_or_close_all(occurrences, look, cx));
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(look.size(tokens::spacing::RELATED))
            .child(look.strong("Generated Cues"))
            .child(
                look.meta(said.clone())
                    .debug_selector(move || format!("cues-{said}")),
            )
            .children(all);
        let list = div()
            .id("cue-rows")
            .debug_selector(|| "cue-rows".into())
            .role(Role::List)
            .aria_label("Generated Cues")
            .track_focus(&focus)
            .on_key_down(
                cx.listener(move |planner, event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if !stroke.modifiers.modified() && planner.walk_cues(item, &stroke.key, cx) {
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                }),
            )
            .flex()
            .flex_col()
            .w_full()
            .children(lines);
        look.stack()
            .child(head)
            // Without rows it is no Tab stop.
            .when(!rows.is_empty(), |part| part.child(list))
    }

    /// **Expand all**, or **Collapse all** when every occurrence is open.
    fn open_or_close_all(
        &mut self,
        occurrences: Vec<OccurrenceId>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let closed = &self.cue_list.closed;
        let open = occurrences.iter().any(|id| closed.contains(id));
        let label = if open { "Expand all" } else { "Collapse all" };
        let press = move |planner: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if open {
                planner.cue_list.closed.clear();
            } else {
                planner.cue_list.closed.extend(occurrences.iter().copied());
            }
            cx.notify();
        };
        self.action("cue-rows-all", label, look, press, cx)
    }

    /// The heading of one occurrence, which selects its first Cue, and the
    /// chevron that opens and closes it.
    fn occurrence_line(
        &self,
        id: OccurrenceId,
        first: CuePlace,
        sung: &[(OccurrenceId, String)],
        mark: Option<Selected>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = sung.iter().position(|(of, _)| *of == id);
        let number = at.map_or(0, |at| at + 1);
        let name = at.and_then(|at| sung.get(at));
        let name = name.map_or_else(|| "Section".to_owned(), |(_, name)| name.clone());
        let open = !self.cue_list.closed.contains(&id);
        let (glyph, verb) = match open {
            true => (icon::CHEVRON_DOWN, "Collapse"),
            false => (icon::CHEVRON_RIGHT, "Expand"),
        };
        let toggle = div()
            .id(SharedString::from(format!("cue-toggle-{}", id.entity())))
            .debug_selector(move || format!("cue-toggle-{number}"))
            .role(Role::Button)
            .aria_label(SharedString::from(format!("{verb} {name}")))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(look.size(tokens::density::COMPACT_CONTROL))
            .on_click(cx.listener(move |planner, _, _, cx| {
                // The heading under it selects a Cue.
                cx.stop_propagation();
                planner.open_occurrence(id, !open, cx);
            }))
            .child(
                svg()
                    .flex_none()
                    .size(look.size(tokens::icon::CONTROL_SIZE))
                    .text_color(rgb(look.palette.text))
                    .data(glyph.as_bytes()),
            );
        let key = SharedString::from(format!("cue-group-{}", id.entity()));
        let line = self.line(key, format!("cue-group-{number}"), name.clone(), mark, look);
        line.aria_expanded(open)
            .on_click(cx.listener(move |planner, _, _, cx| planner.choose_cue(first, cx)))
            .child(toggle)
            .child(look.strong(name).flex_1().min_w_0().truncate())
            .into_any_element()
    }

    fn cue_line(
        &self,
        number: usize,
        row: &CueRow,
        mark: Option<Selected>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = row.place;
        let title = format!("Cue {number} \u{b7} {}", row.kind);
        let operator = row.operator.then(|| {
            look.meta("Operator only")
                .debug_selector(move || format!("operator-only-cue-row-{number}"))
                .flex_none()
        });
        // Of its place, so that a row that moves is still the same one.
        let key = SharedString::from(format!("cue-row-{place:?}"));
        self.line(
            key,
            format!("cue-row-{number}"),
            row.spoken(number),
            mark,
            look,
        )
        .on_click(cx.listener(move |planner, _, _, cx| planner.choose_cue(place, cx)))
        .when(row.occurrence().is_some(), |line| {
            line.pl(look.size(tokens::spacing::SECTION))
        })
        .child(div().flex_none().child(title))
        .children(operator)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::NORMAL)
                .text_color(rgb(look.palette.text_muted))
                .child(row.first().to_owned()),
        )
        .into_any_element()
    }

    /// One line of the list. It is as tall selected as not, so that nothing
    /// moves when the selection does.
    fn line(
        &self,
        key: SharedString,
        selector: String,
        said: String,
        mark: Option<Selected>,
        look: Look,
    ) -> Stateful<Div> {
        let ring = mark.is_some_and(|mark| mark.ring);
        let bar = mark.map(|_| {
            let selector = format!("selected-{selector}");
            div()
                .debug_selector(move || selector)
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(px(SELECTED_BAR))
                .bg(rgb(look.palette.text))
        });
        let reveal = mark.filter(|mark| mark.reveal).map(|_| {
            let reveal = self.panes().middle_reveal();
            // Around the border, so that the whole ring is seen.
            canvas(reveal, |_, (), _, _| {})
                .absolute()
                .top(px(-RING))
                .bottom(px(-RING))
                .left_0()
                .w_full()
        });
        div()
            .id(key)
            .debug_selector(move || selector)
            .role(Role::ListItem)
            .aria_label(SharedString::from(said))
            .aria_selected(mark.is_some())
            .when(ring, |line| line.aria_active_descendant())
            .relative()
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .gap(look.size(tokens::spacing::RELATED))
            .min_h(look.size(tokens::density::COMPACT_ROW))
            .px(look.size(tokens::spacing::CONTROL_INSET))
            .border(px(RING))
            .border_color(match ring {
                true => rgb(look.palette.focus),
                false => rgba(0),
            })
            .text_size(look.size(tokens::typography::LABEL.size))
            .cursor_pointer()
            .when(mark.is_some(), |line| {
                line.bg(rgb(look.palette.selection))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .children(bar)
            .children(reveal)
    }

    fn choose_cue(&mut self, place: CuePlace, cx: &mut Context<Self>) {
        self.inspector
            .update(cx, |inspector, cx| inspector.choose(place, cx));
    }

    fn open_occurrence(&mut self, id: OccurrenceId, open: bool, cx: &mut Context<Self>) {
        let closed = &mut self.cue_list.closed;
        if open {
            closed.remove(&id);
        } else {
            closed.insert(id);
        }
        cx.notify();
    }

    /// Up, Down, Home and End select a Cue; Left and Right close and open the
    /// occurrence that holds it. Says whether the key was one of them.
    fn walk_cues(&mut self, item: MassItemId, key: &str, cx: &mut Context<Self>) -> bool {
        let Ok((rows, at)) = self.inspector.read(cx).rows(item, cx) else {
            return false;
        };
        let last = rows.len().saturating_sub(1);
        let to = match key {
            "down" => (at + 1).min(last),
            "up" => at.saturating_sub(1),
            "home" => 0,
            "end" => last,
            "left" | "right" => {
                let holding = rows.get(at).and_then(CueRow::occurrence);
                if let Some(id) = holding {
                    self.open_occurrence(id, key == "right", cx);
                }
                return holding.is_some();
            }
            _ => return false,
        };
        self.inspector
            .update(cx, |inspector, cx| inspector.go_to(to, cx));
        true
    }
}
