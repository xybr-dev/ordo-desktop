//! How the page is drawn: the two sections and their cards.

use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, IntoElement, ParentElement, Role,
    ScrollHandle, SharedString, Styled, Window, canvas, div, prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::Button,
        focus_visible,
        record::Chip,
        selection::{Choice, Menu, SelectionState},
    },
    tokens,
};

use super::{Card, CardAction, ThemeLibrary, cards::Status, store::ThemesState};
use crate::canonical_views::live_viewport;

/// The narrowest a card gets before a row holds one fewer (mockup).
const CARD_MINIMUM: f32 = 300.0;
/// The widest the page's column gets (mockup).
const COLUMN: f32 = 1180.0;
/// How much of an archived card's picture shows through.
const ARCHIVED_OPACITY: f32 = 0.6;

/// The width of each card: as many columns as fit, sharing the column.
fn card_width(available: f32, minimum: f32, gap: f32) -> f32 {
    let columns = ((available + gap) / (minimum + gap)).floor().max(1.0);
    ((available - (columns - 1.0) * gap) / columns).floor()
}

pub(super) fn render(
    library: &mut ThemeLibrary,
    environment: UiEnvironment,
    gutter: f32,
    window: &mut Window,
    cx: &mut Context<ThemeLibrary>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let gap = scale.apply(tokens::spacing::RELATED + tokens::spacing::UNIT);
    let viewport = window.viewport_size().width.to_f64() as f32;
    let rail = if crate::shell::rail::collapsed(viewport, scale) {
        crate::shell::rail::collapsed_width(scale)
    } else {
        scale.apply(crate::shell::rail::EXPANDED_WIDTH) + tokens::border::SEPARATOR
    };
    let available = (viewport - rail - 2.0 * gutter).min(scale.apply(COLUMN));
    let width = card_width(available, scale.apply(CARD_MINIMUM), gap);

    let system = library.system_card(cx);
    let system = card(library, system, width, environment, window, cx);
    let state = library.store.read(cx).state().clone();
    let parish = match state {
        ThemesState::Loading => note("themes-loading", "Loading Themes\u{2026}", environment),
        ThemesState::Unavailable(message) => {
            let store = library.store.clone();
            let retry = store.read(cx).can_retry(cx).then(|| {
                Button::new("themes-retry", "Try again", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
            });
            note("themes-unavailable", message, environment).children(retry)
        }
        ThemesState::Ready => {
            let parish = library.parish_cards(cx);
            if parish.is_empty() && library.archived_count(cx) > 0 {
                // Nothing shows only because every parish Theme is archived.
                let create = library.create_button("themes-empty-button", true, environment, cx);
                let weak = cx.weak_entity();
                let show = Button::new("themes-empty-show-button", "Show archived", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| {
                        let _ = weak.update(cx, |library, cx| library.set_show_archived(true, cx));
                    });
                note(
                    "themes-all-archived",
                    "All parish themes are archived",
                    environment,
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(scale.apply(tokens::spacing::RELATED)))
                        .child(
                            div()
                                .debug_selector(|| "themes-empty-show-archived".into())
                                .child(show),
                        )
                        .child(
                            div()
                                .debug_selector(|| "themes-empty-create".into())
                                .child(create),
                        ),
                )
            } else if parish.is_empty() {
                let create = library.create_button("themes-empty-button", true, environment, cx);
                note("themes-empty", "No parish themes yet", environment)
                    .child(
                        div()
                            .text_size(px(scale.apply(tokens::typography::META.size)))
                            .text_color(rgb(palette.text_muted))
                            .child(
                                "Masses use Ordo Black until you make your own. A new Theme \
                                 starts as a copy of it, so it\u{2019}s always complete.",
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "themes-empty-create".into())
                            .child(create),
                    )
            } else {
                let cards = parish
                    .into_iter()
                    .map(|model| card(library, model, width, environment, window, cx))
                    .collect::<Vec<_>>();
                grid("themes-parish", "Parish Themes", gap, cards)
            }
        }
    };
    let section = |title: &'static str| {
        div()
            .text_size(px(scale.apply(tokens::typography::HEADING.size)))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    };
    let column = div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .w(px(available))
        .child(section("System Theme"))
        .child(grid("themes-system", "System Theme", gap, vec![system]))
        .child(section("Parish Themes"))
        .child(parish);
    let scroll = library.scroll.clone();
    div()
        .debug_selector(|| "themes-library".into())
        .size_full()
        .relative()
        .bg(rgb(palette.background))
        .child(
            scroll
                .bounded(div().id("themes-scroll"))
                .size_full()
                .p(px(gutter))
                .child(column),
        )
        .children(scroll.indicator("themes", 0.0, window, cx, environment))
        .into_any_element()
}

fn grid(id: &'static str, name: &'static str, gap: f32, cards: Vec<AnyElement>) -> Div {
    div().child(
        div()
            .id(id)
            .role(Role::List)
            .aria_label(name)
            .flex()
            .flex_wrap()
            .items_start()
            .gap(px(gap))
            .children(cards),
    )
}

/// A short state block standing where the parish cards would be.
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

