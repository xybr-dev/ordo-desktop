//! What is painted behind a slide's text, and how readable it leaves the text.
//!
//! A background image is composed once, when its Theme is resolved, into an
//! opaque [`BackgroundPlate`] of the logical canvas. Every frame of that Theme
//! shares it, so all surfaces draw the same bytes. This crate decodes no
//! background file: a [`BackgroundSource`] supplies the pixels.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use domain::identity::ManagedAssetId;
use domain::themes::{
    ContrastLevel, DegradedCause, FocalPoint, Overlay, Rgb, TextContrast, ThemeFinding,
    contrast_ratio,
};

use crate::interface::{Frame, LOGICAL_HEIGHT, LOGICAL_WIDTH};
use crate::shaping::{self, ShapedLine};

/// Most pixels a decoded background may hold: an 8K source, beyond which more
/// detail only costs memory on a 1080p canvas.
pub const MAXIMUM_IMAGE_PIXELS: u64 = 7680 * 4320;

/// Logical pixels between contrast samples: every pixel is read, so no patch
/// a letter stroke could sit on is stepped over, even the one or two pixel
/// strokes of the smallest and lightest text a Theme allows.
const CONTRAST_SAMPLE_STEP: usize = 1;

/// Full weight of one bilinear sample: two axes of 256 steps each.
const FULL_WEIGHT: u64 = 256 * 256;

/// A decoded background image: straight (not premultiplied) RGBA, row-major
/// from the top-left.
///
/// Never empty, never above [`MAXIMUM_IMAGE_PIXELS`], and always exactly
/// `width * height * 4` bytes.
#[derive(Clone, Eq, PartialEq)]
pub struct DecodedImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl DecodedImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, DecodedImageError> {
        if width == 0 || height == 0 {
            return Err(DecodedImageError::Empty);
        }
        // Two u32 values multiply inside u64.
        let pixels = u64::from(width) * u64::from(height);
        if pixels > MAXIMUM_IMAGE_PIXELS {
            return Err(DecodedImageError::TooLarge { width, height });
        }
        let expected = pixels * 4;
        if rgba.len() as u64 != expected {
            return Err(DecodedImageError::WrongLength {
                expected,
                actual: rgba.len() as u64,
            });
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

impl fmt::Debug for DecodedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DecodedImage({}x{})", self.width, self.height)
    }
}

/// Why bytes are not a [`DecodedImage`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodedImageError {
    /// The width or height is zero.
    Empty,
    /// More pixels than [`MAXIMUM_IMAGE_PIXELS`].
    TooLarge { width: u32, height: u32 },
    /// The byte count does not match the size.
    WrongLength { expected: u64, actual: u64 },
}

impl fmt::Display for DecodedImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the image has a zero dimension"),
            Self::TooLarge { width, height } => {
                write!(f, "a {width}x{height} image is too large")
            }
            Self::WrongLength { expected, actual } => {
                write!(f, "the image needs {expected} bytes but has {actual}")
            }
        }
    }
}

impl std::error::Error for DecodedImageError {}

/// Where Theme resolution gets background pixels.
pub trait BackgroundSource {
    /// The whole decoded image, or why it cannot be used. It is shared, so a
    /// source that keeps its pictures hands one out without copying it.
    fn load(&self, asset: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause>;
}

/// A source with no images, for Themes that need none.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoBackgrounds;

impl BackgroundSource for NoBackgrounds {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        Err(DegradedCause::Missing)
    }
}

/// What a frame paints behind its image and text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackgroundPaint {
    Solid(Rgb),
    Plate(Arc<BackgroundPlate>),
}

/// A background image already cropped, flattened onto its fallback color, and
/// overlaid: one opaque RGBA buffer of the logical canvas.
#[derive(Clone, Eq, PartialEq)]
pub struct BackgroundPlate {
    rgba: Vec<u8>,
    digest: u64,
    fallback: Rgb,
}

