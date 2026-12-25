//! The body of a pop-up that chooses one color: suggested colors, a field and
//! a hue strip to mix one, and its code. It knows nothing about what the color
//! is for; the owner says what to offer and judges the result.
//!
//! The owner is told of each change. Changes with the same `gesture`, such as
//! one stretch of dragging, are one step.

use domain::themes::{Hsv, Rgb};
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, canvas, div, hsla, linear_color_stop, linear_gradient, px, relative, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{OverlayHost, escape_first},
    primitives::{
        field::{Field, FieldEvent, FieldState},
        focus_visible,
    },
    tokens,
};

use crate::track::{Moved, track};

/// The most suggested colors shown; each has its own place in the Tab order.
const SWATCHES: usize = 8;
/// The width of one suggested color, eight to a row of a roomy popover, before
/// the text scale.
const SWATCH: f32 = 44.0;
/// The height of the field, low enough for a roomy popover to need no scrolling.
const FIELD: f32 = 120.0;
const STRIP: f32 = 16.0;
/// The radius of the ring that marks the place on the field and the strip.
const MARKER: f32 = 7.0;
/// The keyboard's places here: the suggested colors, then the field and the
/// strip.
const FIELD_PART: usize = SWATCHES;
const STRIP_PART: usize = SWATCHES + 1;
const PARTS: usize = SWATCHES + 2;
/// The code field's number among the parts scrolled into view.
const CODE_PART: usize = PARTS;

pub(crate) enum PickerEvent {
    Picked {
        color: Rgb,
        gesture: u32,
    },
    /// Escape: the owner puts back the color it opened with.
    Cancelled,
}

/// What the owner shows around the controls, asked for on each frame.
pub(crate) struct PickerView {
    /// What the color is used for.
    pub(crate) hint: &'static str,
    /// Named colors to offer.
    pub(crate) suggestions: Vec<(&'static str, Rgb)>,
    /// What is said of the color chosen, under its code.
    pub(crate) verdict: Option<AnyElement>,
}

pub(crate) struct ColorPicker {
    color: Rgb,
    /// Where the field and the strip stand. Kept beside the color, which
    /// names more values than they do.
    hsv: Hsv,
    code: FieldState,
    wrong_code: bool,
    gesture: u32,
    parts: [FocusHandle; PARTS],
    /// Holds the keyboard after a press on the pop-up's own background.
    body: FocusHandle,
    revealed: Option<usize>,
    overlays: OverlayHost,
    _code: Subscription,
}

impl EventEmitter<PickerEvent> for ColorPicker {}

/// The color a typed code names, with or without its `#`.
fn parse_code(text: &str) -> Option<Rgb> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    Rgb::parse(&format!("#{digits}")).ok()
}

