//! What differs between two states of a General Presentation, in words, for its
//! History.

use domain::{
    identity::PresentationSlideId,
    reusable_content::{PresentationContent, PresentationSlide, SlideContent},
};
use storage::NamedContent;

type Named = NamedContent<PresentationContent>;

/// One difference: the short line for its History row, and the whole of it.
type Change = (&'static str, String);

fn quoted(text: &str) -> String {
    if text.is_empty() {
        "nothing".to_owned()
    } else if text.trim().is_empty() {
        "only blank space".to_owned()
    } else {
        format!("\u{201c}{text}\u{201d}")
    }
}

fn optional(text: Option<&String>) -> String {
    text.map_or_else(|| "none".to_owned(), |text| quoted(text))
}

fn seconds(time: u32) -> String {
    if time == 1 {
        "1 second".to_owned()
    } else {
        format!("{time} seconds")
    }
}

fn own_time(time: Option<u32>) -> String {
    time.map_or_else(|| "the entry\u{2019}s time".to_owned(), seconds)
}

fn said(label: &str, version: &str, current: &str) -> String {
    format!("{label}: {version} in this version, {current} now.")
}

fn position(slides: &[PresentationSlide], id: PresentationSlideId) -> Option<usize> {
    slides.iter().position(|held| held.id == id)
}

/// A whole Slide: its words, or what stands for its picture.
fn whole(slide: &PresentationSlide) -> String {
    match &slide.content {
        SlideContent::Text { body, .. } => quoted(body),
        SlideContent::Image {
            description,
            caption,
            ..
        } => description.as_ref().or(caption.as_ref()).map_or_else(
            || "a picture".to_owned(),
            |words| format!("a picture, {}", quoted(words)),
        ),
    }
}

/// Says one text of a Slide, when the two states differ in it.
fn text(
    label: &str,
    was: Option<&String>,
    is: Option<&String>,
    short: &'static str,
    found: &mut Vec<Change>,
) {
    if was != is {
        found.push((short, said(label, &optional(was), &optional(is))));
    }
}

/// The differences of one Slide both states hold, numbered as the version
/// numbers it.
fn slide(number: usize, was: &PresentationSlide, is: &PresentationSlide, found: &mut Vec<Change>) {
    const CHANGED: &str = "Changed a Slide";
    let label = |part: &str| format!("Slide {number} {part}");
    match (&was.content, &is.content) {
        (
            SlideContent::Text {
                header,
                body,
                footer,
            },
            SlideContent::Text {
                header: header_now,
                body: body_now,
                footer: footer_now,
            },
        ) => {
            text(
                &label("header"),
                header.as_ref(),
                header_now.as_ref(),
                CHANGED,
                found,
            );
            if body != body_now {
                let line = said(&label("text"), &quoted(body), &quoted(body_now));
                found.push((CHANGED, line));
            }
            text(
                &label("footer"),
                footer.as_ref(),
                footer_now.as_ref(),
                CHANGED,
                found,
            );
        }
        (
            SlideContent::Image {
                image,
                header,
                caption,
                description,
            },
            SlideContent::Image {
                image: image_now,
                header: header_now,
                caption: caption_now,
                description: description_now,
            },
        ) => {
            if image != image_now {
                let then = description.as_ref().map_or_else(String::new, |words| {
                    format!(" It was described as {}.", quoted(words))
                });
                let now = description_now.as_ref().map_or_else(String::new, |words| {
                    format!(" It is now described as {}.", quoted(words))
                });
                let line = format!("Slide {number}: the picture changed.{then}{now}");
                found.push(("Changed a picture", line));
            }
            text(
                &label("header"),
                header.as_ref(),
                header_now.as_ref(),
                CHANGED,
                found,
            );
            text(
                &label("caption"),
                caption.as_ref(),
                caption_now.as_ref(),
                CHANGED,
                found,
            );
            text(
                &label("description"),
                description.as_ref(),
                description_now.as_ref(),
                CHANGED,
                found,
            );
        }
        // A Slide keeps its kind: a new kind is a new Slide.
        _ => found.push((CHANGED, said(&label("content"), &whole(was), &whole(is)))),
    }
    if was.auto_play_seconds != is.auto_play_seconds {
        let line = said(
            &label("auto-play time"),
            &own_time(was.auto_play_seconds),
            &own_time(is.auto_play_seconds),
        );
        found.push(("Changed the time", line));
    }
}

fn changes(version: &Named, current: &Named) -> Vec<Change> {
    let mut found = Vec::new();
    if version.name != current.name {
        let line = said("Name", &quoted(&version.name), &quoted(&current.name));
        found.push(("Renamed", line));
    }
    let (was, is) = (&version.content, &current.content);
    text(
        "Purpose",
        was.purpose.as_ref(),
        is.purpose.as_ref(),
        "Changed the purpose",
        &mut found,
    );
    if was.auto_play_seconds != is.auto_play_seconds {
        let line = said(
            "Auto-play time",
            &seconds(was.auto_play_seconds),
            &seconds(is.auto_play_seconds),
        );
        found.push(("Changed the time", line));
    }
    let (was, is) = (&was.slides, &is.slides);
    // The order of the Slides both hold, as each state has it.
    let kept: Vec<PresentationSlideId> = was
        .iter()
        .filter(|held| position(is, held.id).is_some())
        .map(|held| held.id)
        .collect();
    let now: Vec<PresentationSlideId> = is
        .iter()
        .filter(|held| position(was, held.id).is_some())
        .map(|held| held.id)
        .collect();
    if kept != now {
        let numbers: Vec<String> = now
            .iter()
            .filter_map(|&id| position(was, id))
            .map(|at| (at + 1).to_string())
            .collect();
        let line = format!(
            "Slide order: this version\u{2019}s Slides now run {}.",
            numbers.join(", ")
        );
        found.push(("Moved a Slide", line));
    }
    for (at, held) in was.iter().enumerate() {
        let number = at + 1;
        match position(is, held.id).and_then(|to| is.get(to)) {
            Some(other) => slide(number, held, other, &mut found),
            None => {
                let line = format!(
                    "Slide {number} was removed after this version: {}",
                    whole(held)
                );
                found.push(("Removed a Slide", line));
            }
        }
    }
    for (at, held) in is.iter().enumerate() {
        if position(was, held.id).is_none() {
            let line = format!(
                "Slide {} was added after this version: {}",
                at + 1,
                whole(held)
            );
            found.push(("Added a Slide", line));
        }
    }
    found
}

/// What one saved change was, in a few words.
pub(super) fn summary(before: &Named, after: &Named) -> &'static str {
    let found = changes(before, after);
    match found.first() {
        Some(&(first, _)) if found.iter().all(|(short, _)| *short == first) => first,
        _ => "Several changes",
    }
}

