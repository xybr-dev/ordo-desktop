//! The Appearance settings: the three text colors, and a background that is a
//! color or a picture (Decisions 100, 224, 225 and 322).

use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use domain::{
    identity::ManagedAssetId,
    themes::{
        Background, ContrastLevel, DegradedCause, FocalPoint, Rgb, ThemeFinding, ThemeSettings,
        contrast_ratio, suggested_backgrounds, suggested_text_colors,
    },
};
use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, canvas, div, img, px, relative, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::Overlay,
    primitives::{Availability, button::Button, focus_visible},
    tokens,
};

use super::{
    ThemeEditor, picture,
    preview::Behind,
    staged::Staged,
    view::{Mark, row},
};
use crate::{
    color_picker::{ColorPicker, PickerEvent, PickerView, hex},
    plate_images,
    songs::import_review::FilePicker,
    track::{Moved, percent, share_of, stepped, track},
};

/// The numbers, after the editor's sections, of the parts here that are
/// scrolled into view one by one, at large text a box being taller than the
/// window. The color rows take the first four.
const COLOR_ROWS: usize = super::SECTIONS;
const MODE_ROW: usize = COLOR_ROWS + 4;
const PICTURE_ROW: usize = MODE_ROW + 1;
const POSITION_ROW: usize = PICTURE_ROW + 1;
const DARKENING_ROW: usize = POSITION_ROW + 1;
/// What one arrow press moves the picture, in percent.
const FOCAL_STEP: i32 = 5;
/// What one step of darkening changes, in percent.
const DARKENING_STEP: u16 = 5;
/// The width of the small picture that is dragged on, before the text scale.
const POSITION_WIDTH: f32 = 280.0;

/// What a color of the Theme is used for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ColorUse {
    Text,
    Labels,
    QuietText,
    /// The background, or what stands in for its picture.
    Background,
}

impl ColorUse {
    const INKS: [Self; 3] = [Self::Text, Self::Labels, Self::QuietText];

    fn of(self, settings: &ThemeSettings) -> Rgb {
        let colors = settings.colors();
        match self {
            Self::Text => colors.text,
            Self::Labels => colors.accent,
            Self::QuietText => colors.muted,
            Self::Background => settings.background().fallback_color(),
        }
    }

    fn set(self, settings: &ThemeSettings, color: Rgb) -> ThemeSettings {
        let mut colors = settings.colors();
        match self {
            Self::Text => colors.text = color,
            Self::Labels => colors.accent = color,
            Self::QuietText => colors.muted = color,
            Self::Background => {
                let background = settings.background().with_fallback(color);
                return settings.with_background(background);
            }
        }
        settings.with_colors(colors)
    }

    /// The selector part, the name and what the color is used for.
    fn copy(self, over_picture: bool) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Text => ("text", "Text", "what is said, sung and read"),
            Self::Labels => ("labels", "Labels", "TUBAG, SALMO"),
            Self::QuietText => ("quiet", "Quiet text", "credits and sources"),
            Self::Background if over_picture => (
                "background",
                "Fallback color",
                "if the picture can\u{2019}t be shown",
            ),
            Self::Background => ("background", "Background color", "behind the text"),
        }
    }
}

/// The color pop-up while it is open.
struct Popup {
    color_use: ColorUse,
    /// The color, the picture and the steps to Undo when it opened, for
    /// Escape.
    color: Rgb,
    picture: Option<ManagedAssetId>,
    before: VecDeque<Staged>,
    _subscriptions: [Subscription; 2],
}

/// What the editor holds for these settings beside what is staged.
pub(super) struct Appearance {
    file_picker: Rc<dyn FilePicker>,
    /// The file dialog and the reading of what it returns. Dropping it, with
    /// the editor, abandons both.
    choosing: Option<Task<()>>,
    /// Why the last file chosen was not taken.
    pub(super) refusal: Option<SharedString>,
    popup: Option<Popup>,
    rows: [FocusHandle; 4],
    /// Where each color row was drawn, which its pop-up opens beside.
    row_bounds: Rc<RefCell<[Bounds<Pixels>; 4]>>,
    position: FocusHandle,
    darkening: FocusHandle,
    /// The row of **Color** and **Picture**, and the picture's buttons.
    modes: FocusHandle,
    buttons: FocusHandle,
    /// Counts presses, so that each drag is its own step.
    presses: u64,
}

