//! How the lists are drawn: the filter bar, the groups and their rows.

use std::{cell::RefCell, rc::Rc};

use domain::identity::{CelebrationId, MassPlanId};
use gpui::{
    AnyElement, App, Context, Div, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Role, SharedString, Stateful, Styled, WeakEntity, Window, canvas, div,
    prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        button::{Button, Tone},
        field::Field,
        focus_visible,
        record::{Chip, StatusTone},
        selection::{Select, SelectionState},
    },
    tokens,
};

use super::{
    MassesIndex, beside,
    model::{self, Group, Key, MenuEntry, NO_CHOIR, PlanRow, RowAction, Tab},
    standing,
    store::State,
};
use crate::masses::shared::{follow, note, row_menu, sync_filter};

/// The widest the column gets, as the `masses-index` mockup draws it.
const COLUMN: f32 = 1180.0;
/// Plan rows start under the Celebration's title, past its chevron and swatch.
const ROW_INSET: f32 = 48.0;
/// The mockup's row height, so a row with a chip is no taller than one without.
const ROW_HEIGHT: f32 = 44.0;
/// Holds the longest readiness words, so a row keeps its shape when they
/// change.
const READINESS_WIDTH: f32 = 260.0;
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
    // The plans of this list, asked for after those on screen.
    let mut listed = Vec::new();
    let content: Vec<AnyElement> = match state {
        State::Loading => {
            let title = "Loading Masses\u{2026}";
            vec![note("masses-loading", title, environment).into_any_element()]
        }
        State::Unavailable(message) => {
            let store = index.store.clone();
            let retry = store.read(cx).can_retry(cx).then(|| {
                Button::new("masses-retry", "Try again", environment)
                    .on_surface(look.palette.background)
                    .on_activate(move |_, cx| store.update(cx, |store, cx| store.reload(cx)))
            });
            let note = note("masses-unavailable", message, environment).children(retry);
            vec![note.into_any_element()]
        }
        State::Ready if index.today.is_none() => vec![
            note(
                "masses-no-date",
                "This computer\u{2019}s date can\u{2019}t be read.",
                environment,
            )
            .into_any_element(),
        ],
        State::Ready if model::is_empty(index.store.read(cx).records()) => {
            index.order.clear();
            index.settle_focus(&[], window, cx);
            let weak = cx.weak_entity();
            vec![nothing_planned(open_templates, weak, look).into_any_element()]
        }
        State::Ready => {
            bar = Some(filters(index, tab, gutter, look, window, cx));
            let all = index.listing(cx);
            // History says nothing of readiness (Decision 285).
            let all = all.iter().filter(|_| tab != Tab::History);
            listed.extend(all.flat_map(|listing| listing.plans(tab)));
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
        .children(content)
        // Last, so that every row has said whether it is on screen.
        .child(ask(index, listed));
    let scroll = index.scroll().clone();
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

/// Asks readiness for the rows on screen and then for the rest of `listed`,
/// once for each change of either.
fn ask(index: &MassesIndex, listed: Vec<MassPlanId>) -> impl IntoElement + use<> {
    let (seen, asked) = (index.seen.clone(), index.asked.clone());
    let readiness = index.readiness.clone();
    canvas(
        move |_, window, cx| {
            let mut wanted = std::mem::take(&mut *seen.borrow_mut());
            wanted.extend(listed);
            if *asked.borrow() != wanted {
                asked.replace(wanted.clone());
                window.defer(cx, move |_, cx| {
                    readiness.update(cx, |store, cx| store.request(&wanted, cx));
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
}

/// A child of a plan's row that notes the plan when the row is on screen.
fn noted(plan: MassPlanId, seen: Rc<RefCell<Vec<MassPlanId>>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if window.content_mask().bounds.intersects(&bounds) {
                seen.borrow_mut().push(plan);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn nothing_planned(
    open_templates: OpenTemplates,
    index: WeakEntity<MassesIndex>,
    look: Look,
) -> Div {
    let new = Button::new("masses-new", "New Celebration", look.environment)
        .tone(Tone::Primary)
        .on_surface(look.palette.background)
        .on_activate(move |window, cx| {
            let _ = index.update(cx, |index, cx| index.new_celebration(window, cx));
        });
    let templates = Button::new("masses-templates", "Open Templates", look.environment)
        .on_surface(look.palette.background)
        .on_activate(move |window, cx| open_templates(window, cx));
    note("masses-nothing", "Nothing is planned yet", look.environment)
        .child(look.muted().child(
            "A Mass template holds what a new Mass plan starts with. You can prepare \
             templates before the first Celebration.",
        ))
        .child(
            div()
                .debug_selector(|| "masses-nothing-new".into())
                .child(new),
        )
        .child(templates)
}

/// **Add Mass** for the Celebration of `group`, a Tab stop while it is the
/// current row.
fn add_button(
    celebration: CelebrationId,
    group: &Group,
    id: &str,
    look: Look,
    stop: bool,
    cx: &mut Context<MassesIndex>,
) -> Div {
    let weak = cx.weak_entity();
    let button = Button::new(
        SharedString::from(format!("{id}-{}", celebration.entity())),
        "Add Mass",
        look.environment,
    )
    .name(format!("Add Mass to {}", group.name))
    .quiet()
    .on_surface(look.palette.surface)
    .tab_stop(stop)
    .on_activate(move |window, cx| {
        let _ = weak.update(cx, |index, cx| {
            index.add_mass(celebration, None, window, cx)
        });
    });
    let selector = format!("{id}-{}", group.title);
    div()
        .debug_selector(move || selector)
        .flex_none()
        .child(button)
}

/// The Celebration of `group`, when a Mass can be added to it.
fn addable(group: &Group, tab: Tab) -> Option<CelebrationId> {
    match group.key {
        Key::Celebration(id) if tab != Tab::Archive && !group.damaged => Some(id),
        _ => None,
    }
}

/// The rows to try once an answer has taken `gone` out of the list: the plans
/// beside it, then its Celebration, which stays when they all leave.
fn after_leaving(order: &[Key], gone: Key) -> Vec<Key> {
    let at = order.iter().position(|key| *key == gone);
    let above = order.get(..at.unwrap_or_default()).unwrap_or_default();
    let group = above.iter().rfind(|key| !matches!(key, Key::Plan(_)));
    let mut wanted = beside(order, &[gone]);
    let plans = wanted
        .iter()
        .take_while(|key| matches!(key, Key::Plan(_)))
        .count();
    if let Some(&group) = group {
        wanted.insert(plans, group);
    }
    wanted
}

fn ready(
    index: &mut MassesIndex,
    tab: Tab,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Vec<AnyElement> {
    let groups = index.groups(tab, cx);
    let order = index.visible(tab, &groups);
    // An answer can take the focused row out of a filtered list.
    if index.ready.is_some() && index.pending_focus.is_none() {
        let held = index.order.iter().find(|key| {
            let handle = index.focus.get(key);
            handle.is_some_and(|handle| handle.contains_focused(window, cx))
        });
        // A surface over the list holds the keyboard for the current row.
        let covered = index.overlays.depth(cx) > 0;
        let held = held.copied().or(index.current.filter(|_| covered));
        let left = |held: &Key| index.order.contains(held) && !order.contains(held);
        if let Some(held) = held.filter(left) {
            index.pending_focus = Some(after_leaving(&index.order, held));
        }
    }
    index.order = order;
    index.rove(window, cx);
    index.settle_focus(&groups, window, cx);
    let mut content = Vec::new();
    if tab == Tab::Archive && !groups.is_empty() {
        let intro = "Archived Masses are hidden from Upcoming and History. Restore brings one \
                     back; deleting is permanent and only possible here.";
        content.push(look.muted().child(intro).into_any_element());
    }
    if groups.is_empty() {
        let filtered = index.filters(tab, cx).is_set();
        let none = |title| note("masses-none", title, look.environment);
        let empty = if filtered {
            note(
                "masses-no-match",
                "No Celebrations match the search and filters.",
                look.environment,
            )
        } else {
            match tab {
                Tab::Upcoming => none("No upcoming Celebrations"),
                Tab::History => none("No past Celebrations"),
                Tab::Archive => none("Nothing archived").child(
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
        let language = index.language_select.clone();
        sync_filter(
            &language,
            "All languages",
            languages.iter().map(|name| (*name).into()),
            index
                .language
                .and_then(|chosen| languages.iter().position(|name| *name == chosen)),
            window,
            cx,
        );
        let choir = index.choir_select.clone();
        sync_filter(
            &choir,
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
        let readiness = (tab == Tab::Upcoming).then(|| readiness_filter(index, look, window, cx));
        [
            Some(
                div()
                    .debug_selector(|| "masses-language".into())
                    .child(language),
            ),
            Some(div().debug_selector(|| "masses-choir".into()).child(choir)),
            readiness,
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
        .children(selects.into_iter().flatten().flatten())
        .children(clear)
}

/// Upcoming's **Readiness** filter.
fn readiness_filter(
    index: &MassesIndex,
    look: Look,
    window: &mut Window,
    cx: &mut Context<MassesIndex>,
) -> Div {
    let state = index.ready_select.clone();
    sync_filter(
        &state,
        "Any readiness",
        ["Ready", "Needs work"].into_iter().map(SharedString::from),
        index.ready.map(|ready| usize::from(!ready)),
        window,
        cx,
    );
    let weak = cx.weak_entity();
    let select = Select::new("masses-readiness", "Readiness", &state, look.environment)
        .on_surface(look.palette.surface)
        .on_select(move |chosen, _, cx| {
            let _ = weak.update(cx, |index, cx| {
                index.ready = chosen.and_then(|at| at.checked_sub(1)).map(|at| at == 0);
                cx.notify();
            });
        });
    div()
        .debug_selector(|| "masses-readiness".into())
        .child(select)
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
    index: &MassesIndex,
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
    let weak = cx.weak_entity();
    let id = SharedString::from(format!("masses-menu-{}", key_id(key)));
    let act = move |action: RowAction, window: &mut Window, cx: &mut App| {
        let _ = weak.update(cx, |index, cx| index.act(key, action, window, cx));
    };
    let (menu, state) = row_menu(id, name, entries, look.environment, window, cx, act);
    // The list is one Tab stop; only the current row's menu follows it.
    state.set_tab_stop(index.current == Some(key), cx);
    Some((div().flex_none().child(menu), state))
}

/// What every focusable row does: keys, right-click and staying in view.
fn focusable(
    index: &mut MassesIndex,
    row: Stateful<Div>,
    key: Key,
    menu: Option<SelectionState>,
    look: Look,
    cx: &mut Context<MassesIndex>,
) -> Stateful<Div> {
    let focus = index.row_focus(key, cx);
    let scroll = index.scroll().handle().clone();
    let follow = follow(key, focus.clone(), index.revealed.clone(), scroll);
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

/// What is said of readiness, as a group's header and a row show it.
fn flag(said: String, tone: Option<StatusTone>, look: Look) -> AnyElement {
    match tone {
        None => look.muted().child(said).into_any_element(),
        Some(_) => standing::label(said, tone, look.environment).into_any_element(),
    }
}

/// The line that stands where a group's rows would be, with **Add Mass**
/// beside it where the Celebration has none.
fn empty_note(
    group: &Group,
    tab: Tab,
    look: Look,
    stop: bool,
    cx: &mut Context<MassesIndex>,
) -> Option<Div> {
    let text = if group.count == 0 && (tab == Tab::Archive || group.damaged) {
        "No Mass plans."
    } else if group.count == 0 {
        "No Mass plans yet. A Celebration needs one before it can be presented or exported."
    } else if group.rows.is_empty() {
        "No Mass plans match the filters."
    } else {
        return None;
    };
    let add = addable(group, tab).filter(|_| group.count == 0);
    let add = add.map(|id| add_button(id, group, "add-first-mass", look, stop, cx));
    Some(
        look.muted()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(look.gap())
            .pl(look.size(ROW_INSET))
            .pr(look.inset())
            .py(look.gap())
            .border_t(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .child(text)
            .children(add),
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
    } else if let Some(note) = empty_note(&group, tab, look, index.current == Some(key), cx) {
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
            group.name
        ),
        look.environment,
    )
    .icon(icon::CHEVRON_RIGHT)
    .icon_turn(open)
    .icon_only()
    .quiet()
    .on_surface(look.palette.surface)
    .on_activate(move |_, cx| {
        let _ = weak.update(cx, |index, cx| {
            index.set_folded(tab, key, !folded, cx);
            index.focus_on(tab, vec![key], cx);
        });
    })
    // The chevron is the row's arrow keys for the pointer, not a Tab stop.
    .tab_stop(false);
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
    let roll_up = group
        .roll_up()
        .into_iter()
        .map(|(said, tone)| flag(said, tone, look));
    // Past Celebrations keep it in their menu alone, and an empty group that is
    // open has it in its note.
    let noted = group.count == 0 && !folded;
    let add = addable(group, tab).filter(|_| tab == Tab::Upcoming && !noted);
    let stop = index.current == Some(key);
    let add = add.map(|id| add_button(id, group, "add-mass", look, stop, cx));
    let menu = menu(index, key, &group.name, &group.actions, look, window, cx);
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
        .children(roll_up.collect::<Vec<_>>())
        .children(add)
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
        let unread = "Can\u{2019}t be read".to_owned();
        vec![
            cell(200.0).child(model::DAMAGED_PLAN).into_any_element(),
            flag(unread, Some(StatusTone::Danger), look),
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
            div()
                .flex_none()
                .w(look.size(READINESS_WIDTH))
                .children(
                    row.standing
                        .map(|known| standing::plan_label(known, look.environment)),
                )
                .into_any_element(),
        ]
    };
    let menu = menu(index, key, &row.name, &row.actions, look, window, cx);
    let (menu, state) = menu.unzip();
    let selector = match row.damaged {
        true => format!("mass-row-{title}-unreadable"),
        false => format!("mass-row-{title}-{}", row.time),
    };
    let opener = cx.weak_entity();
    // A row the last step made.
    let selected = index.selected.contains(&key);
    let fill = look.palette.selection;
    let drawn = div()
        .id(SharedString::from(format!(
            "masses-plan-row-{}",
            key_id(key)
        )))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(row.accessible_name())
        .when(selected, |drawn| drawn.aria_selected(true).bg(rgb(fill)))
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
        .on_click(move |event, _, cx| {
            if let (Key::Plan(plan), 2) = (key, event.click_count()) {
                let _ = opener.update(cx, |index, cx| index.open_plan(plan, cx));
            }
        })
        .children(match key {
            Key::Plan(plan) if row.standing.is_some() => Some(noted(plan, index.seen.clone())),
            _ => None,
        })
        .children(cells)
        // A double press on the menu's button is not one on the row.
        .children(menu.map(|menu| menu.block_mouse_except_scroll()));
    focusable(index, drawn, key, state, look, cx).into_any_element()
}
