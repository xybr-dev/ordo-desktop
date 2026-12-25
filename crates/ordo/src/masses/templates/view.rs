//! How the page is drawn: the filter bar and the rows.

use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, KeyDownEvent, ParentElement, Role,
    SharedString, Styled, Window, canvas, div, prelude::*, px, rgb, svg,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::Button,
        focus_visible,
        record::Chip,
        selection::{Choice, Menu, Select, SelectionState},
    },
    tokens,
};

use super::{Row, RowAction, TemplateLibrary, cards, store::TemplatesState};
use crate::themes::library::view::reveal;

/// The widest the page's column gets, as on Masses → Upcoming.
const COLUMN: f32 = 1180.0;
/// How much of an archived row shows through.
const ARCHIVED_OPACITY: f32 = 0.6;

pub(super) fn render(
    library: &mut TemplateLibrary,
    environment: UiEnvironment,
    gutter: f32,
    window: &mut Window,
    cx: &mut Context<TemplateLibrary>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let gap = scale.apply(tokens::spacing::RELATED);
    let state = library.store.read(cx).state().clone();
    let content: Vec<AnyElement> = match state {
        TemplatesState::Loading => vec![
            note(
                "templates-loading",
                "Loading templates\u{2026}",
                environment,
            )
            .into_any_element(),
        ],
        TemplatesState::Unavailable(message) => {
            let store = library.store.clone();
            let retry = store.read(cx).can_retry(cx).then(|| {
                Button::new("templates-retry", "Try again", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
            });
            vec![
                note("templates-unavailable", message, environment)
                    .children(retry)
                    .into_any_element(),
            ]
        }
        TemplatesState::Ready => ready(library, environment, window, cx),
    };
    let column = div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .w_full()
        .max_w(px(scale.apply(COLUMN)))
        .children(content);
    let scroll = library.scroll.clone();
    div()
        .debug_selector(|| "templates-page".into())
        .size_full()
        .relative()
        .bg(rgb(palette.background))
        .child(
            scroll
                .bounded(div().id("templates-scroll"))
                .size_full()
                .p(px(gutter))
                .child(column),
        )
        .children(scroll.indicator("templates", 0.0, window, cx, environment))
        .into_any_element()
}

fn ready(
    library: &mut TemplateLibrary,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<TemplateLibrary>,
) -> Vec<AnyElement> {
    let scale = environment.preferences().scale;
    let palette = tokens::palette(environment.appearance());
    let list = library.store.read(cx).list();
    if list.templates.is_empty() && list.damaged.is_empty() {
        let create =
            library.new_button("templates-empty-button", "Create template", environment, cx);
        let empty = note("templates-empty", "No templates yet", environment)
            .child(
                div()
                    .text_size(px(scale.apply(tokens::typography::META.size)))
                    .text_color(rgb(palette.text_muted))
                    .child(
                        "A Mass template holds the Mass sections, recurring responses and \
                         Song and Reading slots a new Mass plan starts with, for one \
                         language. Mass plans can still be made without one.",
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "templates-empty-create".into())
                    .child(create),
            );
        return vec![empty.into_any_element()];
    }
    let archived = cards::archived_count(list);
    let languages = cards::languages_in_use(list);
    let tools = tools(library, &languages, archived, environment, window, cx);
    let rows = library.rows(cx);
    let body = if rows.is_empty() && library.language.is_some() {
        note(
            "templates-none-in-language",
            "No templates in this language",
            environment,
        )
        .into_any_element()
    } else if rows.is_empty() {
        // Nothing shows only because every template is archived.
        note(
            "templates-all-archived",
            "All templates are archived",
            environment,
        )
        .into_any_element()
    } else {
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .map(|model| row(library, model, environment, window, cx))
            .collect();
        div()
            .id("templates-list")
            .role(Role::List)
            .aria_label("Mass templates")
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .children(rows)
            .into_any_element()
    };
    vec![tools.into_any_element(), body]
}

/// The language filter and **Show archived**.
fn tools(
    library: &mut TemplateLibrary,
    languages: &[&'static str],
    archived: usize,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<TemplateLibrary>,
) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let choices: Vec<Choice> = std::iter::once("All languages")
        .chain(languages.iter().copied())
        .map(Choice::new)
        .collect();
    let filter: SelectionState = library.filter.clone();
    filter.set_choices(choices, window, cx);
    let at = library
        .language
        .and_then(|language| languages.iter().position(|name| *name == language));
    if at.is_none() {
        library.language = None;
    }
    let at = at.map_or(0, |at| at + 1);
    if filter.selected(cx) != Some(at) {
        filter.select(at, cx);
    }
    let weak = cx.weak_entity();
    let names = languages.to_vec();
    let select = Select::new("templates-language", "Language", &filter, environment)
        .on_surface(palette.background)
        .on_select(move |chosen, _, cx| {
            let language = chosen
                .and_then(|at| at.checked_sub(1))
                .and_then(|at| names.get(at).copied());
            let _ = weak.update(cx, |library, cx| library.set_language(language, cx));
        });
    library.show_archived &= archived > 0;
    let show = library.show_archived;
    let toggle = (archived > 0).then(|| {
        let weak = cx.weak_entity();
        div()
            .debug_selector(|| "templates-show-archived".into())
            .child(
                Button::new(
                    "templates-show-archived-button",
                    format!("Show archived ({archived})"),
                    environment,
                )
                .name("Show archived")
                .current(show)
                .icon(icon::CHECK)
                .icon_hidden(!show)
                .on_surface(palette.background)
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.set_show_archived(!show, cx));
                }),
            )
    });
    div()
        .debug_selector(|| "templates-tools".into())
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(scale.apply(tokens::spacing::GROUP)))
        .child(
            div()
                .debug_selector(|| "templates-language".into())
                .child(select),
        )
        .children(toggle)
}

