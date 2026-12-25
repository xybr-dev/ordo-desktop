//! The four operator viewports onto one finished canonical frame (T0.4 PR 9).
//!
//! This is where `rendering` and `ui` legitimately meet: a completed raster is
//! finished into shared pixels here, and the timeline thumbnail, Inspector,
//! Preview, and Program surfaces each show those same pixels through the one
//! [`ui::canonical_frame`] wrapper. These are four viewports onto one frame,
//! not four workflows: no Cue timeline, Inspector navigation, or
//! Preview-to-Program behavior lives here. The congregation window never
//! mounts any of these; it stays passive, square, and edge-to-edge.

use std::{rc::Rc, sync::Arc};

use domain::themes::Rgb;
use gpui::{
    AnyElement, Corners, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage, StyledImage,
    canvas, div, img, prelude::*, px,
};
use rendering::{BackgroundPaint, BackgroundPlate};
use ui::{canonical_frame::FinishedFrame, environment::UiEnvironment, tokens};

use crate::performance::display_path::{PaintTally, retained_glyphs};
use crate::plate_images::{plate_image, release_dead};

/// Finish a completed raster into the shared pixels every viewport shows.
///
/// The PNG bytes come through the qualified `tiny-skia` edge beside the
/// raster's own density-dependent extent; the logical size stays the
/// `1920x1080` invariant the wrapper owns. `None` when the raster has no
/// backing store to finish.
///
/// Finished rows are padded rightward with opaque black to a multiple of
/// 64px: the pinned GPUI revision uploads viewport images with an unpadded
/// `bytes_per_row`, which its wgpu atlas rejects unless `width * 4` is a
/// multiple of 256, and the failed tile stays cached under its image id, so
/// an unaligned width paints black forever instead of failing loudly. The
/// finished frame keeps the true raster extent as its visible size and
/// records the stride separately, so the wrapper crops the upload-only
/// padding instead of letterboxing it. Densities whose widths already align
/// (100/150/200%) encode byte-identically to the unpadded raster.
pub fn finish_frame(raster: &rendering::RasterizedFrame) -> Option<FinishedFrame> {
    crate::performance::hot_path::note(crate::performance::hot_path::HotPathKind::ImageDecode);
    let (width, height) = (raster.width(), raster.height());
    let aligned = width.next_multiple_of(64);
    let png = if aligned == width {
        raster.encode_png().ok()?
    } else {
        let padded = pad_rows(raster.rgba(), width, height, aligned)?;
        tiny_skia::Pixmap::from_vec(padded, tiny_skia::IntSize::from_wh(aligned, height)?)?
            .encode_png()
            .ok()?
    };
    FinishedFrame::new(png, width, height, aligned)
}

/// Pad one row-major RGBA buffer rightward to `aligned_width` with opaque
/// black, keeping every original pixel byte-identical.
fn pad_rows(rgba: &[u8], width: u32, height: u32, aligned_width: u32) -> Option<Vec<u8>> {
    let (width, height, aligned) = (width as usize, height as usize, aligned_width as usize);
    if aligned < width || rgba.len() != width * height * 4 {
        return None;
    }
    let mut padded = vec![0u8; aligned * height.saturating_mul(4)];
    for (row, dest) in padded.chunks_exact_mut(aligned * 4).enumerate() {
        dest[..width * 4].copy_from_slice(&rgba[row * width * 4..(row + 1) * width * 4]);
        for pixel in dest[width * 4..].chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    Some(padded)
}

/// One timeline cell: the finished frame at grid width. `index` scopes the
/// cell when a row of thumbnails shares a window.
pub fn timeline_thumbnail(
    frame: &FinishedFrame,
    index: usize,
    environment: UiEnvironment,
) -> AnyElement {
    let width = environment.preferences().scale.apply(320.0);
    div()
        .id(("canonical-thumbnail", index))
        .debug_selector(move || format!("canonical-thumbnail-{index}"))
        .w(gpui::px(width))
        .child(ui::canonical_frame::canonical_frame(
            frame,
            width,
            environment,
        ))
        .into_any_element()
}

/// The Inspector viewport: the finished frame beside the selected entity's
/// details.
pub fn inspector_frame(frame: &FinishedFrame, environment: UiEnvironment) -> AnyElement {
    let width = environment.preferences().scale.apply(480.0);
    div()
        .id("canonical-inspector")
        .debug_selector(|| "canonical-inspector".into())
        .w(gpui::px(width))
        .child(ui::canonical_frame::canonical_frame(
            frame,
            width,
            environment,
        ))
        .into_any_element()
}

/// The Preview viewport: the finished frame before it goes live.
pub fn preview_frame(frame: &FinishedFrame, environment: UiEnvironment) -> AnyElement {
    let width = environment.preferences().scale.apply(720.0);
    div()
        .id("canonical-preview")
        .debug_selector(|| "canonical-preview".into())
        .w(gpui::px(width))
        .child(ui::canonical_frame::canonical_frame(
            frame,
            width,
            environment,
        ))
        .into_any_element()
}

/// The operator Program monitor: the finished frame that is live. The
/// congregation window is not this; it stays a separate passive surface.
/// Production Preview and Program share the 720 width, so production holds
/// three distinct operator outer sizes (320 / 480 / 720 before Interface
/// scale), the sizes the milestone qualifies (Decision 266).
pub fn program_frame(frame: &FinishedFrame, environment: UiEnvironment) -> AnyElement {
    let width = environment.preferences().scale.apply(720.0);
    div()
        .id("canonical-program")
        .debug_selector(|| "canonical-program".into())
        .w(gpui::px(width))
        .child(ui::canonical_frame::canonical_frame(
            frame,
            width,
            environment,
        ))
        .into_any_element()
}

/// The live viewport: one retained canonical [`rendering::Frame`] drawn
/// straight into the GPUI scene at any width (Decision 310). This is the
/// path every live surface uses; the raster-based viewports above remain for
/// export only, and this function never calls `rasterize`.
///
/// `width` is already Interface-scaled by the caller; only the corner radius
/// is scaled here. `image` is the eagerly decoded foreground, so the first
/// paint is never a frame without its image.
///
/// The box is exactly `16:9` (`height = width * 9 / 16`), clipped to the
/// operator-only slide-viewport radius. `None` for `frame` is the black box:
/// no frame has arrived yet, or Program is black. Paint order matches
/// `rendering::rasterize`: the frame's background, then the foreground image (when `frame`
/// places one and `image` carries its decoded asset), then the glyphs. The
/// image sits at `placed.bounds` scaled by `width / logical_width`, so the
/// same frame lays out identically at every size; resizing only rescales
/// this element tree and never recomposes the frame.
///
/// `tally` records the glyph paint for tests and diagnostics; production
/// passes `None`.
///
/// A Program fade is [`live_viewport_fading`]; this is the unfaded box.
pub fn live_viewport(
    frame: Option<Arc<rendering::Frame>>,
    image: Option<Arc<RenderImage>>,
    width: f32,
    tally: Option<Rc<PaintTally>>,
    environment: UiEnvironment,
) -> AnyElement {
    live_viewport_fading(frame, image, width, tally, 1.0, environment)
}

/// [`live_viewport`] while the Engine fades the monitor: `opacity` is the
/// `ProgramView` opacity, and a black layer at `1 - opacity` is drawn over
/// the frame, so `1.0` is the plain viewport and `0.0` is solid black. The
/// frame itself is untouched, so a fade never recomposes or repaints
/// differently sized glyphs.
pub fn live_viewport_fading(
    frame: Option<Arc<rendering::Frame>>,
    image: Option<Arc<RenderImage>>,
    width: f32,
    tally: Option<Rc<PaintTally>>,
    opacity: f32,
    environment: UiEnvironment,
) -> AnyElement {
    viewport_box(frame, image, width, tally, opacity, environment, true)
}

/// The congregation window's viewport: the same box and paint as
/// [`live_viewport_fading`] with square corners, because the operator-only
/// viewport radius never reaches a congregation display.
pub fn congregation_viewport(
    frame: Option<Arc<rendering::Frame>>,
    image: Option<Arc<RenderImage>>,
    width: f32,
    opacity: f32,
    environment: UiEnvironment,
) -> AnyElement {
    viewport_box(frame, image, width, None, opacity, environment, false)
}

fn viewport_box(
    frame: Option<Arc<rendering::Frame>>,
    image: Option<Arc<RenderImage>>,
    width: f32,
    tally: Option<Rc<PaintTally>>,
    opacity: f32,
    environment: UiEnvironment,
    rounded: bool,
) -> AnyElement {
    let scale = environment.preferences().scale;
    let height = width * 9.0 / 16.0;
    let radius = px(if rounded {
        scale.apply(tokens::radius::SLIDE_VIEWPORT)
    } else {
        0.0
    });
    let background = frame
        .as_deref()
        .map_or(gpui::rgb(tokens::color::PROJECTION_BACKGROUND), background);
    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .overflow_hidden()
        .when(rounded, |viewport| viewport.rounded(radius))
        .bg(background)
        .child(release_dropped_plates())
        .children(
            viewport_layers(frame, image, width, tally, opacity, radius)
                .into_iter()
                .map(|(_, element)| element),
        )
        .into_any_element()
}

/// Paints nothing. Releases the images of plates that are gone, which a frame
/// with no plate would otherwise never notice.
fn release_dropped_plates() -> impl IntoElement {
    canvas(|_, _, _| (), |_, (), _, cx| release_dead(cx)).absolute()
}

/// What a viewport draws over its background color.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Layer {
    Plate,
    Image,
    Glyphs,
    Cover,
}

