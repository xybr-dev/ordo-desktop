//! How the lists are drawn: the filter bar, the groups and their rows.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Div, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Role, SharedString, Stateful, Styled, Window, canvas, div, prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::Button,
        field::Field,
        focus_visible,
        record::{Chip, Marker, Status, StatusTone},
        selection::{Choice, Menu, Select, SelectionState},
    },
    tokens,
};

use super::{
    MassesIndex,
    model::{self, Group, Key, MenuEntry, NO_CHOIR, PlanRow, RowAction, Tab},
    store::State,
};
use crate::themes::library::view::reveal;

/// The widest the column gets, as the `masses-index` mockup draws it.
const COLUMN: f32 = 1180.0;
/// Plan rows start under the Celebration's title, past its chevron and swatch.
const ROW_INSET: f32 = 48.0;
/// The mockup's row height, so a row with a chip is no taller than one without.
const ROW_HEIGHT: f32 = 44.0;
/// The liturgical color swatch beside a Celebration's title.
const SWATCH: (f32, f32) = (12.0, 28.0);

/// Switches Masses to its Templates tab.
pub(crate) type OpenTemplates = Rc<dyn Fn(&mut Window, &mut App)>;

/// The values every part of the page draws with.
#[derive(Clone, Copy)]
struct Look {
    environment: UiEnvironment,
    palette: tokens::Palette,
}

impl Look {
    fn size(&self, value: f32) -> gpui::Pixels {
        px(self.environment.preferences().scale.apply(value))
    }

    fn gap(&self) -> gpui::Pixels {
        self.size(tokens::spacing::RELATED)
    }

    fn inset(&self) -> gpui::Pixels {
        self.size(tokens::spacing::RELATED + tokens::spacing::UNIT)
    }

    fn muted(&self) -> Div {
        div()
            .text_color(rgb(self.palette.text_muted))
            .text_size(self.size(tokens::typography::META.size))
    }
}

pub(super) fn render(
    index: &mut MassesIndex,
    tab: Tab,
    open_templates: OpenTemplates,
    environment: UiEnvironment,
    gutter: f32,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> AnyElement {
    let look = Look {
        environment,
        palette: tokens::palette(environment.appearance()),
    };
    let state = index.store.read(cx).state().clone();
    let mut bar = None;
    let content: Vec<AnyElement> = match state {
        State::Loading => {
            vec![note("masses-loading", "Loading Masses\u{2026}", look).into_any_element()]
        }
        State::Unavailable(message) => {
            let store = index.store.clone();
            let retry = store.read(cx).can_retry(cx).then(|| {
                Button::new("masses-retry", "Try again", environment)
                    .on_surface(look.palette.background)
                    .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
            });
            let note = note("masses-unavailable", message, look).children(retry);
            vec![note.into_any_element()]
        }
        State::Ready if index.today.is_none() => vec![
            note(
                "masses-no-date",
                "This computer\u{2019}s date can\u{2019}t be read.",
                look,
            )
            .into_any_element(),
        ],
        State::Ready if model::is_empty(index.store.read(cx).records()) => {
            index.order.clear();
            index.settle_focus(&[], window, cx);
            vec![nothing_planned(open_templates, look).into_any_element()]
        }
        State::Ready => {
            bar = Some(filters(index, tab, gutter, look, window, cx));
            ready(index, tab, look, window, cx)
        }
    };
    let column = div()
        .flex()
        .flex_col()
        .gap(look.inset())
        .w_full()
        .max_w(look.size(COLUMN))
        .p(px(gutter))
        .children(content);
    let scroll = index.scroll.clone();
    div()
        .debug_selector(|| "masses-index".into())
        .track_focus(&index.page_focus)
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(look.palette.background))
        .children(bar)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    scroll
                        .bounded(div().id("masses-scroll"))
                        .size_full()
                        .child(column),
                )
                .children(scroll.indicator("masses-scroll", 0.0, window, cx, environment)),
        )
        .into_any_element()
}

/// A short state block standing where the groups would be.
fn note(selector: &'static str, title: impl Into<SharedString>, look: Look) -> Div {
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .items_start()
        .gap(look.gap())
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.into()))
}

