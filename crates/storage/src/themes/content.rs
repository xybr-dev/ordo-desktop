//! The stored form of one Theme revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Reading rebuilds every value
//! through the domain constructors and accepts only the exact bytes this build
//! writes, so an unknown field, name or version, or a value the domain refuses,
//! is damage and never a default.

use domain::identity::ManagedAssetId;
use domain::themes::{
    Alignment, Background, FocalPoint, Layout, LetterCase, Lettering, LineSpacing, Overlay, Rgb,
    RoleStyle, RoleStyles, SafeArea, TextColors, TextRole, ThemeSettings, Typeface,
    VerticalPlacement,
};
use serde::{Deserialize, Serialize};

/// The only document form this build writes and reads.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    name: String,
    roles: Roles,
    colors: Colors,
    background: Fill,
    layout: Placement,
    safe_area: Inset,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Roles {
    lyrics: Role,
    response: Role,
    psalm: Role,
    reading_passage: Role,
    general_text: Role,
    title: Role,
    song_title: Role,
    subtitle: Role,
    meta: Role,
    label: Role,
    citation: Role,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Role {
    sizes: Vec<u32>,
    typeface: Face,
    italic: bool,
    letter_case: Case,
    weight: u16,
    spacing: Spacing,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Face {
    AtkinsonHyperlegibleNext,
    EbGaramond,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Case {
    AsTyped,
    Capitals,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Spacing {
    Tight,
    Normal,
    Loose,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    text: String,
    accent: String,
    muted: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Fill {
    Solid {
        color: String,
    },
    Image {
        asset: String,
        focal: Focal,
        overlay: Option<Veil>,
        fallback: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Focal {
    x: u8,
    y: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Veil {
    color: String,
    opacity: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    alignment: Align,
    placement: Vertical,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Align {
    Centered,
    Left,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Vertical {
    Middle,
    Upper,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inset {
    x: u32,
    y: u32,
}

pub(crate) fn fill_of(background: &Background) -> Fill {
    match background {
        Background::Solid(color) => Fill::Solid {
            color: color.to_string(),
        },
        Background::Image {
            asset,
            focal,
            overlay,
            fallback,
        } => Fill::Image {
            asset: asset.to_string(),
            focal: Focal {
                x: focal.x(),
                y: focal.y(),
            },
            overlay: overlay.map(|overlay| Veil {
                color: overlay.color().to_string(),
                opacity: overlay.opacity(),
            }),
            fallback: fallback.to_string(),
        },
    }
}

/// The background a stored fill spells, or `None` when a value is refused.
pub(crate) fn background_of(fill: Fill) -> Option<Background> {
    let color = |text: &str| Rgb::parse(text).ok();
    Some(match fill {
        Fill::Solid { color: solid } => Background::Solid(color(&solid)?),
        Fill::Image {
            asset,
            focal,
            overlay,
            fallback,
        } => Background::Image {
            asset: asset.parse::<ManagedAssetId>().ok()?,
            focal: FocalPoint::new(focal.x, focal.y).ok()?,
            overlay: match overlay {
                Some(veil) => Some(Overlay::new(color(&veil.color)?, veil.opacity).ok()?),
                None => None,
            },
            fallback: color(&fallback)?,
        },
    })
}

/// The stored text of a Theme state, or `None` if it cannot be written.
pub(super) fn encode(name: &str, settings: &ThemeSettings) -> Option<String> {
    let role = |role| {
        let style = settings.style(role);
        Role {
            sizes: style.sizes().to_vec(),
            typeface: match style.typeface() {
                Typeface::AtkinsonHyperlegibleNext => Face::AtkinsonHyperlegibleNext,
                Typeface::EbGaramond => Face::EbGaramond,
            },
            italic: style.italic(),
            letter_case: match style.letter_case() {
                LetterCase::AsTyped => Case::AsTyped,
                LetterCase::Capitals => Case::Capitals,
            },
            weight: style.weight(),
            spacing: match style.spacing() {
                LineSpacing::Tight => Spacing::Tight,
                LineSpacing::Normal => Spacing::Normal,
                LineSpacing::Loose => Spacing::Loose,
            },
        }
    };
    let colors = settings.colors();
    let layout = settings.layout();
    let document = Document {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        roles: Roles {
            lyrics: role(TextRole::Lyrics),
            response: role(TextRole::Response),
            psalm: role(TextRole::Psalm),
            reading_passage: role(TextRole::ReadingPassage),
            general_text: role(TextRole::GeneralText),
            title: role(TextRole::Title),
            song_title: role(TextRole::SongTitle),
            subtitle: role(TextRole::Subtitle),
            meta: role(TextRole::Meta),
            label: role(TextRole::Label),
            citation: role(TextRole::Citation),
        },
        colors: Colors {
            text: colors.text.to_string(),
            accent: colors.accent.to_string(),
            muted: colors.muted.to_string(),
        },
        background: fill_of(settings.background()),
        layout: Placement {
            alignment: match layout.alignment {
                Alignment::Centered => Align::Centered,
                Alignment::Left => Align::Left,
            },
            placement: match layout.placement {
                VerticalPlacement::Middle => Vertical::Middle,
                VerticalPlacement::Upper => Vertical::Upper,
            },
        },
        safe_area: Inset {
            x: settings.safe_area().x(),
            y: settings.safe_area().y(),
        },
    };
    serde_json::to_string(&document).ok()
}

/// The name and settings of a stored document, or `None` when it is damaged.
pub(super) fn decode(text: &str) -> Option<(String, ThemeSettings)> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema_version != SCHEMA_VERSION {
        return None;
    }
    let roles = document.roles;
    let colors = document.colors;
    let color = |text: &str| Rgb::parse(text).ok();
    let settings = ThemeSettings::new(
        RoleStyles {
            lyrics: style(roles.lyrics)?,
            response: style(roles.response)?,
            psalm: style(roles.psalm)?,
            reading_passage: style(roles.reading_passage)?,
            general_text: style(roles.general_text)?,
            title: style(roles.title)?,
            song_title: style(roles.song_title)?,
            subtitle: style(roles.subtitle)?,
            meta: style(roles.meta)?,
            label: style(roles.label)?,
            citation: style(roles.citation)?,
        },
        TextColors {
            text: color(&colors.text)?,
            accent: color(&colors.accent)?,
            muted: color(&colors.muted)?,
        },
        background_of(document.background)?,
        Layout {
            alignment: match document.layout.alignment {
                Align::Centered => Alignment::Centered,
                Align::Left => Alignment::Left,
            },
            placement: match document.layout.placement {
                Vertical::Middle => VerticalPlacement::Middle,
                Vertical::Upper => VerticalPlacement::Upper,
            },
        },
        SafeArea::new(document.safe_area.x, document.safe_area.y).ok()?,
    )
    .ok()?;
    // serde alone accepts a missing optional key, reordered keys and
    // whitespace, and the colors accept upper case. None of those is canonical.
    if encode(&document.name, &settings)? != text {
        return None;
    }
    Some((document.name, settings))
}

fn style(role: Role) -> Option<RoleStyle> {
    RoleStyle::new(
        role.sizes,
        Lettering {
            typeface: match role.typeface {
                Face::AtkinsonHyperlegibleNext => Typeface::AtkinsonHyperlegibleNext,
                Face::EbGaramond => Typeface::EbGaramond,
            },
            italic: role.italic,
            letter_case: match role.letter_case {
                Case::AsTyped => LetterCase::AsTyped,
                Case::Capitals => LetterCase::Capitals,
            },
            weight: role.weight,
            spacing: match role.spacing {
                Spacing::Tight => LineSpacing::Tight,
                Spacing::Normal => LineSpacing::Normal,
                Spacing::Loose => LineSpacing::Loose,
            },
        },
    )
    .ok()
}