/// The viewport's layers in paint order: GPUI paints children in this order.
fn viewport_layers(
    frame: Option<Arc<rendering::Frame>>,
    image: Option<Arc<RenderImage>>,
    width: f32,
    tally: Option<Rc<PaintTally>>,
    opacity: f32,
    radius: Pixels,
) -> Vec<(Layer, AnyElement)> {
    let mut layers = Vec::new();
    if let Some(frame) = frame {
        let tally = tally.unwrap_or_default();
        if let BackgroundPaint::Plate(plate) = frame.paint() {
            let plate = plate_layer(Arc::clone(plate), radius, tally.clone());
            layers.push((Layer::Plate, plate.into_any_element()));
        }
        if let (Some(placed), Some(image)) = (frame.image(), image) {
            let (logical_width, _) = frame.logical_size();
            let factor = width / logical_width as f32;
            let image = img(image)
                .debug_selector(|| "live-viewport-image".into())
                .absolute()
                .left(px(placed.bounds.x as f32 * factor))
                .top(px(placed.bounds.y as f32 * factor))
                .w(px(placed.bounds.width as f32 * factor))
                .h(px(placed.bounds.height as f32 * factor))
                .object_fit(ObjectFit::Contain);
            layers.push((Layer::Image, image.into_any_element()));
        }
        let glyphs = retained_glyphs(frame, tally);
        layers.push((Layer::Glyphs, glyphs.into_any_element()));
    }
    let cover = 1.0 - opacity.clamp(0.0, 1.0);
    if cover > 0.0 {
        let cover = div()
            .debug_selector(|| "live-viewport-fade".into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::black().opacity(cover));
        layers.push((Layer::Cover, cover.into_any_element()));
    }
    layers
}

/// The solid color behind a frame: its paint, or for a picture background the
/// Theme's saved color, which shows until the picture is ready.
pub(crate) fn background(frame: &rendering::Frame) -> gpui::Rgba {
    match frame.paint() {
        BackgroundPaint::Solid(color) => theme_color(*color),
        BackgroundPaint::Plate(plate) => theme_color(plate.fallback()),
    }
}

/// A Theme color as GPUI paints it.
pub(crate) fn theme_color(color: Rgb) -> gpui::Rgba {
    gpui::rgb(u32::from(color.r) << 16 | u32::from(color.g) << 8 | u32::from(color.b))
}

