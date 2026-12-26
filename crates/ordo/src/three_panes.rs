//! A workspace of three panes: the outline, the middle and the details, the
//! last being `DESIGN.md`'s Inspector. It decides which fit beside each other,
//! holds the slideovers for those that do not, and keeps the keyboard's place
//! between the two. What the panes say is the owner's: see [`PaneOwner`].

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use domain::mass_sections::MassItem;
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Pixels, ScrollHandle, SharedString, Styled,
    WeakEntity, Window, canvas, div, px, rgb,
};
use ui::{
    accessibility::RegionRegistry,
    assets::icon,
    environment::{InterfaceScale, UiEnvironment},
    overlay::{Edge, Overlay, OverlayHost, escape_first},
    primitives::button::Button,
    scroll::Scroll,
    tokens,
};

use crate::{
    mass_structure::Outline,
    shell::{INSPECTOR, MAIN_EDITOR, PRIMARY_LIST},
    themes::library::view::reveal,
};

/// How far Up and Down scroll the middle pane, before scaling: about one row.
const LINE_STEP: f32 = 40.0;
/// The outline stops growing here, so that a wide window goes to the middle.
const OUTLINE_WIDTH: f32 = 360.0;
/// A slideover's margins, header and padding, which the outline's own height
/// has to stop short of so that only the outline scrolls.
const SLIDEOVER_CHROME: f32 = 160.0;

/// The narrowest each pane may be, before the Interface scale.
#[derive(Clone, Copy)]
pub(crate) struct Widths {
    pub outline: f32,
    pub middle: f32,
    pub details: f32,
}

/// How many panes fit beside each other. The details pane gives way first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Layout {
    Three,
    Two,
    One,
}

impl Layout {
    fn of(width: f32, scale: InterfaceScale, widths: Widths) -> Self {
        let two = widths.outline + widths.middle;
        if width >= scale.apply(two + widths.details) {
            Self::Three
        } else if width >= scale.apply(two) {
            Self::Two
        } else {
            Self::One
        }
    }
}

/// A pane that may have to be a slideover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Side {
    Outline,
    Details,
}

/// What a pane is drawn with.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    pub environment: UiEnvironment,
    pub palette: tokens::Palette,
    /// Whether this is the details pane, not the middle one.
    details: bool,
    /// Whether the pane is in a slideover, which does its own scrolling.
    pub slid: bool,
}

impl Look {
    fn middle(environment: UiEnvironment) -> Self {
        Self {
            environment,
            palette: tokens::palette(environment.appearance()),
            details: false,
            slid: false,
        }
    }

    fn details(environment: UiEnvironment, slid: bool) -> Self {
        Self {
            details: true,
            slid,
            ..Self::middle(environment)
        }
    }

    /// The look of content in a surface over the page.
    pub(crate) fn overlay(environment: UiEnvironment) -> Self {
        Self::details(environment, true)
    }

    /// What the pane is drawn on.
    pub(crate) fn surface(self) -> u32 {
        match self.details {
            true => self.palette.surface,
            false => self.palette.background,
        }
    }

    pub(crate) fn size(self, value: f32) -> Pixels {
        px(self.environment.preferences().scale.apply(value))
    }

    /// A column of parts that belong together.
    pub(crate) fn stack(self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(self.size(tokens::spacing::RELATED_TIGHT))
    }

    /// The column a whole pane is.
    pub(crate) fn column(self) -> Div {
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(self.size(tokens::spacing::GROUP))
            .text_color(rgb(self.palette.text))
    }

    pub(crate) fn label(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.size(tokens::typography::LABEL.size))
            .text_color(rgb(self.palette.text_muted))
            .child(text.into())
    }

    pub(crate) fn meta(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.size(tokens::typography::META.size))
            .text_color(rgb(self.palette.text_muted))
            .child(text.into())
    }

    pub(crate) fn strong(self, text: impl Into<SharedString>) -> Div {
        div().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }
}

