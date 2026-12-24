//! The slide navigator and the Inspector of the Lyrics task.
//!
//! Every slide of the selected section is a thumbnail of the canonical frame
//! the congregation would see. Frames are composed off the GPUI thread and
//! cached by (header, body); a section change drops requests nobody waits for
//! any more. Selecting a thumbnail selects the slide's lines in the editor,
//! and the one Inspector describes the selected slide.

use std::{collections::HashSet, sync::Arc};

use domain::{
    pagination::{slide_body, slides},
    song_library::{ArrangementLyrics, PaginationState},
};
use gpui::{
    AnyElement, App, Context, Div, InteractiveElement, IntoElement, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, WeakEntity, Window, canvas, div, prelude::*, px, rgb,
};
use rendering::{TemplateContent, TemplateKind};
use ui::{
    environment::UiEnvironment,
    overlay::Overlay,
    primitives::{button::Button, focus_visible},
    tokens,
};

use super::{
    editor::ArrangementEditor,
    fit::{inspector_warning, inspector_words, slide_label, warning_icon},
    panes::{column, head, reveal, section_name},
    view::EDITOR_FRAME_CAPACITY,
};
use crate::canonical_views::live_viewport;

/// The width of every thumbnail in the navigator, before the Interface scale.
/// Its height is 9/16 of it. One size for a lone slide and a full row alike.
pub const THUMBNAIL_WIDTH: f32 = 160.0;

/// The width of the Inspector's preview, before the Interface scale.
pub const PREVIEW_WIDTH: f32 = 240.0;

/// The title of the Inspector slideover and its opening button.
pub const INSPECTOR: &str = "Inspector";

/// What a composed frame is cached under: the section name and the slide's
/// rendered body.
pub type FrameKey = (Option<String>, String);

/// What the navigator and the Inspector say about the selected slide.
struct Selected {
    section: String,
    /// The section's own label: a section without one has no header on its
    /// frame, and its placeholder name is never composed into a slide.
    label: Option<String>,
    first_lines: Vec<String>,
    slide: usize,
    count: usize,
    bodies: Vec<String>,
    /// The selected section's own pagination review state.
    pagination: PaginationState,
}

impl Selected {
    fn key(&self, slide: usize) -> FrameKey {
        (self.label.clone(), self.bodies[slide].clone())
    }
}

/// The selected section's slides, from the text now in the editor.
fn selected(editor: &ArrangementEditor, content: &ArrangementLyrics, cx: &App) -> Option<Selected> {
    let at = content
        .sections
        .iter()
        .position(|section| Some(section.id) == editor.lyrics.selected)?;
    let text = editor
        .lyrics
        .area
        .as_ref()
        .map(|area| area.value(cx).to_string())
        .unwrap_or_else(|| content.sections[at].lyrics.clone());
    let generated = slides(&text);
    let bodies: Vec<String> = generated
        .iter()
        .map(|source| slide_body(&text, source))
        .collect();
    let first_lines = bodies
        .iter()
        .map(|body| body.lines().next().unwrap_or_default().trim().to_owned())
        .collect();
    Some(Selected {
        section: section_name(&content.sections, at),
        label: content.sections[at].label.clone(),
        first_lines,
        slide: editor.lyrics.slide.min(generated.len().saturating_sub(1)),
        count: generated.len(),
        bodies,
        pagination: content.sections[at].pagination,
    })
}

/// Starts composing the selected section's slides that nothing holds yet and
/// drops the requests of other sections.
pub(super) fn request_frames(
    editor: &mut ArrangementEditor,
    content: &ArrangementLyrics,
    cx: &mut Context<ArrangementEditor>,
) {
    let Some(chosen) = selected(editor, content, cx) else {
        editor.lyrics.pending.clear();
        return;
    };
    let wanted: Vec<FrameKey> = (0..chosen.count).map(|slide| chosen.key(slide)).collect();
    compose_frames(editor, wanted, cx);
}

