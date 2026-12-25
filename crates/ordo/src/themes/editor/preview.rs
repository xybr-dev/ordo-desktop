//! The sample slide beside the controls, drawn off the GPUI thread.
//!
//! One drawing is in flight at a time. A request made meanwhile takes the place
//! of any still waiting, so only the latest is drawn next.

use std::{rc::Rc, sync::Arc};

use domain::{
    identity::ManagedAssetId,
    themes::{Background, DegradedCause, ThemeFinding},
};
use gpui::{AppContext as _, AsyncApp, Context, RenderImage, Task};
use rendering::{
    BackgroundPlate, BackgroundSource, BehindText, DecodedImage, Frame, MAXIMUM_IMAGE_PIXELS,
    ResolvedTheme, TargetDensity, TemplateContent, render_template, resolve_theme,
};
use storage::ThemeRecord;

use super::picture::PickedFile;
use crate::{
    plate_images,
    themes::{library::store::ThemeLibrarySource, runtime::decode_within},
};

/// One slide to draw.
pub(super) struct Request {
    /// The Theme as staged; `None` is Ordo Black.
    pub(super) record: Option<ThemeRecord>,
    pub(super) content: TemplateContent,
    /// The picture chosen and not saved yet.
    pub(super) file: Option<Arc<PickedFile>>,
}

/// A picture's pixels, or why it has none to show.
type Pixels = Result<Arc<DecodedImage>, DegradedCause>;

/// The last picture decoded, kept for the next slide over it.
pub(in crate::themes) type Decoded = Option<(ManagedAssetId, Pixels)>;

/// One saved slide, drawn once.
pub(in crate::themes) struct Slide {
    /// Held for the background plate the frame is shown with.
    _theme: Arc<ResolvedTheme>,
    /// `None` when the slide can't be drawn.
    pub(in crate::themes) frame: Option<Arc<Frame>>,
    /// The fallback color is shown where the picture should be.
    pub(in crate::themes) degraded: bool,
    /// Storage could not be asked for the picture.
    pub(in crate::themes) unread: bool,
}

/// Draws `content` with the saved Theme `record`. `decoded` is shared by the
/// slides of one surface, so that they decode an equal picture once.
pub(in crate::themes) async fn draw_saved(
    source: &dyn ThemeLibrarySource,
    record: ThemeRecord,
    content: TemplateContent,
    decoded: &mut Decoded,
    cx: &mut AsyncApp,
) -> Slide {
    let asset = picture_of(record.theme.settings().background());
    let (pixels, keep) = pixels_for(source, asset, decoded.clone(), None, cx).await;
    let unread = asset.is_some() && keep.is_none();
    if keep.is_some() {
        *decoded = keep;
    }
    let drawn = cx
        .background_spawn(async move { draw_slide(Some(record), content, pixels, None) })
        .await;
    if let (Some(plate), Some(image)) = (drawn.theme.plate(), drawn.image) {
        cx.update(|cx| plate_images::adopt(plate, image, cx));
    }
    let degraded = drawn
        .findings
        .iter()
        .any(|finding| matches!(finding, ThemeFinding::Degraded { .. }));
    let frame = drawn
        .frame
        .map(|(frame, _)| Arc::new(frame))
        .map_err(|error| eprintln!("a Theme sample could not be drawn: {error}"))
        .ok();
    Slide {
        _theme: drawn.theme,
        frame,
        degraded,
        unread,
    }
}

fn picture_of(background: &Background) -> Option<ManagedAssetId> {
    match background {
        Background::Image { asset, .. } => Some(*asset),
        Background::Solid(_) => None,
    }
}

/// The pixels for a slide over `asset`, and what to keep for the next one.
async fn pixels_for(
    source: &dyn ThemeLibrarySource,
    asset: Option<ManagedAssetId>,
    decoded: Decoded,
    file: Option<Arc<PickedFile>>,
    cx: &mut AsyncApp,
) -> (Option<Pixels>, Decoded) {
    let Some(asset) = asset else {
        return (None, None);
    };
    match decoded.filter(|(held, _)| *held == asset) {
        Some(kept) => (Some(kept.1.clone()), Some(kept)),
        None => {
            let (pixels, read) = read_pixels(source, asset, file, cx).await;
            // A picture that could not be asked for is asked again.
            let keep = read.then(|| (asset, pixels.clone()));
            (Some(pixels), keep)
        }
    }
}

