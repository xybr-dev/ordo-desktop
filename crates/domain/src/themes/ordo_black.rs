//! Ordo Black, the built-in Theme (Decision 22). It needs no asset, and its
//! sizes and weights are the ones approved at T0.4.

use crate::identity::{EntityId, RevisionId, ThemeId};
use crate::presentation::ThemeKind;
use crate::themes::interface::Theme;
use crate::themes::model::{
    Alignment, Background, Layout, Lettering, Rgb, RoleStyle, RoleStyles, SafeArea, TextColors,
    ThemeSettings, VerticalPlacement,
};

/// The identity reserved for Ordo Black on every installation.
pub(super) const ORDO_BLACK_ID: ThemeId =
    ThemeId::from_entity(EntityId::from_random_bytes(*b"ordo-black-theme"));
/// The revision of Ordo Black's settings.
const ORDO_BLACK_REVISION: RevisionId =
    RevisionId::from_entity(EntityId::from_random_bytes(*b"ordo-black-rev-1"));

/// The built-in Theme: white text on black. Always the same value.
pub fn ordo_black() -> Theme {
    Theme {
        id: ORDO_BLACK_ID,
        name: "Ordo Black".to_owned(),
        kind: ThemeKind::Fallback,
        settings: ThemeSettings {
            roles: RoleStyles {
                lyrics: style(&[90, 80, 72, 64], 400),
                response: style(&[160, 140, 120, 100], 800),
                psalm: style(&[140, 120, 105, 90], 700),
                reading_passage: style(&[88], 400),
                general_text: style(&[70], 400),
                title: style(&[135], 800),
                song_title: style(&[100], 700),
                subtitle: style(&[68], 300),
                meta: style(&[50], 400),
                label: style(&[50], 400),
                citation: style(&[50], 400),
            },
            colors: TextColors::uniform(Rgb::WHITE),
            background: Background::Solid(Rgb::BLACK),
            layout: Layout {
                alignment: Alignment::Centered,
                placement: VerticalPlacement::Middle,
            },
            safe_area: SafeArea::MINIMUM,
        },
        revision: ORDO_BLACK_REVISION,
    }
}

/// An approved style; a test holds each one to the public validation.
fn style(sizes: &[u32], weight: u16) -> RoleStyle {
    RoleStyle {
        sizes: sizes.to_vec(),
        lettering: Lettering::atkinson(weight),
    }
}
