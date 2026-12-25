//! How the outline is drawn, and which gestures reach it.

use std::{cell::Cell, rc::Rc};

use domain::{
    identity::MassSectionId,
    mass_sections::{MassItem, MassSection, MassSections},
};
use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Div, DragMoveEvent, FontWeight, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, Point, Render, Role, SharedString, Stateful,
    Styled, WeakEntity, Window, canvas, div, prelude::*, px, rgb, svg,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        Availability,
        button::Button,
        field::Field,
        focus_visible,
        selection::{Choice, Menu, Select, SelectionState},
    },
    tokens,
};

use super::{
    Outline, Step,
    moves::{
        drop_on_item, drop_on_section, drop_section, place_of, section_index, step_item,
        step_section,
    },
    outline::{Key, RowAction},
};
use crate::{
    commands::registry::{MASS_OUTLINE_CONTEXT, MoveDown, MoveUp},
    themes::library::view::reveal,
};

/// What a drag is over: the thing a drop would be told, before it happens.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Aim {
    dragged: Key,
    onto: Key,
    /// Over the **No items** line, not the header of the same section.
    empty: bool,
    after: bool,
}

/// How the place a drop would use is marked.
#[derive(Clone, Copy)]
enum Landing {
    /// A line above or below an item, or a whole section.
    Line { on: Key, after: bool },
    /// The whole of an empty or closed section.
    Into(MassSectionId),
}

/// A row being dragged, drawn beside the pointer.
#[derive(Clone)]
struct Dragged {
    key: Key,
    label: SharedString,
    text: u32,
    surface: u32,
    border: u32,
    /// Where in the row it was taken hold of.
    grip: Point<Pixels>,
}

impl Dragged {
    fn held(&self, grip: Point<Pixels>) -> Self {
        Self {
            grip,
            ..self.clone()
        }
    }
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The label is drawn from the row's corner; this clears the pointer,
        // so it never covers what the pointer is on.
        let clear = px(tokens::spacing::GROUP);
        let label = div()
            .debug_selector(|| "outline-drag-label".into())
            .p(px(tokens::spacing::RELATED_TIGHT))
            .rounded(px(tokens::radius::CONTROL))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(self.border))
            .bg(rgb(self.surface))
            .text_color(rgb(self.text))
            .font_family(tokens::typography::OPERATOR_FAMILY)
            .child(self.label.clone());
        div()
            .pl(self.grip.x + clear)
            .pt(self.grip.y + clear)
            .child(label)
    }
}

/// What every row is drawn with.
struct Look {
    environment: UiEnvironment,
    palette: tokens::Palette,
    inset: Pixels,
    tight: Pixels,
}

impl Look {
    fn new(environment: UiEnvironment) -> Self {
        let scale = environment.preferences().scale;
        Self {
            environment,
            palette: tokens::palette(environment.appearance()),
            inset: px(scale.apply(tokens::spacing::RELATED)),
            tight: px(scale.apply(tokens::spacing::RELATED_TIGHT)),
        }
    }

    fn size(&self, value: f32) -> Pixels {
        px(self.environment.preferences().scale.apply(value))
    }

    fn icon(&self, path: &'static str) -> gpui::Svg {
        svg()
            .flex_none()
            .size(self.size(tokens::icon::CONTROL_SIZE))
            .data(path.as_bytes())
            .text_color(rgb(self.palette.text_muted))
    }

    fn meta(&self) -> Div {
        div()
            .flex_none()
            .text_size(self.size(tokens::typography::META.size))
            .text_color(rgb(self.palette.text_muted))
    }

    fn dragged(&self, key: Key, label: SharedString) -> Dragged {
        Dragged {
            key,
            label,
            text: self.palette.text,
            surface: self.palette.surface_secondary,
            border: self.palette.border,
            grip: Point::default(),
        }
    }

