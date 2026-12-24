//! The layout choices a Theme may make (Decision 284) and its safe area.
//! Header, body, and footer anchors belong to the renderer.

use crate::themes::interface::SafeAreaError;

/// Width of the logical slide canvas.
const CANVAS_WIDTH: u32 = 1920;
/// Height of the logical slide canvas.
const CANVAS_HEIGHT: u32 = 1080;

/// Narrowest body a safe area may leave: half the canvas, so large display
/// text still has room for whole words.
pub const MINIMUM_BODY_WIDTH: u32 = CANVAS_WIDTH / 2;
/// Shortest body a safe area may leave: half the canvas, so four lyric lines
/// and their label still fit.
pub const MINIMUM_BODY_HEIGHT: u32 = CANVAS_HEIGHT / 2;

/// Horizontal alignment of lyrics and responses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alignment {
    Centered,
    Left,
}

/// Where the body sits between header and footer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerticalPlacement {
    Middle,
    Upper,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    pub alignment: Alignment,
    pub placement: VerticalPlacement,
}

/// Horizontal and vertical insets on the 1920x1080 canvas.
///
/// Never below 120 by 80 (Decision 255), and never so large that the body is
/// smaller than [`MINIMUM_BODY_WIDTH`] by [`MINIMUM_BODY_HEIGHT`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SafeArea {
    x: u32,
    y: u32,
}

impl SafeArea {
    pub const MINIMUM: Self = Self { x: 120, y: 80 };

    pub fn new(x: u32, y: u32) -> Result<Self, SafeAreaError> {
        if x < Self::MINIMUM.x || y < Self::MINIMUM.y {
            return Err(SafeAreaError::BelowMinimum { x, y });
        }
        // Compared against the largest inset so doubling cannot overflow.
        if x > (CANVAS_WIDTH - MINIMUM_BODY_WIDTH) / 2
            || y > (CANVAS_HEIGHT - MINIMUM_BODY_HEIGHT) / 2
        {
            return Err(SafeAreaError::LeavesTooLittleBody { x, y });
        }
        Ok(Self { x, y })
    }

    pub fn x(self) -> u32 {
        self.x
    }

    pub fn y(self) -> u32 {
        self.y
    }
}
