//! What differs between two saved states of a Theme, in the operator's words
//! (Decision 104).

use crate::themes::{
    Alignment, Background, LetterCase, LineSpacing, Rgb, TextGroup, TextRole, ThemeSettings,
    Typeface, VerticalPlacement,
};

/// Which part of a Theme a difference is in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemePart {
    Name,
    Text(TextGroup),
    LineSpacing,
    Colors,
    Background,
    Layout,
    Margins,
}

/// One difference, said as a version has it and as the current state has it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeDifference {
    pub part: ThemePart,
    pub words: String,
}

fn group_name(group: TextGroup) -> &'static str {
    match group {
        TextGroup::ResponsesAndPsalm => "Responses and psalm",
        TextGroup::Lyrics => "Lyrics",
        TextGroup::ReadingsAndOther => "Readings and other text",
        TextGroup::TitlesAndLabels => "Titles and labels",
    }
}

impl ThemePart {
    fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Text(group) => group_name(group),
            Self::LineSpacing => "line spacing",
            Self::Colors => "colors",
            Self::Background => "background",
            Self::Layout => "layout",
            Self::Margins => "margins",
        }
    }
}

/// Every difference between `version` and `current`, each given as its name and
/// settings. The words of each read "what the version has, now what the current
/// one has". Two equal states have none.
pub fn theme_differences(
    (version_name, version): (&str, &ThemeSettings),
    (current_name, current): (&str, &ThemeSettings),
) -> Vec<ThemeDifference> {
    let mut found = Vec::new();
    let mut add = |part, words| found.push(ThemeDifference { part, words });
    if version_name != current_name {
        add(
            ThemePart::Name,
            format!("Name: {version_name}, now {current_name}"),
        );
    }
    for group in TextGroup::ALL {
        for words in group_differences(group, version, current) {
            add(ThemePart::Text(group), words);
        }
    }
    let spacing_differs = TextRole::ALL
        .into_iter()
        .any(|role| version.style(role).spacing() != current.style(role).spacing());
    if spacing_differs {
        let (was, now) = (version.line_spacing(), current.line_spacing());
        let words = if was == now {
            "Line spacing differs in some text".to_owned()
        } else {
            format!("Line spacing: {}, now {}", spacing(was), spacing(now))
        };
        add(ThemePart::LineSpacing, words);
    }
    let (was, now) = (version.colors(), current.colors());
    for (label, was, now) in [
        ("Text color", was.text, now.text),
        ("Label color", was.accent, now.accent),
        ("Quiet text color", was.muted, now.muted),
    ] {
        if was != now {
            add(ThemePart::Colors, format!("{label}: {was}, now {now}"));
        }
    }
    for words in background_differences(version.background(), current.background()) {
        add(ThemePart::Background, words);
    }
    let (was, now) = (version.layout(), current.layout());
    if was.alignment != now.alignment {
        let (was, now) = (alignment(was.alignment), alignment(now.alignment));
        add(ThemePart::Layout, format!("Alignment: {was}, now {now}"));
    }
    if was.placement != now.placement {
        let (was, now) = (placement(was.placement), placement(now.placement));
        add(ThemePart::Layout, format!("Placement: {was}, now {now}"));
    }
    let (was, now) = (version.safe_area(), current.safe_area());
    if was != now {
        let words = format!(
            "Margins: {} by {}, now {} by {}",
            was.x(),
            was.y(),
            now.x(),
            now.y()
        );
        add(ThemePart::Margins, words);
    }
    found
}

/// One line for a saved change: `Changed name, Lyrics and colors`.
pub fn summarize_theme_changes(differences: &[ThemeDifference]) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for difference in differences {
        let name = difference.part.name();
        if !parts.contains(&name) {
            parts.push(name);
        }
    }
    match parts.split_last() {
        None => "Saved without changes".to_owned(),
        Some((last, [])) => format!("Changed {last}"),
        Some((last, rest)) => format!("Changed {} and {last}", rest.join(", ")),
    }
}

fn group_differences(
    group: TextGroup,
    version: &ThemeSettings,
    current: &ThemeSettings,
) -> Vec<String> {
    // Line spacing is one choice for the whole Theme, so it is said apart.
    let differs = group.kinds().iter().any(|&role| {
        let (was, now) = (version.style(role), current.style(role));
        was.sizes() != now.sizes()
            || was.typeface() != now.typeface()
            || was.italic() != now.italic()
            || was.letter_case() != now.letter_case()
            || was.weight() != now.weight()
    });
    if !differs {
        return Vec::new();
    }
    let name = group_name(group);
    let (was, now) = (version.group(group), current.group(group));
    let mut words = Vec::new();
    if was.typeface != now.typeface {
        let (was, now) = (typeface(was.typeface), typeface(now.typeface));
        words.push(format!("{name}: {was}, now {now}"));
    }
    if was.letter_case != now.letter_case {
        let (was, now) = (letter_case(was.letter_case), letter_case(now.letter_case));
        words.push(format!("{name}: {was}, now {now}"));
    }
    if was.weight != now.weight {
        let (was, now) = (was.weight, now.weight);
        words.push(format!("{name} weight: {was}, now {now}"));
    }
    if was.largest != now.largest {
        let (was, now) = (was.largest, now.largest);
        words.push(format!("{name} size: {was}, now {now}"));
    }
    if group.has_size_range() && was.smallest != now.smallest {
        let (was, now) = (was.smallest, now.smallest);
        words.push(format!("{name} smallest size: {was}, now {now}"));
    }
    if words.is_empty() {
        words.push(format!("{name}: other lettering differs"));
    }
    words
}

