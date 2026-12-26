//! The canonical slides of an entry's texts, composed off the GPUI thread.
//! Only what was asked for last is held, so an older text is never shown and no
//! picture outlives its place on screen.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use domain::pagination::{
    FitProblem, PaginationInput, SlideFit, SlideKind, check, slide_body, slides,
};
use domain::reusable_content::{Exchange, PresentationSlide, SlideContent};
use domain::{identity::ManagedAssetId, themes::ThemeFinding};
use gpui::{
    AnyElement, Context, Div, IntoElement as _, ParentElement, RenderImage, Role, SharedString,
    Styled, Task, div, prelude::*, px, rgb,
};
use rendering::{
    CanonicalMeasure, ForegroundImage, Frame, ResolvedTheme, TargetDensity, TemplateContent,
    TemplateKind, canonical_metrics, divide, render_template,
};
use ui::{environment::UiEnvironment, tokens};

use crate::{canonical_views::live_viewport, themes::parish_theme};

/// The width of a slide beside the words, wide enough to read its lines.
pub(crate) const SLIDE_WIDTH: f32 = 240.0;

/// What one slide says.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SlideKey {
    pub header: Option<String>,
    pub body: String,
    pub footer: Option<String>,
    /// The picture of an image slide, which has no body.
    pub picture: Option<Foreground>,
    /// A Song's identification: the body is its title and the footer its
    /// credits.
    pub identification: bool,
}

/// What the Slides of each response say, under `header`.
pub(crate) fn response_keys(exchanges: &[Exchange], header: Option<&str>) -> Vec<Vec<SlideKey>> {
    let keys = exchanges.iter().map(|held| {
        let text = &held.response.text;
        let keys = slides(text).into_iter().map(|slide| SlideKey {
            header: header.map(str::to_owned),
            body: slide_body(text, &slide),
            footer: None,
            picture: None,
            identification: false,
        });
        keys.collect()
    });
    keys.collect()
}

/// What each Slide of a General Presentation says, by its screens. An image
/// Slide says nothing until `size` knows its picture's.
pub(crate) fn presentation_keys(
    held: &[PresentationSlide],
    size: impl Fn(ManagedAssetId) -> Option<(u32, u32)>,
) -> Vec<Vec<SlideKey>> {
    let keys = held.iter().map(|slide| match &slide.content {
        SlideContent::Text {
            header,
            body,
            footer,
        } => slides(body)
            .iter()
            .map(|part| SlideKey {
                header: header.clone(),
                body: slide_body(body, part),
                footer: footer.clone(),
                picture: None,
                identification: false,
            })
            .collect(),
        SlideContent::Image {
            image,
            header,
            caption,
            ..
        } => image
            .and_then(|asset| {
                Some(SlideKey {
                    header: header.clone(),
                    body: String::new(),
                    footer: caption.clone(),
                    picture: Some(Foreground {
                        asset,
                        size: size(asset)?,
                    }),
                    identification: false,
                })
            })
            .into_iter()
            .collect(),
    });
    keys.collect()
}

/// What composing needs of a picture: which it is and how large.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Foreground {
    pub asset: ManagedAssetId,
    pub size: (u32, u32),
}

/// One composed screen: its words, its frame and what is wrong with it.
pub(crate) struct Drawn {
    pub body: String,
    pub frame: Option<Arc<Frame>>,
    pub trouble: Option<String>,
}

/// The 16:9 place an image Slide keeps for its picture, loaded or not, so that
/// its card is as tall either way.
pub(crate) struct PictureBox {
    /// The decoded picture.
    pub image: Option<Arc<RenderImage>>,
    /// Said over the place while there is no picture to show.
    pub note: Option<AnyElement>,
}

#[derive(Default)]
pub(crate) struct Slides {
    /// Each key's screens: a text too long for one is divided, as in a Mass.
    drawn: HashMap<SlideKey, Vec<Drawn>>,
    pending: HashMap<SlideKey, Task<()>>,
    /// The parish Theme generation the frames belong to.
    generation: u64,
    /// The Theme they were drawn in, when it is not the parish's.
    own_theme: Option<Arc<ResolvedTheme>>,
}

