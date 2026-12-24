//! The Theme Module Interface: the Theme itself, its protection rules, and
//! every error a Theme value can raise.

use std::fmt;

use crate::identity::{RevisionId, ThemeId};
use crate::presentation::ThemeKind;
use crate::themes::model::{
    MAXIMUM_RUNGS, MINIMUM_BODY_HEIGHT, MINIMUM_BODY_WIDTH, MINIMUM_UNPAGINATED_SIZE, TextRole,
    ThemeSettings, Typeface,
};
use crate::themes::ordo_black::ORDO_BLACK_ID;

/// One saved state of a Theme.
///
/// The name is trimmed and not blank. Only [`crate::themes::ordo_black`] builds
/// a [`ThemeKind::Fallback`] Theme, and no other Theme can take its identity.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub(super) id: ThemeId,
    pub(super) name: String,
    pub(super) kind: ThemeKind,
    pub(super) settings: ThemeSettings,
    pub(super) revision: RevisionId,
}

impl Theme {
    /// Build a parish Theme.
    pub fn new(
        id: ThemeId,
        name: &str,
        settings: ThemeSettings,
        revision: RevisionId,
    ) -> Result<Self, ThemeError> {
        if id == ORDO_BLACK_ID {
            return Err(ThemeError::ReservedIdentity);
        }
        Ok(Self {
            id,
            name: trimmed_name(name)?,
            kind: ThemeKind::Custom,
            settings,
            revision,
        })
    }

    /// Stable identity of this Theme.
    pub fn id(&self) -> ThemeId {
        self.id
    }

    /// The name shown to the operator.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether this is a parish Theme or the built-in fallback.
    pub fn kind(&self) -> ThemeKind {
        self.kind
    }

    /// Everything that decides how a slide looks.
    pub fn settings(&self) -> &ThemeSettings {
        &self.settings
    }

    /// Identifies this saved state.
    pub fn revision(&self) -> RevisionId {
        self.revision
    }

    /// Replace the settings as a new revision.
    pub fn edit(
        &mut self,
        settings: ThemeSettings,
        revision: RevisionId,
    ) -> Result<(), ThemeError> {
        self.check_unprotected()?;
        self.check_new_revision(revision)?;
        self.settings = settings;
        self.revision = revision;
        Ok(())
    }

    /// Replace the name as a new revision.
    pub fn rename(&mut self, name: &str, revision: RevisionId) -> Result<(), ThemeError> {
        self.check_unprotected()?;
        self.check_new_revision(revision)?;
        self.name = trimmed_name(name)?;
        self.revision = revision;
        Ok(())
    }

    /// Whether this Theme may be archived.
    pub fn check_archive(&self) -> Result<(), ThemeError> {
        self.check_unprotected()
    }

    /// Whether this Theme may be permanently deleted. No Theme may in the MVP
    /// (Decision 103).
    pub fn check_delete(&self) -> Result<(), ThemeError> {
        self.check_unprotected()?;
        Err(ThemeError::DeletionNotSupported)
    }

    /// An independent parish Theme with the same settings.
    pub fn duplicate(
        &self,
        id: ThemeId,
        revision: RevisionId,
        name: &str,
    ) -> Result<Self, ThemeError> {
        // Ordo Black's identity is refused as reserved, by `new`.
        if id == self.id && id != ORDO_BLACK_ID {
            return Err(ThemeError::DuplicateIdentity);
        }
        if revision == self.revision {
            return Err(ThemeError::DuplicateRevision);
        }
        Self::new(id, name, self.settings.clone(), revision)
    }

    fn check_new_revision(&self, revision: RevisionId) -> Result<(), ThemeError> {
        if revision == self.revision {
            return Err(ThemeError::RevisionUnchanged);
        }
        Ok(())
    }

    /// Either mark of the built-in Theme is enough to protect it.
    fn check_unprotected(&self) -> Result<(), ThemeError> {
        if self.id == ORDO_BLACK_ID || self.kind == ThemeKind::Fallback {
            return Err(ThemeError::Protected);
        }
        Ok(())
    }
}

fn trimmed_name(name: &str) -> Result<String, ThemeError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ThemeError::BlankName);
    }
    Ok(name.to_owned())
}

/// Why a Theme operation is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeError {
    /// The built-in Theme cannot be edited, renamed, archived, or deleted.
    Protected,
    /// Permanent Theme deletion is not in the MVP.
    DeletionNotSupported,
    /// The name is empty once trimmed.
    BlankName,
    /// The identity belongs to the built-in Theme.
    ReservedIdentity,
    /// An edit or rename names the current revision.
    RevisionUnchanged,
    /// A duplicate names its source's Theme identity.
    DuplicateIdentity,
    /// A duplicate names its source's revision.
    DuplicateRevision,
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Protected => "the built-in Theme cannot be changed or removed",
            Self::DeletionNotSupported => "permanent Theme deletion is not supported",
            Self::BlankName => "the Theme name is blank",
            Self::ReservedIdentity => "the identity is reserved for the built-in Theme",
            Self::RevisionUnchanged => "the change needs a new revision",
            Self::DuplicateIdentity => "the copy needs its own Theme identity",
            Self::DuplicateRevision => "the copy needs its own revision",
        })
    }
}