/// Scrolls the page the least that shows `part`.
pub(crate) fn reveal(scroll: ScrollHandle, part: gpui::Bounds<gpui::Pixels>, window: &mut Window) {
    let view = scroll.bounds();
    let shift = if part.top() < view.top() {
        view.top() - part.top()
    } else if part.bottom() > view.bottom() {
        view.bottom() - part.bottom()
    } else {
        return;
    };
    let mut offset = scroll.offset();
    offset.y += shift;
    scroll.set_offset(offset);
    window.refresh();
}

fn card(
    library: &mut ThemeLibrary,
    model: Card,
    width: f32,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<ThemeLibrary>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let id = model.id;
    let key = id.map_or_else(|| "ordo-black".to_owned(), |id| id.entity().to_string());
    let focus: FocusHandle = library.card_focus(id, cx);
    let inset = scale.apply(tokens::spacing::RELATED);
    let border = tokens::border::SEPARATOR;
    let picture_width = width - 2.0 * (inset + border);
    let selected = library.selected == Some(id);
    let specimen = library.store.read(cx).specimen(id);
    let redrawing = library.store.read(cx).redrawing(id);
    let picture = if model.damaged {
        div()
            .w(px(picture_width))
            .h(px(picture_width * 9.0 / 16.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(scale.apply(tokens::radius::SLIDE_VIEWPORT)))
            .bg(rgb(palette.surface_secondary))
            .child("This Theme can\u{2019}t be read")
            .into_any_element()
    } else if specimen.frame.is_some() {
        live_viewport(specimen.frame, None, picture_width, None, environment)
    } else {
        div()
            .w(px(picture_width))
            .h(px(picture_width * 9.0 / 16.0))
            .rounded(px(scale.apply(tokens::radius::SLIDE_VIEWPORT)))
            .bg(rgb(palette.surface_secondary))
            .into_any_element()
    };
    // The picture from before the save stays up, so it says it is old.
    let picture = if redrawing {
        let note = div()
            .absolute()
            .right(px(inset))
            .bottom(px(inset))
            .child(Chip::new("Updating picture", environment));
        div()
            .relative()
            .child(picture)
            .child(note)
            .into_any_element()
    } else {
        picture
    };
    let chips = model.statuses.iter().map(|status| {
        let chip = Chip::new(status.label(), environment);
        if *status == Status::Degraded {
            chip.icon(icon::TRIANGLE_ALERT)
        } else {
            chip
        }
    });
    let about = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .child(
            div()
                .w_full()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(model.name.clone()),
        )
        .children(model.usage.clone().map(|usage| {
            div()
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(palette.text_muted))
                .child(usage)
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                .children(chips),
        );
    let restore = model.restore.then(|| {
        let weak = cx.weak_entity();
        Button::new(
            SharedString::from(format!("theme-restore-{key}")),
            "Restore",
            environment,
        )
        .name(format!("Restore {}", model.name))
        .on_surface(palette.surface)
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |library, cx| {
                library.act_on(id, CardAction::Restore, window, cx);
            });
        })
    });
    let open = model.open.map(|label| {
        let weak = cx.weak_entity();
        let selector = format!("theme-open-{}", model.name);
        let button = Button::new(
            SharedString::from(format!("theme-open-{key}")),
            label,
            environment,
        )
        .name(format!("{label} {}", model.name))
        .on_surface(palette.surface)
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |library, cx| {
                library.act_on(id, CardAction::Edit, window, cx);
            });
        });
        div().debug_selector(move || selector).child(button)
    });
    let menu = (!model.menu.is_empty()).then(|| menu(&model, &key, environment, window, cx));
    let marker = focus.clone();
    let revealed = library.revealed.clone();
    let scroll = library.scroll.handle().clone();
    // Keyboard focus may land on a card below the fold.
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
    .top_0()
    .left_0()
    .size_full();
    let weak = cx.weak_entity();
    let selector = format!("theme-card-{}", model.name);
    let card = div()
        .id(SharedString::from(format!("theme-card-{key}")))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(model.accessible_name())
        .aria_selected(selected)
        .track_focus(&focus)
        .on_click(move |_, _, cx| {
            let _ = weak.update(cx, |library, cx| {
                library.selected = Some(id);
                cx.notify();
            });
        })
        .relative()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .rounded(px(scale.apply(tokens::radius::CONTROL)))
        .border(px(border))
        .border_color(rgb(if selected {
            palette.text
        } else {
            palette.border
        }))
        .bg(rgb(palette.surface))
        .child(follow)
        .child(
            div()
                .p(px(inset))
                .when(model.restore, |picture| picture.opacity(ARCHIVED_OPACITY))
                .child(picture),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(inset))
                .px(px(inset))
                .pb(px(inset))
                .child(about)
                .children(open)
                .children(restore)
                .children(menu),
        );
    focus_visible(card, environment, palette.background).into_any_element()
}

/// The card's `…` menu.
fn menu(
    model: &Card,
    key: &str,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<ThemeLibrary>,
) -> AnyElement {
    let choices: Vec<Choice> = model
        .menu
        .iter()
        .map(|(action, availability)| {
            Choice::new(action.label()).availability(availability.clone())
        })
        .collect();
    let id = SharedString::from(format!("theme-menu-{key}"));
    let state = SelectionState::keyed(id.clone(), choices.clone(), None, window, cx);
    state.set_choices(choices, window, cx);
    let actions: Vec<CardAction> = model.menu.iter().map(|(action, _)| *action).collect();
    let theme = model.id;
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
                library.act_on(theme, action, window, cx);
            });
        }
    })
    .into_any_element()
}
