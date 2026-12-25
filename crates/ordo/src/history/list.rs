//! The History list: sessions as disclosure rows, their revisions inside.
//!
//! The whole list is one Tab stop (DESIGN 619). Up and Down walk the visible
//! rows, Right opens a session and Left closes it (or steps to the session a
//! revision belongs to), and Enter or Space acts on the row. Rows are
//! `Role::ListItem`s with accessible names; the head revision reads as
//! **Current** and opens nothing.

use std::collections::HashSet;

use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
    px, rgb, svg,
};
use ui::{assets::icon, environment::UiEnvironment, overlay::OverlayHost, tokens};

use super::{Load, model::SessionRow};

/// The line shown while History is being read.
pub const LOADING: &str = "Loading History\u{2026}";
/// The footnote of an Arrangement's History (mockup 797).
pub const ARRANGEMENT_FOOTNOTE: &str =
    "Every saved change is kept. Select a revision to compare it with the current Arrangement.";
/// The footnote of a Song's History (mockup 797).
pub const SONG_FOOTNOTE: &str = "Song History covers its title, attribution and metadata. Each Arrangement keeps its own History.";
/// The chip on the head revision.
pub const CURRENT: &str = "Current";

/// One visible row of the list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Item {
    /// A session row, by its position (newest first).
    Session(usize),
    /// A revision row: its session and its position inside it.
    Revision(usize, usize),
}

/// What the list reads and moves, lent by the surface that shows it.
pub(crate) struct ListParts<'a> {
    /// What the surface calls one stored state: `revision` or `version`.
    pub noun: &'static str,
    pub load: &'a Load,
    pub sessions: &'a [SessionRow],
    pub expanded: &'a mut HashSet<usize>,
    /// The row the arrow keys are on.
    pub active: &'a mut Item,
    /// Set by a key that moved the active row, so it is scrolled into view.
    pub reveal: &'a mut bool,
    pub selected: Option<(usize, usize)>,
    pub focus: &'a FocusHandle,
    pub host: &'a OverlayHost,
}

/// The visible rows in order: every session, and the revisions of each
/// expanded one.
fn items(sessions: &[SessionRow], expanded: &HashSet<usize>) -> Vec<Item> {
    let mut items = Vec::new();
    for (si, session) in sessions.iter().enumerate() {
        items.push(Item::Session(si));
        if expanded.contains(&si) {
            items.extend((0..session.revisions.len()).map(|ri| Item::Revision(si, ri)));
        }
    }
    items
}

/// Where the active row is in `items`: the row itself, else the session it
/// belonged to (it vanished when that session closed), else the first.
fn active_index(active: Item, items: &[Item]) -> usize {
    let session = match active {
        Item::Session(si) | Item::Revision(si, _) => si,
    };
    items
        .iter()
        .position(|item| *item == active)
        .or_else(|| {
            items
                .iter()
                .position(|item| *item == Item::Session(session))
        })
        .unwrap_or(0)
}