pub(crate) fn line(text: impl Into<SharedString>, color: u32, environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .w_full()
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(color))
        .child(text.into())
}

pub(crate) fn column(environment: UiEnvironment, spacing: f32) -> Div {
    let scale = environment.preferences().scale;
    div().flex().flex_col().gap(px(scale.apply(spacing)))
}

impl Slides {
    /// What the composed screens say, apart from those of a picture alone.
    #[cfg(test)]
    pub(crate) fn bodies(&self) -> std::collections::BTreeSet<String> {
        let screens = self.drawn.values().flatten();
        let bodies = screens.map(|screen| screen.body.clone());
        bodies.filter(|body| !body.is_empty()).collect()
    }

    /// Composes what is wanted in the parish Theme and drops the rest, work in
    /// flight included. `own` finds these slides again in the editor that
    /// holds them.
    pub(crate) fn request<E: 'static>(
        &mut self,
        kind: SlideKind,
        wanted: &HashSet<SlideKey>,
        own: fn(&mut E) -> &mut Slides,
        cx: &mut Context<E>,
    ) {
        self.request_in(kind, wanted, None, own, cx);
    }

    /// As [`Self::request`], in `theme` where that is not the parish's.
    pub(crate) fn request_in<E: 'static>(
        &mut self,
        kind: SlideKind,
        wanted: &HashSet<SlideKey>,
        theme: Option<Arc<ResolvedTheme>>,
        own: fn(&mut E) -> &mut Slides,
        cx: &mut Context<E>,
    ) {
        let parish = parish_theme(cx);
        let generation = match theme {
            Some(_) => 0,
            None => parish.generation(),
        };
        let drawn_with = theme.clone().unwrap_or_else(|| parish.theme().clone());
        self.drawn_in(generation, theme);
        self.compose(kind, wanted, drawn_with, own, cx);
    }

    /// Drops what was drawn in another Theme.
    fn drawn_in(&mut self, generation: u64, theme: Option<Arc<ResolvedTheme>>) {
        let same_theme = match (&self.own_theme, &theme) {
            (Some(held), Some(theme)) => Arc::ptr_eq(held, theme),
            (held, theme) => held.is_none() && theme.is_none(),
        };
        if generation != self.generation || !same_theme {
            (self.generation, self.own_theme) = (generation, theme);
            self.drawn.clear();
            self.pending.clear();
        }
    }

    fn compose<E: 'static>(
        &mut self,
        kind: SlideKind,
        wanted: &HashSet<SlideKey>,
        theme: Arc<ResolvedTheme>,
        own: fn(&mut E) -> &mut Slides,
        cx: &mut Context<E>,
    ) {
        self.drawn.retain(|key, _| wanted.contains(key));
        self.pending.retain(|key, _| wanted.contains(key));
        for key in wanted {
            if self.drawn.contains_key(key) || self.pending.contains_key(key) {
                continue;
            }
            let (composed, stored, theme) = (key.clone(), key.clone(), theme.clone());
            let task = cx.spawn(async move |editor, cx| {
                let drawn = cx
                    .background_executor()
                    .spawn(async move { draw(kind, composed, &theme) })
                    .await;
                let _ = editor.update(cx, |editor, cx| {
                    let slides = own(editor);
                    slides.pending.remove(&stored);
                    slides.drawn.insert(stored, drawn);
                    cx.notify();
                });
            });
            self.pending.insert(key.clone(), task);
        }
    }

    /// The screens of `keys`, one under the other, or `empty` when there is
    /// none. `number` is the place of their owner among its siblings and
    /// `named` says which of its screens one is. An image slide with a picture
    /// has a `picture` box, which stands where `empty` would.
    pub(crate) fn pictures(
        &self,
        number: usize,
        keys: &[SlideKey],
        empty: &'static str,
        named: impl Fn(usize) -> String,
        picture: Option<PictureBox>,
        environment: UiEnvironment,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let shown = column(environment, tokens::spacing::RELATED).w(px(SLIDE_WIDTH));
        let blank = || {
            div()
                .w(px(SLIDE_WIDTH))
                .h(px(SLIDE_WIDTH * 9.0 / 16.0))
                .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                .bg(rgb(palette.surface_secondary))
                .into_any_element()
        };
        let boxed = picture.is_some();
        let (image, mut note) = match picture {
            Some(picture) => (picture.image, picture.note),
            None => (None, None),
        };
        if keys.is_empty() {
            return if boxed {
                shown.child(noted(blank(), note, environment))
            } else {
                shown.child(line(empty, palette.text_muted, environment))
            };
        }
        let screens = keys.iter().flat_map(|key| match self.drawn.get(key) {
            Some(drawn) => drawn
                .iter()
                .map(|drawn| (key, Some(drawn)))
                .collect::<Vec<_>>(),
            None => vec![(key, None)],
        });
        shown.children(screens.enumerate().map(|(at, (key, drawn))| {
            let slide = at + 1;
            let trouble = drawn.and_then(|drawn| drawn.trouble.clone());
            let picture = match drawn.and_then(|drawn| drawn.frame.clone()) {
                Some(frame) => {
                    live_viewport(Some(frame), image.clone(), SLIDE_WIDTH, None, environment)
                }
                None => blank(),
            };
            let picture = noted(picture, note.take(), environment);
            let body = drawn.map_or(&key.body, |drawn| &drawn.body);
            let said = [key.header.as_ref(), Some(body), key.footer.as_ref()]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .filter(|said| !said.is_empty())
                .collect::<Vec<_>>()
                .join(". ");
            let name = std::iter::once(format!("{}: {said}", named(slide)))
                .chain(trouble.clone())
                .collect::<Vec<_>>()
                .join(". ");
            column(environment, tokens::spacing::RELATED_TIGHT)
                .id(("reusable-slide", number * 1000 + slide))
                .debug_selector(move || format!("reusable-slide-{number}-{slide}"))
                .role(Role::Image)
                .aria_label(SharedString::from(name))
                .child(picture)
                .children(trouble.map(|trouble| {
                    line(trouble, palette.warning, environment)
                        .debug_selector(move || format!("reusable-trouble-{number}-{slide}"))
                }))
        }))
    }
}

