//! The Slides tab's frames: the canonical frame of every slide of one side,
//! composed off the GPUI thread and cached by (section name, slide body), the
//! way the Lyrics navigator caches its thumbnails.

use std::{collections::HashMap, sync::Arc};

use domain::{
    pagination::{slide_body, slides},
    song_library::ArrangementLyrics,
};
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled,
    Subscription, Task, div, px, rgb,
};
use rendering::{FrameCache, FrameEntry, ResolvedTheme};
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
    /// The latest request, so a new parish Theme can ask for it again. The
    /// frames of earlier ones are not on screen any more.
    wanted: Vec<FrameKey>,
    /// The parish Theme generation the frames belong to.
    theme_generation: u64,
    /// The Theme the slides are drawn in: `None` until it is known, and
    /// `Some(None)` for the parish's.
    drawn_in: Option<Option<Arc<ResolvedTheme>>>,
    _theme: Subscription,
}

impl SlideFrames {
    /// An empty cache, drawing in the parish Theme.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            frames: FrameCache::new(CAPACITY),
            pending: HashMap::new(),
            wanted: Vec::new(),
            theme_generation: parish_theme(cx).generation(),
            drawn_in: Some(None),
            _theme: cx.observe_global::<ParishTheme>(Self::theme_changed),
        }
    }

    /// An empty cache that draws nothing until [`Self::draw_in`] names the
    /// Theme.
    pub fn waiting(cx: &mut Context<Self>) -> Self {
        Self {
            drawn_in: None,
            ..Self::new(cx)
        }
    }

    /// Draws in `theme` from now on, the parish's when it is `None`.
    pub fn draw_in(&mut self, theme: Option<Arc<ResolvedTheme>>, cx: &mut Context<Self>) {
        let same = match (&self.drawn_in, &theme) {
            (Some(Some(held)), Some(theme)) => Arc::ptr_eq(held, theme),
            (Some(None), None) => true,
            _ => false,
        };
        if !same {
            self.drawn_in = Some(theme);
            self.compose_again(cx);
        }
    }

    /// Composes every frame again in the new parish Theme, when it is the one
    /// drawn in.
    fn theme_changed(&mut self, cx: &mut Context<Self>) {
        let generation = parish_theme(cx).generation();
        if generation == self.theme_generation {
            return;
        }
        self.theme_generation = generation;
        if matches!(self.drawn_in, Some(None)) {
            self.compose_again(cx);
            cx.notify();
        }
    }

    fn compose_again(&mut self, cx: &mut Context<Self>) {
        self.frames = FrameCache::new(CAPACITY);
        self.pending.clear();
        let wanted = std::mem::take(&mut self.wanted);
        self.request(wanted, cx);
    }

    /// The composed frame of `key`, to compare with another.
    #[cfg(test)]
    pub(crate) fn drawn(&self, key: &FrameKey) -> Option<String> {
        match self.frames.peek(key) {
            Some(FrameEntry::Ready(frame)) => Some(frame.serialize()),
            _ => None,
        }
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
        self.wanted.clone_from(&wanted);
        let theme = match &self.drawn_in {
            None => return,
            Some(None) => parish_theme(cx).theme().clone(),
            Some(Some(own)) => own.clone(),
        };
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

/// Every slide of `lyrics` in sung order; `names` has a name for each of its
/// sections.
pub fn sung_slides(lyrics: &ArrangementLyrics, names: &[String]) -> Vec<SungSlide> {
    let mut sung = Vec::new();
    for (position, occurrence) in lyrics.sequence.iter().enumerate() {
        let mut sections = lyrics.sections.iter().zip(names);
        let Some((section, name)) = sections.find(|(section, _)| section.id == occurrence.section)
        else {
            continue;
        };
        for slide in slides(&section.lyrics) {
            sung.push(SungSlide {
                position,
                name: name.clone(),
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

    fn ready(
        frames: &Entity<SlideFrames>,
        key: &FrameKey,
        cx: &mut TestAppContext,
    ) -> Option<String> {
        frames.read_with(cx, |frames, _| frames.drawn(key))
    }

    #[gpui::test]
    fn a_theme_swap_composes_only_the_latest_request_again(cx: &mut TestAppContext) {
        let frames: Entity<SlideFrames> = cx.new(SlideFrames::new);
        let older = (None, "Gloria".to_owned());
        let latest = (None, "Ave Maria".to_owned());
        for key in [&older, &latest] {
            frames.update(cx, |frames, cx| frames.request(vec![key.clone()], cx));
            cx.run_until_parked();
        }
        cx.update(crate::themes::tests::publish_large);
        cx.run_until_parked();
        assert!(ready(&frames, &latest, cx).is_some());
        assert!(ready(&frames, &older, cx).is_none());
    }

    #[gpui::test]
    fn slides_wait_for_the_theme_named_and_keep_it_when_the_parishs_changes(
        cx: &mut TestAppContext,
    ) {
        let black = cx.update(|cx| parish_theme(cx).theme().clone());
        let key = (None, "Ave Maria".to_owned());
        let frames: Entity<SlideFrames> = cx.new(SlideFrames::waiting);
        frames.update(cx, |frames, cx| frames.request(vec![key.clone()], cx));
        cx.run_until_parked();
        assert_eq!(ready(&frames, &key, cx), None);

        frames.update(cx, |frames, cx| frames.draw_in(Some(black), cx));
        cx.run_until_parked();
        let own = ready(&frames, &key, cx).expect("composed");
        cx.update(crate::themes::tests::publish_large);
        cx.run_until_parked();
        assert_eq!(ready(&frames, &key, cx).as_ref(), Some(&own));

        frames.update(cx, |frames, cx| frames.draw_in(None, cx));
        cx.run_until_parked();
        assert_ne!(ready(&frames, &key, cx).expect("composed"), own);
    }

    #[gpui::test]
    fn slides_still_composing_at_a_theme_swap_are_composed_in_the_new_theme(
        cx: &mut TestAppContext,
    ) {
        let key = (None, "Ave Maria".to_owned());
        let black: Entity<SlideFrames> = cx.new(SlideFrames::new);
        black.update(cx, |frames, cx| frames.request(vec![key.clone()], cx));
        cx.run_until_parked();
        let black = ready(&black, &key, cx).expect("composed");

        let frames: Entity<SlideFrames> = cx.new(SlideFrames::new);
        frames.update(cx, |frames, cx| frames.request(vec![key.clone()], cx));
        cx.update(crate::themes::tests::publish_large);
        cx.run_until_parked();
        assert_ne!(ready(&frames, &key, cx).expect("composed"), black);
    }
}