/// Whether more typing could still make `text` a code.
fn unfinished_code(text: &str) -> bool {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    digits.len() < 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `value` moved by `step`, held between 0 and `end`.
fn stepped(value: u16, step: i32, end: u16) -> u16 {
    let moved = i32::from(value)
        .saturating_add(step)
        .clamp(0, i32::from(end));
    u16::try_from(moved).unwrap_or_default()
}

/// A share of 0 to 1 as a whole number of `end`.
fn share_of(share: f32, end: u16) -> u16 {
    (share.clamp(0.0, 1.0) * f32::from(end)).round() as u16
}

fn hex(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

impl ColorPicker {
    pub(crate) fn new(
        color: Rgb,
        overlays: OverlayHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = FieldState::new(window, cx);
        code.set_value(color.to_string(), window, cx);
        let weak = cx.weak_entity();
        let typed = code.subscribe(cx, move |event, cx| {
            let _ = weak.update(cx, |this: &mut Self, cx| this.typed(event, cx));
        });
        Self {
            color,
            hsv: Hsv::from_rgb(color, 0),
            code,
            wrong_code: false,
            gesture: 0,
            parts: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            body: cx.focus_handle(),
            revealed: None,
            overlays,
            _code: typed,
        }
    }

    /// Where the keyboard starts: the field.
    pub(crate) fn first_focus(&self) -> FocusHandle {
        self.parts[FIELD_PART].clone()
    }

    fn typed(&mut self, event: FieldEvent, cx: &mut Context<Self>) {
        let text = self.code.value(cx);
        let color = parse_code(&text);
        self.wrong_code = match event {
            FieldEvent::Changed => color.is_none() && !unfinished_code(&text),
            FieldEvent::FocusLeft => color.is_none(),
        };
        if event == FieldEvent::Changed
            && let Some(color) = color
            && color != self.color
        {
            self.gesture += 1;
            self.color = color;
            self.hsv = Hsv::from_rgb(color, self.hsv.hue());
            self.emit(cx);
        }
        cx.notify();
    }

    fn emit(&mut self, cx: &mut Context<Self>) {
        let (color, gesture) = (self.color, self.gesture);
        cx.emit(PickerEvent::Picked { color, gesture });
    }

    /// Takes a color chosen other than by typing its code.
    fn choose(&mut self, color: Rgb, hsv: Hsv, window: &mut Window, cx: &mut Context<Self>) {
        self.color = color;
        self.hsv = hsv;
        self.wrong_code = false;
        self.code.set_value(color.to_string(), window, cx);
        self.emit(cx);
        cx.notify();
    }

    /// A press or an arrow key starts a gesture; dragging goes on with it.
    fn began(&mut self, moved: Moved) {
        if !matches!(moved, Moved::Pointer { dragging: true, .. }) {
            self.gesture += 1;
        }
    }

    fn field_moved(&mut self, moved: Moved, window: &mut Window, cx: &mut Context<Self>) {
        self.began(moved);
        let (saturation, brightness) = match moved {
            Moved::Pointer { x, y, .. } => (share_of(x, 100), share_of(1.0 - y, 100)),
            Moved::Step { dx, dy } => (
                stepped(self.hsv.saturation().into(), dx, 100),
                stepped(self.hsv.brightness().into(), -dy, 100),
            ),
        };
        let part = |value: u16| u8::try_from(value).unwrap_or(100);
        let hsv = self.hsv.shaded(part(saturation), part(brightness));
        self.choose(hsv.to_rgb(), hsv, window, cx);
    }

    fn hue_moved(&mut self, moved: Moved, window: &mut Window, cx: &mut Context<Self>) {
        self.began(moved);
        let hue = match moved {
            Moved::Pointer { x, .. } => share_of(x, Hsv::MAXIMUM_HUE),
            Moved::Step { dx, dy } => stepped(self.hsv.hue(), dx - dy, Hsv::MAXIMUM_HUE),
        };
        let hsv = self.hsv.with_hue(hue);
        self.choose(hsv.to_rgb(), hsv, window, cx);
    }

    /// `part`, scrolled into view when the keyboard reaches its `focus`.
    fn followed(
        &self,
        (at, focus): (usize, FocusHandle),
        part: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity();
        div().relative().child(part).child(
            canvas(
                move |bounds, window, cx| {
                    let focused = focus.contains_focused(window, cx);
                    if focused && this.read(cx).revealed != Some(at) {
                        this.update(cx, |this, _| this.revealed = Some(at));
                        let overlays = this.read(cx).overlays.clone();
                        overlays.reveal(bounds, window, cx);
                    }
                },
                |_, (), _, _| (),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    fn swatch(
        &self,
        at: usize,
        (name, color): (&'static str, Rgb),
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let on = color == self.color;
        let square = div()
            .w_full()
            .h(px(scale.apply(tokens::density::COMPACT_CONTROL)))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(if on {
                tokens::border::FOCUS_OUTER
            } else {
                tokens::border::SEPARATOR
            }))
            .border_color(rgb(if on { palette.text } else { palette.border }))
            .bg(rgb(hex(color)));
        let swatch = div()
            .id(("color-swatch", at))
            .debug_selector(move || format!("color-swatch-{name}"))
            .track_focus(&self.parts[at])
            .role(Role::Button)
            .aria_label(format!("{name}, {color}"))
            .aria_selected(on)
            .w(px(scale.apply(SWATCH)))
            .flex()
            .flex_col()
            .items_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.gesture += 1;
                let hsv = Hsv::from_rgb(color, this.hsv.hue());
                this.choose(color, hsv, window, cx);
            }))
            .child(square)
            .child(
                div()
                    .text_size(px(scale.apply(tokens::typography::CAPTION.size)))
                    .child(name),
            );
        let swatch = focus_visible(swatch, environment, palette.surface);
        self.followed((at, self.parts[at].clone()), swatch, cx)
            .into_any_element()
    }

    fn marker(x: f32, y: f32) -> impl IntoElement {
        div()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .ml(px(-MARKER))
            .mt(px(-MARKER))
            .size(px(2.0 * MARKER))
            .rounded_full()
            .border_2()
            .border_color(rgb(0xffffff))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(0x000000)),
            )
    }

    fn field(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let pure = Hsv::new(self.hsv.hue(), 100, 100).to_rgb();
        let weak = cx.weak_entity();
        let value = SharedString::from(format!(
            "Saturation {}%, brightness {}%",
            self.hsv.saturation(),
            self.hsv.brightness()
        ));
        let clear = hsla(0.0, 0.0, 0.0, 0.0);
        let black = hsla(0.0, 0.0, 0.0, 1.0);
        let field = track(
            "color-field",
            "Saturation and brightness",
            &self.parts[FIELD_PART],
            (environment, palette.surface),
            move |moved, window, cx| {
                let _ = weak.update(cx, |this, cx| this.field_moved(moved, window, cx));
            },
        )
        .aria_value(value)
        .w_full()
        .h(px(scale.apply(FIELD)))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(rgb(0xffffff), 0.0),
                    linear_color_stop(rgb(hex(pure)), 1.0),
                )),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(clear, 0.0),
                    linear_color_stop(black, 1.0),
                )),
        )
        .child(Self::marker(
            f32::from(self.hsv.saturation()) / 100.0,
            1.0 - f32::from(self.hsv.brightness()) / 100.0,
        ));
        let focus = self.parts[FIELD_PART].clone();
        self.followed((FIELD_PART, focus), field, cx)
            .into_any_element()
    }

    fn strip(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let weak = cx.weak_entity();
        let pure = |hue: u16| rgb(hex(Hsv::new(hue, 100, 100).to_rgb()));
        // A gradient takes two colors, so the turn is drawn in sixths.
        let sixths = (0..6u16).map(|at| {
            let end = if at == 5 { 0 } else { (at + 1) * 60 };
            div().flex_1().h_full().bg(linear_gradient(
                90.0,
                linear_color_stop(pure(at * 60), 0.0),
                linear_color_stop(pure(end), 1.0),
            ))
        });
        let strip = track(
            "color-hue",
            "Hue",
            &self.parts[STRIP_PART],
            (environment, palette.surface),
            move |moved, window, cx| {
                let _ = weak.update(cx, |this, cx| this.hue_moved(moved, window, cx));
            },
        )
        .aria_value(SharedString::from(format!("{} degrees", self.hsv.hue())))
        .aria_numeric_value(self.hsv.hue().into())
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(Hsv::MAXIMUM_HUE.into())
        .w_full()
        .h(px(scale.apply(STRIP)))
        .flex()
        .children(sixths)
        .child(Self::marker(
            f32::from(self.hsv.hue()) / f32::from(Hsv::MAXIMUM_HUE),
            0.5,
        ));
        let focus = self.parts[STRIP_PART].clone();
        self.followed((STRIP_PART, focus), strip, cx)
            .into_any_element()
    }

    pub(crate) fn render_body(
        &mut self,
        view: PickerView,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let space = scale.apply(tokens::spacing::RELATED_TIGHT);
        let hint = div().font_weight(FontWeight::SEMIBOLD).child(view.hint);
        let offered = !view.suggestions.is_empty();
        let swatches: Vec<AnyElement> = view
            .suggestions
            .into_iter()
            .take(SWATCHES)
            .enumerate()
            .map(|(at, one)| self.swatch(at, one, environment, cx))
            .collect();
        let caption = div().text_color(rgb(palette.text_muted)).child(if offered {
            "Suggested, all easy to read here"
        } else {
            "No suggested color reads well here"
        });
        let code = div().debug_selector(|| "color-code".into()).child(
            Field::new("color-code", "Color code", &self.code, environment)
                .label_hidden()
                .fill()
                .on_surface(palette.surface),
        );
        let code = self.followed((CODE_PART, self.code.focus_handle(cx)), code, cx);
        let wrong = self.wrong_code.then(|| {
            div()
                .debug_selector(|| "color-code-wrong".into())
                .text_color(rgb(palette.danger))
                .child("That isn\u{2019}t a color code. Use # and six of 0 to 9 or a to f.")
        });
        let body = div()
            .debug_selector(|| "color-picker".into())
            .track_focus(&self.body)
            .flex()
            .flex_col()
            .gap(px(space))
            .text_color(rgb(palette.text))
            .child(hint)
            .child(caption)
            .child(div().flex().flex_wrap().gap(px(space)).children(swatches))
            .child(self.field(environment, cx))
            .child(self.strip(environment, cx))
            .child(code)
            .children(wrong)
            .children(view.verdict);
        let weak = cx.weak_entity();
        escape_first(body, move |_, cx: &mut App| {
            let _ = weak.update(cx, |_, cx| cx.emit(PickerEvent::Cancelled));
            // The surface still closes.
            false
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_taken_whole_with_or_without_its_mark() {
        let gold = Rgb::parse("#f4d990").expect("color");
        for text in ["#f4d990", "F4D990", " #F4D990 "] {
            assert_eq!(parse_code(text), Some(gold), "{text}");
        }
        for text in ["", "#", "#f4d99", "#f4d9900", "#gold00", "f4 d9 90"] {
            assert_eq!(parse_code(text), None, "{text}");
        }
        assert!(unfinished_code("#f4d"));
        assert!(!unfinished_code("#go"));
        assert!(!unfinished_code("#f4d9900"));
    }
}