/// `picture` with `note` over the whole of it, taking no room of its own.
fn noted(picture: AnyElement, note: Option<AnyElement>, environment: UiEnvironment) -> AnyElement {
    let Some(note) = note else {
        return picture;
    };
    let palette = tokens::palette(environment.appearance());
    div()
        .relative()
        .w(px(SLIDE_WIDTH))
        .child(picture)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(SLIDE_WIDTH))
                .h(px(SLIDE_WIDTH * 9.0 / 16.0))
                .flex()
                .items_center()
                .text_center()
                .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                .bg(rgb(palette.surface_secondary))
                .child(note),
        )
        .into_any_element()
}

/// The screens a Mass would show the key as, composed.
fn draw(kind: SlideKind, key: SlideKey, theme: &ResolvedTheme) -> Vec<Drawn> {
    let content = TemplateContent {
        kind: match kind {
            SlideKind::GeneralText => TemplateKind::GeneralText,
            SlideKind::Lyrics => TemplateKind::Lyrics,
            SlideKind::Response => TemplateKind::Response,
            SlideKind::ReadingPassage => TemplateKind::ReadingPassage,
            SlideKind::Psalm => TemplateKind::Psalm,
        },
        header: key.header,
        body: key.body,
        footer: key.footer,
        image: None,
    };
    if key.identification {
        let content = TemplateContent {
            kind: TemplateKind::SongIdentification,
            ..content
        };
        return vec![screen_of(kind, content, theme)];
    }
    if let Some(picture) = key.picture {
        let content = TemplateContent {
            kind: TemplateKind::GeneralImage,
            image: Some(ForegroundImage {
                id: picture.asset.to_string(),
                natural_width: picture.size.0,
                natural_height: picture.size.1,
            }),
            ..content
        };
        return vec![screen_of(kind, content, theme)];
    }
    divide(&content, theme)
        .into_iter()
        .map(|screen| screen_of(kind, screen, theme))
        .collect()
}