/// The background picture across the whole viewport. It paints nothing until
/// the plate's image exists.
fn plate_layer(
    plate: Arc<BackgroundPlate>,
    radius: Pixels,
    tally: Rc<PaintTally>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let painted = plate_image(&plate, cx).and_then(|image| {
                let id = image.id;
                window
                    .paint_image(bounds, bounds, Corners::all(radius), image, 0, false)
                    .ok()
                    .map(|()| id)
            });
            tally.set_plate_image(painted);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use ui::environment::{
        InterfaceScale, PreparationAppearance, ResolvedAppearance, UiPreferences,
    };

    const SCALES: [InterfaceScale; 5] = [
        InterfaceScale::Percent100,
        InterfaceScale::Percent125,
        InterfaceScale::Percent150,
        InterfaceScale::Percent175,
        InterfaceScale::Percent200,
    ];

    fn environment_at(scale: InterfaceScale) -> UiEnvironment {
        UiEnvironment::new(
            UiPreferences {
                appearance: PreparationAppearance::Light,
                scale,
                ..Default::default()
            },
            ResolvedAppearance::Light,
        )
    }

    /// One mixed-language fixture through the production path: the
    /// runtime-owned canonical worker composes from live operator state,
    /// and these views rasterize and finish from that payload — never from
    /// a direct renderer call.
    fn compose_through_worker() -> (rendering::Frame, rendering::Diagnostics) {
        use crate::canonical::CanonicalCommand;
        use platform::tasks::{OwnedWorker, WorkerKind};
        use rendering::{TemplateContent, TemplateKind};

        let content = TemplateContent {
            kind: TemplateKind::Lyrics,
            header: Some("Bersikulo".to_owned()),
            body: "Maayong buntag, mga igsoon!\nPagdayeg sa Ginoo \u{2014} awit 95".to_owned(),
            footer: None,
            image: None,
        };
        let (commands, requests) = std::sync::mpsc::channel();
        let mut worker = OwnedWorker::spawn(WorkerKind::Canonical, move |cancel| {
            crate::canonical::serve_canonical(requests, cancel)
        })
        .expect("canonical worker must start");
        let environment = UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light);
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        commands
            .send(CanonicalCommand::Compose {
                environment,
                window_scale: 1.0,
                content,
                theme: Default::default(),
                reply: reply_tx,
            })
            .expect("canonical worker must accept the probe");
        let composed = reply_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("canonical worker must answer")
            .expect("fixture must compose through the worker");
        commands.send(CanonicalCommand::Stop).ok();
        let _ = worker.cancel_and_join();
        composed
    }

    /// One mixed-language fixture through the real path: compose on the
    /// production worker, then rasterize and finish, the way the runtime
    /// hands a frame to these views.
    fn finished_fixture() -> FinishedFrame {
        use rendering::TargetDensity;

        let (frame, _) = compose_through_worker();
        let raster = rendering::rasterize(&frame, TargetDensity::SCALE_100, &HashMap::new())
            .expect("fixture must rasterize");
        finish_frame(&raster).expect("raster must finish")
    }

    #[test]
    fn finishing_keeps_the_raster_extent_beside_the_bytes() {
        let finished = finished_fixture();
        assert_eq!(finished.logical_size(), (1920, 1080));
        assert_eq!(finished.pixel_size(), (1920, 1080));
        assert!(!finished.image().bytes().is_empty());
    }

    fn finished_at_density(percent: u16) -> rendering::RasterizedFrame {
        use rendering::TargetDensity;

        let density = TargetDensity::from_percent(percent).expect("valid density");
        let (frame, _) = compose_through_worker();
        rendering::rasterize(&frame, density, &HashMap::new()).expect("fixture must rasterize")
    }

    #[test]
    fn every_finished_width_survives_the_upload_alignment() {
        // The pinned GPUI revision uploads viewport images with an unpadded
        // bytes_per_row, which wgpu rejects unless width * 4 is a multiple
        // of 256: an unaligned stride paints black forever under its cached
        // image id instead of failing loudly. The finished frame keeps the
        // true density-derived extent as its visible size and carries the
        // stride separately for the wrapper to crop.
        for (percent, extent) in [
            (100, (1920, 1080)),
            (125, (2400, 1350)),
            (150, (2880, 1620)),
            (175, (3360, 1890)),
            (200, (3840, 2160)),
        ] {
            let finished = finish_frame(&finished_at_density(percent)).expect("raster must finish");
            let (pixel_w, pixel_h) = finished.pixel_size();
            assert_eq!((pixel_w, pixel_h), extent);
            let (upload_w, upload_h) = finished.upload_size();
            assert_eq!(upload_h, pixel_h);
            assert_eq!(upload_w % 64, 0);
            assert!(upload_w >= pixel_w);
            let decoded = tiny_skia::Pixmap::decode_png(finished.image().bytes())
                .expect("finished bytes must stay a decodable PNG");
            assert_eq!((decoded.width(), decoded.height()), (upload_w, upload_h));
        }
    }

    #[test]
    fn aligned_densities_finish_byte_identical_to_the_raster() {
        // Padding must be a no-op where the raster already aligns: 100, 150,
        // and 200% keep their exact finished bytes.
        for percent in [100, 150, 200] {
            let raster = finished_at_density(percent);
            let expected = raster.encode_png().expect("raster must encode");
            let finished = finish_frame(&raster).expect("raster must finish");
            assert_eq!(finished.image().bytes(), expected.as_slice());
            assert_eq!(
                finished.pixel_size(),
                (raster.width(), raster.height()),
                "{percent}% keeps its density-scaled extent"
            );
        }
    }

    #[test]
    fn padding_preserves_content_beside_opaque_black() {
        // 125% rasterizes 2400 wide and uploads 2432: the finished frame
        // keeps the true extent as its visible size, the original columns
        // keep their ink, and the stride's pad column is opaque black,
        // invisible against the slide background once cropped.
        let raster = finished_at_density(125);
        let finished = finish_frame(&raster).expect("raster must finish");
        assert_eq!(finished.pixel_size(), (2400, 1350));
        assert_eq!(finished.upload_size(), (2432, 1350));
        let decoded = tiny_skia::Pixmap::decode_png(finished.image().bytes())
            .expect("finished bytes must stay a decodable PNG");
        let (width, data) = (decoded.width(), decoded.data());
        assert!(
            data.chunks_exact(4).any(|pixel| pixel[0] > 32),
            "the finished slide must keep its glyph ink"
        );
        for y in 0..decoded.height() {
            let at = ((y * width + 2400) * 4) as usize;
            assert_eq!(
                &data[at..at + 4],
                &[0, 0, 0, 255],
                "the first pad column must stay opaque black on row {y}"
            );
        }
    }

    #[test]
    fn every_viewport_takes_the_same_finished_pixels() {
        // The data-level half of the exit check: at both viewport presets and
        // every Interface scale, all four consumers take the one shared frame,
        // so identical source bytes is structural, not coincidental. No
        // compositor output is claimed here, only the shared image source.
        let finished = finished_fixture();
        let expected = finished.image().bytes().to_vec();
        for scale in SCALES {
            let environment = environment_at(scale);
            for viewport in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
                let _ = viewport;
                let _ = timeline_thumbnail(&finished, 0, environment);
                let _ = inspector_frame(&finished, environment);
                let _ = preview_frame(&finished, environment);
                let _ = program_frame(&finished, environment);
                assert_eq!(
                    finished.image().bytes(),
                    expected.as_slice(),
                    "shared source bytes must survive {viewport:?} at {scale:?}"
                );
            }
        }
    }

    struct ViewportsHost {
        frame: FinishedFrame,
        environment: UiEnvironment,
    }

    impl gpui::Render for ViewportsHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
                .flex()
                .flex_col()
                .child(timeline_thumbnail(&self.frame, 0, self.environment))
                .child(inspector_frame(&self.frame, self.environment))
                .child(preview_frame(&self.frame, self.environment))
                .child(program_frame(&self.frame, self.environment))
        }
    }

    /// One operator viewport mounted alone, so its inner `canonical-frame`
    /// pixels box is unambiguous (the combined host reuses the same inner
    /// selectors four times). `which`: 0 thumbnail, 1 inspector, 2 preview,
    /// 3 program.
    struct SingleViewportHost {
        frame: FinishedFrame,
        environment: UiEnvironment,
        which: u8,
    }

    impl gpui::Render for SingleViewportHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            // The viewport must not be the window root: a width-only root
            // stretches to the window height, hiding the viewport's own
            // 16:9 box. Nesting it under a full-size parent keeps the
            // measured outer box honest.
            div().size_full().child(match self.which {
                0 => timeline_thumbnail(&self.frame, 0, self.environment),
                1 => inspector_frame(&self.frame, self.environment),
                2 => preview_frame(&self.frame, self.environment),
                _ => program_frame(&self.frame, self.environment),
            })
        }
    }

    /// The rendered half of the exit check: one fixture in all four viewports
    /// at both viewport presets and every Interface scale. Each outer box
    /// holds `16:9` and differs only in outer scale; the shared frame inside
    /// never moves. Production Preview and Program share the 720 width, so
    /// only three distinct outer sizes exist here (Decision 266).
    /// Source bytes plus geometry only, never compositor output (see the
    /// milestone E2E below for why no screenshot exists on this host).
    #[gpui::test]
    fn four_viewports_hold_one_frame_across_presets_and_scales(cx: &mut gpui::TestAppContext) {
        cx.update(ui::init).unwrap();
        let frame = finished_fixture();
        let expected = frame.image().bytes().to_vec();
        let (host, cx) = cx.add_window_view(|_, _| ViewportsHost {
            frame: frame.clone(),
            environment: environment_at(InterfaceScale::Percent100),
        });

        for (width, height) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
            cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
            for scale in SCALES {
                let environment = environment_at(scale);
                host.update(cx, |host, cx| {
                    host.environment = environment;
                    cx.notify();
                });
                cx.run_until_parked();

                for (selector, base) in [
                    ("canonical-thumbnail-0", 320.0f32),
                    ("canonical-inspector", 480.0),
                    ("canonical-preview", 720.0),
                    ("canonical-program", 720.0),
                ] {
                    let leaked: &'static str = Box::leak(selector.to_owned().into_boxed_str());
                    let bounds = cx
                        .debug_bounds(leaked)
                        .unwrap_or_else(|| panic!("{selector} must render"));
                    let outer = scale.apply(base);
                    let (actual_w, actual_h) =
                        (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    assert!(
                        (actual_w - outer).abs() < 1.0,
                        "{selector} outer width must follow scale: got {actual_w} for {outer}"
                    );
                    assert!(
                        (actual_h - outer * 9.0 / 16.0).abs() < 1.0,
                        "{selector} must hold 16:9: got {actual_h} for {outer}"
                    );
                }
                assert!(
                    cx.debug_bounds("canonical-frame").is_some(),
                    "the shared wrapper must render inside every viewport"
                );
                assert_eq!(
                    frame.image().bytes(),
                    expected.as_slice(),
                    "shared source bytes must not move with preset or scale"
                );
            }
        }
    }

    /// No operator-only node reaches the congregation window: it mounts no
    /// canonical viewport, keeps its Program and status selectors, reserves
    /// the Program pixels box edge-to-edge (black until the background
    /// encode lands, then the complete image), and takes no focus.
    #[gpui::test]
    fn congregation_mounts_no_operator_viewport(cx: &mut gpui::TestAppContext) {
        use presentation::{CongregationState, OutputStatus, ProgramFrame};

        cx.update(ui::init).unwrap();
        let state = CongregationState::new(
            ProgramFrame::new(7, 1, 1, vec![0, 0, 0, 255]).expect("complete frame"),
            OutputStatus::Connected,
        );
        let (_, cx) = cx.add_window_view(|_, cx| crate::CongregationView::new(state, cx));
        cx.run_until_parked();

        for selector in [
            "canonical-frame",
            "canonical-thumbnail-0",
            "canonical-inspector",
            "canonical-preview",
            "canonical-program",
        ] {
            assert!(
                cx.debug_bounds(selector).is_none(),
                "congregation must not mount {selector}"
            );
        }
        assert!(cx.debug_bounds("program-frame-7").is_some());
        assert!(cx.debug_bounds("output-status-Connected").is_some());
        assert!(
            cx.debug_bounds("congregation-frame-pixels").is_some(),
            "congregation must paint the complete Program pixels"
        );
        assert!(cx.update(|window, cx| window.focused(cx).is_none()));
    }

    /// T0.4 milestone E2E (`MILESTONES.md` T0.4 `[UI-AUTO]`): render one
    /// mixed-language fixture once, display it in the four operator viewports
    /// plus the production congregation renderer, check every surface's
    /// image source plus geometry, and assert identical canonical content
    /// and unchanged pagination.
    ///
    /// Composition runs once on the production canonical worker; the raster,
    /// the operator [`FinishedFrame`], and the congregation
    /// [`presentation::ProgramFrame`] each derive once from that single
    /// frame. All five surfaces mount for real: the four operator viewports
    /// through their production wrappers at production sizes (timeline 320 /
    /// Inspector 480 / Preview 720 / Program 720, before Interface scale;
    /// Preview and Program share 720, so only three distinct operator outer
    /// sizes exist, per Decision 266), and the congregation output through
    /// the production [`crate::CongregationView`], which reserves the Program
    /// pixels box edge-to-edge (black until the background encode lands).
    /// This is source-byte plus geometry inspection only, NOT a compositor
    /// screenshot: `gpui::TestAppContext` always constructs `TestPlatform`
    /// without any headless renderer on every OS, so
    /// `window.render_to_image` returns `Err` on macOS too and no compositor
    /// pixel readback exists to claim here. No screenshot is attempted and
    /// no mocked pixels are claimed as compositor output; the gate is each
    /// surface's measured outer/inner bounds plus its `img` image source
    /// (id and decodable backing bytes) against the one rasterization.
    /// Captured-pixel equivalence is not automated: it is recorded as row 28
    /// in `docs/qualification/milestone-0/EXCEPTIONS.md`, and packaged
    /// canonical bytes are compared by `windows-canonical-invariance`. This
    /// host proves the sources and boxes a capture would read. Only outer bounds may differ; everything inside
    /// must stay identical. Mounted congregation isolation stays
    /// pinned by `congregation_mounts_no_operator_viewport` and window
    /// topology by `native-runtime/tests/runtime.rs`; this E2E pins the
    /// shared content and pagination.
    #[gpui::test]
    fn milestone_e2e_one_fixture_feeds_four_viewports_and_congregation(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::canonical::CanonicalCommand;
        use platform::tasks::{OwnedWorker, WorkerKind};
        use presentation::{CongregationState, OutputStatus, ProgramFrame};
        use rendering::{TargetDensity, TemplateContent, TemplateKind};

        cx.update(ui::init).unwrap();

        // One mixed-language fixture: Cebuano, Tagalog, and English lines
        // plus bundled-fallback glyphs (peso sign, Greek alpha), so the
        // composition exercises the Noto path with real ids, never `.notdef`.
        let content = TemplateContent {
            kind: TemplateKind::Lyrics,
            header: Some("Mixed".to_owned()),
            body: "Maayong buntag, mga igsoon!\nmagandang umaga, mga kapatid \u{2014} awit 95 \u{3B1}\nthe choir sings, salmo 7 \u{20B1}".to_owned(),
            footer: None,
            image: None,
        };

        // Compose once, on the production worker off the GPUI thread.
        let (commands, requests) = std::sync::mpsc::channel();
        let mut worker = OwnedWorker::spawn(WorkerKind::Canonical, move |cancel| {
            crate::canonical::serve_canonical(requests, cancel)
        })
        .expect("canonical worker must start");
        let environment = UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light);
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        commands
            .send(CanonicalCommand::Compose {
                environment,
                window_scale: 1.0,
                content,
                theme: Default::default(),
                reply: reply_tx,
            })
            .expect("canonical worker must accept the fixture");
        let (frame, diagnostics) = reply_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("canonical worker must answer")
            .expect("fixture must compose through the worker");
        commands.send(CanonicalCommand::Stop).ok();
        let _ = worker.cancel_and_join();

        // Capture the canonical output and pagination once, at the edge.
        let baseline_serialization = frame.serialize();
        let baseline_pagination = frame.pagination().clone();
        let baseline_warnings = diagnostics.warnings.clone();
        assert!(
            baseline_serialization.contains("font=fallback"),
            "the mixed-language fixture must exercise the bundled fallback"
        );
        assert!(
            !baseline_serialization
                .lines()
                .any(|line| line.contains(" id=0 ")),
            "the fixture must pin real fallback glyphs, never `.notdef`"
        );

        // Rasterize once; both renderers derive from this single sampling.
        let raster = rendering::rasterize(&frame, TargetDensity::SCALE_100, &HashMap::new())
            .expect("fixture must rasterize");
        assert_eq!(raster.logical_size(), (1920, 1080));
        let raster_bytes = raster.rgba().to_vec();
        let (raster_w, raster_h) = (raster.width(), raster.height());

        // Finish once per renderer from the one composition.
        let finished = finish_frame(&raster).expect("raster must finish");
        let finished_bytes = finished.image().bytes().to_vec();
        let program =
            ProgramFrame::from_raster(1, raster).expect("raster must feed the congregation seam");
        // The congregation renderer shows the same sampling: identical bytes
        // and extent under the one revision.
        assert_eq!(program.revision(), 1);
        assert_eq!((program.width(), program.height()), (raster_w, raster_h));
        assert_eq!(
            program.rgba(),
            raster_bytes.as_slice(),
            "congregation bytes must equal the rasterized canonical output"
        );
        let congregation = CongregationState::new(program, OutputStatus::Connected);
        assert_eq!(
            congregation.program().rgba(),
            raster_bytes.as_slice(),
            "congregation state must carry the one composition"
        );

        // Measure the one finished frame in all four operator viewports,
        // then mount the production congregation renderer on the same
        // composition: each `add_window_view` borrows the app context, so
        // the operator assertions close out before the second window opens.
        {
            let (_, cx) = cx.add_window_view(|_, _| ViewportsHost {
                frame: finished.clone(),
                environment: environment_at(InterfaceScale::Percent100),
            });
            // Measure every operator surface at both qualified viewport presets;
            // only the outer scale is normalized, everything inside must stay
            // identical. Backing bytes plus bounds here, not a screenshot.
            for (width, height) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
                cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
                cx.run_until_parked();
                let mut outers = Vec::new();
                for (selector, base) in [
                    ("canonical-thumbnail-0", 320.0f32),
                    ("canonical-inspector", 480.0),
                    ("canonical-preview", 720.0),
                    ("canonical-program", 720.0),
                ] {
                    let leaked: &'static str = Box::leak(selector.to_owned().into_boxed_str());
                    let bounds = cx
                        .debug_bounds(leaked)
                        .unwrap_or_else(|| panic!("{selector} must render at {width}x{height}"));
                    let (actual_w, actual_h) =
                        (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    assert!(
                        (actual_w - base).abs() < 1.0,
                        "{selector} outer width must follow its viewport: got {actual_w} for {base}"
                    );
                    assert!(
                        (actual_h - base * 9.0 / 16.0).abs() < 1.0,
                        "{selector} must hold 16:9: got {actual_h} for {base}"
                    );
                    outers.push(actual_w);
                }
                // Production Preview and Program share the 720 width by design
                // (Decision 266), so only three distinct operator outer sizes
                // exist; the shared frame inside never moves.
                assert!(
                    (outers[2] - outers[3]).abs() < 1.0,
                    "production Preview and Program share 720: {outers:?}"
                );
                let mut sorted = outers.clone();
                sorted.sort_by(|left, right| left.total_cmp(right));
                let mut distinct: Vec<f32> = Vec::with_capacity(4);
                for width in sorted {
                    let is_new = match distinct.last() {
                        None => true,
                        Some(last) => (width - *last).abs() > 1.0,
                    };
                    if is_new {
                        distinct.push(width);
                    }
                }
                assert_eq!(
                    distinct.len(),
                    3,
                    "production holds three distinct operator outer sizes: {outers:?}"
                );
                for pair in distinct.windows(2) {
                    assert!(
                        pair[1] - pair[0] > 1.0,
                        "viewports must differ only in outer scale: {outers:?}"
                    );
                }
                assert_eq!(
                    finished.image().bytes(),
                    finished_bytes.as_slice(),
                    "shared operator source bytes must not move with the preset"
                );
            }
        }

        // Per-surface image-source plus geometry only, never compositor
        // output: each operator viewport mounts alone so its inner pixels
        // box is unambiguous. The mounted `img` source (id and decodable
        // backing bytes) must equal the one rasterization beside each
        // surface's measured bounds. No compositor screenshot is attempted:
        // `TestAppContext` supplies no headless renderer on any OS, so
        // `render_to_image` would return `Err` everywhere.
        for (which, selector, base) in [
            (0u8, "canonical-thumbnail-0", 320.0f32),
            (1, "canonical-inspector", 480.0),
            (2, "canonical-preview", 720.0),
            (3, "canonical-program", 720.0),
        ] {
            let (host, cx) = cx.add_window_view(|_, _| SingleViewportHost {
                frame: finished.clone(),
                environment: environment_at(InterfaceScale::Percent100),
                which,
            });
            cx.simulate_resize(gpui::size(gpui::px(1920.0), gpui::px(1080.0)));
            cx.run_until_parked();
            let leaked: &'static str = Box::leak(selector.to_owned().into_boxed_str());
            let outer = cx
                .debug_bounds(leaked)
                .unwrap_or_else(|| panic!("{selector} must render alone"));
            let (outer_w, outer_h) = (f32::from(outer.size.width), f32::from(outer.size.height));
            assert!(
                (outer_w - base).abs() < 1.0 && (outer_h - base * 9.0 / 16.0).abs() < 1.0,
                "{selector} alone must hold its viewport box: got {outer_w}x{outer_h} for {base}"
            );
            let inner = cx
                .debug_bounds("canonical-frame-pixels")
                .unwrap_or_else(|| panic!("{selector} must paint its pixels box"));
            let (inner_w, inner_h) = (f32::from(inner.size.width), f32::from(inner.size.height));
            assert!(
                (inner_w - base).abs() < 1.0 && (inner_h - base * 9.0 / 16.0).abs() < 1.0,
                "{selector} pixels box must fill its viewport box: got {inner_w}x{inner_h} for {base}"
            );
            let (source_id, source_bytes) = host.read_with(cx, |host, _| {
                (host.frame.image().id(), host.frame.image().bytes().to_vec())
            });
            assert_eq!(
                source_id,
                finished.image().id(),
                "{selector} must show the shared image source"
            );
            let decoded = tiny_skia::Pixmap::decode_png(&source_bytes)
                .unwrap_or_else(|_| panic!("{selector} bytes must stay a decodable PNG"));
            assert_eq!(
                decoded.data(),
                raster_bytes.as_slice(),
                "{selector} backing bytes must equal the one rasterization"
            );
        }

        // The congregation surface's boxes plus backing bytes: the pixels
        // box must fill the 16:9 window edge-to-edge, and the exact backing
        // bytes the background encode publishes must decode to the one
        // rasterization. Source bytes plus bounds only, never compositor
        // output; no compositor screenshot is attempted here either.
        let (congregation_view, cx) =
            cx.add_window_view(|_, cx| crate::CongregationView::new(congregation.clone(), cx));
        cx.simulate_resize(gpui::size(gpui::px(1920.0), gpui::px(1080.0)));
        cx.run_until_parked();
        let pixels = cx
            .debug_bounds("congregation-frame-pixels")
            .expect("congregation must reserve the Program pixels box");
        let (actual_w, actual_h) = (f32::from(pixels.size.width), f32::from(pixels.size.height));
        assert!(
            (actual_w - 1920.0).abs() < 1.0 && (actual_h - 1080.0).abs() < 1.0,
            "congregation pixels box must fill the output: got {actual_w}x{actual_h}"
        );
        // The background encode lands via the Context executors; park until
        // the complete image publishes (the surface holds black until then).
        for _ in 0..100 {
            let ready = congregation_view.read_with(cx, |view, _| view.image().is_some());
            if ready {
                break;
            }
            cx.run_until_parked();
        }
        let painted = congregation_view.read_with(cx, |view, _| {
            view.image()
                .expect("congregation background encode must land")
                .bytes()
                .to_vec()
        });
        let decoded = tiny_skia::Pixmap::decode_png(&painted)
            .expect("congregation bytes must stay a decodable PNG");
        assert_eq!(
            (decoded.width(), decoded.height()),
            (raster_w, raster_h),
            "congregation output must carry the raster extent"
        );
        assert_eq!(
            decoded.data(),
            raster_bytes.as_slice(),
            "congregation backing bytes must equal the one rasterization"
        );
        let decoded = tiny_skia::Pixmap::decode_png(&finished_bytes)
            .expect("operator bytes must stay a decodable PNG");
        assert_eq!(
            decoded.data(),
            raster_bytes.as_slice(),
            "operator backing bytes must equal the one rasterization"
        );

        // Unchanged pagination: the one logical frame still serializes and
        // paginates exactly as composed, after every surface consumed it.
        assert_eq!(
            frame.serialize(),
            baseline_serialization,
            "canonical content must be identical on every surface"
        );
        assert_eq!(
            frame.pagination(),
            &baseline_pagination,
            "pagination inputs must be unchanged on every surface"
        );
        assert_eq!(
            diagnostics.warnings, baseline_warnings,
            "diagnostics must ride beside the complete frame unchanged"
        );
        assert_eq!(
            congregation.program().rgba(),
            raster_bytes.as_slice(),
            "congregation backing bytes must still equal the one rasterization"
        );
    }
}

