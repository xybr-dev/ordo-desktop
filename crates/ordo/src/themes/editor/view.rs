//! How the editor is drawn: its header, the sample slide and the controls.

use domain::themes::{
    Alignment, Background, GroupChange, LetterCase, LineSpacing, Rgb, TextGroup, ThemeSettings,
    Typeface, VerticalPlacement,
};
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, canvas, div, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        Availability,
        button::{Button, Tone},
        selection::{Choice, Select, SelectionState, Tabs},
        truncated,
    },
    tokens,
};

use super::{
    ThemeEditor,
    specimens::{SAMPLES, Sample},
};
use crate::{
    canonical_views::live_viewport,
    commands::registry::{EDIT_SESSION_CONTEXT, Save, Undo},
    themes::library::view::reveal,
};

/// The width of the controls beside the slide, at 100% text.
const CONTROLS: f32 = 440.0;
/// The narrowest slide worth keeping beside the controls, at 100% text.
const SLIDE_MINIMUM: f32 = 420.0;
/// What the header, the sample bar and a note take of the window's height
/// above and below the slide, at 100% text.
const AROUND_SLIDE: f32 = 230.0;
/// The most of the window's height the slide takes when the controls go under
/// it, so that both show.
const STACKED_SLIDE_SHARE: f32 = 0.4;
/// The sizes offered, beside whatever the Theme has now.
const OFFERED_SIZES: [u32; 17] = [
    48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 140, 150, 160, 176, 192, 216,
];

/// The places, after the boxes of controls, that the keyboard scrolls to.
const TABS: usize = 6;
const SAMPLE_BAR: usize = 7;

const WEIGHTS: [(u16, &str); 3] = [(400, "Regular"), (700, "Bold"), (800, "ExtraBold")];

/// The selector part, the title and the hint of a group's box.
fn group_copy(group: TextGroup) -> (&'static str, &'static str, &'static str) {
    match group {
        TextGroup::ResponsesAndPsalm => ("responses", "Responses and psalm", "what the people say"),
        TextGroup::Lyrics => ("lyrics", "Lyrics", "what the people sing"),
        TextGroup::ReadingsAndOther => ("readings", "Readings and other text", "longer text"),
        TextGroup::TitlesAndLabels => ("titles", "Titles and labels", "TUBAG, song titles"),
    }
}