    /// A line across the top or bottom edge of `element`.
    fn lined(&self, element: AnyElement, after: bool) -> AnyElement {
        let height = self.size(3.0);
        let line = div()
            .debug_selector(|| "outline-landing-line".into())
            .absolute()
            .left_0()
            .right_0()
            .h(height)
            .bg(rgb(self.palette.primary_foreground))
            .map(|line| match after {
                true => line.bottom(-height / 2.0),
                false => line.top(-height / 2.0),
            });
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .child(element)
            .child(line)
            .into_any_element()
    }
}

/// Whether a drop at `at` on the row of `onto` counts as after it. A section
/// dropped among another's items goes by that whole section's half.
fn lower_half(dragged: Key, onto: Key, row: &Area, section: &Area, at: Point<Pixels>) -> bool {
    let among = matches!((dragged, onto), (Key::Section(_), Key::Item(_)));
    let area = if among { section } else { row };
    at.y > area.get().center().y
}

/// A menu entry that is there or not by position.
fn applies(applies: bool) -> Availability {
    if applies {
        Availability::Available
    } else {
        Availability::Disabled
    }
}

/// Where something was last painted.
type Area = Rc<Cell<Bounds<Pixels>>>;

/// Records where its parent is painted.
fn measure(area: Area) -> impl IntoElement {
    canvas(move |bounds, _, _| area.set(bounds), |_, (), _, _| {})
        .absolute()
        .size_full()
}