/// The pixels of the one picture a Theme's background names.
struct OnePicture(Option<Pixels>);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        match &self.0 {
            Some(Ok(pixels)) => Ok(Arc::clone(pixels)),
            Some(Err(cause)) => Err(*cause),
            None => Err(DegradedCause::Missing),
        }
    }
}

pub(super) struct Preview {
    source: Rc<dyn ThemeLibrarySource>,
    next: Option<Request>,
    /// Dropping it, with the editor, cancels the drawing.
    drawing: Option<Task<()>>,
    /// The Theme of the slide shown. Holding it keeps its background plate, so
    /// the next drawing reuses the same image.
    theme: Arc<ResolvedTheme>,
    frame: Option<Arc<Frame>>,
    overflows: bool,
    /// The last picture decoded, so that changing a color decodes nothing.
    decoded: Decoded,
    /// What the slide shown has to say of its Theme.
    findings: Vec<ThemeFinding>,
    /// The background the slide shown was drawn with; `None` before the
    /// first, and for Ordo Black.
    drawn: Option<Background>,
    /// What is behind the text of a slide drawn over a picture.
    behind: Option<BehindText>,
    /// Set when storage could not be asked for the picture.
    unread: bool,
}

/// What the slide shown says is behind its text.
pub(super) enum Behind<'a> {
    /// The slide over this background has not been drawn yet.
    Pending,
    /// The picture cannot be shown, so its fallback color is.
    Fallback,
    Picture(&'a BehindText),
}

impl Preview {
    pub(super) fn new(source: Rc<dyn ThemeLibrarySource>) -> Self {
        Self {
            source,
            next: None,
            drawing: None,
            theme: Arc::default(),
            frame: None,
            overflows: false,
            decoded: None,
            findings: Vec::new(),
            drawn: None,
            behind: None,
            unread: false,
        }
    }

    /// The last slide drawn; `None` before the first.
    pub(super) fn frame(&self) -> Option<Arc<Frame>> {
        self.frame.clone()
    }

    /// Whether the slide shown has text that does not fit it.
    pub(super) fn overflows(&self) -> bool {
        self.overflows
    }

    /// The picture of the slide shown, composed as it is projected.
    pub(super) fn plate(&self) -> Option<Arc<BackgroundPlate>> {
        self.theme.plate().cloned()
    }

    pub(super) fn findings(&self) -> &[ThemeFinding] {
        &self.findings
    }

    /// What is behind the text over `background`, a picture.
    pub(super) fn behind(&self, background: &Background) -> Behind<'_> {
        if self.drawn.as_ref() != Some(background) {
            return Behind::Pending;
        }
        let degraded = self
            .findings
            .iter()
            .any(|finding| matches!(finding, ThemeFinding::Degraded { .. }));
        match &self.behind {
            _ if degraded => Behind::Fallback,
            Some(text) => Behind::Picture(text),
            None => Behind::Pending,
        }
    }

    /// Whether the picture of the slide shown could not be asked for, which
    /// says nothing of whether it is there.
    pub(super) fn unread(&self) -> bool {
        self.unread
    }

    pub(super) fn show(&mut self, request: Request, cx: &mut Context<Self>) {
        self.next = Some(request);
        if self.drawing.is_none() {
            self.draw(cx);
        }
    }

    fn draw(&mut self, cx: &mut Context<Self>) {
        let Some(Request {
            record,
            content,
            file,
        }) = self.next.take()
        else {
            return;
        };
        let source = self.source.clone();
        let decoded = self.decoded.clone();
        let held = self.theme.plate().cloned();
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let background = record
                .as_ref()
                .map(|record| record.theme.settings().background().clone());
            let asset = background.as_ref().and_then(picture_of);
            let (pixels, keep) = pixels_for(source.as_ref(), asset, decoded, file, cx).await;
            let unread = asset.is_some() && keep.is_none();
            let drawn = cx
                .background_spawn(async move { draw_slide(record, content, pixels, held) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.drawing = None;
                if let Some(keep) = keep {
                    this.decoded = Some(keep);
                }
                if let (Some(plate), Some(image)) = (drawn.theme.plate(), drawn.image) {
                    plate_images::adopt(plate, image, cx);
                }
                this.theme = drawn.theme;
                this.findings = drawn.findings;
                this.behind = drawn.behind;
                this.drawn = background;
                this.unread = unread;
                match drawn.frame {
                    Ok((frame, overflows)) => {
                        this.overflows = overflows;
                        this.frame = Some(Arc::new(frame));
                    }
                    Err(error) => {
                        eprintln!("a Theme sample could not be drawn: {error}");
                        this.overflows = true;
                        this.frame = None;
                    }
                }
                cx.defer(plate_images::release_dead);
                this.draw(cx);
                cx.notify();
            });
        }));
    }
}

