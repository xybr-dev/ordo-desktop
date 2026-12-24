//! The Songs list pane: header, search and filters, and one ruled column of
//! result rows, or the one state that replaces the rows (loading, unavailable,
//! empty library, archived-only, no match).

use domain::song_library::{Evidence, SongHit, SongLibrary};
use gpui::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    Styled, Window, accesskit::Role, div, prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        Availability,
        button::{Button, Tone},
        list::{self, Badge, ListRow},
    },
    tokens,
};

use super::{READING_FILES, SongsWorkspace, filters};
use crate::songs::store::LibraryState;

/// Why Song creation is unavailable until the library is readable.
pub(super) const CREATE_REASON: &str = "The parish library is not open yet";

/// A short state block: a title, a line or more of explanation, and actions.
pub(super) fn notice(
    selector: &'static str,
    title: impl Into<SharedString>,
    lines: Vec<String>,
    actions: Vec<AnyElement>,
    environment: UiEnvironment,
) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .items_start()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .w_full()
        .p(px(scale.apply(tokens::spacing::GROUP)))
        .child(
            div()
                .text_size(px(scale.apply(tokens::typography::HEADING.size)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text))
                .child(title.into()),
        )
        .children(lines.into_iter().map(|line| {
            div()
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(palette.text_muted))
                .child(line)
        }))
        .children(actions)
}

/// The evidence line under a Song's title: shown only when the match was not
/// on the title itself.
pub(super) fn evidence_line(hit: &SongHit) -> Option<String> {
    let first = hit.evidence.first()?;
    Some(match first {
        Evidence::Title => return None,
        Evidence::Alias { text } => format!("Alias \u{b7} {text}"),
        Evidence::Attribution { text, .. } => format!("Attribution \u{b7} {text}"),
        Evidence::ArrangementTitle { text, .. } => format!("Arrangement \u{b7} {text}"),
        Evidence::Choir { name, .. } => format!("Choir \u{b7} {name}"),
        Evidence::Language { text, .. } => format!("Language \u{b7} {text}"),
        Evidence::Lyric { line, .. } => format!("Lyric \u{b7} {line}"),
    })
}

/// `m of n arrangements`, shown when a filter is active or not every
/// Arrangement matches.
pub(super) fn count_line(hit: &SongHit, filtered: bool) -> Option<String> {
    let matching = hit.matching_arrangements.len();
    (filtered || matching < hit.total_arrangements).then(|| {
        format!(
            "{matching} of {} Arrangement{}",
            hit.total_arrangements,
            if hit.total_arrangements == 1 { "" } else { "s" }
        )
    })
}

/// The button that opens the New song panel; unavailable until the library is
/// readable, because there is nothing to compare or write to before then.
fn new_song_button(
    id: &'static str,
    label: &'static str,
    ready: bool,
    focus: Option<&gpui::FocusHandle>,
    environment: UiEnvironment,
    cx: &Context<SongsWorkspace>,
) -> Button {
    let button = Button::new(id, label, environment)
        .icon(icon::PLUS)
        .tone(Tone::Primary)
        .on_activate(SongsWorkspace::act(cx, |workspace, window, cx| {
            workspace.open_new_song(window, cx);
        }));
    let button = match focus {
        Some(handle) => button.track_focus(handle),
        None => button,
    };
    if ready {
        button
    } else {
        button.availability(Availability::unavailable(CREATE_REASON))
    }
}

/// The button that picks files to import (Decision 21); unavailable until the
/// library is readable, because there is nothing to classify them against.
fn import_button(
    id: &'static str,
    ready: bool,
    focus: Option<&gpui::FocusHandle>,
    environment: UiEnvironment,
    cx: &Context<SongsWorkspace>,
) -> Button {
    let button = Button::new(id, "Import .ordo", environment)
        .icon(icon::FILE_DOWN)
        .on_activate(SongsWorkspace::act(cx, |workspace, window, cx| {
            workspace.import(window, cx);
        }));
    let button = match focus {
        Some(handle) => button.track_focus(handle),
        None => button,
    };
    if ready {
        button
    } else {
        button.availability(Availability::unavailable(CREATE_REASON))
    }
}