fn hex(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

/// Ctrl+Z and Ctrl+S, on each part of the editor that can hold the keyboard.
fn edit_keys<E: InteractiveElement>(element: E, cx: &mut Context<ThemeEditor>) -> E {
    element
        .key_context(EDIT_SESSION_CONTEXT)
        .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
        .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
}

/// One choice of a row, marked with a check while it is the one in use.
struct Mark {
    /// Tells it from every other choice on the page.
    key: String,
    label: &'static str,
    /// Its accessible name, which says what it is a choice of.
    name: String,
    on: bool,
    enabled: bool,
}

impl ThemeEditor {
    fn option(
        &self,
        option: Mark,
        environment: UiEnvironment,
        activate: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let weak = cx.weak_entity();
        let selector = format!("theme-{}", option.key);
        div()
            .debug_selector(move || selector)
            .child(
                Button::new(
                    SharedString::from(format!("theme-option-{}", option.key)),
                    option.label,
                    environment,
                )
                .name(option.name)
                .current(option.on)
                .icon(icon::CHECK)
                .icon_hidden(!option.on)
                .on_surface(palette.surface)
                .availability(if option.enabled {
                    Availability::Available
                } else {
                    Availability::Disabled
                })
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| activate(this, cx));
                }),
            )
            .into_any_element()
    }

    /// The header the shell draws in place of the workspace's, with `present`
    /// kept at its end.
    pub(crate) fn render_header(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        present: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let space = scale.apply(tokens::spacing::RELATED);
        let name = self.name();

        let library = self.library.clone();
        let back = Button::new("theme-editor-back", "Themes", environment)
            .name("Back to Themes")
            .icon(icon::ARROW_LEFT)
            .quiet()
            .on_surface(palette.surface)
            .track_focus(&self.back)
            .on_activate(move |window, cx| {
                let _ = library.update(cx, |library, cx| library.back(window, cx));
            });
        let title = truncated(
            div()
                .id("theme-editor-title")
                .debug_selector(|| "theme-editor-title".into())
                .min_w_0()
                .truncate()
                .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                .child(name.clone()),
            name,
            environment,
        );
        let unsaved = self.is_dirty().then(|| {
            div()
                .debug_selector(|| "theme-editor-unsaved".into())
                .text_color(rgb(palette.text_muted))
                .child("Unsaved changes")
        });
        let weak = cx.weak_entity();
        let duplicate = Button::new("theme-editor-duplicate", "Duplicate Theme", environment)
            .on_surface(palette.surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.duplicate(window, cx));
            });
        // Ordo Black takes no change, so it has nothing to save.
        let save = self.record.is_some().then(|| {
            let weak = cx.weak_entity();
            let ready = self.is_dirty() && !self.saving && !self.conflicted;
            div().debug_selector(|| "theme-editor-save".into()).child(
                Button::new("theme-editor-save-button", "Save", environment)
                    .tone(Tone::Primary)
                    .on_surface(palette.surface)
                    .availability(if ready {
                        Availability::Available
                    } else {
                        Availability::Disabled
                    })
                    .on_activate(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.save(window, cx));
                    }),
            )
        });
        let row = div()
            .debug_selector(|| "theme-editor-header".into())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(space))
            .px(px(gutter))
            .py(px(space))
            .bg(rgb(palette.surface))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(
                div()
                    .debug_selector(|| "theme-editor-back".into())
                    .child(back),
            )
            .child(title)
            .children(unsaved)
            .child(div().flex_1())
            .child(
                div()
                    .debug_selector(|| "theme-editor-duplicate".into())
                    .child(duplicate),
            )
            .children(save)
            .child(present);
        edit_keys(row, cx).into_any_element()
    }

    /// The page under the header.
    pub(crate) fn render_body(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = scale.apply(tokens::spacing::GROUP);
        if self.pending_focus && self.overlays.depth(cx) == 0 {
            self.pending_focus = false;
            let back = self.back.clone();
            // The header is drawn by this same frame, so focus moves after it.
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| back.focus(window, cx)).ok();
                })
                .detach();
        }
        let viewport = window.viewport_size();
        let width = viewport.width.to_f64() as f32;
        let height = viewport.height.to_f64() as f32;
        let rail = if crate::shell::rail::collapsed(width, scale) {
            crate::shell::rail::collapsed_width(scale)
        } else {
            scale.apply(crate::shell::rail::EXPANDED_WIDTH) + tokens::border::SEPARATOR
        };
        let available = width - rail - 2.0 * gutter;
        let controls_width = scale.apply(CONTROLS);
        let beside = available >= controls_width + gap + scale.apply(SLIDE_MINIMUM);
        let tallest = if beside {
            (height - scale.apply(AROUND_SLIDE)).max(0.0)
        } else {
            height * STACKED_SLIDE_SHARE
        };
        let widest = if beside {
            available - controls_width - gap
        } else {
            available
        };
        let slide_width = widest.min(tallest * 16.0 / 9.0).max(0.0).floor();

        let notes = self.notes(environment, cx);
        // Under each other, the slide comes first so that it is on screen.
        let preview = self.preview_column(slide_width, !beside, environment, cx);
        let controls = self.controls(environment, window, cx);
        let scroll = self.scroll.clone();
        let page = if beside {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(gap))
                .px(px(gutter))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .py(px(gap))
                        .overflow_hidden()
                        .child(preview),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(controls_width))
                        .h_full()
                        .relative()
                        .child(
                            scroll
                                .bounded(div().id("theme-editor-controls"))
                                .size_full()
                                .py(px(gap))
                                .child(controls),
                        )
                        .children(scroll.indicator("theme-editor", 0.0, window, cx, environment)),
                )
        } else {
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    scroll
                        .bounded(div().id("theme-editor-page"))
                        .size_full()
                        .p(px(gutter))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(gap))
                                .child(preview)
                                .child(controls),
                        ),
                )
                .children(scroll.indicator("theme-editor", 0.0, window, cx, environment))
        };
        let body = div()
            .debug_selector(|| "theme-editor".into())
            .track_focus(&self.body)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .text_color(rgb(palette.text))
            .children(notes)
            .child(page);
        edit_keys(body, cx).into_any_element()
    }

    /// What the operator has to know before changing or saving this Theme.
    fn notes(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> Option<Div> {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let name = self.name();
        let strip = |selector: &'static str, text: String| {
            div()
                .debug_selector(move || selector.into())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .px(px(scale.apply(tokens::spacing::GROUP)))
                .py(px(scale.apply(tokens::spacing::RELATED)))
                .bg(rgb(palette.surface_secondary))
                .child(div().min_w_0().child(text))
        };
        let note = if self.record.is_none() {
            strip(
                "theme-editor-read-only",
                format!(
                    "{name} can\u{2019}t be changed. It\u{2019}s the safety Theme every Mass \
                     can fall back on. Duplicate it to make a parish Theme you can edit."
                ),
            )
        } else if self.conflicted {
            let weak = cx.weak_entity();
            let load = Button::new("theme-editor-reload", "Load the saved Theme", environment)
                .on_surface(palette.surface_secondary)
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        // The strip and its button go with the conflict.
                        this.body.focus(window, cx);
                        this.load_saved(cx);
                    });
                });
            strip(
                "theme-editor-conflict",
                format!(
                    "{name} was changed somewhere else, so your changes can\u{2019}t be saved \
                     over it. Duplicate Theme keeps them in a copy."
                ),
            )
            .child(load)
        } else if self.plans > 1 && self.is_dirty() {
            strip(
                "theme-editor-shared",
                format!(
                    "Shared Theme. Saving updates the {} Mass plans that use {name}. To change \
                     only some, use Duplicate Theme.",
                    self.plans
                ),
            )
        } else {
            return None;
        };
        Some(note)
    }

    /// The sample bar and the slide it chooses.
    fn preview_column(
        &mut self,
        width: f32,
        slide_first: bool,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let space = scale.apply(tokens::spacing::RELATED);
        let samples: Vec<AnyElement> = SAMPLES
            .iter()
            .enumerate()
            .map(|(at, sample)| {
                let option = Mark {
                    key: format!("sample-{at}"),
                    label: sample.name,
                    name: format!("Show a sample slide: {}", sample.name),
                    on: at == self.sample,
                    enabled: true,
                };
                self.option(
                    option,
                    environment,
                    move |this, cx| this.show_sample(at, cx),
                    cx,
                )
            })
            .collect();
        let preview = self.preview.read(cx);
        let (frame, overflows) = (preview.frame(), preview.overflows());
        let picture = SAMPLES.get(self.sample).and_then(Sample::picture);
        let slide = match frame {
            Some(frame) => live_viewport(Some(frame), picture, width, None, environment),
            None => div()
                .w(px(width))
                .h(px(width * 9.0 / 16.0))
                .bg(rgb(palette.surface_secondary))
                .into_any_element(),
        };
        let bar = div().flex().flex_wrap().gap(px(space)).children(samples);
        let slide = div()
            .debug_selector(|| "theme-editor-slide".into())
            .flex_none()
            .w(px(width))
            .child(slide);
        let overflow = overflows.then(|| {
            div()
                .debug_selector(|| "theme-editor-overflow".into())
                .child("This sample doesn\u{2019}t fit on one slide with these settings.")
        });
        let column = div().flex().flex_col().gap(px(space));
        if slide_first {
            // The bar is then inside the page that scrolls.
            let bar = self.followed(SAMPLE_BAR, bar);
            column.child(slide).children(overflow).child(bar)
        } else {
            column.child(bar).child(slide).children(overflow)
        }
    }

    /// The three tabs and what the chosen one holds.
    fn controls(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = scale.apply(tokens::spacing::GROUP);
        let weak = cx.weak_entity();
        let tabs = Tabs::new(
            "theme-editor-tabs",
            "Theme settings",
            &self.tabs,
            environment,
        )
        .on_surface(palette.background)
        .on_select(move |_, _, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let panel: Vec<AnyElement> = match self.tabs.selected(cx) {
            Some(1) => vec![self.appearance(environment)],
            Some(2) => self.layout(environment, cx),
            _ => self.typography(environment, window, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(gap))
            .child(self.followed(TABS, div().child(tabs)))
            .children(panel)
    }

    /// A titled box of controls, scrolled into view when the keyboard enters.
    fn section(
        &self,
        at: usize,
        (title, hint): (&'static str, Option<&'static str>),
        environment: UiEnvironment,
        rows: Vec<AnyElement>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let space = scale.apply(tokens::spacing::RELATED);
        let frame = div()
            .flex()
            .flex_col()
            .gap(px(space))
            .p(px(space))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface));
        let hint = hint.map(|hint| div().text_color(rgb(palette.text_muted)).child(hint));
        let heading = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap(px(space))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(hint);
        self.followed(at, frame)
            .child(heading)
            .children(rows)
            .into_any_element()
    }

    /// `part`, scrolled into view when the keyboard enters it.
    fn followed(&self, at: usize, part: Div) -> Div {
        let Some(handle) = self.sections.get(at) else {
            return part;
        };
        let marker = handle.clone();
        let revealed = self.revealed.clone();
        let scroll = self.scroll.handle().clone();
        let follow = canvas(
            move |bounds, window, cx| {
                if marker.contains_focused(window, cx) && revealed.get() != Some(at) {
                    revealed.set(Some(at));
                    reveal(scroll.clone(), bounds, window);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        part.relative().track_focus(handle).child(follow)
    }

    fn typography(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut sections: Vec<AnyElement> = TextGroup::ALL
            .into_iter()
            .enumerate()
            .map(|(at, group)| {
                let rows = self.group_rows(group, environment, window, cx);
                let (_, title, hint) = group_copy(group);
                self.section(at, (title, Some(hint)), environment, rows)
            })
            .collect();
        let held = self.staged.line_spacing();
        let spacings = [
            (LineSpacing::Tight, "tight", "Tight"),
            (LineSpacing::Normal, "normal", "Normal"),
            (LineSpacing::Loose, "loose", "Loose"),
        ]
        .map(|(spacing, key, label)| {
            let option = Mark {
                key: format!("spacing-{key}"),
                label,
                name: format!("Line spacing: {label}"),
                on: spacing == held,
                enabled: self.record.is_some(),
            };
            let activate = move |this: &mut Self, cx: &mut Context<Self>| {
                let next = this.staged.with_line_spacing(spacing);
                this.change(next, cx);
            };
            self.option(option, environment, activate, cx)
        });
        let rows = vec![row(environment, spacings)];
        sections.push(self.section(4, ("Line spacing", None), environment, rows));
        sections
    }

    fn group_rows(
        &mut self,
        group: TextGroup,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let style = self.staged.group(group);
        let faces = [
            (Typeface::AtkinsonHyperlegibleNext, "atkinson", "Atkinson"),
            (Typeface::EbGaramond, "garamond", "EB Garamond"),
        ]
        .map(|(face, part, label)| {
            let on = face == style.typeface;
            let change = GroupChange::Typeface(face);
            self.group_option(group, part, label, on, change, environment, cx)
        });
        let cases = [
            (LetterCase::AsTyped, "as-typed", "As typed"),
            (LetterCase::Capitals, "capitals", "CAPITALS"),
        ]
        .map(|(case, part, label)| {
            let on = case == style.letter_case;
            let change = GroupChange::LetterCase(case);
            self.group_option(group, part, label, on, change, environment, cx)
        });
        let (lightest, heaviest) = style.typeface.weights();
        let weights: Vec<AnyElement> = WEIGHTS
            .into_iter()
            .filter(|(weight, _)| (lightest..=heaviest).contains(weight))
            .map(|(weight, label)| {
                let on = weight == style.weight;
                let change = GroupChange::Weight(weight);
                let part = format!("weight-{weight}");
                self.group_option(group, &part, label, on, change, environment, cx)
            })
            .collect();
        let mut rows = vec![
            row(environment, faces.into_iter().chain(cases)),
            row(
                environment,
                std::iter::once(div().child("Weight").into_any_element()).chain(weights),
            ),
        ];
        let sizes = if group.has_size_range() {
            let largest = self.size(group, true, "Largest size", environment, window, cx);
            let smallest = self.size(group, false, "Smallest size", environment, window, cx);
            let to = div().child("to").into_any_element();
            vec![largest, to, smallest]
        } else {
            vec![self.size(group, true, "Size", environment, window, cx)]
        };
        let label = div().child("Size").into_any_element();
        rows.push(row(environment, std::iter::once(label).chain(sizes)));
        if group == TextGroup::TitlesAndLabels {
            rows.push(
                div()
                    .child("As typed and CAPITALS change the titles only.")
                    .into_any_element(),
            );
        }
        rows
    }

    /// A choice that changes every kind of text of `group`.
    #[allow(clippy::too_many_arguments)]
    fn group_option(
        &self,
        group: TextGroup,
        part: &str,
        label: &'static str,
        on: bool,
        change: GroupChange,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, title, _) = group_copy(group);
        let option = Mark {
            key: format!("{key}-{part}"),
            label,
            name: format!("{title}: {label}"),
            on,
            enabled: self.record.is_some(),
        };
        let activate = move |this: &mut Self, cx: &mut Context<Self>| {
            this.change_group(group, change, cx);
        };
        self.option(option, environment, activate, cx)
    }

    /// One size of a group: its largest, or else its smallest.
    fn size(
        &mut self,
        group: TextGroup,
        largest: bool,
        label: &'static str,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, title, _) = group_copy(group);
        let end = if largest { "largest" } else { "smallest" };
        let held = self.staged.group(group);
        let current = if largest { held.largest } else { held.smallest };
        let selector = format!("theme-{key}-{end}");
        let shown = div().debug_selector(move || selector);
        if self.record.is_none() {
            return shown.child(current.to_string()).into_any_element();
        }
        let sizes = size_choices(&self.staged, group, largest);
        let selected = sizes.iter().position(|&size| size == current);
        let choices: Vec<Choice> = sizes
            .iter()
            .map(|size| Choice::new(size.to_string()))
            .collect();
        let id = SharedString::from(format!("theme-size-{key}-{end}"));
        let state = SelectionState::keyed(id.clone(), choices.clone(), selected, window, cx);
        state.set_choices(choices, window, cx);
        if let Some(at) = selected
            && state.selected(cx) != Some(at)
        {
            state.select(at, cx);
        }
        let weak = cx.weak_entity();
        let select = Select::new(id, format!("{label}, {title}"), &state, environment)
            .value_only()
            .on_surface(tokens::palette(environment.appearance()).surface)
            .on_select(move |chosen, _, cx| {
                let Some(&size) = chosen.and_then(|at| sizes.get(at)) else {
                    return;
                };
                let _ = weak.update(cx, |this, cx| {
                    let held = this.staged.group(group);
                    let change = if largest {
                        GroupChange::Sizes {
                            largest: size,
                            smallest: held.smallest,
                        }
                    } else {
                        GroupChange::Sizes {
                            largest: held.largest,
                            smallest: size,
                        }
                    };
                    this.change_group(group, change, cx);
                });
            });
        shown.child(select).into_any_element()
    }

    fn layout(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let held = self.staged.layout();
        let enabled = self.record.is_some();
        let alignments = [
            (Alignment::Centered, "centered", "Centered"),
            (Alignment::Left, "left", "Left"),
        ]
        .map(|(alignment, key, label)| {
            let option = Mark {
                key: format!("align-{key}"),
                label,
                name: format!("Alignment: {label}"),
                on: alignment == held.alignment,
                enabled,
            };
            let activate = move |this: &mut Self, cx: &mut Context<Self>| {
                let mut layout = this.staged.layout();
                layout.alignment = alignment;
                let next = this.staged.with_layout(layout);
                this.change(next, cx);
            };
            self.option(option, environment, activate, cx)
        });
        let placements = [
            (VerticalPlacement::Middle, "middle", "Middle"),
            (VerticalPlacement::Upper, "upper", "Upper"),
        ]
        .map(|(placement, key, label)| {
            let option = Mark {
                key: format!("place-{key}"),
                label,
                name: format!("Placement: {label}"),
                on: placement == held.placement,
                enabled,
            };
            let activate = move |this: &mut Self, cx: &mut Context<Self>| {
                let mut layout = this.staged.layout();
                layout.placement = placement;
                let next = this.staged.with_layout(layout);
                this.change(next, cx);
            };
            self.option(option, environment, activate, cx)
        });
        let alignment = vec![row(environment, alignments)];
        let placement = vec![row(environment, placements)];
        vec![
            self.section(
                0,
                ("Alignment of lyrics and responses", None),
                environment,
                alignment,
            ),
            self.section(1, ("Placement", None), environment, placement),
        ]
    }

    /// The colors and background as they are, not changed here.
    fn appearance(&self, environment: UiEnvironment) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let colors = self.staged.colors();
        let swatch = |label: &'static str, color: Rgb| {
            let value = format!("#{:06x}", hex(color));
            let square = scale.apply(tokens::density::DEFAULT_CONTROL);
            row(
                environment,
                [
                    div()
                        .size(px(square))
                        .border(px(tokens::border::SEPARATOR))
                        .border_color(rgb(palette.border))
                        .bg(rgb(hex(color)))
                        .into_any_element(),
                    div().child(label).into_any_element(),
                    div()
                        .text_color(rgb(palette.text_muted))
                        .child(value)
                        .into_any_element(),
                ],
            )
        };
        let background = match self.staged.background() {
            Background::Solid(color) => swatch("Background color", *color),
            Background::Image { fallback, .. } => swatch(
                "Picture, over this color if it can\u{2019}t be read",
                *fallback,
            ),
        };
        let rows = vec![
            swatch("Text", colors.text),
            swatch("Labels", colors.accent),
            swatch("Quiet text", colors.muted),
            background,
            div()
                .child("Colors and the background can\u{2019}t be changed here yet.")
                .into_any_element(),
        ];
        div()
            .debug_selector(|| "theme-editor-appearance".into())
            .child(self.section(5, ("Colors and background", None), environment, rows))
            .into_any_element()
    }
}