impl Appearance {
    pub(super) fn new(file_picker: Rc<dyn FilePicker>, cx: &mut Context<ThemeEditor>) -> Self {
        Self {
            file_picker,
            choosing: None,
            refusal: None,
            popup: None,
            rows: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            row_bounds: Rc::default(),
            position: cx.focus_handle().tab_stop(true),
            darkening: cx.focus_handle().tab_stop(true),
            modes: cx.focus_handle(),
            buttons: cx.focus_handle(),
            presses: 0,
        }
    }
}

/// What is said while the slide a contrast is read from is being drawn.
const CHECKING: &str = "Checking contrast";

/// The words for a contrast (Decision 284), and the end of their selector.
fn verdict(level: ContrastLevel) -> (&'static str, &'static str, &'static str) {
    match level {
        ContrastLevel::Good => ("\u{2713}", "Good contrast", "good"),
        ContrastLevel::Warning => ("\u{25b2}", "Low contrast", "low"),
        ContrastLevel::TooLow => ("\u{25b2}", "Very low contrast", "very-low"),
    }
}

/// One decimal, never rounded up over a threshold.
fn ratio_text(ratio: f64) -> String {
    format!("{:.1} : 1", (ratio * 10.0).floor() / 10.0)
}

fn verdict_color(level: ContrastLevel, palette: &tokens::Palette) -> u32 {
    match level {
        ContrastLevel::Good => palette.text_muted,
        ContrastLevel::Warning => palette.warning,
        ContrastLevel::TooLow => palette.danger,
    }
}

impl ThemeEditor {
    /// The contrast `ink` would have with what is behind the text: over a
    /// picture by the renderer's rule, on the slide shown. `None` until that
    /// slide has been drawn over this picture.
    fn ink_ratio(&self, ink: Rgb, cx: &gpui::App) -> Option<f64> {
        let background = self.staged.settings.background();
        if self.staged.picture().is_some() {
            match self.preview.read(cx).behind(background) {
                Behind::Pending => return None,
                Behind::Picture(text) => return Some(text.worst_contrast(ink)),
                Behind::Fallback => {}
            }
        }
        Some(contrast_ratio(ink, background.fallback_color()))
    }

    /// The contrast of one color; a background is judged by the text color
    /// that reads worst on it.
    pub(super) fn contrast(&self, color_use: ColorUse, cx: &gpui::App) -> Option<f64> {
        let settings = &self.staged.settings;
        if color_use != ColorUse::Background {
            return self.ink_ratio(color_use.of(settings), cx);
        }
        let behind = color_use.of(settings);
        ColorUse::INKS
            .into_iter()
            .map(|ink| contrast_ratio(ink.of(settings), behind))
            .min_by(f64::total_cmp)
    }

    /// The colors to offer; `None` while none can be judged.
    fn suggestions(&self, color_use: ColorUse, cx: &gpui::App) -> Option<Vec<(&'static str, Rgb)>> {
        let settings = &self.staged.settings;
        let offered = if color_use == ColorUse::Background {
            let inks = ColorUse::INKS.map(|ink| ink.of(settings));
            suggested_backgrounds(&inks)
        } else {
            self.ink_ratio(color_use.of(settings), cx)?;
            suggested_text_colors(|color| self.ink_ratio(color, cx))
        };
        let named = offered.into_iter().map(|one| (one.name, one.color));
        Some(named.collect())
    }

    pub(super) fn appearance(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let scale = environment.preferences().scale;
        let inks =
            Vec::from(ColorUse::INKS.map(|color_use| self.color_row(color_use, environment, cx)));
        let background = self.background(environment, cx);
        let panel = div()
            .debug_selector(|| "theme-editor-appearance".into())
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .child(self.boxed(
                ("Text colors", Some("contrast is for the slide shown")),
                environment,
                inks,
            ))
            .child(self.boxed(("Background", None), environment, background));
        vec![panel.into_any_element()]
    }