/// The named progress indicator shown while picked files are read.
pub(super) fn reading(environment: UiEnvironment) -> gpui::Stateful<gpui::Div> {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .id("songs-reading")
        .debug_selector(|| "songs-reading".into())
        .role(Role::ProgressIndicator)
        .aria_label(READING_FILES)
        .flex_none()
        .px(px(scale.apply(tokens::spacing::CONTROL_INSET)))
        .py(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .border_b(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border))
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(palette.text_muted))
        .child(READING_FILES)
}

/// The pane the shell hosts in its list region.
pub(super) fn render(
    workspace: &mut SongsWorkspace,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<SongsWorkspace>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let store = workspace.store.clone();
    let state = store.read(cx).state().clone();

    let header = div()
        .debug_selector(|| "songs-header".into())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .px(px(scale.apply(tokens::spacing::CONTROL_INSET)))
        .py(px(scale.apply(tokens::spacing::RELATED)))
        .bg(rgb(palette.surface))
        .border_b(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border))
        .child(
            div()
                .debug_selector(|| "songs-title".into())
                .text_size(px(scale.apply(tokens::typography::HEADING.size)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text))
                .child("Songs"),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .min_w_0()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(
                    div()
                        .debug_selector(|| "songs-import-header".into())
                        .min_w_0()
                        .child(
                            import_button(
                                "songs-import-header-button",
                                matches!(state, LibraryState::Ready),
                                Some(&workspace.import_focus),
                                environment,
                                cx,
                            )
                            .on_surface(palette.surface),
                        ),
                )
                .child(
                    div().debug_selector(|| "songs-new".into()).min_w_0().child(
                        new_song_button(
                            "songs-new-button",
                            "New song",
                            matches!(state, LibraryState::Ready),
                            None,
                            environment,
                            cx,
                        )
                        .on_surface(palette.surface),
                    ),
                ),
        );
    let progress = workspace.reading.then(|| reading(environment));

    let body: AnyElement = match state {
        LibraryState::Loading => notice(
            "songs-loading",
            "Opening the parish library",
            vec!["Songs appear here as soon as the library is read.".to_owned()],
            Vec::new(),
            environment,
        )
        .into_any_element(),
        LibraryState::Unavailable(message) => notice(
            "songs-unavailable",
            "The parish library couldn't be opened.",
            vec![message.to_string()],
            Vec::new(),
            environment,
        )
        .into_any_element(),
        LibraryState::Ready => ready(workspace, &store, environment, window, cx),
    };

    div()
        .debug_selector(|| "songs-list-pane".into())
        .size_full()
        .flex()
        .flex_col()
        .child(header)
        .children(progress)
        .child(body)
        .into_any_element()
}