fn nothing_planned(open_templates: OpenTemplates, look: Look) -> Div {
    let templates = Button::new("masses-templates", "Open Templates", look.environment)
        .on_surface(look.palette.background)
        .on_activate(move |window, cx| open_templates(window, cx));
    note("masses-nothing", "Nothing is planned yet", look)
        .child(look.muted().child(
            "A Mass template holds what a new Mass plan starts with. You can prepare \
             templates before the first Celebration.",
        ))
        .child(templates)
}

fn ready(
    index: &mut MassesIndex,
    tab: Tab,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Vec<AnyElement> {
    let groups = index.groups(tab, cx);
    index.order = index.visible(tab, &groups);
    index.settle_focus(&groups, window, cx);
    let mut content = Vec::new();
    if tab == Tab::Archive && !groups.is_empty() {
        let intro = "Archived Masses are hidden from Upcoming and History. Restore brings one \
                     back; deleting is permanent and only possible here.";
        content.push(look.muted().child(intro).into_any_element());
    }
    if groups.is_empty() {
        let filtered = index.filters(tab, cx).is_set();
        let empty = if filtered {
            note(
                "masses-no-match",
                "No Celebrations match the search and filters.",
                look,
            )
        } else {
            match tab {
                Tab::Upcoming => note("masses-none", "No upcoming Celebrations", look),
                Tab::History => note("masses-none", "No past Celebrations", look),
                Tab::Archive => note("masses-none", "Nothing archived", look).child(
                    look.muted()
                        .child("Archive a Celebration or a Mass from its \u{2026} menu."),
                ),
            }
        };
        content.push(empty.into_any_element());
        return content;
    }
    let label = match tab {
        Tab::Upcoming => "Upcoming Celebrations",
        Tab::History => "Past Celebrations",
        Tab::Archive => "Archived Celebrations and Masses",
    };
    let drawn: Vec<AnyElement> = groups
        .into_iter()
        .map(|group| drawn_group(index, tab, group, look, window, cx))
        .collect();
    let list = div()
        .id("masses-list")
        .role(Role::List)
        .aria_label(label)
        .flex()
        .flex_col()
        .gap(look.inset())
        .children(drawn);
    content.push(list.into_any_element());
    content
}

/// Search, then the language and Choir filters where they apply, then
/// **Clear**.
fn filters(
    index: &mut MassesIndex,
    tab: Tab,
    gutter: f32,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Div {
    let environment = look.environment;
    let surface = look.palette.surface;
    let selects = (tab != Tab::Archive).then(|| {
        let (languages, choirs) = index.choices(cx);
        // A choice whose records are gone is no choice.
        index.language = index.language.filter(|chosen| languages.contains(chosen));
        index.choir = index
            .choir
            .filter(|chosen| choirs.iter().any(|(id, _)| id == chosen));
        let language = sync(
            &index.language_select,
            "All languages",
            languages.iter().map(|name| (*name).into()),
            index
                .language
                .and_then(|chosen| languages.iter().position(|name| *name == chosen)),
            window,
            cx,
        );
        let choir = sync(
            &index.choir_select,
            "All choirs",
            choirs.iter().map(|(_, name)| name.clone().into()),
            index
                .choir
                .and_then(|chosen| choirs.iter().position(|(id, _)| *id == chosen)),
            window,
            cx,
        );
        let weak = cx.weak_entity();
        let language = Select::new("masses-language", "Language", &language, environment)
            .on_surface(surface)
            .on_select(move |chosen, _, cx| {
                let chosen = chosen.and_then(|at| at.checked_sub(1));
                let chosen = chosen.and_then(|at| languages.get(at).copied());
                let _ = weak.update(cx, |index, cx| {
                    index.language = chosen;
                    cx.notify();
                });
            });
        let weak = cx.weak_entity();
        let choir = Select::new("masses-choir", "Choir", &choir, environment)
            .on_surface(surface)
            .on_select(move |chosen, _, cx| {
                let chosen = chosen.and_then(|at| at.checked_sub(1));
                let chosen = chosen.and_then(|at| choirs.get(at).map(|(id, _)| *id));
                let _ = weak.update(cx, |index, cx| {
                    index.choir = chosen;
                    cx.notify();
                });
            });
        [
            div()
                .debug_selector(|| "masses-language".into())
                .child(language),
            div().debug_selector(|| "masses-choir".into()).child(choir),
        ]
    });
    let clear = index.filters(tab, cx).is_set().then(|| {
        let weak = cx.weak_entity();
        let button = Button::new("masses-clear", "Clear", environment)
            .name("Clear search and filters")
            .on_surface(surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |index, cx| index.clear_filters(window, cx));
            });
        div().debug_selector(|| "masses-clear".into()).child(button)
    });
    div()
        .debug_selector(|| "masses-filters".into())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(look.gap())
        .px(px(gutter))
        .py(look.inset())
        .bg(rgb(surface))
        .border_b(px(tokens::border::SEPARATOR))
        .border_color(rgb(look.palette.border))
        .child(
            div()
                .debug_selector(|| "masses-search".into())
                .flex_1()
                .min_w(look.size(220.0))
                .max_w(look.size(420.0))
                .child(
                    Field::new("masses-search-field", "Search", &index.search, environment)
                        .placeholder("Search Celebrations, choirs, presiders")
                        .label_hidden()
                        .fill()
                        .on_surface(surface),
                ),
        )
        .children(selects.into_iter().flatten())
        .children(clear)
}