fn screen_of(kind: SlideKind, content: TemplateContent, theme: &ResolvedTheme) -> Drawn {
    // A picture has no words to measure, and a title is not divided.
    let pictured = content.kind == TemplateKind::GeneralImage;
    let title = content.kind == TemplateKind::SongIdentification;
    let unfit = (!pictured && !title)
        .then(|| fit(kind, &content, theme))
        .flatten();
    let Ok((frame, diagnostics)) = render_template(&content, theme, TargetDensity::SCALE_100)
    else {
        return Drawn {
            body: content.body,
            frame: None,
            trouble: Some("Can\u{2019}t draw this slide.".to_owned()),
        };
    };
    let overflows = diagnostics
        .findings
        .iter()
        .any(|finding| matches!(finding, ThemeFinding::Overflow { .. }));
    // An image slide's words are not divided, so they can only be shortened.
    let no_fit = match (pictured, title) {
        (true, _) => LONG_WORDS,
        (_, true) => LONG_TITLE,
        _ => NO_FIT,
    };
    let problem = unfit.or_else(|| overflows.then(|| no_fit.to_owned()));
    let missing = diagnostics
        .findings
        .iter()
        .find_map(|finding| match finding {
            ThemeFinding::MissingCharacters { characters } => Some(format!(
                "Ordo\u{2019}s slide fonts have no \u{201c}{characters}\u{201d}. Remove or \
                 replace it."
            )),
            _ => None,
        });
    let trouble = [problem, missing]
        .into_iter()
        .flatten()
        .reduce(|first, second| format!("{first} {second}"));
    Drawn {
        body: content.body,
        frame: Some(Arc::new(frame)),
        trouble,
    }
}

/// Said of a slide whose fit is unknown.
const UNMEASURED: &str = "Can\u{2019}t check whether this slide fits.";
/// Said when no more is known about why a slide does not fit.
const NO_FIT: &str = "Doesn\u{2019}t fit the screen. Split it with a blank line.";

/// Said of an image slide whose header or caption does not fit.
const LONG_WORDS: &str = "Doesn\u{2019}t fit the screen. Make the header or caption shorter.";
/// Said of a Song's identification that does not fit.
const LONG_TITLE: &str = "Doesn\u{2019}t fit the screen. Make the title or credits shorter.";

/// Why the text does not fit or could not be measured, or `None` when it fits.
fn fit(kind: SlideKind, content: &TemplateContent, theme: &ResolvedTheme) -> Option<String> {
    let Ok(metrics) = canonical_metrics(kind, theme) else {
        return Some(UNMEASURED.to_owned());
    };
    let input = PaginationInput {
        kind,
        text: &content.body,
        header: content.header.as_deref(),
        footer: content.footer.as_deref(),
        metrics: &metrics,
    };
    let slides = check(&input, &CanonicalMeasure::new(theme)).slides;
    let problems = slides.into_iter().find_map(|slide| match slide.fit {
        SlideFit::DoesNotFit(problems) => Some(problems),
        SlideFit::Fits { .. } => None,
    })?;
    let word = problems.iter().find_map(|problem| match problem {
        FitProblem::BrokenWord { word } => Some(word),
        _ => None,
    });
    let measured = problems
        .iter()
        .any(|problem| !matches!(problem, FitProblem::NotMeasured { .. }));
    match word {
        Some(word) => Some(format!(
            "Doesn\u{2019}t fit: \u{201c}{word}\u{201d} is too long for one line."
        )),
        None if measured => Some(NO_FIT.to_owned()),
        None => Some(UNMEASURED.to_owned()),
    }
}