/// Starts composing the wanted frames that nothing holds yet and drops the
/// requests nobody waits for any more. Composition runs off the GPUI thread;
/// both tasks share the one cache.
///
/// `wanted` is in the order the operator needs the frames. A request is cut at
/// the cache's capacity, so it can never evict its own members: the frames
/// past the cut stay placeholders. Frames already held are marked recent, so
/// what is on screen is the last thing the cache lets go of.
pub(crate) fn compose_frames(
    editor: &mut ArrangementEditor,
    wanted: Vec<FrameKey>,
    cx: &mut Context<ArrangementEditor>,
) {
    let faces = crate::typefaces::slide_faces(cx);
    compose_missing(
        &mut editor.lyrics.frames,
        &mut editor.lyrics.pending,
        wanted,
        EDITOR_FRAME_CAPACITY,
        true,
        |stored, content| {
            let faces = faces.clone();
            cx.spawn(async move |editor, cx| {
                let composed = cx
                    .background_executor()
                    .spawn(async move { rendering::compose(&content, &faces.theme().await) })
                    .await;
                let _ = editor.update(cx, |editor, cx| {
                    editor.lyrics.pending.remove(&stored);
                    if composed.is_err() {
                        editor.lyrics.failed.insert(stored.clone());
                    } else {
                        editor.lyrics.failed.remove(&stored);
                    }
                    editor.lyrics.frames.insert(stored, composed.map(Arc::new));
                    if let Some(content) = editor.content(cx) {
                        editor.refresh_unrenderable(&content);
                    }
                    cx.notify();
                });
            })
        },
    );
}

/// The one place a canonical Lyrics frame's content is decided (header, body,
/// no footer, no image), shared by the editor's thumbnails and History's
/// Slides tab so the two can never compose different frames.
///
/// Cuts `wanted` (deduplicated, in order) at `capacity`, optionally drops the
/// `pending` requests nobody waits for any more (`prune`), and calls `spawn`
/// with the key and content of every frame nothing holds or composes yet; the
/// task it returns is kept in `pending` until its owner removes it.
pub(crate) fn compose_missing(
    frames: &mut rendering::FrameCache<FrameKey>,
    pending: &mut std::collections::HashMap<FrameKey, gpui::Task<()>>,
    wanted: Vec<FrameKey>,
    capacity: usize,
    prune: bool,
    mut spawn: impl FnMut(FrameKey, TemplateContent) -> gpui::Task<()>,
) {
    let mut seen = HashSet::new();
    let wanted: Vec<FrameKey> = wanted
        .into_iter()
        .filter(|key| seen.insert(key.clone()))
        .take(capacity)
        .collect();
    if prune {
        let keep: HashSet<&FrameKey> = wanted.iter().collect();
        pending.retain(|key, _| keep.contains(key));
    }
    for key in wanted {
        if frames.get(&key).is_some() || pending.contains_key(&key) {
            continue;
        }
        let content = TemplateContent {
            kind: TemplateKind::Lyrics,
            header: key.0.clone(),
            body: key.1.clone(),
            footer: None,
            image: None,
        };
        let task = spawn(key.clone(), content);
        pending.insert(key, task);
    }
}

/// A slide tile's role and accessible name; `name` says which slide it is.
pub(crate) fn slide_semantics(
    editor: &ArrangementEditor,
    tile: Stateful<Div>,
    key: &FrameKey,
    name: String,
) -> Stateful<Div> {
    tile.role(Role::ListItem)
        .aria_label(slide_label(name, editor.slide_does_not_fit(key)))
}

/// The line under a thumbnail: its number, the warning when it does not fit,
/// and its first line.
pub(crate) fn caption(
    number: usize,
    first_line: &str,
    warning: Option<String>,
    environment: UiEnvironment,
) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let text = first_line.to_owned();
    div()
        .flex()
        .items_center()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(palette.text_muted))
        .child(
            div()
                .flex_none()
                .debug_selector(move || format!("caption-number-{number}"))
                .child(number.to_string()),
        )
        .children(warning.map(|selector| {
            div()
                .flex_none()
                .debug_selector(move || selector)
                .child(warning_icon(environment))
        }))
        .child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector(move || format!("caption-line-{number}"))
                .child(text),
        )
}