#[cfg(test)]
mod live_viewport_tests {
    use super::*;
    use crate::performance::display_path::glyph_count;
    use crate::presenter::frames::test_support::{fixture_snapshot, frame_ids};
    use gpui::{Context, Render, TestAppContext, Window, size};
    use ui::environment::{ResolvedAppearance, UiPreferences};

    /// Thumbnail, mini, and monitor widths in logical px.
    const WIDTHS: [f32; 3] = [270.0, 360.0, 488.0];

    fn environment() -> UiEnvironment {
        UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light)
    }

    struct Host {
        frame: Option<Arc<rendering::Frame>>,
        image: Option<Arc<RenderImage>>,
        tallies: Vec<Rc<PaintTally>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut column = div().flex().flex_col().items_start();
            for (index, width) in WIDTHS.into_iter().enumerate() {
                column = column.child(
                    div()
                        .debug_selector(move || format!("viewport-{index}"))
                        .child(live_viewport(
                            self.frame.clone(),
                            self.image.clone(),
                            width,
                            Some(self.tallies[index].clone()),
                            environment(),
                        )),
                );
            }
            column
        }
    }

    fn open(
        cx: &mut TestAppContext,
        frame: Option<Arc<rendering::Frame>>,
        image: Option<Arc<RenderImage>>,
    ) -> (gpui::Entity<Host>, &mut gpui::VisualTestContext) {
        cx.update(ui::init).unwrap();
        let (host, cx) = cx.add_window_view(|_, _| Host {
            frame,
            image,
            tallies: WIDTHS.iter().map(|_| Rc::default()).collect(),
        });
        cx.simulate_resize(size(px(900.0), px(900.0)));
        cx.run_until_parked();
        (host, cx)
    }

    fn compose_fixture(
        cx: &TestAppContext,
        with_image: bool,
    ) -> (Arc<rendering::Frame>, Option<Arc<RenderImage>>) {
        let snapshot = fixture_snapshot();
        let id = frame_ids(&snapshot, with_image)[0];
        let content = snapshot.frame(id).expect("fixture frame");
        let frame = Arc::new(rendering::compose(content).expect("fixture composes"));
        let image = content.image.as_ref().map(|foreground| {
            let asset = domain::presentation::AssetId::parse(&foreground.id).unwrap();
            let bytes = snapshot.asset(asset).expect("fixture asset").to_vec();
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
            cx.update(|app| image.to_image_data(app.svg_renderer()))
                .expect("fixture asset decodes")
        });
        (frame, image)
    }

    #[gpui::test]
    fn one_frame_paints_the_same_glyphs_at_every_width_in_16_by_9(cx: &mut TestAppContext) {
        let (frame, _) = compose_fixture(cx, false);
        let expected = glyph_count(&frame);
        assert!(expected > 0, "the fixture frame must place glyphs");
        let (host, cx) = open(cx, Some(frame), None);

        for (index, width) in WIDTHS.into_iter().enumerate() {
            let selector: &'static str = Box::leak(format!("viewport-{index}").into_boxed_str());
            let bounds = cx.debug_bounds(selector).expect("viewport is on screen");
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            assert!((w - width).abs() < 0.5, "width {w} != {width}");
            assert!(
                (h - width * 9.0 / 16.0).abs() < 0.5,
                "height {h} is not 16:9"
            );

            let tally = host.read_with(cx, |host, _| host.tallies[index].clone());
            // The GPUI test platform has a fake text system. Every glyph
            // placement still succeeds there (the display-path tests rely on
            // the same), so the tally counts successes; the attempts check
            // below is the weaker form that would still hold if a platform
            // refused glyphs.
            assert_eq!(
                tally.glyphs() + tally.failed(),
                expected,
                "attempts at {width}"
            );
            assert_eq!(tally.failed(), 0, "failed glyphs at {width}");
            // No opaque quad may sit over a foreground image.
            assert_eq!(tally.quads(), 0, "background quads at {width}");
            assert_eq!(tally.glyphs(), expected, "glyphs at {width}");
        }
    }

    #[gpui::test]
    fn the_placed_image_scales_with_the_viewport(cx: &mut TestAppContext) {
        let (frame, image) = compose_fixture(cx, true);
        let placed = frame.image().expect("image frame places an image").bounds;
        let (logical_width, _) = frame.logical_size();
        let (_host, cx) = open(cx, Some(frame), image);

        // Every viewport holds an image element under one shared selector,
        // and the lookup returns one of them: derive which viewport it
        // belongs to from its width, then check the whole placement there.
        let image = cx
            .debug_bounds("live-viewport-image")
            .expect("image element");
        let close = |a: gpui::Pixels, b: f32| (f32::from(a) - b).abs() < 0.5;
        let index = WIDTHS
            .iter()
            .position(|width| {
                close(
                    image.size.width,
                    placed.width as f32 * width / logical_width as f32,
                )
            })
            .expect("the image width matches one viewport's scale");
        let factor = WIDTHS[index] / logical_width as f32;
        let selector: &'static str = Box::leak(format!("viewport-{index}").into_boxed_str());
        let viewport = cx.debug_bounds(selector).expect("viewport");
        assert!(close(image.size.height, placed.height as f32 * factor));
        assert!(close(
            image.origin.x - viewport.origin.x,
            placed.x as f32 * factor
        ));
        assert!(close(
            image.origin.y - viewport.origin.y,
            placed.y as f32 * factor
        ));
    }

    #[gpui::test]
    fn no_frame_is_a_black_box_that_paints_nothing(cx: &mut TestAppContext) {
        let (host, cx) = open(cx, None, None);
        let bounds = cx.debug_bounds("viewport-2").expect("viewport");
        assert!((f32::from(bounds.size.height) - WIDTHS[2] * 9.0 / 16.0).abs() < 0.5);
        host.read_with(cx, |host, _| {
            assert!(host.tallies.iter().all(|tally| tally.draws() == 0));
        });
    }

    /// The live path draws the retained frame; only export rasterizes.
    #[test]
    fn live_viewport_never_rasterizes() {
        // The repo checks out with CRLF on Windows (`core.autocrlf`).
        let source = include_str!("canonical_views.rs").replace(['\r'], "");
        let start = source.find("pub fn live_viewport(").expect("live_viewport");
        let body = &source[start..];
        let end = body.find("\n}\n").expect("end of live_viewport");
        let body = &body[..end];
        assert!(!body.contains("rasterize"));
        assert!(!body.contains("finish_frame"));
    }
}