impl BackgroundPlate {
    /// Cover-fit `image` onto the canvas around `focal`, over `fallback`,
    /// then lay the overlay on top.
    pub(crate) fn compose(
        image: &DecodedImage,
        focal: FocalPoint,
        overlay: Option<Overlay>,
        fallback: Rgb,
    ) -> Self {
        // Bilinear sampling reads 2 by 2 pixels, so a picture with two or more
        // pixels per canvas pixel is first averaged down by the whole factor.
        let (num, den) = cover_scale(image.width, image.height);
        let factor = num / den;
        let reduced;
        let image = if factor >= 2 {
            reduced = box_reduce(image, factor);
            &reduced
        } else {
            image
        };
        let (width, height) = (image.width, image.height);
        let (num, den) = cover_scale(width, height);
        let columns = axis(LOGICAL_WIDTH, width, num, den, focal.x());
        let rows = axis(LOGICAL_HEIGHT, height, num, den, focal.y());
        let mut rgba = vec![0; LOGICAL_WIDTH as usize * LOGICAL_HEIGHT as usize * 4];
        resample(&image.rgba, width, &columns, &rows, fallback, &mut rgba);
        if let Some(overlay) = overlay {
            lay(overlay, &mut rgba);
        }
        let digest = fnv1a64(&rgba);
        Self {
            rgba,
            digest,
            fallback,
        }
    }

    /// The one shared allocation of this plate, so surfaces tell plates apart
    /// by address and never compare pixels while painting. The pixels are
    /// compared here, so a digest collision cannot hand out another picture.
    pub(crate) fn intern(self) -> Arc<Self> {
        static LIVE: Mutex<Vec<Weak<BackgroundPlate>>> = Mutex::new(Vec::new());
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        live.retain(|plate| plate.strong_count() > 0);
        let known = live
            .iter()
            .filter_map(Weak::upgrade)
            .find(|known| known.digest == self.digest && **known == self);
        known.unwrap_or_else(|| {
            let plate = Arc::new(self);
            live.push(Arc::downgrade(&plate));
            plate
        })
    }

    /// The Theme's saved color, for a surface that cannot show the plate yet.
    pub fn fallback(&self) -> Rgb {
        self.fallback
    }

    /// Opaque RGBA, [`LOGICAL_WIDTH`] by [`LOGICAL_HEIGHT`], row-major.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// A stable fingerprint of the pixels.
    pub fn digest(&self) -> u64 {
        self.digest
    }

    /// Paint the plate over a whole canvas of another size.
    pub(crate) fn paint_scaled(&self, width: u32, height: u32, canvas: &mut [u8]) {
        if (width, height) == (LOGICAL_WIDTH, LOGICAL_HEIGHT) {
            canvas.copy_from_slice(&self.rgba);
            return;
        }
        let columns = axis(width, LOGICAL_WIDTH, LOGICAL_WIDTH, width, 0);
        let rows = axis(height, LOGICAL_HEIGHT, LOGICAL_HEIGHT, height, 0);
        // The plate is opaque, so the color under it never shows.
        resample(
            &self.rgba,
            LOGICAL_WIDTH,
            &columns,
            &rows,
            Rgb::BLACK,
            canvas,
        );
    }
}

impl fmt::Debug for BackgroundPlate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BackgroundPlate({:016x})", self.digest)
    }
}

/// Cover: the axis that needs the larger scale sets it for both, so
/// `num / den` source pixels make one canvas pixel.
fn cover_scale(width: u32, height: u32) -> (u32, u32) {
    let wider = u64::from(width) * u64::from(LOGICAL_HEIGHT)
        >= u64::from(height) * u64::from(LOGICAL_WIDTH);
    if wider {
        (height, LOGICAL_HEIGHT)
    } else {
        (width, LOGICAL_WIDTH)
    }
}

/// Average each `factor` by `factor` block into one pixel, weighting colors by
/// alpha. The few pixels past the last whole block are dropped evenly from both
/// edges. `factor` never exceeds either side.
fn box_reduce(image: &DecodedImage, factor: u32) -> DecodedImage {
    let (width, height) = (image.width / factor, image.height / factor);
    let (left, top) = (image.width % factor / 2, image.height % factor / 2);
    let (factor, stride) = (factor as usize, image.width as usize);
    let count = (factor * factor) as u64;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let mut color = [0_u64; 3];
            let mut alpha = 0_u64;
            for row in 0..factor {
                let start =
                    ((top as usize + y * factor + row) * stride + left as usize + x * factor) * 4;
                for pixel in image.rgba[start..start + factor * 4].chunks_exact(4) {
                    let weight = u64::from(pixel[3]);
                    alpha += weight;
                    for (sum, &channel) in color.iter_mut().zip(&pixel[..3]) {
                        *sum += weight * u64::from(channel);
                    }
                }
            }
            for sum in color {
                rgba.push(((sum + alpha / 2).checked_div(alpha).unwrap_or(0)) as u8);
            }
            rgba.push(((alpha + count / 2) / count) as u8);
        }
    }
    DecodedImage {
        width,
        height,
        rgba,
    }
}