/// The pixels of `asset`, from the chosen file or from storage, and whether
/// the answer is worth keeping.
async fn read_pixels(
    source: &dyn ThemeLibrarySource,
    asset: ManagedAssetId,
    file: Option<Arc<PickedFile>>,
    cx: &mut AsyncApp,
) -> (Pixels, bool) {
    let chosen = file.filter(|file| file.asset == asset);
    let bytes = match &chosen {
        Some(_) => None,
        None => match source.picture(asset).await {
            Ok(Ok(bytes)) => Some(bytes),
            Ok(Err(cause)) => return (Err(cause), true),
            Err(error) => {
                eprintln!("a parish Theme's picture could not be read: {error}");
                return (Err(DegradedCause::Missing), false);
            }
        },
    };
    let pixels = cx
        .background_spawn(async move {
            let bytes = match (&bytes, &chosen) {
                (Some(bytes), _) => bytes,
                (None, Some(file)) => &file.bytes,
                (None, None) => return Err(DegradedCause::Missing),
            };
            decode_within(bytes, MAXIMUM_IMAGE_PIXELS).map(Arc::new)
        })
        .await;
    (pixels, true)
}

struct Drawn {
    theme: Arc<ResolvedTheme>,
    /// The new image of the picture; `None` when the one shown stays.
    image: Option<Arc<RenderImage>>,
    findings: Vec<ThemeFinding>,
    behind: Option<BehindText>,
    /// The slide and whether its text does not fit.
    frame: Result<(Frame, bool), rendering::RenderError>,
}

/// Resolves and draws one slide. It composes and reads pixels, so it runs off
/// the GPUI thread.
fn draw_slide(
    record: Option<ThemeRecord>,
    content: TemplateContent,
    pixels: Option<Pixels>,
    held: Option<Arc<BackgroundPlate>>,
) -> Drawn {
    let (theme, findings) = match &record {
        Some(record) => {
            let resolved = resolve_theme(&record.theme, &OnePicture(pixels));
            (Arc::new(resolved.theme), resolved.findings)
        }
        None => (Arc::default(), Vec::new()),
    };
    // One image for each picture: an unchanged one keeps the image it has.
    let image = theme
        .plate()
        .filter(|plate| !held.as_ref().is_some_and(|held| Arc::ptr_eq(held, plate)))
        .and_then(|plate| plate_images::render_image(plate));
    let frame = render_template(&content, &theme, TargetDensity::SCALE_100);
    let behind = match (&frame, theme.plate()) {
        (Ok((frame, _)), Some(_)) => BehindText::of(frame),
        _ => None,
    };
    let frame = frame.map(|(frame, diagnostics)| {
        let overflows = diagnostics
            .findings
            .iter()
            .any(|finding| matches!(finding, ThemeFinding::Overflow { .. }));
        (frame, overflows)
    });
    Drawn {
        theme,
        image,
        findings,
        behind,
        frame,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::TestAppContext;

    use super::*;
    use crate::songs::StorageSlot;

    fn request(body: &str) -> Request {
        Request {
            record: None,
            content: TemplateContent {
                kind: rendering::TemplateKind::Lyrics,
                header: None,
                body: body.to_owned(),
                footer: None,
                image: None,
            },
            file: None,
        }
    }

    #[gpui::test]
    fn only_the_latest_of_the_slides_asked_for_during_a_drawing_is_drawn(cx: &mut TestAppContext) {
        let preview = cx.new(|_| Preview::new(Rc::new(StorageSlot::default())));
        let drawn = Rc::new(Cell::new(0));
        let counted = drawn.clone();
        let _observer =
            cx.update(|cx| cx.observe(&preview, move |_, _| counted.set(counted.get() + 1)));

        preview.update(cx, |preview, cx| {
            preview.show(request("Una"), cx);
            preview.show(request("Ikaduha"), cx);
            preview.show(request("Ikatulo"), cx);
        });
        cx.run_until_parked();

        assert_eq!(drawn.get(), 2, "the first, then the latest");
        let (latest, _) = render_template(
            &request("Ikatulo").content,
            &ResolvedTheme::default(),
            TargetDensity::SCALE_100,
        )
        .expect("drawn");
        let shown = preview.read_with(cx, |preview, _| preview.frame());
        assert_eq!(shown.as_deref(), Some(&latest));
    }
}