/// A frame box of `width`: the composed frame when it is ready, else an empty
/// box of the same size.
pub(crate) fn picture(
    editor: &ArrangementEditor,
    key: &FrameKey,
    width: f32,
    environment: UiEnvironment,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    match editor.lyrics.frames.peek(key) {
        Some(rendering::FrameEntry::Ready(frame)) => {
            live_viewport(Some(frame.clone()), None, width, None, environment)
        }
        _ => div()
            .w(px(width))
            .h(px(width * 9.0 / 16.0))
            .rounded(px(tokens::radius::SLIDE_VIEWPORT))
            .bg(rgb(palette.surface_secondary))
            .into_any_element(),
    }
}

/// The wrapping row of thumbnails of the selected section.
pub(super) fn thumbnails(
    editor: &ArrangementEditor,
    weak: &WeakEntity<ArrangementEditor>,
    content: &ArrangementLyrics,
    environment: UiEnvironment,
    cx: &App,
) -> Option<AnyElement> {
    let chosen = selected(editor, content, cx).filter(|chosen| chosen.count > 0)?;
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let width = scale.apply(THUMBNAIL_WIDTH);
    let tiles = (0..chosen.count).map(|slide| {
        let choose = weak.clone();
        let current = slide == chosen.slide;
        let key = chosen.key(slide);
        let unfit = editor.slide_does_not_fit(&key);
        let tile = div().id(("arrangement-thumbnail", slide));
        let tile = slide_semantics(editor, tile, &key, format!("Slide {}", slide + 1))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .cursor_pointer()
            .when_some(editor.lyrics.thumbs.get(slide), |tile, handle| {
                tile.track_focus(handle)
            })
            .relative()
            .when(editor.lyrics.reveal_thumb == Some(slide), |tile| {
                let body = editor.body.clone();
                tile.child(
                    canvas(
                        move |bounds, window, cx| reveal(&body, bounds, window, cx),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .aria_selected(current)
            .on_click(move |_, window, cx| {
                let _ = choose.update(cx, |editor, cx| editor.select_slide(slide, window, cx));
            })
            .child(
                div()
                    .debug_selector(move || format!("thumb-{slide}"))
                    .flex_none()
                    .w(px(width))
                    .h(px(width * 9.0 / 16.0))
                    .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                    .border(px(tokens::border::SEPARATOR))
                    .border_color(rgb(if current {
                        tokens::color::PRIMARY
                    } else {
                        palette.border
                    }))
                    // The frame sits inside the border, not over it.
                    .child(picture(
                        editor,
                        &key,
                        width - 2.0 * tokens::border::SEPARATOR,
                        environment,
                    )),
            )
            .child(caption(
                slide + 1,
                &chosen.first_lines[slide],
                unfit.then(|| format!("thumb-warning-{slide}")),
                environment,
            ));
        focus_visible(tile, environment, palette.background)
    });
    Some(
        div()
            .debug_selector(|| "arrangement-thumbnails".into())
            .flex()
            .flex_wrap()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .children(tiles)
            .into_any_element(),
    )
}

/// The pagination state in the operator's words.
pub fn pagination_label(state: PaginationState) -> &'static str {
    match state {
        PaginationState::Draft => "Draft",
        PaginationState::Approved => "Approved",
        PaginationState::NeedsReview => "Needs review",
    }
}

/// The Inspector's content: the selected slide, larger, and what is known of
/// it.
pub(super) fn inspector_body(
    editor: &ArrangementEditor,
    content: &ArrangementLyrics,
    environment: UiEnvironment,
    cx: &App,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let Some(chosen) = selected(editor, content, cx).filter(|chosen| chosen.count > 0) else {
        return div()
            .text_color(rgb(palette.text_muted))
            .child("Nothing to inspect yet.")
            .into_any_element();
    };
    let row = |label: &'static str, value: String| {
        div()
            .flex()
            .justify_between()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .child(div().text_color(rgb(palette.text_muted)).child(label))
            .child(div().text_color(rgb(palette.text)).child(value))
    };
    let key = chosen.key(chosen.slide);
    let words = editor.slide_verdict(&key).and_then(inspector_words);
    column(environment)
        .child(
            div()
                .debug_selector(|| "inspector-preview".into())
                .child(picture(
                    editor,
                    &key,
                    scale.apply(PREVIEW_WIDTH),
                    environment,
                )),
        )
        .children(
            words
                .as_ref()
                .and_then(|words| inspector_warning(words, environment)),
        )
        .child(
            div()
                .debug_selector(|| "inspector-meta".into())
                .flex()
                .flex_col()
                .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                .child(row("Section", chosen.section.clone()))
                .child(row(
                    "Position",
                    format!("Slide {} of {}", chosen.slide + 1, chosen.count),
                ))
                .child(row(
                    "Pagination",
                    words
                        .as_ref()
                        .and_then(|words| words.pagination.clone())
                        .unwrap_or_else(|| pagination_label(chosen.pagination).to_owned()),
                ))
                .children(words.and_then(|words| words.size).map(|size| {
                    let shown = size.clone();
                    row("Lyric size", size)
                        .debug_selector(move || format!("inspector-lyric-size-{shown}"))
                })),
        )
        .into_any_element()
}

/// The Inspector pane of a wide window.
pub(super) fn inspector_pane(
    editor: &ArrangementEditor,
    content: &ArrangementLyrics,
    environment: UiEnvironment,
    cx: &App,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    column(environment)
        .debug_selector(|| "arrangement-inspector".into())
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(head(INSPECTOR, environment))
                .children(
                    selected(editor, content, cx)
                        .filter(|chosen| chosen.count > 0)
                        .map(|chosen| {
                            div()
                                .debug_selector(|| "inspector-slide".into())
                                .text_size(px(scale.apply(tokens::typography::META.size)))
                                .text_color(rgb(palette.text_muted))
                                .child({
                                    let (slide, count) = (chosen.slide + 1, chosen.count);
                                    // The selector carries what is read, so a
                                    // test can check which slide is named.
                                    div()
                                        .debug_selector(move || {
                                            format!("inspector-slide-{slide}-of-{count}")
                                        })
                                        .child(format!("Slide {slide} of {count}"))
                                })
                        }),
                ),
        )
        .child(inspector_body(editor, content, environment, cx))
        .into_any_element()
}

/// The button of a narrow window that opens the Inspector as a slideover.
pub(crate) fn inspector_button(
    weak: &WeakEntity<ArrangementEditor>,
    environment: UiEnvironment,
) -> Button {
    let weak = weak.clone();
    let palette = tokens::palette(environment.appearance());
    Button::new("arrangement-inspector-button", INSPECTOR, environment)
        .on_surface(palette.background)
        .on_activate(move |window, cx| open_inspector(&weak, window, cx))
}

/// Opens the Inspector as a labelled slideover whose body follows the
/// editor.
fn open_inspector(weak: &WeakEntity<ArrangementEditor>, window: &mut Window, cx: &mut App) {
    let Some(overlays) = weak
        .update(cx, |editor, _| editor.lyrics.overlays.clone())
        .ok()
        .flatten()
    else {
        return;
    };
    let editor = weak.clone();
    let overlay = Overlay::slideover(INSPECTOR)
        .description("The selected slide and what is known of it.")
        .body(move |environment, _, cx| {
            let Some(editor) = editor.upgrade() else {
                return div().into_any_element();
            };
            let editor = editor.read(cx);
            match editor.content(cx) {
                Some(content) if editor.tab(cx) == super::editor::TaskTab::Sequence => {
                    crate::songs::sequence::inspector::body(editor, &content, environment)
                }
                Some(content) => inspector_body(editor, &content, environment, cx),
                None => div().into_any_element(),
            }
        })
        .secondary("Close", |_, _| {});
    overlays.open(overlay, window, cx);
}