/// What the owner of a three-pane page keeps for it, for one visit.
pub(crate) struct Panes {
    /// Starts the debug selectors and element ids of this page.
    name: &'static str,
    details_title: &'static str,
    widths: Widths,
    overlays: OverlayHost,
    layout: Layout,
    /// The text size of the last width taken, if one has been.
    scale: Option<InterfaceScale>,
    /// The slideover that is open, and its surface.
    side: Option<(Side, usize)>,
    /// How many times each slideover has been opened.
    openings: [usize; 2],
    /// The buttons that open the outline and the details.
    openers: [FocusHandle; 2],
    /// The outline and details panes, while they have a place on the page.
    sides: [FocusHandle; 2],
    middle: FocusHandle,
    middle_scroll: Scroll,
    details_scroll: Scroll,
    /// The parts of the panes, and the one the keyboard is followed in.
    parts: HashMap<SharedString, FocusHandle>,
    revealed: Rc<RefCell<Option<Followed>>>,
    /// How often a slideover drew its pane.
    #[cfg(test)]
    pub(crate) draws: usize,
}

impl Panes {
    pub(crate) fn new(
        name: &'static str,
        details_title: &'static str,
        widths: Widths,
        overlays: OverlayHost,
        cx: &mut App,
    ) -> Self {
        Self {
            name,
            details_title,
            widths,
            overlays,
            layout: Layout::Three,
            scale: None,
            side: None,
            openings: [0; 2],
            openers: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            sides: [(); 2].map(|()| cx.focus_handle()),
            middle: cx.focus_handle(),
            middle_scroll: Scroll::new(),
            details_scroll: Scroll::new(),
            parts: HashMap::new(),
            revealed: Rc::default(),
            #[cfg(test)]
            draws: 0,
        }
    }

    /// Whether the outline pane, and the details pane, hold the keyboard.
    #[cfg(test)]
    pub(crate) fn sides_focused(&self, window: &Window) -> [bool; 2] {
        [0, 1].map(|at| self.sides[at].is_focused(window))
    }

    /// The middle pane's own focus. Its keys scroll it while it holds the
    /// keyboard.
    pub(crate) fn middle_focus(&self) -> &FocusHandle {
        &self.middle
    }

    /// Scrolls the middle pane so that a rectangle of it is in view.
    pub(crate) fn middle_reveal(
        &self,
    ) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let scroll = self.middle_scroll.handle().clone();
        move |bounds, window, _| reveal_part(scroll, bounds, window)
    }

    /// Scrolls the details pane, on the page or `slid` over it, so that a
    /// rectangle of it is in view.
    pub(crate) fn details_reveal(
        &self,
        slid: bool,
    ) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let scroll = self.details_scroll.handle().clone();
        let overlays = self.overlays.clone();
        move |bounds, window, cx| {
            if slid {
                overlays.reveal(bounds, window, cx);
            } else {
                reveal_part(scroll.clone(), bounds, window);
            }
        }
    }

    fn title(&self, side: Side) -> &'static str {
        match side {
            Side::Outline => "Outline",
            Side::Details => self.details_title,
        }
    }
}

/// Gives the details pane the keys that scroll the middle one, while the
/// keyboard is on `pane` or on a control in it that leaves them.
fn details_keys<E: InteractiveElement>(
    element: E,
    pane: FocusHandle,
    scroll: impl Fn(&App) -> Option<ScrollHandle> + 'static,
    line: Pixels,
) -> E {
    element.on_key_down(move |event: &KeyDownEvent, window, cx| {
        let stroke = &event.keystroke;
        if !stroke.modifiers.modified()
            && (pane.within_focused(window, cx) || pane.contains_focused(window, cx))
            && scroll(cx).is_some_and(|scroll| scroll_by_key(&scroll, &stroke.key, line, window))
        {
            cx.stop_propagation();
            window.prevent_default();
        }
    })
}

/// The part that holds the keyboard, as it was last drawn.
struct Followed {
    focus: FocusHandle,
    part: FocusHandle,
    /// Its place in what is scrolled, which scrolling leaves as it is.
    top: Pixels,
    height: Pixels,
    /// Whether the whole of it was in view. Not known on a surface over the
    /// page, which has a scroll of its own.
    seen: bool,
}

