//! The sample slide beside the controls, drawn off the GPUI thread.
//!
//! One drawing is in flight at a time. A request made meanwhile takes the place
//! of any still waiting, so only the latest is drawn next.

use std::{rc::Rc, sync::Arc};

use domain::{
    identity::ManagedAssetId,
    themes::{Background, DegradedCause, Rgb, TEXT_SUGGESTIONS, ThemeFinding},
};
use gpui::{AppContext as _, AsyncApp, Context, RenderImage, Task};
use rendering::{
    BackgroundPlate, BackgroundSource, DecodedImage, Frame, MAXIMUM_IMAGE_PIXELS, ResolvedTheme,
    TargetDensity, TemplateContent, render_template, resolve_theme, worst_contrasts,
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

/// The pixels of the one picture a Theme's background names.
struct OnePicture(Option<Pixels>);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<DecodedImage, DegradedCause> {
        match &self.0 {
            Some(Ok(pixels)) => Ok(DecodedImage::clone(pixels)),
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
    decoded: Option<(ManagedAssetId, Pixels)>,
    /// What the slide shown has to say of its Theme.
    findings: Vec<ThemeFinding>,
    /// Over a picture, the worst contrast of each color it was judged with.
    ratios: Vec<(Rgb, f64)>,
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
            ratios: Vec::new(),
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

    /// The contrast `ink` would have over the picture of the slide shown, by
    /// the renderer's worst-region rule.
    pub(super) fn ratio(&self, ink: Rgb) -> Option<f64> {
        let judged = self.ratios.iter().find(|(color, _)| *color == ink);
        judged.map(|(_, ratio)| *ratio)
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
            let asset =
                record
                    .as_ref()
                    .and_then(|record| match record.theme.settings().background() {
                        Background::Image { asset, .. } => Some(*asset),
                        Background::Solid(_) => None,
                    });
            let (pixels, keep) = match asset {
                None => (None, None),
                Some(asset) => match decoded.filter(|(held, _)| *held == asset) {
                    Some(kept) => (Some(kept.1.clone()), Some(kept)),
                    None => {
                        let (pixels, read) = read_pixels(source.as_ref(), asset, file, cx).await;
                        // A picture that could not be asked for is asked again.
                        let keep = read.then(|| (asset, pixels.clone()));
                        (Some(pixels), keep)
                    }
                },
            };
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
                this.ratios = drawn.ratios;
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
    ratios: Vec<(Rgb, f64)>,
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
    let mut ratios = Vec::new();
    if let (Ok((frame, _)), Some(record), Some(_)) = (&frame, &record, theme.plate()) {
        let colors = record.theme.settings().colors();
        let inks: Vec<Rgb> = [colors.text, colors.accent, colors.muted]
            .into_iter()
            .chain(TEXT_SUGGESTIONS.iter().map(|one| one.color))
            .collect();
        let worst = worst_contrasts(frame, &inks).unwrap_or_default();
        ratios = inks.into_iter().zip(worst).collect();
    }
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
        ratios,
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
