//! A comparison said in lines. The list is one Tab stop: Up, Down, Home and
//! End walk the lines and scroll to them.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, Role, Window, div, prelude::*, px, rgb, rgba,
};
use ui::{environment::UiEnvironment, overlay::OverlayHost, tokens};

pub(crate) struct Lines {
    /// Names each line for tests: `{name}-{position}`.
    name: &'static str,
    lines: Rc<[String]>,
    active: usize,
    /// Set by a key, so the active line is scrolled into view.
    reveal: bool,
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
        self.active = match event.keystroke.key.as_str() {
            "down" => (self.active + 1).min(last),
            "up" => self.active.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        self.reveal = true;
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
                let scroll = (reveal && at == self.active).then(|| {
                    let host = self.host.clone();
                    gpui::canvas(
                        move |bounds, window, cx| host.reveal(bounds, window, cx),
                        |_, _, _, _| {},
                    )
                    .absolute()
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