impl Followed {
    fn new(
        focus: FocusHandle,
        part: FocusHandle,
        bounds: Bounds<Pixels>,
        scroll: &ScrollHandle,
        slid: bool,
    ) -> Self {
        let view = scroll.bounds();
        Self {
            focus,
            part,
            top: bounds.top() - scroll.offset().y,
            height: bounds.size.height,
            seen: !slid && bounds.top() >= view.top() && bounds.bottom() <= view.bottom(),
        }
    }

    /// Takes the place of `last`, and says whether to scroll to it: the
    /// keyboard has come here, or what changed on the page pushed the part out
    /// of view. One that was scrolled away stays away.
    fn replaces(self, last: &mut Option<Self>) -> bool {
        let scrolls = match last.as_ref().filter(|last| last.focus == self.focus) {
            None => true,
            // The first part that holds the keyboard is the one followed.
            Some(last) if last.part != self.part => return false,
            Some(last) => {
                let moved = (self.top - last.top).abs() > px(0.5)
                    || (self.height - last.height).abs() > px(0.5);
                last.seen && !self.seen && moved
            }
        };
        *last = Some(self);
        scrolls
    }
}

/// Scrolls a pane the least that shows `part`. One taller than the pane is
/// shown from its top, so that a field at its top stays in view.
pub(crate) fn reveal_part(scroll: ScrollHandle, mut part: Bounds<Pixels>, window: &mut Window) {
    part.size.height = part.size.height.min(scroll.bounds().size.height);
    reveal(scroll, part, window);
}

/// Scrolls as `key` asks, and says whether it is a scrolling key.
fn scroll_by_key(scroll: &ScrollHandle, key: &str, line: Pixels, window: &mut Window) -> bool {
    let (mut offset, end) = (scroll.offset(), scroll.max_offset().y);
    // A line is kept in view from the page before.
    let page = (scroll.bounds().size.height - line).max(line);
    // Scrolled down is a negative offset.
    let to = match key {
        "up" => offset.y + line,
        "down" => offset.y - line,
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "home" => px(0.0),
        "end" => -end,
        _ => return false,
    };
    offset.y = to.max(-end).min(px(0.0));
    scroll.set_offset(offset);
    window.refresh();
    true
}

/// An outline's pick: in its slideover, an item closes it and puts the keyboard
/// on the item, in the middle pane.
pub(crate) fn pick_closes<T: PaneOwner>(
    owner: WeakEntity<T>,
) -> impl Fn(&mut Window, &mut App) -> bool {
    move |window, cx| {
        owner
            .update(cx, |owner, cx| {
                // Not whether it is still open: the second click of a double
                // click lands on the slideover as it leaves.
                let slid = !owner.is_fixed(Side::Outline);
                if slid {
                    owner.close_side(window, cx);
                    let middle = owner.panes().middle.clone();
                    middle.focus(window, cx);
                }
                slid
            })
            .unwrap_or(false)
    }
}