/// The live path and the raster path draw the same Theme.
#[cfg(test)]
mod theme_paint_tests {
    use super::*;
    use crate::performance::display_path::PaintedLine;
    use crate::plate_images::{conversions_and_held, plate_image};
    use domain::identity::{EntityId, ManagedAssetId, RevisionId, ThemeId};
    use domain::themes::{
        Background, DegradedCause, FocalPoint, Lettering, Overlay, Rgb, RoleStyle, RoleStyles,
        TextColors, TextRole, Theme, ThemeSettings, Typeface, ordo_black,
    };
    use gpui::{Context, Hsla, Render, TestAppContext, VisualTestContext, Window, size};
    use rendering::{
        BackgroundPaint, BackgroundPlate, BackgroundSource, DecodedImage, RasterizedFrame,
        TargetDensity, TemplateContent, TemplateKind,
    };
    use std::collections::HashMap;
    use ui::environment::{ResolvedAppearance, UiPreferences};

    const TEXT: Rgb = Rgb {
        r: 250,
        g: 220,
        b: 40,
    };
    const ACCENT: Rgb = Rgb {
        r: 244,
        g: 217,
        b: 144,
    };
    const MUTED: Rgb = Rgb {
        r: 181,
        g: 196,
        b: 221,
    };
    const GREEN: Rgb = Rgb {
        r: 10,
        g: 80,
        b: 40,
    };
    const WIDTH: f32 = 480.0;
    /// A point clear of the text in every specimen.
    const CORNER: (u32, u32) = (40, 40);
    /// A second background point, in the picture's other half.
    const FAR_CORNER: (u32, u32) = (1880, 1040);