/// The two source pixels one destination pixel reads on one axis, and the
/// second one's weight out of 256.
struct Sample {
    low: usize,
    high: usize,
    weight: u64,
}

/// Bilinear sample positions in exact integer math, so every machine gets the
/// same bytes. `num / den` is source pixels per destination pixel, and
/// `focal` is the percent of the cropped-away length that lies before the
/// kept region. Pixel centers map to pixel centers.
fn axis(length: u32, source: u32, num: u32, den: u32, focal: u8) -> Vec<Sample> {
    let (num, den) = (i64::from(num), i64::from(den));
    // Cropped-away source length times `den`; Cover keeps it from going
    // negative.
    let slack = i64::from(source) * den - i64::from(length) * num;
    let last = i64::from(source) - 1;
    (0..i64::from(length))
        .map(|at| {
            // The source position in units of 1 / (200 * den).
            let units = 2 * slack * i64::from(focal) + 100 * (2 * at + 1) * num - 100 * den;
            let fixed = (units * 256).div_euclid(200 * den).clamp(0, last * 256);
            let low = fixed / 256;
            Sample {
                low: low as usize,
                high: (low + 1).min(last) as usize,
                weight: (fixed % 256) as u64,
            }
        })
        .collect()
}

/// Sample straight-alpha `source` into the opaque `target`, over `under`.
/// Colors are weighted by their alpha, so a transparent pixel's hidden color
/// never bleeds into its neighbors.
fn resample(
    source: &[u8],
    source_width: u32,
    columns: &[Sample],
    rows: &[Sample],
    under: Rgb,
    target: &mut [u8],
) {
    let stride = source_width as usize;
    let under = [under.r, under.g, under.b];
    let full = 255 * FULL_WEIGHT;
    for (row, line) in rows.iter().zip(target.chunks_exact_mut(columns.len() * 4)) {
        for (column, out) in columns.iter().zip(line.chunks_exact_mut(4)) {
            let (left, top) = (256 - column.weight, 256 - row.weight);
            let corners = [
                (column.low, row.low, left * top),
                (column.high, row.low, column.weight * top),
                (column.low, row.high, left * row.weight),
                (column.high, row.high, column.weight * row.weight),
            ];
            let mut color = [0_u64; 3];
            let mut alpha = 0_u64;
            for (x, y, weight) in corners {
                let at = (y * stride + x) * 4;
                let weighted = weight * u64::from(source[at + 3]);
                alpha += weighted;
                for (sum, &channel) in color.iter_mut().zip(&source[at..at + 3]) {
                    *sum += weighted * u64::from(channel);
                }
            }
            for ((byte, sum), under) in out.iter_mut().zip(color).zip(under) {
                *byte = ((sum + u64::from(under) * (full - alpha) + full / 2) / full) as u8;
            }
            out[3] = 255;
        }
    }
}

fn lay(overlay: Overlay, rgba: &mut [u8]) {
    let color = overlay.color();
    let color = [color.r, color.g, color.b];
    let opacity = u32::from(overlay.opacity());
    for pixel in rgba.chunks_exact_mut(4) {
        for (byte, over) in pixel.iter_mut().zip(color) {
            let mixed = u32::from(*byte) * (100 - opacity) + u32::from(over) * opacity;
            *byte = ((mixed + 50) / 100) as u8;
        }
    }
}

/// FNV-1a, written out because this crate takes no hashing dependency.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The frame's text contrast when it is below good: the worst ratio between
/// each line's ink and anything painted in or just around its text. A
/// picture background is judged with its fallback color too, which shows until
/// the picture is ready. A frame with no text has no finding.
///
/// This reads every pixel under the text, so call it off the GPUI thread.
pub fn contrast_finding(frame: &Frame) -> Option<ThemeFinding> {
    let mut worst: Option<f64> = None;
    for line in text_lines(frame) {
        let text = TextContrast::new(line.ink);
        behind(frame, line, |color| {
            let ratio = text.ratio(color);
            worst = Some(worst.map_or(ratio, |worst| worst.min(ratio)));
        });
    }
    let ratio = worst?;
    let level = ContrastLevel::of(ratio);
    (level != ContrastLevel::Good).then_some(ThemeFinding::LowContrast { ratio, level })
}

