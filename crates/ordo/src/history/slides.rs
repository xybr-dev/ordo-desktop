//! The Slides tab's frames: the canonical frame of every slide of one side,
//! composed off the GPUI thread and cached by (section name, slide body), the
//! way the Lyrics navigator caches its thumbnails.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use domain::{
    pagination::{slide_body, slides},
    song_library::ArrangementLyrics,
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled,
    Subscription, Task, div, px, rgb,
};
use rendering::{FrameCache, FrameEntry};
use ui::{environment::UiEnvironment, tokens};

use crate::{
    canonical_views::live_viewport,
    songs::lyrics::navigator::compose_missing,
    themes::{ParishTheme, compose, parish_theme},
};

/// What a composed frame is cached under: the section name and the slide's
/// rendered body.
pub type FrameKey = (Option<String>, String);

/// The most frames held at once, as the Lyrics editor's cache.
pub const CAPACITY: usize = 512;

/// The frames the Slides tab shows, and the composition still in flight.
pub struct SlideFrames {
    frames: FrameCache<FrameKey>,
    pending: HashMap<FrameKey, Task<()>>,
    /// Every frame asked for, so a new parish Theme can ask again.
    wanted: Vec<FrameKey>,
    /// The parish Theme generation the frames belong to.
    theme_generation: u64,
    _theme: Subscription,
}

impl SlideFrames {
    /// An empty cache.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            frames: FrameCache::new(CAPACITY),
            pending: HashMap::new(),
            wanted: Vec::new(),
            theme_generation: parish_theme(cx).generation(),
            _theme: cx.observe_global::<ParishTheme>(Self::theme_changed),
        }
    }

    /// Composes every frame again in the new Theme.
    fn theme_changed(&mut self, cx: &mut Context<Self>) {
        let generation = parish_theme(cx).generation();
        if generation == self.theme_generation {
            return;
        }
        self.theme_generation = generation;
        self.frames = FrameCache::new(CAPACITY);
        self.pending.clear();
        let wanted = std::mem::take(&mut self.wanted);
        self.request(wanted, cx);
        cx.notify();
    }

    /// Frames composed or failed, held now.
    pub fn held(&self) -> usize {
        self.frames.len()
    }

    /// Frames being composed now.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Starts composing the wanted frames that nothing holds yet. Composition
    /// runs on the background executor; the request is cut at the cache's
    /// capacity so it never evicts its own members.
    pub fn request(&mut self, wanted: Vec<FrameKey>, cx: &mut Context<Self>) {
        let mut seen: HashSet<FrameKey> = self.wanted.iter().cloned().collect();
        self.wanted.extend(
            wanted
                .iter()
                .filter(|key| seen.insert((*key).clone()))
                .cloned(),
        );
        let theme = parish_theme(cx).theme().clone();
        // The same composition the editor's thumbnails use; both sides of a
        // comparison stay pending together, so nothing is pruned.
        compose_missing(
            &mut self.frames,
            &mut self.pending,
            wanted,
            CAPACITY,
            false,
            |stored, content| {
                let theme = theme.clone();
                cx.spawn(async move |frames, cx| {
                    let composed = cx
                        .background_executor()
                        .spawn(async move { compose(&content, &theme) })
                        .await;
                    let _ = frames.update(cx, |frames, cx| {
                        frames.pending.remove(&stored);
                        frames.frames.insert(stored, composed.map(Arc::new));
                        cx.notify();
                    });
                })
            },
        );
    }

    /// A frame box of `width`: the composed frame when it is ready, else an
    /// empty box of the same size.
    pub fn picture(&self, key: &FrameKey, width: f32, environment: UiEnvironment) -> AnyElement {
        match self.frames.peek(key) {
            Some(FrameEntry::Ready(frame)) => {
                live_viewport(Some(frame.clone()), None, width, None, environment)
            }
            Some(FrameEntry::Unavailable(_)) => {
                // A frame that failed must not look like one still loading.
                let palette = tokens::palette(environment.appearance());
                div()
                    .debug_selector(|| "compare-slide-failed".into())
                    .w(px(width))
                    .h(px(width * 9.0 / 16.0))
                    .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                    .bg(rgb(palette.surface_secondary))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::spacing::RELATED_TIGHT))
                    .text_size(px(tokens::typography::META.size))
                    .text_color(rgb(palette.warning))
                    .child(
                        gpui::svg()
                            .flex_none()
                            .size(px(tokens::icon::CONTROL_SIZE))
                            .text_color(rgb(palette.warning))
                            .data(ui::assets::icon::TRIANGLE_ALERT.as_bytes()),
                    )
                    .child("Can\u{2019}t draw this slide")
                    .into_any_element()
            }
            _ => div()
                .w(px(width))
                .h(px(width * 9.0 / 16.0))
                .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                .bg(rgb(
                    tokens::palette(environment.appearance()).surface_secondary
                ))
                .into_any_element(),
        }
    }
}

/// One slide of the Sequence, in sung order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SungSlide {
    /// The zero-based position of its occurrence.
    pub position: usize,
    /// The section's name.
    pub name: String,
    /// Where the frame is cached.
    pub key: FrameKey,
}

/// Every slide of `lyrics` in sung order.
pub fn sung_slides(lyrics: &ArrangementLyrics) -> Vec<SungSlide> {
    let mut sung = Vec::new();
    for (position, occurrence) in lyrics.sequence.iter().enumerate() {
        let Some(section) = lyrics
            .sections
            .iter()
            .find(|section| section.id == occurrence.section)
        else {
            continue;
        };
        for slide in slides(&section.lyrics) {
            sung.push(SungSlide {
                position,
                name: section
                    .label
                    .clone()
                    .unwrap_or_else(|| "Unnamed section".to_owned()),
                key: (section.label.clone(), slide_body(&section.lyrics, &slide)),
            });
        }
    }
    sung
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, Entity, TestAppContext};

    use super::*;

    #[gpui::test]
    fn a_new_parish_theme_composes_the_shown_slides_again(cx: &mut TestAppContext) {
        let frames: Entity<SlideFrames> = cx.new(SlideFrames::new);
        let key = (None, "Ave Maria".to_owned());
        frames.update(cx, |frames, cx| frames.request(vec![key.clone()], cx));
        cx.run_until_parked();
        let drawn = |cx: &mut TestAppContext| {
            frames.read_with(cx, |frames, _| match frames.frames.peek(&key) {
                Some(FrameEntry::Ready(frame)) => Some(frame.serialize()),
                _ => None,
            })
        };
        let black = drawn(cx).expect("composed");

        cx.update(crate::themes::tests::show_large_theme);
        cx.run_until_parked();
        assert_ne!(drawn(cx).expect("composed again"), black);
    }
}