impl std::error::Error for ThemeError {}

/// The text is not a `#rrggbb` color.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbError;

impl fmt::Display for RgbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("color text is not #rrggbb")
    }
}

impl std::error::Error for RgbError {}

/// A percentage is above 100.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PercentError {
    /// The refused value.
    pub value: u8,
}

impl fmt::Display for PercentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is above 100 percent", self.value)
    }
}

impl std::error::Error for PercentError {}

/// Why a size ladder and weight are not a valid role style.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleStyleError {
    /// The size ladder has no rung.
    EmptySizes,
    /// The size ladder has more than [`MAXIMUM_RUNGS`] rungs.
    TooManySizes { count: usize },
    /// A rung is zero.
    ZeroSize,
    /// A rung is above [`crate::pagination::MAXIMUM_SIZE`].
    SizeAboveMaximum { size: u32 },
    /// The size ladder is not strictly descending.
    SizesNotDescending { earlier: u32, later: u32 },
    /// The weight is outside what the typeface has.
    WeightOutOfRange { typeface: Typeface, weight: u16 },
    /// The typeface has no italic form.
    ItalicUnavailable { typeface: Typeface },
}

impl fmt::Display for RoleStyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySizes => f.write_str("the size ladder is empty"),
            Self::TooManySizes { count } => {
                write!(f, "{count} sizes exceed the {MAXIMUM_RUNGS} rung limit")
            }
            Self::ZeroSize => f.write_str("a text size is zero"),
            Self::SizeAboveMaximum { size } => write!(
                f,
                "size {size} is above the maximum size {}",
                crate::pagination::MAXIMUM_SIZE
            ),
            Self::SizesNotDescending { earlier, later } => write!(
                f,
                "size {later} does not follow {earlier} in descending order"
            ),
            Self::WeightOutOfRange { typeface, weight } => {
                let (lightest, heaviest) = typeface.weights();
                write!(
                    f,
                    "weight {weight} is outside {lightest} to {heaviest} for {typeface:?}"
                )
            }
            Self::ItalicUnavailable { typeface } => write!(f, "{typeface:?} has no italic"),
        }
    }
}

impl std::error::Error for RoleStyleError {}

/// Why role styles do not make valid Theme settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsError {
    /// A paginated role reaches below [`crate::pagination::MINIMUM_SIZE`].
    SizeBelowMinimum { role: TextRole, size: u32 },
    /// An unpaginated role reaches below
    /// [`crate::themes::MINIMUM_UNPAGINATED_SIZE`].
    SizeBelowReadableMinimum { role: TextRole, size: u32 },
    /// A header or footer role is too large to compose.
    SizeAboveRoleMaximum {
        role: TextRole,
        size: u32,
        maximum: u32,
    },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SizeBelowMinimum { role, size } => write!(
                f,
                "{role:?} size {size} is below the minimum size {}",
                crate::pagination::MINIMUM_SIZE
            ),
            Self::SizeBelowReadableMinimum { role, size } => write!(
                f,
                "{role:?} size {size} is below the minimum size {MINIMUM_UNPAGINATED_SIZE}"
            ),
            Self::SizeAboveRoleMaximum {
                role,
                size,
                maximum,
            } => write!(
                f,
                "{role:?} size {size} is above its maximum size {maximum}"
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

/// Why two insets are not a valid safe area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SafeAreaError {
    /// An inset is below the 120 by 80 minimum.
    BelowMinimum { x: u32, y: u32 },
    /// The body left would be smaller than [`MINIMUM_BODY_WIDTH`] by
    /// [`MINIMUM_BODY_HEIGHT`].
    LeavesTooLittleBody { x: u32, y: u32 },
}

impl fmt::Display for SafeAreaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BelowMinimum { x, y } => {
                write!(f, "safe area {x} by {y} is below the 120 by 80 minimum")
            }
            Self::LeavesTooLittleBody { x, y } => write!(
                f,
                "safe area {x} by {y} leaves a body under {MINIMUM_BODY_WIDTH} by {MINIMUM_BODY_HEIGHT}"
            ),
        }
    }
}

impl std::error::Error for SafeAreaError {}

/// An image with no width or no height cannot be judged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmptyImageError;

impl fmt::Display for EmptyImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the image has a zero dimension")
    }
}

impl std::error::Error for EmptyImageError {}