/// A page laid out as three panes. It gives the outline and what the other two
/// say; the provided methods do the rest.
pub(crate) trait PaneOwner: Sized + 'static {
    /// What the outline's sections hold.
    type Item: MassItem + Clone + 'static;

    fn panes(&self) -> &Panes;
    fn panes_mut(&mut self) -> &mut Panes;
    fn outline(&self) -> &Entity<Outline<Self::Item>>;
    fn middle(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement;
    fn details(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement;
    /// Gives a slideover's content the page's own keys, as Undo.
    fn slideover_keys(body: Div, cx: &mut Context<Self>) -> Div;

    fn is_fixed(&self, side: Side) -> bool {
        match side {
            Side::Outline => self.panes().layout != Layout::One,
            Side::Details => self.panes().layout == Layout::Three,
        }
    }

    fn opener(&self, side: Side) -> &FocusHandle {
        &self.panes().openers[side as usize]
    }

    /// The panes that need a button to open them.
    fn hidden(&self) -> impl Iterator<Item = Side> + '_ {
        [Side::Outline, Side::Details]
            .into_iter()
            .filter(|side| !self.is_fixed(*side))
    }

    /// The buttons that open the panes with no room of their own.
    fn openers(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> Vec<Div> {
        let palette = tokens::palette(environment.appearance());
        let name = self.panes().name;
        let buttons = self.hidden().map(|side| {
            let owner = cx.weak_entity();
            let title = self.panes().title(side);
            let button = Button::new(title, title, environment)
                .icon(match side {
                    Side::Outline => icon::LIST,
                    Side::Details => icon::SLIDERS_HORIZONTAL,
                })
                .on_surface(palette.surface)
                .track_focus(self.opener(side))
                .on_activate(move |window, cx| {
                    let _ = owner.update(cx, |owner, cx| owner.open_side(side, window, cx));
                });
            div()
                .debug_selector(move || format!("{name}-open-{title}"))
                .child(button)
        });
        buttons.collect()
    }

    fn open_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let overlays = self.panes().overlays.clone();
        if overlays.depth(cx) > 0 {
            return;
        }
        // Where the keyboard goes back to when it closes.
        self.opener(side).clone().focus(window, cx);
        let (body, closed) = (cx.weak_entity(), cx.weak_entity());
        let panes = self.panes_mut();
        panes.openings[side as usize] += 1;
        let opening = panes.openings[side as usize];
        let edge = match side {
            Side::Outline => Edge::Left,
            Side::Details => Edge::Right,
        };
        let overlay = Overlay::side_pane(panes.title(side), edge)
            .body(move |environment, window, cx| {
                body.update(cx, |owner, cx| {
                    side_body(owner, (side, opening), environment, window, cx)
                })
                .unwrap_or_else(|_| div().into_any_element())
            })
            .on_close(move |_, cx| {
                // It may close from inside the owner's own update.
                let closed = closed.clone();
                cx.defer(move |cx| {
                    let _ = closed.update(cx, |owner, cx| {
                        let panes = owner.panes_mut();
                        let latest = panes.openings[side as usize] == opening;
                        if latest && panes.side.is_some_and(|(held, _)| held == side) {
                            panes.side = None;
                        }
                        cx.notify();
                    });
                });
            });
        let id = overlays.open(overlay, window, cx);
        let panes = self.panes_mut();
        panes.side = Some((side, id));
        // On the pane, so the page's keys work before a control has the
        // keyboard.
        panes.sides[side as usize].clone().focus(window, cx);
    }

    /// Closes the slideover, if one is open.
    fn close_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, id)) = self.panes_mut().side.take() {
            self.panes().overlays.clone().close(id, window, cx);
        }
    }

    /// Takes the width the workspace has now, keeping the keyboard somewhere
    /// that is still drawn. Each render calls it first: [`Self::openers`] and
    /// [`Self::columns`] draw what it decided.
    fn arrange(
        &mut self,
        width: f32,
        scale: InterfaceScale,
        regions: &RegionRegistry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let both = [Side::Outline, Side::Details];
        let was = both.map(|side| self.is_fixed(side));
        // A pane's region, not only the pane: F6 rests there when the pane
        // has no control.
        let held = regions.focused_region(window, cx);
        let panes = self.panes_mut();
        let layout = Layout::of(width, scale, panes.widths);
        let moved = std::mem::replace(&mut panes.layout, layout) != layout;
        let before = panes.scale.replace(scale);
        // What has the keyboard may be out of view now.
        if moved || before != Some(scale) {
            panes.revealed.borrow_mut().take();
        }
        for (side, was) in both.into_iter().zip(was) {
            let pane = self.panes().sides[side as usize].clone();
            let region = match side {
                Side::Outline => PRIMARY_LIST,
                Side::Details => INSPECTOR,
            };
            let lost = was && !self.is_fixed(side) && held.as_deref() == Some(region);
            let arriving = before.is_none() && side == Side::Outline && !self.is_fixed(side);
            // A dialog opened with the page keeps the keyboard.
            if lost || (arriving && self.panes().overlays.depth(cx) == 0) {
                let opener = self.opener(side).clone();
                window.defer(cx, move |window, cx| opener.focus(window, cx));
            }
            if arriving {
                // Or the outline would take the keyboard when it is first
                // drawn, which may be long after.
                self.outline()
                    .clone()
                    .update(cx, |outline, _| outline.forget_focus());
            }
            // A pane with a place again has no button: the keyboard on it
            // would leave the page with it.
            if !was && self.is_fixed(side) && self.opener(side).is_focused(window) {
                window.defer(cx, move |window, cx| pane.focus(window, cx));
            }
        }
        if let Some((side, id)) = self.panes().side
            && self.is_fixed(side)
        {
            let pane = self.panes().sides[side as usize].clone();
            // The keyboard stays where it is: in the pane, which keeps its
            // controls in its new place, or on a surface above the slideover.
            let keep = pane.contains_focused(window, cx) || self.panes().overlays.depth(cx) > 1;
            let back = window.focused(cx).filter(|_| keep).unwrap_or(pane);
            let owner = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |owner, cx| {
                    // An earlier render may have asked already.
                    if owner.panes().side == Some((side, id)) {
                        owner.close_side(window, cx);
                        back.focus(window, cx);
                    }
                });
            });
        }
    }

    /// Puts the keyboard back in the outline, or on what stands for it while it
    /// has no place.
    fn return_to_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.panes().side {
            Some((Side::Details, _)) => {
                let pane = self.panes().sides[Side::Details as usize].clone();
                pane.focus(window, cx);
            }
            None if !self.is_fixed(Side::Outline) => {
                self.opener(Side::Outline).clone().focus(window, cx);
            }
            _ => self
                .outline()
                .clone()
                .update(cx, |outline, cx| outline.focus_current(cx)),
        }
    }

    /// The panes that fit, side by side, each an `F6` region of `regions`.
    fn columns(
        &mut self,
        width: f32,
        environment: UiEnvironment,
        gutter: f32,
        regions: &mut RegionRegistry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = Look::middle(environment);
        let scale = environment.preferences().scale;
        let panes = self.panes();
        let (name, widths) = (panes.name, panes.widths);
        let rest = match panes.layout {
            Layout::Three => widths.middle + widths.details,
            Layout::Two | Layout::One => widths.middle,
        };
        let outline_width = (width - scale.apply(rest)).clamp(
            scale.apply(widths.outline),
            scale.apply(OUTLINE_WIDTH.max(widths.outline)),
        );
        // Regions join the F6 cycle in call order, which is reading order. The
        // outline is drawn first too: that drops a selection that is gone.
        let outline = self.is_fixed(Side::Outline).then(|| {
            let outline = self
                .outline()
                .clone()
                .update(cx, |outline, cx| outline.render(environment, window, cx));
            let pane = div()
                .track_focus(&self.panes().sides[Side::Outline as usize])
                .size_full()
                .border_r(px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border))
                .child(outline);
            regions
                .region(PRIMARY_LIST, window, cx)
                .flex_none()
                .h_full()
                .w(px(outline_width))
                .child(pane)
        });
        let content = self.middle(look, window, cx);
        let scroll = self.panes().middle_scroll.clone();
        let pane = div()
            .debug_selector(move || format!("{name}-item-pane"))
            .relative()
            .size_full()
            .child(
                scroll
                    // It covers the pane, so it is what a click reaches.
                    .bounded(
                        div()
                            .id(SharedString::from(format!("{name}-item-scroll")))
                            .track_focus(&self.panes().middle),
                    )
                    .size_full()
                    .p(px(gutter))
                    .child(content),
            )
            .children(scroll.indicator(&format!("{name}-item"), 0.0, window, cx, environment));
        let (keys, keyed) = (
            self.panes().middle.clone(),
            self.panes().middle_scroll.handle().clone(),
        );
        let line = px(scale.apply(LINE_STEP));
        let middle = regions
            .region(MAIN_EDITOR, window, cx)
            // Only while the pane, or its region, has the keyboard itself: a
            // control in it keeps its keys.
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let stroke = &event.keystroke;
                if !stroke.modifiers.modified()
                    && keys.within_focused(window, cx)
                    && scroll_by_key(&keyed, &stroke.key, line, window)
                {
                    cx.stop_propagation();
                    window.prevent_default();
                }
            })
            .flex_1()
            .min_w_0()
            .h_full()
            .child(pane);
        let details = self.is_fixed(Side::Details).then(|| {
            let look = Look::details(environment, false);
            let content = self.details(look, window, cx);
            let scroll = self.panes().details_scroll.clone();
            let pane = div()
                .debug_selector(move || format!("{name}-details-pane"))
                .track_focus(&self.panes().sides[Side::Details as usize])
                .relative()
                .size_full()
                .bg(rgb(look.palette.surface))
                .border_l(px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border))
                .child(
                    scroll
                        .bounded(div().id(SharedString::from(format!("{name}-details-scroll"))))
                        .size_full()
                        .p(px(gutter))
                        .child(content),
                )
                .children(scroll.indicator(
                    &format!("{name}-details"),
                    0.0,
                    window,
                    cx,
                    environment,
                ));
            let keys = self.panes().sides[Side::Details as usize].clone();
            let keyed = self.panes().details_scroll.handle().clone();
            let region = regions.region(INSPECTOR, window, cx);
            details_keys(region, keys, move |_| Some(keyed.clone()), line)
                .flex_none()
                .h_full()
                .w(px(scale.apply(widths.details)))
                .child(pane)
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(outline)
            .child(middle)
            .children(details)
    }

    /// A part of a pane that is scrolled into view when the keyboard arrives
    /// in it.
    fn part(
        &mut self,
        selector: impl Into<SharedString>,
        look: Look,
        content: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selector = selector.into();
        let panes = self.panes_mut();
        let handle = panes
            .parts
            .entry(selector.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let marker = handle.clone();
        let revealed = panes.revealed.clone();
        let overlays = panes.overlays.clone();
        let scroll = match look.details {
            true => panes.details_scroll.handle().clone(),
            false => panes.middle_scroll.handle().clone(),
        };
        let follow = canvas(
            move |bounds, window, cx| {
                let held = window
                    .focused(cx)
                    .filter(|_| marker.contains_focused(window, cx));
                let Some(focus) = held else {
                    return;
                };
                let now = Followed::new(focus, marker, bounds, &scroll, look.slid);
                if now.replaces(&mut revealed.borrow_mut()) {
                    if look.slid {
                        overlays.reveal(bounds, window, cx);
                    } else {
                        reveal_part(scroll.clone(), bounds, window);
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        content
            .debug_selector(move || selector.to_string())
            .track_focus(&handle)
            .relative()
            .child(follow)
            .into_any_element()
    }
}

fn side_body<T: PaneOwner>(
    owner: &mut T,
    (side, opening): (Side, usize),
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    // A pane is drawn once: not on a surface still leaving after it was opened
    // again, and not on any once it has its place back.
    if owner.is_fixed(side) || owner.panes().openings[side as usize] != opening {
        return div().into_any_element();
    }
    #[cfg(test)]
    {
        owner.panes_mut().draws += 1;
    }
    let handle = owner.panes().sides[side as usize].clone();
    let body = match side {
        Side::Outline => {
            let entity = owner.outline().clone();
            let outline = entity.update(cx, |outline, cx| outline.render(environment, window, cx));
            let scale = environment.preferences().scale;
            let height = window.viewport_size().height - px(scale.apply(SLIDEOVER_CHROME));
            let pane = div().track_focus(&handle);
            escape_first(pane, move |window, cx| {
                entity.update(cx, |outline, cx| outline.dismiss(window, cx))
            })
            .flex()
            .flex_col()
            .h(height)
            .child(outline)
        }
        Side::Details => {
            let look = Look::details(environment, true);
            let content = owner.details(look, window, cx);
            let overlays = owner.panes().overlays.clone();
            let line = px(environment.preferences().scale.apply(LINE_STEP));
            let pane = div().track_focus(&handle).child(content);
            details_keys(pane, handle.clone(), move |cx| overlays.body(cx), line)
        }
    };
    T::slideover_keys(body, cx).into_any_element()
}
