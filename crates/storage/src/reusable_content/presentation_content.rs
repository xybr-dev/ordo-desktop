//! The stored form of one General Presentation revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Only the exact bytes this build
//! writes are accepted, so an unknown field or version is damage and never a
//! default. An image is named by its asset identity, as a Theme revision does.

use domain::identity::ManagedAssetId;
use domain::reusable_content::{PresentationContent, PresentationSlide, SlideContent};
use serde::{Deserialize, Serialize};

use super::GeneralPresentationContent;

/// The only document form this build writes and reads.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    name: String,
    purpose: Option<String>,
    auto_play_seconds: u32,
    slides: Vec<Slide>,
}

/// The content of an entry without its name, as a Mass item's own copy of it
/// is stored.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Body {
    purpose: Option<String>,
    auto_play_seconds: u32,
    slides: Vec<Slide>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slide {
    id: String,
    auto_play_seconds: Option<u32>,
    content: Content,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Content {
    Text {
        header: Option<String>,
        body: String,
        footer: Option<String>,
    },
    Image {
        asset: Option<String>,
        header: Option<String>,
        caption: Option<String>,
        description: Option<String>,
    },
}

fn slide_of(slide: &PresentationSlide) -> Slide {
    Slide {
        id: slide.id.to_string(),
        auto_play_seconds: slide.auto_play_seconds,
        content: match slide.content.clone() {
            SlideContent::Text {
                header,
                body,
                footer,
            } => Content::Text {
                header,
                body,
                footer,
            },
            SlideContent::Image {
                image,
                header,
                caption,
                description,
            } => Content::Image {
                asset: image.map(|image| image.to_string()),
                header,
                caption,
                description,
            },
        },
    }
}

fn slide(stored: Slide) -> Option<PresentationSlide> {
    Some(PresentationSlide {
        id: stored.id.parse().ok()?,
        auto_play_seconds: stored.auto_play_seconds,
        content: match stored.content {
            Content::Text {
                header,
                body,
                footer,
            } => SlideContent::Text {
                header,
                body,
                footer,
            },
            Content::Image {
                asset,
                header,
                caption,
                description,
            } => SlideContent::Image {
                image: match asset {
                    Some(asset) => Some(asset.parse::<ManagedAssetId>().ok()?),
                    None => None,
                },
                header,
                caption,
                description,
            },
        },
    })
}

pub(crate) fn body_of(content: &PresentationContent) -> Body {
    Body {
        purpose: content.purpose.clone(),
        auto_play_seconds: content.auto_play_seconds,
        slides: content.slides.iter().map(slide_of).collect(),
    }
}

/// The content of a stored body, or `None` when it is damaged. The domain's own
/// rules are the caller's to check.
pub(crate) fn content_of(body: Body) -> Option<PresentationContent> {
    Some(PresentationContent {
        purpose: body.purpose,
        auto_play_seconds: body.auto_play_seconds,
        slides: body.slides.into_iter().map(slide).collect::<Option<_>>()?,
    })
}

/// The stored text of an entry's state, or `None` if it cannot be written.
pub(super) fn encode(state: &GeneralPresentationContent) -> Option<String> {
    let body = body_of(&state.content);
    let document = Document {
        schema_version: SCHEMA_VERSION,
        name: state.name.clone(),
        purpose: body.purpose,
        auto_play_seconds: body.auto_play_seconds,
        slides: body.slides,
    };
    serde_json::to_string(&document).ok()
}

/// The state in a stored document, or `None` when it is damaged. The domain's
/// own rules are the caller's to check.
pub(super) fn decode(text: &str) -> Option<GeneralPresentationContent> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema_version != SCHEMA_VERSION {
        return None;
    }
    let state = GeneralPresentationContent {
        name: document.name,
        content: content_of(Body {
            purpose: document.purpose,
            auto_play_seconds: document.auto_play_seconds,
            slides: document.slides,
        })?,
    };
    // Only the canonical bytes are accepted.
    (encode(&state)? == text).then_some(state)
}