/// The colors painted in or just around a frame's text, ready to judge any
/// text color against all of them by the rule of [`contrast_finding`]. Each is
/// read and weighed once, however many colors are judged.
#[derive(Clone, Debug)]
pub struct BehindText {
    /// One color of each lightness found, darkest first, each with its
    /// contrast against black, which rises with its lightness.
    shades: Vec<(f64, Rgb)>,
}

impl BehindText {
    /// `None` for a frame with no text.
    ///
    /// This reads every pixel under the text, so call it off the GPUI thread.
    pub fn of(frame: &Frame) -> Option<Self> {
        let black = TextContrast::new(Rgb::BLACK);
        let mut shades = Vec::new();
        for line in text_lines(frame) {
            behind(frame, line, |color| {
                shades.push((black.ratio(color), color));
            });
        }
        shades.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        shades.dedup_by(|a, b| a.0.total_cmp(&b.0).is_eq());
        shades.shrink_to_fit();
        (!shades.is_empty()).then_some(Self { shades })
    }

    /// The worst ratio `ink` has with anything behind the text.
    pub fn worst_contrast(&self, ink: Rgb) -> f64 {
        let text = TextContrast::new(ink);
        let own = contrast_ratio(Rgb::BLACK, ink);
        let above = self.shades.partition_point(|(shade, _)| *shade < own);
        // The worst is one of the two nearest in lightness.
        self.shades
            .iter()
            .skip(above.saturating_sub(1))
            .take(2)
            .map(|&(_, color)| text.ratio(color))
            .fold(f64::INFINITY, f64::min)
    }
}

fn text_lines(frame: &Frame) -> impl Iterator<Item = &ShapedLine> {
    frame
        .header_lines()
        .iter()
        .chain(frame.body_lines())
        .chain(frame.footer_lines())
        .filter(|line| !line.text.trim().is_empty())
}

/// Calls `judge` with every color painted in or just around one line's text.
fn behind(frame: &Frame, line: &ShapedLine, mut judge: impl FnMut(Rgb)) {
    match frame.paint() {
        BackgroundPaint::Solid(color) => judge(*color),
        BackgroundPaint::Plate(plate) => {
            judge(plate.fallback());
            let clamp = |at: i64, end: u32| at.clamp(0, i64::from(end)) as usize;
            let (x, y) = (i64::from(line.x), i64::from(line.y));
            // Accents, descenders and italic overhangs leave the line box, so
            // the measured ink widens it, with a margin that grows with the
            // size.
            let pad = i64::from(line.size / 8);
            let (mut left, mut right) = (x, x + i64::from(line.width));
            let (mut top, mut bottom) = (y, y + i64::from(line.height));
            // The bundled bytes parse, or no frame could have been shaped with
            // them.
            if let Some(ink) = shaping::load_faces_for(line.face, line.weight)
                .and_then(|faces| shaping::ink_bounds(line, &faces))
            {
                (left, right) = (left.min(ink.left), right.max(ink.right));
                (top, bottom) = (top.min(ink.top), bottom.max(ink.bottom));
            }
            let columns = clamp(left - pad, LOGICAL_WIDTH)..clamp(right + pad, LOGICAL_WIDTH);
            let rows = clamp(top - pad, LOGICAL_HEIGHT)..clamp(bottom + pad, LOGICAL_HEIGHT);
            // Neighbors are often one color, which is judged once.
            let mut seen = None;
            for y in rows.step_by(CONTRAST_SAMPLE_STEP) {
                for x in columns.clone().step_by(CONTRAST_SAMPLE_STEP) {
                    let at = (y * LOGICAL_WIDTH as usize + x) * 4;
                    let color = Rgb {
                        r: plate.rgba[at],
                        g: plate.rgba[at + 1],
                        b: plate.rgba[at + 2],
                    };
                    if seen != Some(color) {
                        seen = Some(color);
                        judge(color);
                    }
                }
            }
        }
    }
}