/// A surface that lists an entity's History. It says where the rows are and
/// what opening a revision does; the list itself is the same for every entity.
pub(crate) trait HistoryList: Sized + 'static {
    fn parts(&mut self) -> ListParts<'_>;

    /// Opens the comparison of one revision that can be opened.
    fn open_revision(
        &mut self,
        session: usize,
        revision: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// Acts on a row: a session opens or closes, a revision opens its
    /// comparison, and the head (Current) opens nothing.
    fn activate(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let parts = self.parts();
        *parts.active = item;
        parts.focus.focus(window, cx);
        match item {
            Item::Session(si) => {
                if !parts.expanded.remove(&si) {
                    parts.expanded.insert(si);
                }
                cx.notify();
            }
            Item::Revision(si, ri) => {
                let inert = parts
                    .sessions
                    .get(si)
                    .and_then(|session| session.revisions.get(ri))
                    .is_none_or(|row| row.current || row.unreadable);
                if inert {
                    cx.notify();
                    return;
                }
                self.open_revision(si, ri, window, cx);
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let parts = self.parts();
        let items = items(parts.sessions, parts.expanded);
        if items.is_empty() {
            return;
        }
        let at = active_index(*parts.active, &items);
        let item = items[at];
        let mut act = false;
        let handled = match event.keystroke.key.as_str() {
            "down" => {
                *parts.active = items[(at + 1).min(items.len() - 1)];
                true
            }
            "up" => {
                *parts.active = items[at.saturating_sub(1)];
                true
            }
            "home" => {
                *parts.active = items[0];
                true
            }
            "end" => {
                *parts.active = items[items.len() - 1];
                true
            }
            "right" => {
                if let Item::Session(si) = item {
                    parts.expanded.insert(si);
                }
                true
            }
            "left" => {
                match item {
                    Item::Session(si) => {
                        parts.expanded.remove(&si);
                    }
                    Item::Revision(si, _) => {
                        *parts.active = Item::Session(si);
                    }
                }
                true
            }
            "enter" | "space" => {
                act = true;
                true
            }
            _ => false,
        };
        if act {
            self.activate(item, window, cx);
        }
        if handled {
            *self.parts().reveal = true;
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
        }
    }

    /// Draws the list, or its loading line or refusal, over `footnote`.
    fn render_list(
        &mut self,
        footnote: &'static str,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let meta = px(scale.apply(tokens::typography::META.size));
        let gap = px(scale.apply(tokens::spacing::RELATED_TIGHT));
        let ListParts {
            noun,
            load,
            sessions,
            expanded,
            active,
            reveal,
            selected,
            focus,
            host,
        } = self.parts();
        let body: AnyElement = match load {
            Load::Loading => div()
                .debug_selector(|| "history-loading".into())
                .text_size(meta)
                .text_color(rgb(palette.text_muted))
                .child(LOADING)
                .into_any_element(),
            Load::Failed(message) => div()
                .id("history-failed")
                .debug_selector(|| "history-failed".into())
                .role(Role::Alert)
                .aria_label(message.clone())
                .child(message.clone())
                .into_any_element(),
            Load::Ready => {
                let items = items(sessions, expanded);
                let active = active_index(*active, &items);
                let reveal = std::mem::take(reveal);
                let focused = focus.is_focused(window);
                let shown = Shown {
                    noun,
                    sessions,
                    expanded,
                    selected,
                    host,
                };
                let rows: Vec<AnyElement> = items
                    .iter()
                    .enumerate()
                    .map(|(at, item)| {
                        let ring = at == active && focused;
                        row(&shown, *item, ring, at == active && reveal, environment, cx)
                    })
                    .collect();
                div()
                    .id("history-list")
                    .debug_selector(|| "history-list".into())
                    .track_focus(focus)
                    .role(Role::List)
                    .aria_label("History")
                    .on_key_down(cx.listener(|this: &mut Self, event, window, cx| {
                        this.on_key(event, window, cx);
                    }))
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .children(rows)
                    .into_any_element()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .child(body)
            .child(
                div()
                    .text_size(meta)
                    .text_color(rgb(palette.text_muted))
                    .child(footnote),
            )
            .into_any_element()
    }
}

/// What a row is drawn from.
struct Shown<'a> {
    noun: &'static str,
    sessions: &'a [SessionRow],
    expanded: &'a HashSet<usize>,
    selected: Option<(usize, usize)>,
    host: &'a OverlayHost,
}

fn row<V: HistoryList>(
    list: &Shown<'_>,
    item: Item,
    ring: bool,
    reveal: bool,
    environment: UiEnvironment,
    cx: &mut Context<V>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let meta = px(scale.apply(tokens::typography::META.size));
    let gap = px(scale.apply(tokens::spacing::RELATED_TIGHT));
    let glyph = px(scale.apply(tokens::icon::CONTROL_SIZE));
    let selected = |si: usize, ri: usize| list.selected == Some((si, ri));
    let shown = reveal.then(|| {
        let host = list.host.clone();
        gpui::canvas(
            // The canvas sits inside the row's one-pixel border.
            move |bounds: gpui::Bounds<gpui::Pixels>, window, cx| {
                host.reveal(bounds.dilate(px(1.0)), window, cx);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    let base = |id: SharedString, selector: String, name: String| {
        div()
            .id(id)
            .debug_selector(move || selector.clone())
            .role(Role::ListItem)
            .aria_label(name)
            .relative()
            .when(ring, |row| row.aria_active_descendant())
            .flex()
            .items_center()
            .gap(gap)
            .p(gap)
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .cursor_pointer()
            .border_1()
            .border_color(rgb(if ring { palette.focus } else { palette.border }))
    };
    match item {
        Item::Session(si) => {
            let session = &list.sessions[si];
            let open = list.expanded.contains(&si);
            let count = match session.revisions.len() {
                1 => format!("1 {}", list.noun),
                n => format!("{n} {}s", list.noun),
            };
            base(
                format!("history-session-{si}").into(),
                format!("history-session-{si}"),
                format!(
                    "{}, {} {}, {count}",
                    session.what, session.when, session.how
                ),
            )
            .aria_expanded(open)
            .on_click(cx.listener(move |this: &mut V, _, window, cx| {
                this.activate(Item::Session(si), window, cx);
            }))
            .children(shown)
            .child(
                svg()
                    .flex_none()
                    .size(glyph)
                    .text_color(rgb(palette.text_muted))
                    .data(
                        if open {
                            icon::CHEVRON_DOWN
                        } else {
                            icon::CHEVRON_RIGHT
                        }
                        .as_bytes(),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(session.what.clone()),
                    )
                    .child(
                        div()
                            .text_size(meta)
                            .text_color(rgb(palette.text_muted))
                            .child(format!("{} \u{b7} {}", session.when, session.how)),
                    ),
            )
            .child(
                div()
                    .text_size(meta)
                    .text_color(rgb(palette.text_muted))
                    .child(count),
            )
            .into_any_element()
        }
        Item::Revision(si, ri) => {
            let row = &list.sessions[si].revisions[ri];
            let name = if row.current {
                format!("{} {}, current {}", row.at, row.what, list.noun)
            } else {
                format!("{} {}", row.at, row.what)
            };
            base(
                format!("history-revision-{si}-{ri}").into(),
                format!("history-revision-{si}-{ri}"),
                name,
            )
            .ml(px(scale.apply(tokens::spacing::RELATED) * 2.0))
            .aria_selected(selected(si, ri))
            .when(selected(si, ri), |row| row.bg(rgb(palette.selection)))
            .when(row.current || row.unreadable, |element| {
                let why = if row.unreadable {
                    format!("This {} can\u{2019}t be read.", list.noun)
                } else {
                    format!("The current {} opens no comparison.", list.noun)
                };
                element.cursor_default().aria_description(format!(
                    "{}. {why}",
                    ui::primitives::Availability::UNAVAILABLE
                ))
            })
            .on_click(cx.listener(move |this: &mut V, _, window, cx| {
                this.activate(Item::Revision(si, ri), window, cx);
            }))
            .children(shown)
            .child(
                div()
                    .text_size(meta)
                    .text_color(rgb(palette.text_muted))
                    .child(row.at.clone()),
            )
            .child(div().flex_1().min_w_0().child(row.what.clone()))
            .child(if row.current {
                div()
                    .debug_selector(|| "history-current".into())
                    .px(gap)
                    .rounded(px(scale.apply(tokens::radius::CONTROL)))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .text_size(meta)
                    .child(CURRENT)
                    .into_any_element()
            } else if row.unreadable {
                div().flex_none().size(glyph).into_any_element()
            } else {
                svg()
                    .flex_none()
                    .size(glyph)
                    .text_color(rgb(palette.text_muted))
                    .data(icon::CHEVRON_RIGHT.as_bytes())
                    .into_any_element()
            })
            .into_any_element()
        }
    }
}
