//! Ordo Black, the built-in Theme (Decision 22). It needs no asset and asks for
//! bundled faces only; its layout and colors follow the parish decks (Decision
//! 317).

use crate::identity::{EntityId, RevisionId, ThemeId};
use crate::presentation::ThemeKind;
use crate::themes::interface::Theme;
use crate::themes::model::{
    Alignment, Background, Layout, LetterCase, Lettering, Rgb, RoleStyle, RoleStyles, SafeArea,
    TextColors, ThemeSettings, Typeface, VerticalPlacement,
};

/// The identity reserved for Ordo Black on every installation.
pub(super) const ORDO_BLACK_ID: ThemeId =
    ThemeId::from_entity(EntityId::from_random_bytes(*b"ordo-black-theme"));
/// The revision of Ordo Black's settings.
const ORDO_BLACK_REVISION: RevisionId =
    RevisionId::from_entity(EntityId::from_random_bytes(*b"ordo-black-rev-2"));

const CREAM: Rgb = Rgb {
    r: 0xfb,
    g: 0xf8,
    b: 0xf0,
};
const GOLD: Rgb = Rgb {
    r: 0xf4,
    g: 0xd9,
    b: 0x90,
};
const GREY_BLUE: Rgb = Rgb {
    r: 0xb5,
    g: 0xc4,
    b: 0xdd,
};

/// The built-in Theme: cream, gold and grey-blue text on black. Always the
/// same value.
pub fn ordo_black() -> Theme {
    Theme {
        id: ORDO_BLACK_ID,
        name: "Ordo Black".to_owned(),
        kind: ThemeKind::Fallback,
        settings: ThemeSettings {
            roles: RoleStyles {
                lyrics: deck(&[96, 88, 80, 72, 64]),
                response: deck(&[160, 140, 120, 104, 96]),
                psalm: deck(&[160, 140, 120, 104, 96]),
                reading_passage: style(&[88], Lettering::atkinson(400)),
                general_text: style(&[70], Lettering::atkinson(400)),
                title: style(&[116], garamond(false)),
                song_title: style(&[112], garamond(false)),
                subtitle: style(&[60], garamond(true)),
                meta: style(&[50], garamond(false)),
                label: style(
                    &[44],
                    Lettering {
                        letter_case: LetterCase::Capitals,
                        ..garamond(false)
                    },
                ),
                citation: style(&[152, 128, 112], garamond(false)),
            },
            colors: TextColors {
                text: CREAM,
                accent: GOLD,
                muted: GREY_BLUE,
            },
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
fn style(sizes: &[u32], lettering: Lettering) -> RoleStyle {
    RoleStyle {
        sizes: sizes.to_vec(),
        lettering,
    }
}

/// What people say and sing: Atkinson ExtraBold, as typed.
fn deck(sizes: &[u32]) -> RoleStyle {
    style(sizes, Lettering::atkinson(800))
}

/// Titles, labels and references: EB Garamond bold.
fn garamond(italic: bool) -> Lettering {
    Lettering {
        typeface: Typeface::EbGaramond,
        italic,
        ..Lettering::atkinson(700)
    }
}