    /// One color with its name and code; pressing it opens the pop-up.
    fn color_row(
        &self,
        color_use: ColorUse,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let space = scale.apply(tokens::spacing::RELATED);
        let color = color_use.of(&self.staged.settings);
        let (key, title, _) = color_use.copy(self.staged.picture().is_some());
        let level = self.contrast(color_use, cx).map(ContrastLevel::of);
        let words = level.map_or(CHECKING, |level| verdict(level).1);
        let judged = match level {
            Some(level) => {
                let (icon, words, end) = verdict(level);
                div()
                    .debug_selector(move || format!("theme-contrast-{key}-{end}"))
                    .text_color(rgb(verdict_color(level, &palette)))
                    .child(format!("{icon} {words}"))
            }
            None => div()
                .debug_selector(move || format!("theme-contrast-{key}-checking"))
                .text_color(rgb(palette.text_muted))
                .child(CHECKING),
        };
        let square = scale.apply(tokens::density::COMPACT_CONTROL);
        let at = color_use as usize;
        let bounds = self.appearance.row_bounds.clone();
        let line = div()
            .id(("theme-color-row", at))
            .debug_selector(move || format!("theme-color-{key}"))
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(space))
            .p(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(
                canvas(
                    move |drawn, _, _| {
                        if let Some(held) = bounds.borrow_mut().get_mut(at) {
                            *held = drawn;
                        }
                    },
                    |_, (), _, _| (),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .size(px(square))
                    .border(px(tokens::border::SEPARATOR))
                    .border_color(rgb(palette.border_strong))
                    .bg(rgb(hex(color))),
            )
            .child(div().child(title))
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child(color.to_string()),
            )
            .child(judged);
        match self.appearance.rows.get(at) {
            // Ordo Black's colors are only read.
            Some(focus) if self.record.is_some() => {
                let line = line
                    .child(self.follower(COLOR_ROWS + at, focus))
                    .track_focus(focus)
                    .role(Role::Button)
                    .aria_label(format!("{title}, {color}, {words}"))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_color(color_use, window, cx);
                    }));
                focus_visible(line, environment, palette.surface).into_any_element()
            }
            _ => line.into_any_element(),
        }
    }

    fn open_color(&mut self, color_use: ColorUse, window: &mut Window, cx: &mut Context<Self>) {
        if self.record.is_none() || self.appearance.popup.is_some() {
            return;
        }
        let color = color_use.of(&self.staged.settings);
        let overlays = self.overlays.clone();
        let picker = cx.new(|cx| ColorPicker::new(color, overlays, window, cx));
        let told = cx.subscribe(&picker, Self::picked);
        let drawn = cx.observe(&picker, |_, _, cx| cx.notify());
        let at = color_use as usize;
        let anchor = self.appearance.row_bounds.borrow().get(at).copied();
        let focus = picker.read(cx).first_focus();
        let (_, title, _) = color_use.copy(self.staged.picture().is_some());
        let editor = cx.weak_entity();
        let closing = editor.clone();
        let shown = picker.clone();
        let overlay = Overlay::popover(title, anchor.unwrap_or_default())
            .roomy()
            .body(move |environment, _, cx| {
                editor
                    .update(cx, |editor, cx| {
                        editor.picker_body(color_use, &shown, environment, cx)
                    })
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .primary_focus(&focus)
            .on_close(move |window, cx| {
                let closing = closing.clone();
                // What the pop-up said as it closed is heard first.
                window.defer(cx, move |_, cx| {
                    let _ = closing.update(cx, |editor, cx| {
                        editor.appearance.popup = None;
                        editor.merging = None;
                        cx.notify();
                    });
                });
            });
        self.overlays.open(overlay, window, cx);
        self.merging = None;
        self.appearance.popup = Some(Popup {
            color_use,
            color,
            picture: self.staged.picture(),
            before: self.earlier.clone(),
            _subscriptions: [told, drawn],
        });
        cx.notify();
    }

    fn picked(&mut self, _: Entity<ColorPicker>, event: &PickerEvent, cx: &mut Context<Self>) {
        let Some(popup) = &self.appearance.popup else {
            return;
        };
        let color_use = popup.color_use;
        match *event {
            PickerEvent::Picked { color, gesture } => {
                let next = color_use.set(&self.staged.settings, color);
                let next = self.staged.with_settings(next);
                self.stage(next, Some(("color", gesture.into())), cx);
            }
            PickerEvent::Cancelled => {
                let next = color_use.set(&self.staged.settings, popup.color);
                let next = self.staged.with_settings(next);
                if popup.picture != self.staged.picture() {
                    // A picture arrived meanwhile: the steps taken since
                    // stay, so that Undo still reaches the picture before.
                    self.stage(next, None, cx);
                } else if next != self.staged {
                    self.earlier = popup.before.clone();
                    self.staged = next;
                    self.merging = None;
                    self.redraw(cx);
                }
            }
        }
    }

    fn picker_body(
        &mut self,
        color_use: ColorUse,
        picker: &Entity<ColorPicker>,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let (_, title, hint) = color_use.copy(self.staged.picture().is_some());
        let verdict_line = self.contrast(color_use, cx).map(|ratio| {
            let level = ContrastLevel::of(ratio);
            let (icon, words, end) = verdict(level);
            let color = if level == ContrastLevel::Good {
                palette.text
            } else {
                verdict_color(level, &palette)
            };
            div()
                .debug_selector(move || format!("color-verdict-{end}"))
                .text_color(rgb(color))
                .child(format!(
                    "{icon} Contrast {} \u{b7} {words}",
                    ratio_text(ratio)
                ))
                .into_any_element()
        });
        let checking = || {
            div()
                .debug_selector(|| "color-verdict-checking".into())
                .text_color(rgb(palette.text_muted))
                .child(CHECKING)
                .into_any_element()
        };
        let view = PickerView {
            title,
            hint,
            suggestions: self.suggestions(color_use, cx),
            verdict: Some(verdict_line.unwrap_or_else(checking)),
        };
        picker.update(cx, |picker, cx| picker.render_body(view, environment, cx))
    }

    /// Opens a pop-up as its row does, for a test where the row is off screen.
    #[cfg(test)]
    pub(crate) fn open_quiet_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_color(ColorUse::QuietText, window, cx);
    }

    fn background(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let over_picture = self.staged.picture().is_some();
        let modes = [(false, "color", "Color"), (true, "picture", "Picture")].map(
            |(picture, key, label)| {
                let option = Mark {
                    key: format!("background-{key}"),
                    label,
                    name: format!("Background: {label}"),
                    on: picture == over_picture,
                    enabled: self.record.is_some(),
                };
                let activate = move |this: &mut Self, cx: &mut Context<Self>| {
                    if picture {
                        this.use_a_picture(cx);
                    } else {
                        let next = this.staged.color_instead();
                        this.stage(next, None, cx);
                    }
                };
                self.option(option, environment, activate, cx)
            },
        );
        let modes = row(environment, modes);
        let mut rows = vec![self.kept_in_view(MODE_ROW, &self.appearance.modes, modes)];
        if over_picture {
            rows.extend(self.picture_controls(environment, cx));
        }
        if self.appearance.choosing.is_some() {
            rows.push(
                div()
                    .debug_selector(|| "theme-picture-reading".into())
                    .child("Choosing a picture\u{2026}")
                    .into_any_element(),
            );
        }
        if let Some(refusal) = &self.appearance.refusal {
            rows.push(
                div()
                    .debug_selector(|| "theme-picture-refused".into())
                    .text_color(rgb(palette.danger))
                    .child(refusal.clone())
                    .into_any_element(),
            );
        }
        rows.push(self.color_row(ColorUse::Background, environment, cx));
        rows
    }

    /// `row`, scrolled into view when the keyboard enters it.
    fn kept_in_view(&self, at: usize, focus: &FocusHandle, row: AnyElement) -> AnyElement {
        div()
            .relative()
            .track_focus(focus)
            .child(row)
            .child(self.follower(at, focus))
            .into_any_element()
    }

    fn picture_controls(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let background = self.staged.settings.background().clone();
        let name = self
            .staged
            .unsaved_file()
            .map_or_else(|| "Saved picture".to_owned(), |file| file.name.clone());
        let preview = self.preview.read(cx);
        let (findings, unread) = (preview.findings().to_vec(), preview.unread());
        // A 16:9 picture shows whole, so there is nothing to position.
        let cropped = findings
            .iter()
            .any(|finding| matches!(finding, ThemeFinding::NotSixteenByNine { .. }));
        let mut rows = vec![
            div()
                .debug_selector(|| "theme-picture-name".into())
                .child(name)
                .into_any_element(),
        ];
        for finding in findings {
            let (selector, words) = match finding {
                ThemeFinding::Degraded { .. } if unread => (
                    "theme-picture-unread",
                    "This Theme\u{2019}s picture couldn\u{2019}t be read just now. Slides use \
                     the fallback color.",
                ),
                ThemeFinding::Degraded {
                    cause: DegradedCause::Missing,
                    ..
                } => (
                    "theme-picture-missing",
                    "This Theme\u{2019}s picture is missing. Slides use the fallback color \
                     until another one is chosen.",
                ),
                ThemeFinding::Degraded {
                    cause: DegradedCause::Corrupt,
                    ..
                } => (
                    "theme-picture-damaged",
                    "This Theme\u{2019}s picture is damaged. Slides use the fallback color \
                     until another one is chosen.",
                ),
                ThemeFinding::NotSixteenByNine { .. } => (
                    "theme-picture-cropped",
                    "Not 16:9 \u{b7} Parts of this picture will be cropped",
                ),
                ThemeFinding::LowSourceResolution { .. } => (
                    "theme-picture-small",
                    "May look soft on higher-resolution screens",
                ),
                _ => continue,
            };
            rows.push(
                div()
                    .debug_selector(move || selector.into())
                    .text_color(rgb(palette.warning))
                    .child(words)
                    .into_any_element(),
            );
        }
        let replace = {
            let weak = cx.weak_entity();
            Button::new(
                "theme-picture-replace",
                "Choose another\u{2026}",
                environment,
            )
            .on_surface(palette.surface)
            .availability(if self.appearance.choosing.is_none() {
                Availability::Available
            } else {
                Availability::Disabled
            })
            .on_activate(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.choose_picture(cx));
            })
        };
        let remove = {
            let weak = cx.weak_entity();
            Button::new("theme-picture-remove", "Remove picture", environment)
                .on_surface(palette.surface)
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        // The button goes with the picture.
                        this.body.focus(window, cx);
                        let next = this.staged.without_picture();
                        this.stage(next, None, cx);
                    });
                })
        };
        let buttons = row(
            environment,
            [
                div()
                    .debug_selector(|| "theme-picture-replace".into())
                    .child(replace)
                    .into_any_element(),
                div()
                    .debug_selector(|| "theme-picture-remove".into())
                    .child(remove)
                    .into_any_element(),
            ],
        );
        rows.push(self.kept_in_view(PICTURE_ROW, &self.appearance.buttons, buttons));
        if let Background::Image { focal, .. } = background {
            if cropped {
                rows.extend(self.position(focal, environment, cx));
            }
            rows.extend(self.darkening(background.darkening(), environment, cx));
        }
        rows
    }

    /// The picture as cropped, dragged on to choose what of it shows.
    fn position(
        &mut self,
        focal: FocalPoint,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let Some(plate) = self.preview.read(cx).plate() else {
            return Vec::new();
        };
        let image = plate_images::plate_image(&plate, cx);
        let width = scale.apply(POSITION_WIDTH);
        let weak = cx.weak_entity();
        let at = SharedString::from(format!("Left {}%, top {}%", focal.x(), focal.y()));
        let small = track(
            "theme-picture-position",
            "Picture position",
            &self.appearance.position,
            (environment, palette.surface),
            move |moved, _, cx| {
                let _ = weak.update(cx, |this, cx| this.position_moved(moved, cx));
            },
        )
        .aria_value(at.clone())
        .w(px(width))
        .max_w_full()
        .h(px(width * 9.0 / 16.0))
        .bg(rgb(palette.surface_secondary))
        .child(self.follower(POSITION_ROW, &self.appearance.position))
        .children(image.map(|image| img(image).absolute().top_0().left_0().size_full()))
        .child(
            div()
                .absolute()
                .left(relative(f32::from(focal.x()) / 100.0))
                .top(relative(f32::from(focal.y()) / 100.0))
                .ml(px(-6.0))
                .mt(px(-6.0))
                .size(px(12.0))
                .rounded_full()
                .border_2()
                .border_color(rgb(0xffffff))
                .bg(rgb(0x000000)),
        );
        vec![
            div()
                .child("Position: drag, or use the arrow keys")
                .into_any_element(),
            small.into_any_element(),
            div()
                .text_color(rgb(palette.text_muted))
                .child(at)
                .into_any_element(),
        ]
    }

    fn darkening(
        &mut self,
        strength: u8,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let weak = cx.weak_entity();
        let value = SharedString::from(format!("{strength}%"));
        let strip = track(
            "theme-picture-darkening",
            "Darkening",
            &self.appearance.darkening,
            (environment, palette.surface),
            move |moved, _, cx| {
                let _ = weak.update(cx, |this, cx| this.darkening_moved(moved, cx));
            },
        )
        .aria_value(value.clone())
        .aria_numeric_value(strength.into())
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(100.0)
        .w_full()
        .h(px(scale.apply(tokens::density::COMPACT_CONTROL)))
        .border(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border_strong))
        .child(self.follower(DARKENING_ROW, &self.appearance.darkening))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(relative(f32::from(strength) / 100.0))
                .bg(rgb(palette.primary_foreground)),
        );
        vec![
            div().child(format!("Darkening {value}")).into_any_element(),
            strip.into_any_element(),
        ]
    }

    fn position_moved(&mut self, moved: Moved, cx: &mut Context<Self>) {
        let Background::Image { focal, .. } = *self.staged.settings.background() else {
            return;
        };
        let (x, y) = match moved {
            Moved::Pointer { x, y, .. } => (share_of(x, 100), share_of(y, 100)),
            Moved::Step { dx, dy, .. } => (
                stepped(focal.x(), dx * FOCAL_STEP, 100),
                stepped(focal.y(), dy * FOCAL_STEP, 100),
            ),
        };
        let Ok(point) = FocalPoint::new(percent(x), percent(y)) else {
            return;
        };
        let background = self.staged.settings.background().with_focal(point);
        self.drag_to(("position", moved), background, cx);
    }

    fn darkening_moved(&mut self, moved: Moved, cx: &mut Context<Self>) {
        let held = self.staged.settings.background();
        let strength = match moved {
            Moved::Pointer { x, .. } => {
                (share_of(x, 100) + DARKENING_STEP / 2) / DARKENING_STEP * DARKENING_STEP
            }
            Moved::Step { dx, dy, .. } => {
                let step = (dx - dy) * i32::from(DARKENING_STEP);
                stepped(held.darkening(), step, 100)
            }
        };
        let background = held.with_darkening(percent(strength));
        self.drag_to(("darkening", moved), background, cx);
    }

    /// Stages a background from a track: a press or a key starts a step, which
    /// dragging and a held key go on with.
    fn drag_to(
        &mut self,
        (track, moved): (&'static str, Moved),
        background: Background,
        cx: &mut Context<Self>,
    ) {
        if !moved.continues() {
            self.appearance.presses += 1;
        }
        let next = self.staged.with_background(background);
        self.stage(next, Some((track, self.appearance.presses)), cx);
    }

    /// The picture kept aside comes back; with none, one is chosen.
    fn use_a_picture(&mut self, cx: &mut Context<Self>) {
        if self.staged.picture().is_some() {
            return;
        }
        match self.staged.picture_again() {
            Some(next) => self.stage(next, None, cx),
            None => self.choose_picture(cx),
        }
    }

    /// Asks for a picture file and reads it off the GPUI thread. It is stored
    /// by the next **Save**.
    fn choose_picture(&mut self, cx: &mut Context<Self>) {
        if self.record.is_none() || self.appearance.choosing.is_some() {
            return;
        }
        let answer = self.appearance.file_picker.pick_picture(cx);
        self.appearance.refusal = None;
        self.appearance.choosing = Some(cx.spawn(async move |this, cx| {
            let path = answer.await.and_then(|paths| paths.into_iter().next());
            let read = match path {
                Some(path) => Some(
                    cx.background_spawn(async move {
                        picture::read(&path)
                            .map_err(|refusal| refusal.message(&picture::file_name(&path)))
                    })
                    .await,
                ),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.appearance.choosing = None;
                match read {
                    Some(Ok(file)) => {
                        let next = this.staged.with_file(file);
                        this.stage(next, None, cx);
                    }
                    Some(Err(refusal)) => {
                        this.overlays.announce_status(refusal.clone(), cx);
                        this.appearance.refusal = Some(refusal.into());
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
