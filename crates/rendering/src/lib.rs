//! Canonical congregation-slide rendering.
//!
//! Rendering behavior begins in T0.4. This crate may consume domain values but
//! must not acquire GPUI operator-layout behavior.

pub mod background;
pub mod fonts;
pub mod frame_cache;
pub mod frame_scheduler;
pub mod interface;
pub mod pagination;
pub mod raster;
pub mod shaping;
pub mod specimens;
pub mod templates;
pub mod theme_resolution;

pub use background::{
    BackgroundPaint, BackgroundPlate, BackgroundSource, DecodedImage, DecodedImageError,
    MAXIMUM_IMAGE_PIXELS, NoBackgrounds, contrast_finding,
};
pub use fonts::{InstalledFaceError, InstalledFaces, MAXIMUM_FACE_BYTES};
pub use frame_cache::{FRAME_CAPACITY, FrameCache, FrameEntry, MIN_CAPACITY};
pub use frame_scheduler::{
    Completion, FrameScheduler, FrameSlot, MAX_VISIBLE, PRELOAD_RADIUS, Ticket, UnavailableReason,
    compose,
};
pub use interface::{
    Diagnostics, ForegroundImage, Frame, LOGICAL_HEIGHT, LOGICAL_WIDTH, MIN_SAFE_INSET_X,
    MIN_SAFE_INSET_Y, PlacedImage, Rect, RenderError, SemanticContent, SlideBackground,
    TargetDensity, render,
};
pub use pagination::{CanonicalMeasure, canonical_metrics};
pub use raster::{RasterError, RasterizedFrame, rasterize};
pub use shaping::{
    Alignment, BODY_FONT_SIZE, BODY_LINE_HEIGHT, Fit, PaginationInputs, PlacedGlyph,
    REGULAR_WEIGHT, ShapedLine, line_height_for,
};
pub use specimens::{SPECIMEN_IMAGE_ID, Specimen, specimens};
pub use templates::{TemplateContent, TemplateKind, render_template};
pub use theme_resolution::{ResolvedTheme, ThemeResolution, resolve_theme};