/// The Select of one filter with `all` first, showing the choice at `chosen`.
fn sync(
    state: &SelectionState,
    all: &'static str,
    names: impl Iterator<Item = SharedString>,
    chosen: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> SelectionState {
    let choices = std::iter::once(Choice::new(all))
        .chain(names.map(Choice::new))
        .collect();
    state.set_choices(choices, window, cx);
    let at = chosen.map_or(0, |at| at + 1);
    if state.selected(cx) != Some(at) {
        state.select(at, cx);
    }
    state.clone()
}

fn key_id(key: Key) -> String {
    match key {
        Key::Celebration(id) => id.entity().to_string(),
        Key::Plan(id) => id.entity().to_string(),
        Key::Others => "others".to_owned(),
    }
}

/// The `…` menu of a row that has entries, and what opens it.
fn menu(
    key: Key,
    name: &str,
    entries: &[MenuEntry],
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Option<(Div, SelectionState)> {
    if entries.is_empty() {
        return None;
    }
    let choices: Vec<Choice> = entries
        .iter()
        .map(|(_, label, availability)| Choice::new(*label).availability(availability.clone()))
        .collect();
    let id = SharedString::from(format!("masses-menu-{}", key_id(key)));
    let state = SelectionState::keyed(id.clone(), choices.clone(), None, window, cx);
    state.set_choices(choices, window, cx);
    let actions: Vec<RowAction> = entries.iter().map(|(action, ..)| *action).collect();
    let weak = cx.weak_entity();
    let menu = Menu::new(
        id,
        format!("More actions for {name}"),
        &state,
        look.environment,
    )
    .icon(icon::ELLIPSIS)
    .on_surface(look.palette.surface)
    .on_select(move |chosen, window, cx| {
        if let Some(action) = chosen.and_then(|at| actions.get(at).copied()) {
            let _ = weak.update(cx, |index, cx| index.act(key, action, window, cx));
        }
    });
    Some((div().flex_none().child(menu), state))
}

/// What every focusable row does: keys, right-click and staying in view.
/// Choosing a row does nothing yet; opening a plan is added here.
fn focusable(
    index: &mut MassesIndex,
    row: Stateful<Div>,
    key: Key,
    menu: Option<SelectionState>,
    look: Look,
    cx: &mut Context<MassesIndex>,
) -> Stateful<Div> {
    let focus = index.row_focus(key, cx);
    let marker = focus.clone();
    let revealed = index.revealed.clone();
    let scroll = index.scroll.handle().clone();
    // Keyboard focus may land on a row below the fold.
    let follow = canvas(
        move |bounds, window, _| {
            if marker.is_focused(window) && revealed.get() != Some(key) {
                revealed.set(Some(key));
                reveal(scroll.clone(), bounds, window);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full();
    let (weak, held, keyed) = (cx.weak_entity(), focus.clone(), menu.clone());
    let row = row
        .track_focus(&focus)
        .relative()
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let stroke = &event.keystroke;
            // The row's own keys, not those of a control inside it.
            if !held.is_focused(window) || stroke.modifiers.alt || stroke.modifiers.control {
                return;
            }
            let name = stroke.key.as_str();
            let handled = if name == "menu" || (name == "f10" && stroke.modifiers.shift) {
                keyed.as_ref().is_some_and(|menu| {
                    menu.open(window, cx);
                    true
                })
            } else {
                weak.update(cx, |index, cx| index.key_down(key, name, window, cx))
                    .unwrap_or(false)
            };
            if handled {
                cx.stop_propagation();
                window.prevent_default();
            }
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            if let Some(menu) = &menu {
                menu.open(window, cx);
                cx.stop_propagation();
            }
        })
        .child(follow);
    focus_visible(row, look.environment, look.palette.surface)
}

fn status(text: impl Into<SharedString>, tone: StatusTone, look: Look) -> Status {
    let marker = match tone {
        StatusTone::Danger => Marker::Diamond,
        StatusTone::Warning => Marker::Square,
        StatusTone::Live => Marker::Dot,
    };
    Status::new(text, tone, marker, look.environment)
}

/// What is left to check, with a marker only when something is.
fn needs(findings: usize, look: Look) -> AnyElement {
    match findings {
        0 => look.muted().child(model::needs_text(0)).into_any_element(),
        n => status(model::needs_text(n), StatusTone::Warning, look).into_any_element(),
    }
}

/// The line that stands where a group's rows would be.
fn empty_note(group: &Group, look: Look) -> Option<Div> {
    let text = if group.count == 0 {
        // **Add Mass** goes beside this line.
        "No Mass plans yet. A Celebration needs one before it can be presented or exported."
    } else if group.rows.is_empty() {
        "No Mass plans match the filters."
    } else {
        return None;
    };
    Some(
        look.muted()
            .pl(look.size(ROW_INSET))
            .pr(look.inset())
            .py(look.gap())
            .border_t(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .child(text),
    )
}

fn drawn_group(
    index: &mut MassesIndex,
    tab: Tab,
    group: Group,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> AnyElement {
    let key = group.key;
    let id = key_id(key);
    let folded = index.is_folded(tab, &group);
    // The group's plans grow from its header down while fading in, and its
    // chevron turns with them; folding reverses both (`DESIGN.md`).
    let fold_id = SharedString::from(format!("masses-fold-{id}"));
    let open = ui::motion::fold(fold_id.clone(), !folded, window, cx);
    let head = head(index, tab, &group, open, look, window, cx);
    let rows: Vec<AnyElement> = if open == 0.0 {
        Vec::new()
    } else if let Some(note) = empty_note(&group, look) {
        vec![note.into_any_element()]
    } else {
        let title = group.title.clone();
        group
            .rows
            .into_iter()
            .map(|row| plan_row(index, &title, row, look, window, cx))
            .collect()
    };
    let title = group.title;
    div()
        .debug_selector(move || format!("celebration-group-{title}"))
        .flex_none()
        .flex()
        .flex_col()
        .w_full()
        .rounded(look.size(tokens::radius::CONTROL))
        .border(px(tokens::border::SEPARATOR))
        .border_color(rgb(look.palette.border))
        .bg(rgb(look.palette.surface))
        .child(head)
        .children((!rows.is_empty()).then(|| {
            let (natural, record) = ui::motion::natural_height(fold_id, window, cx);
            let content = div().flex_none().flex().flex_col().w_full().children(rows);
            div()
                .flex()
                .flex_col()
                .w_full()
                .on_children_prepainted(record)
                // Clipped only while it moves: once open nothing is cut off,
                // and a group that reflows keeps all of its plans in view.
                .when(open < 1.0, |container| {
                    container
                        .overflow_hidden()
                        .opacity(open)
                        .h(px(natural.unwrap_or(0.0) * open))
                })
                .child(content)
        }))
        .into_any_element()
}

fn head(
    index: &mut MassesIndex,
    tab: Tab,
    group: &Group,
    open: f32,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Stateful<Div> {
    let key = group.key;
    let id = key_id(key);
    let folded = index.is_folded(tab, group);
    let weak = cx.weak_entity();
    let fold = Button::new(
        SharedString::from(format!("masses-fold-button-{id}")),
        format!(
            "{} {}",
            if folded { "Expand" } else { "Collapse" },
            group.title
        ),
        look.environment,
    )
    .icon(icon::CHEVRON_RIGHT)
    .icon_turn(open)
    .icon_only()
    .quiet()
    .on_surface(look.palette.surface)
    .on_activate(move |_, cx| {
        let _ = weak.update(cx, |index, cx| index.set_folded(tab, key, !folded, cx));
    });
    let swatch = group
        .color
        .and_then(|color| model::color(color).1)
        .map(|fill| {
            div()
                .flex_none()
                .w(look.size(SWATCH.0))
                .h(look.size(SWATCH.1))
                .rounded(look.size(tokens::radius::CONTROL))
                .border(px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border_strong))
                .bg(rgb(fill))
        });
    let mut meta = group.facts.clone();
    meta.push(group.count_text());
    let selector = format!("celebration-{}", group.title);
    let about = div()
        .flex_1()
        .min_w(look.size(200.0))
        .flex()
        .flex_col()
        .child(
            div()
                .debug_selector(move || selector)
                .w_full()
                .font_weight(FontWeight::SEMIBOLD)
                .child(group.title.clone()),
        )
        .child(look.muted().w_full().child(meta.join(" \u{b7} ")));
    let roll_up = if group.damaged {
        Some(status("Can\u{2019}t be read", StatusTone::Danger, look).into_any_element())
    } else if group.count == 0 {
        Some(status("No Mass plans", StatusTone::Danger, look).into_any_element())
    } else {
        Some(needs(group.needs, look))
    };
    let menu = menu(key, &group.title, &group.actions, look, window, cx);
    let (menu, state) = menu.unzip();
    let selector = format!("celebration-row-{}", group.title);
    let row = div()
        .id(SharedString::from(format!("masses-group-{id}")))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(group.accessible_name())
        .aria_expanded(!folded)
        .flex()
        .flex_wrap()
        .items_center()
        .w_full()
        .gap(look.gap())
        .px(look.inset())
        .py(look.gap())
        .rounded(look.size(tokens::radius::CONTROL))
        .child(fold)
        .children(swatch)
        .child(about)
        .children(roll_up)
        .children(menu);
    focusable(index, row, key, state, look, cx)
}

fn plan_row(
    index: &mut MassesIndex,
    title: &str,
    row: PlanRow,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> AnyElement {
    let key = row.key;
    let cell = |share: f32| div().flex_1().min_w(look.size(share));
    let cells: Vec<AnyElement> = if row.damaged {
        vec![
            cell(200.0).child(model::DAMAGED_PLAN).into_any_element(),
            status("Can\u{2019}t be read", StatusTone::Danger, look).into_any_element(),
        ]
    } else {
        let choir = row.choir.clone();
        let presider = row.presider.clone();
        vec![
            div()
                .flex()
                .flex_wrap()
                .flex_none()
                .items_center()
                .gap(look.gap())
                .min_w(look.size(190.0))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(row.when.clone()),
                )
                .children(
                    row.anticipated
                        .then(|| Chip::new("Anticipated", look.environment)),
                )
                .into_any_element(),
            div()
                .flex_none()
                .min_w(look.size(80.0))
                .child(row.language.unwrap_or_default())
                .into_any_element(),
            cell(140.0)
                .when(choir.is_none(), |cell| {
                    cell.text_color(rgb(look.palette.text_muted))
                })
                .child(choir.unwrap_or_else(|| NO_CHOIR.to_owned()))
                .into_any_element(),
            cell(140.0)
                .text_color(rgb(look.palette.text_muted))
                .child(presider.unwrap_or_else(|| "No presider".to_owned()))
                .into_any_element(),
            needs(row.findings.unwrap_or_default(), look),
        ]
    };
    let name = if row.damaged {
        row.name.clone()
    } else {
        format!("the {} Mass of {title}", row.time)
    };
    let menu = menu(key, &name, &row.actions, look, window, cx);
    let (menu, state) = menu.unzip();
    let selector = match row.damaged {
        true => format!("mass-row-{title}-unreadable"),
        false => format!("mass-row-{title}-{}", row.time),
    };
    let drawn = div()
        .id(SharedString::from(format!("masses-plan-{}", key_id(key))))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(row.accessible_name())
        .flex()
        .flex_wrap()
        .items_center()
        .w_full()
        .gap(look.inset())
        .min_h(look.size(ROW_HEIGHT))
        .pl(look.size(ROW_INSET))
        .pr(look.inset())
        .py(look.size(tokens::spacing::UNIT))
        .border_t(px(tokens::border::SEPARATOR))
        .border_color(rgb(look.palette.border))
        .text_size(look.size(tokens::typography::LABEL.size))
        .children(cells)
        .children(menu);
    focusable(index, drawn, key, state, look, cx).into_any_element()
}