fn background_differences(version: &Background, current: &Background) -> Vec<String> {
    let color = |color: Rgb| format!("the color {color}");
    match (version, current) {
        (Background::Solid(was), Background::Solid(now)) if was != now => {
            vec![format!("Background color: {was}, now {now}")]
        }
        (Background::Solid(was), Background::Image { .. }) => {
            vec![format!("Background: {}, now a picture", color(*was))]
        }
        (Background::Image { .. }, Background::Solid(now)) => {
            vec![format!("Background: a picture, now {}", color(*now))]
        }
        (
            Background::Image {
                asset: was_asset,
                focal: was_focal,
                overlay: was_overlay,
                fallback: was_fallback,
            },
            Background::Image {
                asset: now_asset,
                focal: now_focal,
                overlay: now_overlay,
                fallback: now_fallback,
            },
        ) => {
            let mut words = Vec::new();
            if was_asset != now_asset {
                words.push("Background picture: another picture".to_owned());
            }
            if was_focal != now_focal {
                words.push(format!(
                    "Picture position: {}% across and {}% down, now {}% and {}%",
                    was_focal.x(),
                    was_focal.y(),
                    now_focal.x(),
                    now_focal.y()
                ));
            }
            let (was, now) = (version.darkening(), current.darkening());
            if was != now {
                words.push(format!("Darkening: {was}%, now {now}%"));
            } else if was_overlay != now_overlay {
                words.push("Darkening color differs".to_owned());
            }
            if was_fallback != now_fallback {
                words.push(format!(
                    "Fallback color: {was_fallback}, now {now_fallback}"
                ));
            }
            words
        }
        (Background::Solid(_), Background::Solid(_)) => Vec::new(),
    }
}

fn typeface(typeface: Typeface) -> &'static str {
    match typeface {
        Typeface::AtkinsonHyperlegibleNext => "Atkinson",
        Typeface::EbGaramond => "EB Garamond",
    }
}

fn letter_case(case: LetterCase) -> &'static str {
    match case {
        LetterCase::AsTyped => "as typed",
        LetterCase::Capitals => "capitals",
    }
}

fn spacing(spacing: LineSpacing) -> &'static str {
    match spacing {
        LineSpacing::Tight => "tight",
        LineSpacing::Normal => "normal",
        LineSpacing::Loose => "loose",
    }
}

fn alignment(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Centered => "centered",
        Alignment::Left => "left",
    }
}

fn placement(placement: VerticalPlacement) -> &'static str {
    match placement {
        VerticalPlacement::Middle => "middle",
        VerticalPlacement::Upper => "upper",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        identity::{EntityId, ManagedAssetId},
        themes::{FocalPoint, GroupChange, Overlay, TextColors, ordo_black},
    };

    fn picture(asset: u8, (x, y): (u8, u8), darkening: u8, fallback: Rgb) -> ThemeSettings {
        ordo_black().settings().with_background(Background::Image {
            asset: ManagedAssetId::from_entity(EntityId::from_random_bytes([asset; 16])),
            focal: FocalPoint::new(x, y).expect("percent"),
            overlay: Some(Overlay::new(Rgb::BLACK, darkening).expect("percent")),
            fallback,
        })
    }

    #[test]
    fn each_part_of_a_picture_background_that_changed_is_said() {
        let was = picture(1, (50, 50), 20, Rgb::BLACK);
        let light = ordo_black().settings().colors().text;
        let cases = [
            (
                picture(2, (50, 50), 20, Rgb::BLACK),
                "Background picture: another picture".to_owned(),
            ),
            (
                picture(1, (10, 90), 20, Rgb::BLACK),
                "Picture position: 50% across and 50% down, now 10% and 90%".to_owned(),
            ),
            (
                picture(1, (50, 50), 40, Rgb::BLACK),
                "Darkening: 20%, now 40%".to_owned(),
            ),
            (
                picture(1, (50, 50), 20, light),
                format!("Fallback color: {}, now {light}", Rgb::BLACK),
            ),
        ];
        for (now, words) in cases {
            let found = theme_differences(("Misa", &was), ("Misa", &now));
            let said = ThemeDifference {
                part: ThemePart::Background,
                words,
            };
            assert_eq!(found, [said]);
        }
    }

    #[test]
    fn equal_states_have_no_difference() {
        let black = ordo_black();
        let same = ("Misa", black.settings());
        assert_eq!(theme_differences(same, same), []);
        assert_eq!(summarize_theme_changes(&[]), "Saved without changes");
    }

    #[test]
    fn every_changed_part_is_said_and_summed_up_in_one_line() {
        let black = ordo_black();
        let was = black.settings();
        let mut layout = was.layout();
        layout.alignment = Alignment::Left;
        let now = was
            .with_group(TextGroup::Lyrics, GroupChange::Weight(400))
            .expect("weight")
            .with_colors(TextColors::uniform(Rgb::BLACK))
            .with_layout(layout)
            .with_line_spacing(LineSpacing::Loose);
        let found = theme_differences(("Misa", was), ("Pista", &now));
        let weight = was.group(TextGroup::Lyrics).weight;
        let words: Vec<&str> = found.iter().map(|one| one.words.as_str()).collect();
        assert_eq!(words.first(), Some(&"Name: Misa, now Pista"));
        assert!(words.contains(&format!("Lyrics weight: {weight}, now 400").as_str()));
        assert!(words.contains(&"Line spacing: normal, now loose"));
        assert!(words.contains(&"Alignment: centered, now left"));
        assert_eq!(
            summarize_theme_changes(&found),
            "Changed name, Lyrics, line spacing, colors and layout"
        );
    }
}
