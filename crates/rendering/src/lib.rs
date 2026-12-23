//! Canonical congregation-slide rendering.
//!
//! Rendering behavior begins in T0.4. This crate may consume domain values but
//! must not acquire GPUI operator-layout behavior.

pub mod fonts;
pub mod frame_cache;
pub mod frame_scheduler;
pub mod interface;
pub mod pagination;
pub mod raster;
pub mod shaping;
pub mod templates;

pub use frame_cache::{FRAME_CAPACITY, FrameCache, FrameEntry, MIN_CAPACITY};
pub use frame_scheduler::{
    Completion, FrameScheduler, FrameSlot, MAX_VISIBLE, PRELOAD_RADIUS, Ticket, UnavailableReason,
    compose,
};
pub use interface::{
    Diagnostics, ForegroundImage, Frame, LOGICAL_HEIGHT, LOGICAL_WIDTH, MIN_SAFE_INSET_X,
    MIN_SAFE_INSET_Y, PlacedImage, Rect, RenderError, SemanticContent, SlideBackground,
    TargetDensity, Theme, render,
};
pub use pagination::{CanonicalMeasure, canonical_metrics};
pub use raster::{RasterError, RasterizedFrame, rasterize};
pub use shaping::{
    Alignment, BODY_FONT_SIZE, BODY_LINE_HEIGHT, CELEBRATION_SUBTITLE_WEIGHT,
    CELEBRATION_TITLE_WEIGHT, EMPHASIS_WEIGHT, Fit, PaginationInputs, PlacedGlyph, REGULAR_WEIGHT,
    RESPONSE_WEIGHT, ShapedLine, line_height_for,
};
pub use templates::{
    CELEBRATION_SUBTITLE_SIZE, CELEBRATION_TITLE_SIZE, LYRIC_SIZES, PROVISIONAL_DISPLAY_SIZE,
    PROVISIONAL_META_SIZE, PROVISIONAL_PASSAGE_SIZE, PSALM_SIZES, READING_PASSAGE_SIZE,
    RESPONSE_SIZES, SONG_TITLE_SIZE, TemplateContent, TemplateKind, render_template,
};
