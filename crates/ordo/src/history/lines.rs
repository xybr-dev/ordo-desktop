//! A comparison said in lines. The list is one Tab stop: Up, Down, Home and
//! End walk the lines and scroll to them. Up and Down page through a line
//! taller than the surface before they leave it.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, Bounds, Context, FocusHandle, KeyDownEvent, Pixels, Role, Window, div, prelude::*,
    px, rgb, rgba,
};
use ui::{environment::UiEnvironment, overlay::OverlayHost, tokens};

pub(crate) struct Lines {
    /// Names each line for tests: `{name}-{position}`.
    name: &'static str,
    lines: Rc<[String]>,
    active: usize,
    /// Set by a key, so the active line is scrolled into view.
    reveal: bool,
    /// The last key came to the active line from below it.
    from_below: bool,
    /// Where the active line was last drawn.
    shown: Rc<Cell<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    host: OverlayHost,
}

impl Lines {
    pub(crate) fn new(
        name: &'static str,
        lines: Vec<String>,
        host: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            name,
            lines: lines.into(),
            active: 0,
            reveal: false,
            from_below: false,
            shown: Rc::default(),
            focus: cx.focus_handle().tab_stop(true),
            host,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let last = self.lines.len().saturating_sub(1);
        let key = event.keystroke.key.as_str();
        let to = match key {
            "down" => (self.active + 1).min(last),
            "up" => self.active.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        let paged = matches!(key, "up" | "down")
            && self
                .shown
                .get()
                .is_some_and(|part| self.host.page(part, key == "up", window, cx));
        if !paged {
            self.active = to;
            self.from_below = matches!(key, "up" | "end");
            self.shown.set(None);
            self.reveal = true;
        }
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    pub(crate) fn render(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let focused = self.focus.is_focused(window);
        let reveal = std::mem::take(&mut self.reveal);
        let rows: Vec<AnyElement> = self
            .lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let name = self.name;
                let ring = focused && at == self.active;
                let from_below = self.from_below;
                let scroll = (at == self.active).then(|| {
                    let (host, shown) = (self.host.clone(), self.shown.clone());
                    gpui::canvas(
                        move |bounds, window, cx| {
                            shown.set(Some(bounds));
                            if reveal {
                                host.reveal_line(bounds, from_below, window, cx);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                });
                div()
                    .id((name, at))
                    .debug_selector(move || format!("{name}-{at}"))
                    .role(Role::ListItem)
                    .aria_label(line.clone())
                    .relative()
                    .when(ring, |row| row.aria_active_descendant())
                    .p(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                    .border_1()
                    .border_color(if ring { rgb(palette.focus) } else { rgba(0) })
                    .children(scroll)
                    .child(line.clone())
                    .into_any_element()
            })
            .collect();
        div()
            .id(self.name)
            .track_focus(&self.focus)
            .role(Role::List)
            .aria_label("What differs")
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }
}