/// A short state block standing where the rows would be.
fn note(selector: &'static str, title: impl Into<SharedString>, environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .items_start()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.into()))
}

fn row(
    library: &mut TemplateLibrary,
    model: Row,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<TemplateLibrary>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let id = model.id;
    let key = id.entity().to_string();
    let focus = library.row_focus(id, cx);
    let inset = px(scale.apply(tokens::spacing::RELATED));
    let tight = px(scale.apply(tokens::spacing::RELATED_TIGHT));
    let chips = |labels: Vec<SharedString>| {
        labels
            .into_iter()
            .map(|label| Chip::new(label, environment))
            .collect::<Vec<_>>()
    };
    let roles = model
        .fallback
        .clone()
        .map(SharedString::from)
        .into_iter()
        .chain(model.archived.then(|| "Archived".into()))
        .collect();
    let applies = model.applies.iter().map(|label| (*label).into()).collect();
    let about = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(tight)
        .when(model.archived, |about| about.opacity(ARCHIVED_OPACITY))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(inset)
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(model.name.clone()),
                )
                .children(chips(roles)),
        )
        .child(
            div()
                .w_full()
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(palette.text_muted))
                .child(model.detail.clone()),
        )
        .child(div().flex().flex_wrap().gap(tight).children(chips(applies)));
    let marker = focus.clone();
    let revealed = library.revealed.clone();
    let scroll = library.scroll.handle().clone();
    // Keyboard focus may land on a row below the fold.
    let follow = canvas(
        move |bounds, window, _| {
            if marker.is_focused(window) && revealed.get() != Some(id) {
                revealed.set(Some(id));
                reveal(scroll.clone(), bounds, window);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full();
    let selector = format!("template-row-{}", model.name);
    let row = div()
        .id(SharedString::from(format!("template-row-{key}")))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(model.accessible_name())
        .track_focus(&focus)
        .relative()
        .w_full()
        .flex()
        .items_start()
        .gap(inset)
        .p(inset)
        .rounded(px(scale.apply(tokens::radius::CONTROL)))
        .border(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .child(follow)
        .child(
            svg()
                .flex_none()
                .size(px(scale.apply(tokens::density::DEFAULT_CONTROL / 2.0)))
                .data(icon::FILE_TEXT.as_bytes())
                .text_color(rgb(palette.text_muted)),
        )
        .child(about)
        .children(edit_button(&model, environment, cx))
        .child(menu(&model, &key, environment, window, cx))
        .on_key_down({
            let (weak, focus) = (cx.weak_entity(), focus.clone());
            let editable = editable(&model);
            move |event: &KeyDownEvent, window, cx| {
                // The row's own Enter, not one of a control inside it.
                if editable && event.keystroke.key == "enter" && focus.is_focused(window) {
                    cx.stop_propagation();
                    window.prevent_default();
                    let _ = weak.update(cx, |library, cx| library.edit(id, cx));
                }
            }
        });
    focus_visible(row, environment, palette.background).into_any_element()
}

fn editable(model: &Row) -> bool {
    let mut menu = model.menu.iter();
    menu.any(|(action, _, availability)| *action == RowAction::Edit && availability.is_available())
}

/// **Edit**, on a row that can be edited.
fn edit_button(
    model: &Row,
    environment: UiEnvironment,
    cx: &mut Context<TemplateLibrary>,
) -> Option<gpui::Div> {
    let (id, name) = (model.id, model.name.clone());
    let weak = cx.weak_entity();
    editable(model).then(|| {
        let button = Button::new(
            SharedString::from(format!("template-edit-{}", id.entity())),
            "Edit",
            environment,
        )
        .name(format!("Edit {name}"))
        .on_surface(tokens::palette(environment.appearance()).surface)
        .on_activate(move |_, cx| {
            let _ = weak.update(cx, |library, cx| library.edit(id, cx));
        });
        div()
            .debug_selector(move || format!("template-edit-{name}"))
            .child(button)
    })
}

/// The row's `…` menu.
fn menu(
    model: &Row,
    key: &str,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<TemplateLibrary>,
) -> AnyElement {
    let choices: Vec<Choice> = model
        .menu
        .iter()
        .map(|(_, label, availability)| {
            Choice::new(label.clone()).availability(availability.clone())
        })
        .collect();
    let id = SharedString::from(format!("template-menu-{key}"));
    let state = SelectionState::keyed(id.clone(), choices.clone(), None, window, cx);
    state.set_choices(choices, window, cx);
    let actions: Vec<RowAction> = model.menu.iter().map(|(action, ..)| *action).collect();
    let template = model.id;
    let weak = cx.weak_entity();
    Menu::new(
        id,
        format!("More actions for {}", model.name),
        &state,
        environment,
    )
    .icon(icon::ELLIPSIS)
    .on_surface(tokens::palette(environment.appearance()).surface)
    .on_select(move |chosen, window, cx| {
        if let Some(action) = chosen.and_then(|at| actions.get(at).copied()) {
            let _ = weak.update(cx, |library, cx| {
                library.act_on(template, action, window, cx);
            });
        }
    })
    .into_any_element()
}