/// A line of controls that wraps rather than cutting any off.
fn row(environment: UiEnvironment, children: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .children(children)
        .into_any_element()
}

/// The sizes a group can be given at one end, the current one among them. A
/// group with two sizes offers none that would move the other one.
fn size_choices(settings: &ThemeSettings, group: TextGroup, largest: bool) -> Vec<u32> {
    let held = settings.group(group);
    let takes = |size: u32| {
        let crosses = if largest {
            size < held.smallest
        } else {
            size > held.largest
        };
        if group.has_size_range() && crosses {
            return false;
        }
        let change = if largest {
            GroupChange::Sizes {
                largest: size,
                smallest: held.smallest,
            }
        } else {
            GroupChange::Sizes {
                largest: held.largest,
                smallest: size,
            }
        };
        // A size past a limit comes back as another one.
        settings.with_group(group, change).is_ok_and(|next| {
            let next = next.group(group);
            (if largest { next.largest } else { next.smallest }) == size
        })
    };
    let mut sizes: Vec<u32> = OFFERED_SIZES
        .into_iter()
        .filter(|&size| takes(size))
        .collect();
    sizes.push(if largest { held.largest } else { held.smallest });
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

#[cfg(test)]
mod tests {
    use domain::themes::ordo_black;

    use super::*;

    #[test]
    fn a_size_is_offered_only_on_its_own_side_of_the_other_one() {
        let black = ordo_black();
        let settings = black.settings();
        let ranged = TextGroup::ALL
            .into_iter()
            .filter(|group| group.has_size_range());
        for group in ranged {
            let held = settings.group(group);
            let largest = size_choices(settings, group, true);
            let smallest = size_choices(settings, group, false);
            assert!(largest.iter().all(|&size| size >= held.smallest));
            assert!(smallest.iter().all(|&size| size <= held.largest));
            assert!(largest.len() > 1 && smallest.len() > 1);
        }
    }
}