    struct Source;

    impl BackgroundSource for Source {
        fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
            let rgba = (0..90u32)
                .flat_map(|y| (0..160u32).map(move |x| (x, y)))
                .flat_map(|(x, y)| [x as u8, 60, 2 * y as u8, 255])
                .collect();
            DecodedImage::new(160, 90, rgba)
                .map(Arc::new)
                .map_err(|_| DegradedCause::Corrupt)
        }
    }

    fn frame(background: Background) -> Arc<rendering::Frame> {
        frame_of(
            background,
            TemplateContent {
                kind: TemplateKind::Lyrics,
                header: None,
                body: "II".to_owned(),
                footer: None,
                image: None,
            },
        )
    }

    fn frame_of(background: Background, content: TemplateContent) -> Arc<rendering::Frame> {
        let black = ordo_black();
        let style = |role| black.settings().style(role).clone();
        let roles = RoleStyles {
            lyrics: style(TextRole::Lyrics),
            response: style(TextRole::Response),
            psalm: style(TextRole::Psalm),
            reading_passage: style(TextRole::ReadingPassage),
            general_text: style(TextRole::GeneralText),
            title: style(TextRole::Title),
            song_title: style(TextRole::SongTitle),
            subtitle: style(TextRole::Subtitle),
            meta: style(TextRole::Meta),
            label: style(TextRole::Label),
            citation: style(TextRole::Citation),
        };
        let settings = ThemeSettings::new(
            roles,
            TextColors::uniform(TEXT),
            background,
            black.settings().layout(),
            black.settings().safe_area(),
        )
        .expect("valid settings");
        let theme = Theme::new(
            ThemeId::from_entity(EntityId::from_random_bytes([1; 16])),
            "Specimen",
            settings,
            RevisionId::from_entity(EntityId::from_random_bytes([2; 16])),
        )
        .expect("a parish Theme");
        let resolved = rendering::resolve_theme(&theme, &Source).theme;
        let (frame, _) = rendering::render_template(&content, &resolved, TargetDensity::SCALE_100)
            .expect("the slide composes");
        Arc::new(frame)
    }

    fn solid() -> Arc<rendering::Frame> {
        frame(Background::Solid(GREEN))
    }

    fn picture() -> Arc<rendering::Frame> {
        dimmed(40)
    }

    /// The picture Theme under a black overlay of `opacity` percent, so each
    /// opacity is a different plate.
    fn dimmed(opacity: u8) -> Arc<rendering::Frame> {
        frame(Background::Image {
            asset: ManagedAssetId::from_entity(EntityId::from_random_bytes([3; 16])),
            focal: FocalPoint::new(50, 50).expect("percent"),
            overlay: Some(Overlay::new(Rgb::BLACK, opacity).expect("percent")),
            fallback: GREEN,
        })
    }

    fn plate(frame: &rendering::Frame) -> &Arc<BackgroundPlate> {
        match frame.paint() {
            BackgroundPaint::Plate(plate) => plate,
            BackgroundPaint::Solid(_) => panic!("the picture theme paints a plate"),
        }
    }

    /// One view showing several Themes at once.
    struct Cards(Vec<(Arc<rendering::Frame>, Rc<PaintTally>)>);

    impl Render for Cards {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .size_full()
                .children(self.0.iter().map(|(frame, tally)| {
                    live_viewport(
                        Some(frame.clone()),
                        None,
                        100.0,
                        Some(tally.clone()),
                        UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light),
                    )
                }))
        }
    }

    /// Run queued work, giving up on a view that never stops asking for more.
    fn settles(cx: &mut VisualTestContext) -> bool {
        (0..2_000).any(|_| !cx.executor().tick())
    }

    #[gpui::test]
    fn nine_plates_in_one_view_are_each_converted_once(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let frames: Vec<_> = (0..9).map(|step| dimmed(step * 10)).collect();
        let cards: Vec<_> = frames
            .iter()
            .map(|frame| (frame.clone(), Rc::<PaintTally>::default()))
            .collect();
        let (view, cx) = cx.add_window_view(|_, _| Cards(cards));
        cx.simulate_resize(size(px(600.0), px(400.0)));

        assert!(settles(cx), "the view must come to rest");
        view.read_with(cx, |view, _| {
            assert!(
                view.0
                    .iter()
                    .all(|(_, tally)| tally.plate_image().is_some())
            );
        });
        assert_eq!(cx.update(|_, cx| conversions_and_held(cx)), (9, 9));
    }

    #[gpui::test]
    fn an_idle_window_keeps_its_plate_while_nine_others_are_viewed(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let idle = dimmed(95);
        let (_idle_window, _) = cx.add_window_view(|_, _| Retained(idle.clone()));
        let kept = plate(&idle).clone();
        let shown = cx.update(|cx| plate_image(&kept, cx));
        assert!(shown.is_none());
        cx.run_until_parked();
        let first = cx.update(|cx| plate_image(&kept, cx)).expect("ready");

        for step in 0..9 {
            let other = dimmed(step * 10);
            cx.update(|cx| plate_image(plate(&other), cx));
            cx.run_until_parked();
        }

        cx.update(|cx| {
            let still = plate_image(&kept, cx).expect("still ready");
            assert_eq!(still.id, first.id);
            assert_eq!(conversions_and_held(cx).0, 10);
        });
    }

    #[gpui::test]
    fn plates_dropped_before_conversion_leave_nothing_behind(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let frames: Vec<_> = (0..9).map(|step| dimmed(step * 10 + 1)).collect();
        let plates: Vec<_> = frames
            .iter()
            .map(|frame| Arc::downgrade(plate(frame)))
            .collect();
        cx.update(|cx| {
            for frame in &frames {
                assert!(plate_image(plate(frame), cx).is_none());
            }
        });
        drop(frames);
        assert!(
            plates.iter().all(|plate| plate.strong_count() == 0),
            "a queued conversion must not keep its plate"
        );

        let (_, cx) = cx.add_window_view(|_, _| Cards(vec![(solid(), Rc::default())]));
        assert!(settles(cx), "the view must come to rest");
        assert_eq!(cx.update(|_, cx| conversions_and_held(cx).1), 0);
    }

    #[gpui::test]
    fn painting_a_viewport_releases_the_image_of_a_dropped_plate(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let frame = dimmed(15);
        cx.update(|cx| plate_image(plate(&frame), cx));
        cx.run_until_parked();
        drop(frame);
        assert_eq!(cx.update(|cx| conversions_and_held(cx).1), 1);

        let (_, cx) = cx.add_window_view(|_, _| Cards(vec![(solid(), Rc::default())]));
        assert!(settles(cx), "the view must come to rest");
        assert_eq!(cx.update(|_, cx| conversions_and_held(cx).1), 0);
    }

    #[gpui::test]
    fn a_dropped_plate_is_released(cx: &mut TestAppContext) {
        let first = dimmed(10);
        cx.update(|cx| plate_image(plate(&first), cx));
        cx.run_until_parked();
        drop(first);

        let second = dimmed(20);
        cx.update(|cx| {
            plate_image(plate(&second), cx);
            assert_eq!(conversions_and_held(cx), (2, 1));
        });
    }

    fn exported(frame: &rendering::Frame) -> RasterizedFrame {
        rendering::rasterize(frame, TargetDensity::SCALE_100, &HashMap::new())
            .expect("the frame rasterizes")
    }

    fn pixel(raster: &RasterizedFrame, (x, y): (u32, u32)) -> [u8; 4] {
        let at = ((y * raster.width() + x) * 4) as usize;
        raster.rgba()[at..at + 4].try_into().expect("four bytes")
    }

    /// The middle of the first capital I's stem.
    fn stem(frame: &rendering::Frame) -> (u32, u32) {
        let line = &frame.body_lines()[0];
        let (first, second) = (&line.glyphs[0], &line.glyphs[1]);
        (
            ((first.x + second.x) / 2) as u32,
            (first.y - line.size as i32 / 3) as u32,
        )
    }

    fn color([r, g, b, _]: [u8; 4]) -> gpui::Rgba {
        gpui::rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
    }

    struct Host {
        frame: Option<Arc<rendering::Frame>>,
        opacity: f32,
        tally: Rc<PaintTally>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(live_viewport_fading(
                self.frame.clone(),
                None,
                WIDTH,
                Some(self.tally.clone()),
                self.opacity,
                UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light),
            ))
        }
    }

    fn open(cx: &mut TestAppContext) -> (gpui::Entity<Host>, &mut VisualTestContext) {
        cx.update(ui::init).unwrap();
        let (host, cx) = cx.add_window_view(|_, _| Host {
            frame: None,
            opacity: 1.0,
            tally: Rc::default(),
        });
        cx.simulate_resize(size(px(900.0), px(600.0)));
        cx.run_until_parked();
        (host, cx)
    }

    fn show(cx: &mut VisualTestContext, host: &gpui::Entity<Host>, frame: Arc<rendering::Frame>) {
        host.update(cx, |host, cx| {
            host.frame = Some(frame);
            cx.notify();
        });
    }

    /// The colors of the quads spanning the whole viewport, bottom first.
    fn viewport_quads(cx: &mut VisualTestContext) -> Vec<gpui::Background> {
        cx.update(|window, _| {
            let width = WIDTH * window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| (quad.bounds.size.width.0 - width).abs() < 0.5)
                .map(|quad| quad.background)
                .collect()
        })
    }

    #[gpui::test]
    fn a_solid_theme_paints_the_exported_colors(cx: &mut TestAppContext) {
        let frame = solid();
        let raster = exported(&frame);
        let (host, cx) = open(cx);
        show(cx, &host, frame.clone());
        cx.run_until_parked();

        let background = pixel(&raster, CORNER);
        assert_eq!(background, [GREEN.r, GREEN.g, GREEN.b, 255]);
        assert_eq!(viewport_quads(cx), vec![color(background).into()]);

        let ink = pixel(&raster, stem(&frame));
        assert_eq!(ink, [TEXT.r, TEXT.g, TEXT.b, 255]);
        host.read_with(cx, |host, _| {
            assert_eq!(host.tally.text_color(), Some(Hsla::from(color(ink))));
        });
    }

    /// General text with a header and a footer in the parish decks' lettering:
    /// each line its own face and ink.
    fn deck_lettered() -> Arc<rendering::Frame> {
        let black = ordo_black();
        let lettered = |role: TextRole, typeface, italic, weight| {
            let lettering = Lettering {
                typeface,
                italic,
                weight,
                ..black.settings().style(role).lettering()
            };
            RoleStyle::new(black.settings().style(role).sizes().to_vec(), lettering)
                .expect("the face has the weight")
        };
        let style = |role| black.settings().style(role).clone();
        let roles = RoleStyles {
            general_text: lettered(
                TextRole::GeneralText,
                Typeface::AtkinsonHyperlegibleNext,
                false,
                800,
            ),
            label: lettered(TextRole::Label, Typeface::EbGaramond, false, 700),
            meta: lettered(TextRole::Meta, Typeface::EbGaramond, true, 700),
            lyrics: style(TextRole::Lyrics),
            response: style(TextRole::Response),
            psalm: style(TextRole::Psalm),
            reading_passage: style(TextRole::ReadingPassage),
            title: style(TextRole::Title),
            song_title: style(TextRole::SongTitle),
            subtitle: style(TextRole::Subtitle),
            citation: style(TextRole::Citation),
        };
        let colors = TextColors {
            text: TEXT,
            accent: ACCENT,
            muted: MUTED,
        };
        let settings = ThemeSettings::new(
            roles,
            colors,
            Background::Solid(GREEN),
            black.settings().layout(),
            black.settings().safe_area(),
        )
        .expect("valid settings");
        let theme = Theme::new(
            ThemeId::from_entity(EntityId::from_random_bytes([1; 16])),
            "Deck",
            settings,
            RevisionId::from_entity(EntityId::from_random_bytes([2; 16])),
        )
        .expect("a parish Theme");
        let resolved = rendering::resolve_theme(&theme, &Source).theme;
        let content = TemplateContent {
            kind: TemplateKind::GeneralText,
            header: Some("Verse".to_owned()),
            body: "Glory".to_owned(),
            footer: Some("Credit".to_owned()),
            image: None,
        };
        let (frame, _) = rendering::render_template(&content, &resolved, TargetDensity::SCALE_100)
            .expect("the slide composes");
        Arc::new(frame)
    }

    #[gpui::test]
    fn each_line_is_painted_in_its_own_face_and_ink(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        show(cx, &host, deck_lettered());
        cx.run_until_parked();

        let painted = |family: &'static str, weight: f32, style, ink: Rgb| {
            let mut font = gpui::font(family);
            font.weight = gpui::FontWeight(weight);
            font.style = style;
            PaintedLine {
                font,
                color: Hsla::from(theme_color(ink)),
            }
        };
        host.read_with(cx, |host, _| {
            assert_eq!(
                host.tally.lines(),
                [
                    painted("EB Garamond", 700.0, gpui::FontStyle::Normal, ACCENT),
                    painted(
                        "Atkinson Hyperlegible Next",
                        800.0,
                        gpui::FontStyle::Normal,
                        TEXT
                    ),
                    painted("EB Garamond", 700.0, gpui::FontStyle::Italic, MUTED),
                ]
            );
        });
    }

    #[gpui::test]
    fn an_image_theme_paints_the_exported_plate(cx: &mut TestAppContext) {
        let frame = picture();
        let raster = exported(&frame);
        let (host, cx) = open(cx);
        show(cx, &host, frame.clone());
        cx.run_until_parked();

        let BackgroundPaint::Plate(plate) = frame.paint() else {
            panic!("the picture theme paints a plate");
        };
        let image = cx
            .update(|_, cx| plate_image(plate, cx))
            .expect("the plate image is ready");
        host.read_with(cx, |host, _| {
            assert_eq!(host.tally.plate_image(), Some(image.id));
            let ink = pixel(&raster, stem(&frame));
            assert_eq!(host.tally.text_color(), Some(Hsla::from(color(ink))));
        });
        let bytes = image.as_bytes(0).expect("one frame");
        for point in [CORNER, FAR_CORNER] {
            let at = ((point.1 * 1920 + point.0) * 4) as usize;
            // GPUI images are BGRA.
            let live = [bytes[at + 2], bytes[at + 1], bytes[at], bytes[at + 3]];
            assert_eq!(live, pixel(&raster, point), "at {point:?}");
        }
        assert_ne!(pixel(&raster, CORNER), pixel(&raster, FAR_CORNER));
    }

    #[gpui::test]
    fn a_plate_that_is_not_ready_paints_the_fallback_with_the_text(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        // No run_until_parked: the background conversion has not run.
        show(cx, &host, picture());

        assert_eq!(
            viewport_quads(cx),
            vec![color([GREEN.r, GREEN.g, GREEN.b, 255]).into()]
        );
        host.read_with(cx, |host, _| {
            assert_eq!(host.tally.plate_image(), None);
            assert_eq!(host.tally.glyphs(), 2);
        });
    }

    #[gpui::test]
    fn equal_plates_share_one_image(cx: &mut TestAppContext) {
        let (first, second) = (picture(), picture());
        let (BackgroundPaint::Plate(first), BackgroundPaint::Plate(second)) =
            (first.paint(), second.paint())
        else {
            panic!("the picture theme paints a plate");
        };
        // Resolution hands out one allocation per distinct plate.
        assert!(Arc::ptr_eq(first, second));
        cx.update(|cx| assert!(plate_image(first, cx).is_none()));
        cx.run_until_parked();
        cx.update(|cx| {
            let image = plate_image(first, cx).expect("ready");
            assert_eq!(plate_image(second, cx).expect("ready").id, image.id);
        });
    }

    struct Retained(Arc<rendering::Frame>);

    impl Render for Retained {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(WIDTH)).h(px(WIDTH * 9.0 / 16.0)).child(
                crate::performance::display_path::retained_frame(self.0.clone(), Rc::default()),
            )
        }
    }

    #[gpui::test]
    fn the_retained_frame_paints_the_theme_background(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let (_, cx) = cx.add_window_view(|_, _| Retained(solid()));
        cx.run_until_parked();

        assert_eq!(
            viewport_quads(cx),
            vec![color([GREEN.r, GREEN.g, GREEN.b, 255]).into()]
        );
    }

    #[test]
    fn a_plate_frame_paints_the_plate_the_image_the_text_then_the_fade() {
        let frame = frame_of(
            Background::Image {
                asset: ManagedAssetId::from_entity(EntityId::from_random_bytes([3; 16])),
                focal: FocalPoint::new(50, 50).expect("percent"),
                overlay: None,
                fallback: GREEN,
            },
            TemplateContent {
                kind: TemplateKind::GeneralImage,
                header: Some("II".to_owned()),
                body: String::new(),
                footer: None,
                image: Some(rendering::ForegroundImage {
                    id: "foreground".to_owned(),
                    natural_width: 16,
                    natural_height: 9,
                }),
            },
        );
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(16, 9),
        )]));
        let layers: Vec<_> = viewport_layers(Some(frame), Some(image), WIDTH, None, 0.5, px(0.0))
            .into_iter()
            .map(|(layer, _)| layer)
            .collect();
        // GPUI paints children in this order, each over the one before.
        assert_eq!(
            layers,
            [Layer::Plate, Layer::Image, Layer::Glyphs, Layer::Cover]
        );
    }

    struct Congregation(Arc<rendering::Frame>);

    impl Render for Congregation {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(congregation_viewport(
                Some(self.0.clone()),
                None,
                WIDTH,
                1.0,
                UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light),
            ))
        }
    }

    #[gpui::test]
    fn the_congregation_viewport_paints_the_theme_square(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let frame = picture();
        let (_, cx) = cx.add_window_view(|_, _| Congregation(frame.clone()));
        cx.run_until_parked();

        assert_eq!(
            viewport_quads(cx),
            vec![color([GREEN.r, GREEN.g, GREEN.b, 255]).into()]
        );
        cx.update(|window, cx| {
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .all(|quad| quad.corner_radii.top_left.0 == 0.0)
            );
            assert!(plate_image(plate(&frame), cx).is_some());
            assert_eq!(conversions_and_held(cx), (1, 1));
        });
    }

    #[gpui::test]
    fn a_fade_over_a_colored_theme_goes_to_pure_black(cx: &mut TestAppContext) {
        let (host, cx) = open(cx);
        host.update(cx, |host, _| host.opacity = 0.0);
        show(cx, &host, solid());
        cx.run_until_parked();

        assert_eq!(
            viewport_quads(cx).last(),
            Some(&gpui::black().opacity(1.0).into())
        );
    }
}
