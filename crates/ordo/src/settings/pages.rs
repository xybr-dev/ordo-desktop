//! The list of Settings pages on the left (Decision 280).

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FocusHandle, IntoElement, KeyDownEvent, ParentElement, Styled,
    Window, div, prelude::*, px, rgb,
};
use ui::{environment::UiEnvironment, primitives::list::ListRow, tokens};

/// A Settings page. Only pages that hold something are listed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Page {
    /// The parish name and the defaults a new Mass copies.
    #[default]
    Parish,
    /// Interface scale and appearance on this computer.
    Interface,
}

/// One row of the list: a page, or the link to the Diagnostics destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Row {
    /// Shows a page beside the list.
    Page(Page),
    /// Leaves Settings for Diagnostics.
    Diagnostics,
}

const ROWS: [(Row, &str); 3] = [
    (Row::Page(Page::Parish), "Parish"),
    (Row::Page(Page::Interface), "Interface"),
    (Row::Diagnostics, "Diagnostics"),
];

/// What choosing a row does, run by the view that owns the window.
pub type Choose = Rc<dyn Fn(Row, &mut Window, &mut App)>;

/// The page showing, and the focus of each row.
pub struct Pages {
    /// The page beside the list.
    pub page: Page,
    rows: [FocusHandle; ROWS.len()],
}

impl Pages {
    /// The list on its first page.
    pub fn new<T>(cx: &mut Context<T>) -> Self {
        Self {
            page: Page::default(),
            rows: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    /// Up, Down, Home and End walk the rows. Reaching a page shows it;
    /// Diagnostics waits to be activated, because it leaves Settings.
    pub fn render(&self, environment: UiEnvironment, choose: Choose) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let rows = ROWS.iter().enumerate().map(|(at, (row, title))| {
            let (row, choose) = (*row, choose.clone());
            let list_row = ListRow::new(("settings-page", at), *title, environment)
                .selected(row == Row::Page(self.page))
                .on_surface(palette.background)
                .track_focus(&self.rows[at])
                .on_activate(move |window, cx| choose(row, window, cx));
            div()
                .when(row == Row::Diagnostics, |link| {
                    link.mt(px(scale.apply(tokens::spacing::GROUP)))
                        .border_t(px(tokens::border::SEPARATOR))
                        .border_color(rgb(palette.border))
                })
                .child(list_row)
        });
        let rows: Vec<_> = rows.collect();
        let handles = self.rows.clone();
        div()
            .id("settings-pages")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let Some(at) = handles.iter().position(|row| row.is_focused(window)) else {
                    return;
                };
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let to = match event.keystroke.key.as_str() {
                    "up" => at.saturating_sub(1),
                    "down" => (at + 1).min(ROWS.len() - 1),
                    "home" => 0,
                    "end" => ROWS.len() - 1,
                    _ => return,
                };
                cx.stop_propagation();
                window.prevent_default();
                window.focus(&handles[to], cx);
                if let (row @ Row::Page(_), _) = ROWS[to] {
                    choose(row, window, cx);
                }
            })
            .children(rows)
            .into_any_element()
    }
}
