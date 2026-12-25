//! The open search under a picker's control: a field, its rows and **Done**.
//!
//! The Arrangement details form and the Mass template dialog draw the same one.
//! What is searched, and what choosing does, stay with the caller.

use std::rc::Rc;

use gpui::{
    App, Bounds, Div, ParentElement, Pixels, Styled, Window, canvas, div, prelude::*, px, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::OverlayHost,
    primitives::{
        button::Button,
        field::{Field, FieldState},
        list::ListRow,
    },
    tokens,
};

/// What taking the row at an index does.
pub(crate) type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Scrolls the surface holding the box to show a rectangle of it.
pub(crate) type Reveal = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App)>;

/// A [`Reveal`] for a box on the surface `host` has open.
pub(crate) fn in_surface(host: OverlayHost) -> Reveal {
    Box::new(move |bounds, window, cx| host.reveal(bounds, window, cx))
}

/// What the search shows now.
pub(crate) struct SearchBox<'a> {
    /// The selector of the whole box.
    pub selector: &'static str,
    /// What the selectors of its rows, list and buttons start with.
    pub prefix: &'static str,
    /// The element ids of the rows and of **Done**.
    pub row_id: &'static str,
    pub done_id: &'static str,
    pub field_id: &'static str,
    pub name: &'static str,
    pub placeholder: &'static str,
    pub field: &'a FieldState,
    /// Each row's title and detail.
    pub rows: Vec<(String, Option<String>)>,
    /// The row Enter takes.
    pub active: usize,
    /// Scrolls the surface holding the box to show the active row; given
    /// only for the frame after the keyboard moved it.
    pub reveal: Option<Reveal>,
    /// What to say when there is no row.
    pub none: Option<String>,
    pub foot: &'static str,
}

pub(crate) fn search_box(
    spec: SearchBox<'_>,
    environment: UiEnvironment,
    choose: Choose,
    done: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let SearchBox {
        selector,
        prefix,
        row_id,
        done_id,
        field_id,
        name,
        placeholder,
        field,
        rows,
        active,
        mut reveal,
        none,
        foot,
    } = spec;
    let empty = rows.is_empty();
    let items = rows
        .into_iter()
        .enumerate()
        .map(|(at, (title, detail))| {
            let choose = choose.clone();
            let mut row = ListRow::new((row_id, at), title, environment)
                .selected(at == active)
                .on_surface(palette.surface)
                .on_activate(move |window, cx| choose(at, window, cx));
            if let Some(detail) = detail {
                row = row.detail(detail);
            }
            let reveal = (at == active).then(|| reveal.take()).flatten();
            let follow = reveal.map(|reveal| {
                canvas(
                    move |bounds, window, cx| reveal(bounds, window, cx),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            });
            div()
                .debug_selector(move || format!("{prefix}-row-{at}"))
                .relative()
                .w_full()
                .child(row)
                .children(follow)
        })
        .collect::<Vec<_>>();
    let meta = move |text: String| {
        div()
            .text_size(px(scale.apply(tokens::typography::META.size)))
            .text_color(rgb(palette.text_muted))
            .child(text)
    };
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .w_full()
        .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
        .rounded(px(scale.apply(tokens::radius::CONTROL)))
        .border(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border))
        .child(
            div()
                .debug_selector(move || format!("{selector}-search"))
                .child(
                    Field::new(field_id, name, field, environment)
                        .placeholder(placeholder)
                        .label_hidden()
                        .on_surface(palette.surface),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("{prefix}-list"))
                .flex()
                .flex_col()
                .w_full()
                .children(items)
                .when_some(none.filter(|_| empty), |list, none| {
                    list.child(
                        div()
                            .debug_selector(move || format!("{prefix}-none"))
                            .child(meta(none)),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(div().min_w_0().child(meta(foot.to_owned())))
                .child(
                    Button::new(done_id, "Done", environment)
                        .quiet()
                        .on_surface(palette.surface)
                        .on_activate(done),
                ),
        )
}