/// Every difference between a version and the current state.
pub(super) fn differences(version: &Named, current: &Named) -> Vec<String> {
    let found = changes(version, current).into_iter();
    found.map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use domain::identity::{EntityId, ManagedAssetId};

    use super::*;

    fn entity(n: u8) -> EntityId {
        EntityId::from_random_bytes([n; 16])
    }

    fn held(n: u8, content: SlideContent) -> PresentationSlide {
        PresentationSlide {
            id: PresentationSlideId::from_entity(entity(n)),
            auto_play_seconds: None,
            content,
        }
    }

    fn words(n: u8, body: &str) -> PresentationSlide {
        held(
            n,
            SlideContent::Text {
                header: None,
                body: body.to_owned(),
                footer: None,
            },
        )
    }

    fn picture(n: u8, image: u8, description: &str) -> PresentationSlide {
        held(
            n,
            SlideContent::Image {
                image: Some(ManagedAssetId::from_entity(entity(image))),
                header: None,
                caption: None,
                description: Some(description.to_owned()),
            },
        )
    }

    fn named(slides: Vec<PresentationSlide>) -> Named {
        NamedContent {
            name: "Notices".to_owned(),
            content: PresentationContent {
                slides,
                ..PresentationContent::default()
            },
        }
    }

    #[test]
    fn name_purpose_and_both_times_are_said_in_words() {
        let version = named(vec![words(1, "Hello")]);
        let mut current = version.clone();
        current.name = "Weekly".to_owned();
        current.content.purpose = Some("Before Mass".to_owned());
        current.content.auto_play_seconds = 10;
        current.content.slides[0].auto_play_seconds = Some(1);
        assert_eq!(
            differences(&version, &current),
            [
                "Name: \u{201c}Notices\u{201d} in this version, \u{201c}Weekly\u{201d} now.",
                "Purpose: none in this version, \u{201c}Before Mass\u{201d} now.",
                "Auto-play time: 8 seconds in this version, 10 seconds now.",
                "Slide 1 auto-play time: the entry\u{2019}s time in this version, 1 second now.",
            ]
        );
        assert_eq!(summary(&version, &current), "Several changes");
    }

    #[test]
    fn slides_say_what_was_added_removed_moved_and_repictured() {
        let version = named(vec![
            words(1, "One"),
            picture(2, 7, "The church"),
            words(3, "Three"),
        ]);
        let current = named(vec![
            picture(2, 8, "The hall"),
            words(1, "Uno"),
            words(4, "Four"),
        ]);
        assert_eq!(
            differences(&version, &current),
            [
                "Slide order: this version\u{2019}s Slides now run 2, 1.",
                "Slide 1 text: \u{201c}One\u{201d} in this version, \u{201c}Uno\u{201d} now.",
                "Slide 2: the picture changed. It was described as \u{201c}The church\u{201d}. It is \
                 now described as \u{201c}The hall\u{201d}.",
                "Slide 2 description: \u{201c}The church\u{201d} in this version, \
                 \u{201c}The hall\u{201d} now.",
                "Slide 3 was removed after this version: \u{201c}Three\u{201d}",
                "Slide 3 was added after this version: \u{201c}Four\u{201d}",
            ]
        );
    }
}