impl<I: MassItem + Clone + 'static> Outline<I> {
    /// The pane: its heading, the Add panel and every section.
    pub(crate) fn render(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::new(environment);
        let sections = self.sections(cx);
        self.sync(&sections, window, cx);
        let head = self.head(&look, cx);
        let adding = self
            .adding
            .then(|| self.add_panel(&sections, &look, window, cx));
        let mark = self
            .aim
            .filter(|_| cx.has_active_drag())
            .and_then(|aim| self.landing(&sections, aim));
        let mut rows = Vec::new();
        for section in sections.sections() {
            let area = Area::default();
            let mut group = vec![self.header(&sections, section, &area, &look, window, cx)];
            if !self.closed.contains(&section.id()) {
                for item in section.items() {
                    let described = (self.host.describe)(item);
                    let id = item.id();
                    let row = self.item(&sections, id, described, &area, &look, window, cx);
                    group.push(match mark {
                        Some(Landing::Line { on, after }) if on == Key::Item(id) => {
                            look.lined(row, after)
                        }
                        _ => row,
                    });
                }
                if section.items().is_empty() {
                    group.push(self.empty(section.id(), &look, cx));
                }
            }
            let into = matches!(mark, Some(Landing::Into(at)) if at == section.id());
            let whole = div()
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(tokens::border::SEPARATOR))
                .child(measure(area))
                .children(group)
                .when(into, |whole| {
                    whole.child(
                        div()
                            .debug_selector(|| "outline-landing-section".into())
                            .absolute()
                            .top(-px(tokens::border::SEPARATOR))
                            .left_0()
                            .right_0()
                            .bottom(-px(tokens::border::SEPARATOR))
                            .border_2()
                            .border_color(rgb(look.palette.primary_foreground))
                            .rounded(look.size(tokens::radius::CONTROL)),
                    )
                })
                .into_any_element();
            rows.push(match mark {
                Some(Landing::Line { on, after }) if on == Key::Section(section.id()) => {
                    look.lined(whole, after)
                }
                _ => whole,
            });
        }
        let scroll = self.scroll.clone();
        let title = self.host.title.clone();
        let weak = cx.weak_entity();
        div()
            .debug_selector(|| "outline".into())
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && cx.has_active_drag() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                    let _ = weak.update(cx, |outline, _| {
                        outline.hover = None;
                        outline.aim = None;
                    });
                }
            })
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(rgb(look.palette.surface))
            .child(head)
            .child(
                div()
                    .debug_selector(|| "outline-scroller".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        scroll
                            .bounded(div().id("outline-scroll"))
                            .size_full()
                            .children(adding)
                            .child(
                                div()
                                    .id("outline-list")
                                    .role(Role::List)
                                    .aria_label(title)
                                    .flex()
                                    .flex_col()
                                    .p(look.tight)
                                    .gap(px(tokens::border::SEPARATOR))
                                    .children(rows),
                            ),
                    )
                    .children(scroll.indicator("outline", 0.0, window, cx, environment)),
            )
            .into_any_element()
    }

    /// The mark for what a drop at `aim` would do, if it would move anything.
    fn landing(&self, sections: &MassSections<I>, aim: Aim) -> Option<Landing> {
        let line = Landing::Line {
            on: aim.onto,
            after: aim.after,
        };
        let home = |item| {
            let at = place_of(sections, item)?.0;
            sections.sections().get(at).map(MassSection::id)
        };
        match (aim.dragged, aim.onto) {
            (Key::Item(dragged), Key::Item(onto)) => {
                drop_on_item(sections, dragged, onto, aim.after).map(|_| line)
            }
            (Key::Item(dragged), Key::Section(onto)) => {
                drop_on_section(sections, dragged, onto)?;
                let last = sections.section(onto)?.items().last();
                Some(match last {
                    Some(last) if !self.closed.contains(&onto) => Landing::Line {
                        on: Key::Item(last.id()),
                        after: true,
                    },
                    _ => Landing::Into(onto),
                })
            }
            (Key::Section(dragged), onto) => {
                let onto = match onto {
                    Key::Section(id) => id,
                    Key::Item(id) => home(id)?,
                };
                drop_section(sections, dragged, onto, aim.after)?;
                Some(Landing::Line {
                    on: Key::Section(onto),
                    after: aim.after,
                })
            }
        }
    }

    /// The pointer of a drag moved: it is over `aim`, or has left it.
    fn aimed(&mut self, aim: Aim, over: bool, cx: &mut Context<Self>) {
        let here = |at: &Aim| at.onto == aim.onto && at.empty == aim.empty;
        let next = match over {
            true => Some(aim),
            false => self.aim.filter(|at| !here(at)),
        };
        if self.aim != next {
            self.aim = next;
            cx.notify();
        }
    }

    fn head(&mut self, look: &Look, cx: &mut Context<Self>) -> Div {
        let environment = look.environment;
        let weak = cx.weak_entity();
        let button = |id: &'static str, label: &'static str| {
            Button::new(id, label, environment).on_surface(look.palette.surface)
        };
        let (expand, collapse, add) = (weak.clone(), weak.clone(), weak);
        let adding = self.adding;
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(look.tight)
            .p(look.inset)
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.host.title.clone()),
            )
            .child(
                button("outline-expand", "Expand all")
                    .quiet()
                    .on_activate(move |_, cx| {
                        let _ = expand.update(cx, |outline, cx| outline.expand_all(cx));
                    }),
            )
            .child(
                button("outline-collapse", "Collapse all")
                    .quiet()
                    .on_activate(move |_, cx| {
                        let _ = collapse.update(cx, |outline, cx| outline.collapse_all(cx));
                    }),
            )
            .child(
                button("outline-add", "Add")
                    .icon(icon::PLUS)
                    .current(adding)
                    .track_focus(&self.add_focus)
                    .on_activate(move |window, cx| {
                        let _ = add.update(cx, |outline, cx| {
                            outline.set_adding(!adding, window, cx);
                        });
                    }),
            )
    }

    /// Where something would be added, the way to change that, and what can be.
    fn add_panel(
        &mut self,
        sections: &MassSections<I>,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let environment = look.environment;
        let destination = self.destination(sections);
        let labels: Vec<Choice> = sections
            .sections()
            .iter()
            .map(|section| Choice::new(section.label().to_owned()))
            .collect();
        let ids: Vec<MassSectionId> = sections.sections().iter().map(MassSection::id).collect();
        let at = destination.and_then(|to| section_index(sections, to.section));
        self.add_into.set_choices(labels.clone(), window, cx);
        match (at, self.add_into.selected(cx)) {
            (Some(at), chosen) if chosen != Some(at) => self.add_into.select(at, cx),
            // A selection can't be cleared, so it starts again.
            (None, Some(_)) => self.add_into = SelectionState::new(labels, None, cx),
            _ => {}
        }
        let words: SharedString = match destination.and_then(|to| sections.section(to.section)) {
            None => "Choose a section first".into(),
            Some(section) => match self.selected.and_then(|id| sections.item(id)) {
                Some(item) => format!(
                    "Adds to {}, after {}",
                    section.label(),
                    (self.host.describe)(item).title
                )
                .into(),
                None => format!("Adds to the end of {}", section.label()).into(),
            },
        };
        let weak = cx.weak_entity();
        let into = Select::new(
            "outline-into",
            "Add to section",
            &self.add_into,
            environment,
        )
        .on_surface(look.palette.surface)
        .on_select(move |chosen, _, cx| {
            if let Some(id) = chosen.and_then(|at| ids.get(at).copied()) {
                let _ = weak.update(cx, |outline, cx| {
                    outline.target = Some(id);
                    outline.selected = None;
                    cx.notify();
                });
            }
        });
        let scroll = self.scroll.handle().clone();
        let revealed = self.revealed.clone();
        let offer_revealed = self.offer_revealed.clone();
        let offers: Vec<Div> = self
            .host
            .additions
            .iter()
            .enumerate()
            .map(|(at, addition)| {
                // Tab brings an offer into view, once per arrival.
                let focus = window
                    .use_keyed_state(("outline-offer-focus", at), cx, |_, cx| {
                        cx.focus_handle().tab_stop(true)
                    })
                    .read(cx)
                    .clone();
                let follow = canvas(
                    {
                        let (focus, scroll) = (focus.clone(), scroll.clone());
                        let (row, offer) = (revealed.clone(), offer_revealed.clone());
                        move |bounds, window, _| {
                            if focus.is_focused(window) && offer.get() != Some(at) {
                                offer.set(Some(at));
                                row.set(None);
                                reveal(scroll.clone(), bounds, window);
                            }
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full();
                // The heading already says it, so only the tree repeats it.
                let unsaid = addition.make.is_ok() && destination.is_none();
                let availability = match &addition.make {
                    Err(reason) => Availability::unavailable(reason.clone()),
                    Ok(_) if destination.is_none() => {
                        Availability::unavailable("Choose a section first")
                    }
                    Ok(_) => Availability::Available,
                };
                let weak = cx.weak_entity();
                let button = Button::new(("outline-addition", at), addition.label, environment)
                    .track_focus(&focus)
                    .icon(addition.icon)
                    .quiet()
                    .leading()
                    .on_surface(look.palette.surface_secondary)
                    .availability(availability)
                    .on_activate(move |window, cx| {
                        let _ = weak.update(cx, |outline, cx| outline.add_item(at, window, cx));
                    });
                let button = if unsaid { button.cue_hidden() } else { button };
                let label = addition.label;
                div()
                    .debug_selector(move || format!("outline-offer-{label}"))
                    .relative()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(follow)
                    .child(button)
            })
            .collect();
        let weak = cx.weak_entity();
        div()
            .id("outline-add-panel")
            .debug_selector(|| "outline-add-panel".into())
            .flex_none()
            .flex()
            .flex_col()
            .items_start()
            .gap(look.tight)
            .p(look.inset)
            .bg(rgb(look.palette.surface_secondary))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    let _ = weak.update(cx, |outline, cx| outline.set_adding(false, window, cx));
                }
            })
            .child(
                div()
                    .debug_selector(|| "outline-destination".into())
                    .child(words),
            )
            .child(div().debug_selector(|| "outline-into".into()).child(into))
            .children(offers)
            .into_any_element()
    }

    /// The `…` menu of one row, which right-click and the menu key also open.
    fn menu(
        &mut self,
        key: Key,
        name: &str,
        choices: Vec<(RowAction, &'static str, Availability)>,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, SelectionState) {
        let shown: Vec<Choice> = choices
            .iter()
            .map(|(_, label, availability)| Choice::new(*label).availability(availability.clone()))
            .collect();
        let state = self
            .menus
            .entry(key)
            .or_insert_with(|| SelectionState::new(shown.clone(), None, cx))
            .clone();
        state.set_choices(shown, window, cx);
        // The outline is one Tab stop; only the current row's menu follows it.
        state.set_tab_stop(self.current == Some(key), cx);
        let actions: Vec<RowAction> = choices.iter().map(|(action, ..)| *action).collect();
        let weak = cx.weak_entity();
        let menu = Menu::new(
            SharedString::from(format!("outline-menu-{}", key.entity())),
            format!("Actions for {name}"),
            &state,
            look.environment,
        )
        .icon(icon::ELLIPSIS)
        .on_surface(look.palette.surface)
        .on_select(move |chosen, window, cx| {
            if let Some(action) = chosen.and_then(|at| actions.get(at).copied()) {
                let _ = weak.update(cx, |outline, cx| outline.act(key, action, window, cx));
            }
        });
        (menu.into_any_element(), state)
    }

    /// What every focusable row does: keys, right-click, dropping and staying
    /// in view. `section` is where its whole section is painted.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        key: Key,
        selector: String,
        menu: SelectionState,
        section: &Area,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.row_focus(key, cx);
        let weak = cx.weak_entity();
        let held = focus.clone();
        // A control inside the row shares its key context; these keys are the
        // row's alone, and never act while a name is typed.
        let own = move |window: &Window, cx: &mut gpui::App| {
            let own = held.is_focused(window);
            if !own {
                cx.propagate();
            }
            own
        };
        let (up, down) = (own.clone(), own);
        let (stepped_up, stepped_down) = (weak.clone(), weak.clone());
        let keyed = (weak.clone(), focus.clone(), menu.clone());
        let pressed = weak.clone();
        let dropped = weak.clone();
        let aimed = weak;
        let section = section.clone();
        let held_over = section.clone();
        // Where the row was painted, so a drop can tell its upper half from
        // its lower half.
        let area = Area::default();
        let measured = area.clone();
        let marker = focus.clone();
        let revealed = self.revealed.clone();
        let scroll = self.scroll.handle().clone();
        let follow = canvas(
            move |bounds, window, cx| {
                measured.set(bounds);
                if marker.contains_focused(window, cx) && revealed.get() != Some(key) {
                    revealed.set(Some(key));
                    reveal(scroll.clone(), bounds, window);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        let row = div()
            .id(SharedString::from(format!("outline-row-{}", key.entity())))
            .debug_selector(move || selector)
            .track_focus(&focus)
            .key_context(MASS_OUTLINE_CONTEXT)
            .role(Role::ListItem)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(look.tight)
            .px(look.tight)
            .rounded(look.size(tokens::radius::CONTROL))
            .on_action(move |_: &MoveUp, window, cx| {
                if up(window, cx) {
                    let _ = stepped_up.update(cx, |outline, cx| outline.step(key, Step::Up, cx));
                }
            })
            .on_action(move |_: &MoveDown, window, cx| {
                if down(window, cx) {
                    let _ =
                        stepped_down.update(cx, |outline, cx| outline.step(key, Step::Down, cx));
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let (weak, focus, menu) = &keyed;
                let stroke = &event.keystroke;
                if !focus.is_focused(window) || stroke.modifiers.alt || stroke.modifiers.control {
                    return;
                }
                let name = stroke.key.as_str();
                if name == "menu" || (name == "f10" && stroke.modifiers.shift) {
                    menu.open(window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                let handled = weak
                    .update(cx, |outline, cx| outline.key_down(key, name, window, cx))
                    .unwrap_or(false);
                if handled {
                    cx.stop_propagation();
                    window.prevent_default();
                }
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                let _ = pressed.update(cx, |outline, cx| {
                    outline.current = Some(key);
                    cx.notify();
                });
                menu.open(window, cx);
                cx.stop_propagation();
            })
            .drag_over::<Dragged>({
                let surface = look.palette.surface_secondary;
                move |style, _, _, _| style.bg(rgb(surface))
            })
            .on_drag_move({
                let area = area.clone();
                move |event: &DragMoveEvent<Dragged>, _, cx| {
                    let dragged = event.drag(cx).key;
                    let at = event.event.position;
                    let aim = Aim {
                        dragged,
                        onto: key,
                        empty: false,
                        after: lower_half(dragged, key, &area, &held_over, at),
                    };
                    let over = event.bounds.contains(&at);
                    let _ = aimed.update(cx, |outline, cx| outline.aimed(aim, over, cx));
                }
            })
            .on_drop(move |dragged: &Dragged, window, cx| {
                let at = window.mouse_position();
                let after = lower_half(dragged.key, key, &area, &section, at);
                let _ = dropped.update(cx, |outline, cx| {
                    outline.dropped(dragged.key, key, after, cx);
                });
            })
            .child(follow);
        focus_visible(row, look.environment, look.palette.surface)
    }

    fn key_down(
        &mut self,
        key: Key,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match (name, key) {
            ("f2", _) => self.start_rename(key, window, cx),
            // Delete removes an item; a section goes from its menu. Handled here,
            // not as a registry command, which stays the Sequence list's.
            ("delete", Key::Item(_)) => self.remove(key, cx),
            ("left", Key::Section(id)) => self.set_open(id, false, cx),
            ("right", Key::Section(id)) => self.set_open(id, true, cx),
            ("left", Key::Item(id)) => {
                let sections = self.sections(cx);
                let place = super::moves::place_of(&sections, id);
                if let Some(section) = place.and_then(|(at, _)| sections.sections().get(at)) {
                    self.focus_row(Key::Section(section.id()), cx);
                }
            }
            ("enter" | "space", Key::Section(id)) => self.target_section(id, cx),
            ("enter" | "space", Key::Item(id)) => self.select_item(id, cx),
            _ => return self.walk(key, name, cx),
        }
        true
    }

    /// The name, or the field that renames it.
    fn name(&self, key: Key, label: SharedString, look: &Look, cx: &mut Context<Self>) -> Div {
        let cell = div().flex_1().min_w_0();
        let Some(rename) = self.renaming.as_ref().filter(|r| r.key == key) else {
            return cell.truncate().child(label);
        };
        let title = match key {
            Key::Section(_) => "Section name",
            Key::Item(_) => "Item name",
        };
        let weak = cx.weak_entity();
        // The name keeps its place, unseen, so the row keeps its height and
        // the field stands over it.
        let field = Field::new("outline-name", title, &rename.field, look.environment)
            .label_hidden()
            .fill()
            .on_surface(look.palette.surface);
        let over = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .debug_selector(|| "outline-name-field".into())
                    .child(field),
            );
        cell.debug_selector(|| "outline-rename".into())
            .flex()
            .flex_col()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let commit = match event.keystroke.key.as_str() {
                    "enter" => true,
                    "escape" => false,
                    // Every other key is the field's alone.
                    _ => return,
                };
                cx.stop_propagation();
                window.prevent_default();
                let _ = weak.update(cx, |outline, cx| {
                    if commit {
                        outline.commit_rename(cx);
                    } else {
                        outline.cancel_rename(cx);
                    }
                });
            })
            .child(
                div()
                    .relative()
                    .child(div().truncate().invisible().child(label))
                    .child(over),
            )
            .children(rename.reason.clone().map(|reason| {
                div()
                    .debug_selector(|| "outline-rename-reason".into())
                    // Clear of the field, which is taller than the name.
                    .pt(look.inset)
                    .text_size(look.size(tokens::typography::META.size))
                    .text_color(rgb(look.palette.warning))
                    .child(reason)
            }))
    }

    /// The name over the reason its owner's trial gives, struck through when
    /// the item would be left out.
    fn marked(
        &self,
        key: Key,
        title: SharedString,
        mark: super::Mark,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let struck = format!("outline-struck-{title}");
        let reason = format!("outline-mark-{title}");
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                self.name(key, title, look, cx)
                    .flex_none()
                    .when(mark.omitted, |name| {
                        name.debug_selector(move || struck)
                            .line_through()
                            .text_color(rgb(look.palette.text_muted))
                    }),
            )
            .child(
                div()
                    .debug_selector(move || reason)
                    .text_size(look.size(tokens::typography::META.size))
                    .text_color(rgb(look.palette.text_muted))
                    .child(mark.reason),
            )
    }

    fn header(
        &mut self,
        sections: &MassSections<I>,
        section: &MassSection<I>,
        area: &Area,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = section.id();
        let key = Key::Section(id);
        let label: SharedString = section.label().to_owned().into();
        let open = !self.closed.contains(&id);
        let count = section.items().len();
        let removable = match sections.can_remove_section(id) {
            Ok(()) => Availability::Available,
            Err(domain::mass_sections::SectionError::SectionNotEmpty(_)) => {
                Availability::unavailable("Move or remove its items first")
            }
            Err(_) => Availability::unavailable("The last section can\u{2019}t be removed"),
        };
        let choices = vec![
            (RowAction::Rename, "Rename", Availability::Available),
            (
                RowAction::AddAbove,
                "Add section above",
                Availability::Available,
            ),
            (
                RowAction::AddBelow,
                "Add section below",
                Availability::Available,
            ),
            (
                RowAction::Up,
                "Move up",
                applies(step_section(sections, id, Step::Up).is_some()),
            ),
            (
                RowAction::Down,
                "Move down",
                applies(step_section(sections, id, Step::Down).is_some()),
            ),
            (RowAction::Remove, "Remove section", removable),
        ];
        let (menu, state) = self.menu(key, &label, choices, look, window, cx);
        let items = if count == 1 { "item" } else { "items" };
        let targeted = self.target == Some(id);
        let weak = cx.weak_entity();
        let (toggle, choose, hover) = (weak.clone(), weak.clone(), weak);
        let dragged = look.dragged(key, label.clone());
        let renaming = self.renaming.as_ref().is_some_and(|r| r.key == key);
        let selector = format!("outline-section-{label}");
        let grip = div()
            .id("grip")
            .debug_selector({
                let label = label.clone();
                move || format!("outline-grip-{label}")
            })
            .flex()
            .flex_none()
            .cursor_grab()
            .on_drag(dragged, |dragged, grip, _, cx| {
                cx.new(|_| dragged.held(grip))
            })
            .child(look.icon(icon::GRIP_VERTICAL));
        let caret = Button::new(
            SharedString::from(format!("outline-caret-{}", key.entity())),
            format!("{} {label}", if open { "Collapse" } else { "Expand" }),
            look.environment,
        )
        .icon(icon::CHEVRON_RIGHT)
        .icon_turn(if open { 1.0 } else { 0.0 })
        .icon_only()
        .quiet()
        .on_surface(look.palette.surface)
        .on_activate(move |_, cx| {
            let _ = toggle.update(cx, |outline, cx| {
                outline.set_open(id, !open, cx);
                outline.focus_row(Key::Section(id), cx);
            });
        });
        // The caret is the header's arrow keys for the pointer, not a stop.
        let caret = caret.track_focus(
            &window
                .use_keyed_state(
                    SharedString::from(format!("outline-caret-focus-{}", key.entity())),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone(),
        );
        let body = div()
            .id("body")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(look.inset)
            .py(look.inset)
            .when(!renaming, |body| {
                body.on_click(move |event, window, cx| {
                    let _ = choose.update(cx, |outline, cx| {
                        outline.target_section(id, cx);
                        if event.click_count() == 2 {
                            outline.start_rename(key, window, cx);
                        }
                    });
                })
            })
            .child(
                self.name(key, label.clone(), look, cx)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                look.meta()
                    .debug_selector({
                        let label = label.clone();
                        move || format!("outline-count-{label}")
                    })
                    .child(count.to_string()),
            );
        self.row(key, selector, state, area, look, cx)
            .aria_label(format!("{label}, {count} {items}"))
            .aria_expanded(open)
            .aria_selected(targeted)
            .when(targeted, |row| row.bg(rgb(look.palette.selection)))
            .on_drag_move(move |event: &DragMoveEvent<Dragged>, _, cx| {
                let over = matches!(event.drag(cx).key, Key::Item(_))
                    && event.bounds.contains(&event.event.position);
                let _ = hover.update(cx, |outline, cx| outline.resting_on(id, over, cx));
            })
            .child(grip)
            .child(caret)
            .child(body)
            .child(menu)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn item(
        &mut self,
        sections: &MassSections<I>,
        id: domain::identity::MassItemId,
        described: super::Described,
        area: &Area,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = Key::Item(id);
        let title = described.title.clone();
        let choices = vec![
            (RowAction::Rename, "Rename", Availability::Available),
            (
                RowAction::Up,
                "Move up",
                applies(step_item(sections, id, Step::Up).is_some()),
            ),
            (
                RowAction::Down,
                "Move down",
                applies(step_item(sections, id, Step::Down).is_some()),
            ),
            (RowAction::Remove, "Remove", Availability::Available),
        ];
        let (menu, state) = self.menu(key, &title, choices, look, window, cx);
        let selected = self.selected == Some(id);
        let renaming = self.renaming.as_ref().is_some_and(|r| r.key == key);
        let mut name = format!("{title}, {}", described.kind);
        if let Some(note) = described.note {
            name.push_str(&format!(", {note}"));
        }
        let mark = described.mark;
        if let Some(mark) = &mark {
            name.push_str(&format!(", {}", mark.reason));
        }
        let weak = cx.weak_entity();
        let body = div()
            .id("body")
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(look.inset)
            .py(look.inset)
            .when(!renaming, |body| {
                body.on_click(move |event, window, cx| {
                    let _ = weak.update(cx, |outline, cx| {
                        outline.select_item(id, cx);
                        if event.click_count() == 2 {
                            outline.start_rename(key, window, cx);
                        }
                    });
                })
            })
            .child(look.icon(described.icon))
            .child(match mark {
                None => self.name(key, title.clone(), look, cx),
                Some(mark) => self.marked(key, title.clone(), mark, look, cx),
            })
            .children(described.note.map(|note| look.meta().child(note)));
        let dragged = look.dragged(key, title.clone());
        self.row(key, format!("outline-item-{title}"), state, area, look, cx)
            .aria_label(name)
            .aria_selected(selected)
            .pl(look.size(tokens::spacing::SECTION))
            .when(selected, |row| row.bg(rgb(look.palette.selection)))
            .when(!renaming, |row| {
                row.on_drag(dragged, |dragged, grip, _, cx| {
                    cx.new(|_| dragged.held(grip))
                })
            })
            .child(body)
            .child(menu)
            .into_any_element()
    }

    /// The **No items** line, which an item can be dropped on.
    fn empty(&self, section: MassSectionId, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let surface = look.palette.surface_secondary;
        let aimed = weak.clone();
        div()
            .debug_selector(move || format!("outline-empty-{}", section.entity()))
            .flex_none()
            .pl(look.size(tokens::spacing::SECTION))
            .py(look.tight)
            .text_size(look.size(tokens::typography::META.size))
            .text_color(rgb(look.palette.text_muted))
            .drag_over::<Dragged>(move |style, _, _, _| style.bg(rgb(surface)))
            .on_drag_move(move |event: &DragMoveEvent<Dragged>, _, cx| {
                let aim = Aim {
                    dragged: event.drag(cx).key,
                    onto: Key::Section(section),
                    empty: true,
                    after: true,
                };
                let over = event.bounds.contains(&event.event.position);
                let _ = aimed.update(cx, |outline, cx| outline.aimed(aim, over, cx));
            })
            .on_drop(move |dragged: &Dragged, _, cx| {
                let _ = weak.update(cx, |outline, cx| {
                    outline.dropped(dragged.key, Key::Section(section), true, cx);
                });
            })
            .child("No items")
            .into_any_element()
    }
}