/// The list pane once the library is readable.
fn ready(
    workspace: &mut SongsWorkspace,
    store: &gpui::Entity<crate::songs::store::LibraryStore>,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<SongsWorkspace>,
) -> AnyElement {
    let library = store.read(cx).library();
    if library.songs().next().is_none() {
        return empty_library(&workspace.empty_focus, environment, cx).into_any_element();
    }
    let bar = filters::bar(workspace, environment, cx);
    let library = store.read(cx).library();
    let query = workspace.query.clone();
    let untouched = query.text.trim().is_empty() && !filters::any_active(&query);
    let everything_archived = library.songs().all(|song| song.is_archived());

    let content: AnyElement = if workspace.hits.is_empty() {
        if untouched && everything_archived && !query.include_archived {
            notice(
                "songs-archived-only",
                "All songs are archived",
                vec!["Include archived to look at them.".to_owned()],
                vec![
                    Button::new(
                        "songs-archived-only-action",
                        "Include archived",
                        environment,
                    )
                    .track_focus(&workspace.empty_focus)
                    .on_activate(SongsWorkspace::act(cx, |workspace, _, cx| {
                        workspace.set_include_archived(true, cx);
                    }))
                    .into_any_element(),
                ],
                environment,
            )
            .into_any_element()
        } else {
            no_match(library, workspace, environment, cx).into_any_element()
        }
    } else {
        // Titles are copied out so the library borrow ends before the rows
        // (which need the context mutably for the scroll indicator) are built.
        let titles = workspace
            .hits
            .iter()
            .map(|hit| {
                library
                    .song(hit.song)
                    .map(|song| (song.title().to_owned(), song.is_archived()))
                    .unwrap_or_default()
            })
            .collect();
        rows(workspace, titles, environment, window, cx)
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(bar)
        .child(content)
        .into_any_element()
}

/// The empty library, in the same two-pane workspace.
fn empty_library(
    focus: &gpui::FocusHandle,
    environment: UiEnvironment,
    cx: &Context<SongsWorkspace>,
) -> Div {
    notice(
        "songs-empty",
        "No songs yet",
        vec!["Songs you create or import appear here, ready to use in any Mass.".to_owned()],
        vec![
            div()
                .debug_selector(|| "songs-create".into())
                .child(new_song_button(
                    "songs-create-button",
                    "Create song",
                    true,
                    Some(focus),
                    environment,
                    cx,
                ))
                .into_any_element(),
            div()
                .debug_selector(|| "songs-import".into())
                .child(import_button(
                    "songs-import-button",
                    true,
                    None,
                    environment,
                    cx,
                ))
                .into_any_element(),
        ],
        environment,
    )
}

/// No Song matches: names the search text and active filters and offers the
/// one correction. Never first-use guidance.
fn no_match(
    library: &SongLibrary,
    workspace: &SongsWorkspace,
    environment: UiEnvironment,
    cx: &Context<SongsWorkspace>,
) -> Div {
    let query = &workspace.query;
    let text = query.text.trim();
    let mut parts = Vec::new();
    if !text.is_empty() {
        parts.push(format!("\u{201c}{text}\u{201d}"));
    }
    if filters::any_active(query) {
        parts.push(format!(
            "these filters ({})",
            filters::describe(library, query)
        ));
    }
    let line = match parts.len() {
        0 => "No song is shown with the current settings.".to_owned(),
        1 => format!("Nothing matches {}.", parts[0]),
        _ => format!("Nothing matches {} with {}.", parts[0], parts[1]),
    };
    notice(
        "songs-no-match",
        "No songs match",
        vec![line],
        vec![
            Button::new(
                "songs-clear-button",
                "Clear search and filters",
                environment,
            )
            .track_focus(&workspace.empty_focus)
            .on_activate(SongsWorkspace::act(cx, |workspace, window, cx| {
                workspace.clear_search_and_filters(window, cx);
            }))
            .into_any_element(),
        ],
        environment,
    )
}

/// The ruled column of result rows.
fn rows(
    workspace: &SongsWorkspace,
    titles: Vec<(String, bool)>,
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut Context<SongsWorkspace>,
) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let filtered = filters::any_active(&workspace.query);
    let scroll = workspace.list_scroll.clone();
    let rows = workspace
        .hits
        .iter()
        .zip(titles)
        .enumerate()
        .map(|(at, (hit, (title, archived)))| {
            let id = hit.song;
            let mut badges = Vec::new();
            if let Some(count) = count_line(hit, filtered) {
                badges.push(Badge::new(count, environment));
            }
            if archived {
                badges.push(Badge::new("Archived", environment));
            }
            let row = ListRow::new(("songs-row", at), title, environment)
                .badges(badges)
                .selected(workspace.selected == Some(id))
                .on_surface(palette.background)
                .on_activate(SongsWorkspace::act(cx, move |workspace, _, cx| {
                    // A row chosen by hand ends the focus the last archive or
                    // deletion arranged.
                    workspace.focus_song = None;
                    workspace.select(id, cx);
                }));
            let row = match evidence_line(hit) {
                Some(line) => row.detail(line),
                None => row,
            };
            let row = if workspace.focus_song == Some(id) {
                row.track_focus(&workspace.row_focus)
            } else {
                row
            };
            div()
                .debug_selector(move || format!("songs-row-{at}"))
                .w_full()
                .child(row)
        })
        .collect::<Vec<_>>();
    div()
        .debug_selector(|| "songs-results".into())
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            list::arrows(scroll.bounded(div().id("songs-list")))
                .size_full()
                .flex()
                .flex_col()
                .children(rows),
        )
        .children(scroll.indicator("songs-list", 0.0, window, cx, environment))
        .into_any_element()
}
