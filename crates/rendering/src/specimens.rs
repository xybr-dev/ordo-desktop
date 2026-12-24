//! One sample slide of each canonical kind, to show what a Theme does.
//!
//! The Theme acceptance goldens pin these, and a Theme preview can draw the
//! same ones.

use crate::interface::ForegroundImage;
use crate::templates::{TemplateContent, TemplateKind};

/// The foreground identity of the General image specimen. A caller that
/// rasterizes it supplies PNG bytes under this key.
pub const SPECIMEN_IMAGE_ID: &str = "specimen-image";

/// One sample slide and the stable name it is known by.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Specimen {
    pub name: &'static str,
    pub content: TemplateContent,
}

/// Every specimen, in a fixed order. The black slide is left out because no
/// Theme changes it.
pub fn specimens() -> Vec<Specimen> {
    let text = |name, kind, header: Option<&str>, body: &str, footer: Option<&str>| Specimen {
        name,
        content: TemplateContent {
            kind,
            header: header.map(str::to_owned),
            body: body.to_owned(),
            footer: footer.map(str::to_owned),
            image: None,
        },
    };
    let lyrics = "Maghiusa kita pag-awit\nSa Ginoo nga buhi";
    let mut image = text(
        "general-image",
        TemplateKind::GeneralImage,
        Some("Parish Fiesta"),
        "",
        Some("Procession after the Mass"),
    );
    image.content.image = Some(ForegroundImage {
        id: SPECIMEN_IMAGE_ID.to_owned(),
        natural_width: 1600,
        natural_height: 900,
    });
    vec![
        text(
            "celebration-title",
            TemplateKind::CelebrationTitle,
            Some("Solemnity"),
            "The Nativity of the Lord",
            Some("December 25"),
        ),
        text(
            "song-identification",
            TemplateKind::SongIdentification,
            None,
            "Maghiusa Kita",
            Some("Composer name\nParish Choir"),
        ),
        text(
            "lyrics-with-label",
            TemplateKind::Lyrics,
            Some("Chorus"),
            lyrics,
            None,
        ),
        text(
            "lyrics-without-label",
            TemplateKind::Lyrics,
            None,
            lyrics,
            None,
        ),
        text(
            "response",
            TemplateKind::Response,
            Some("Response:"),
            "Salamat sa Dios.",
            None,
        ),
        text(
            "reading-identification",
            TemplateKind::ReadingIdentification,
            None,
            "Pagbasa gikan sa Sulat ni San Pablo ngadto sa mga Taga-Roma",
            Some("Roma 8:28-30"),
        ),
        text(
            "reading-passage",
            TemplateKind::ReadingPassage,
            None,
            "Mga igsoon, nasayod kita nga sa tanang butang ang Dios nagabuhat alang sa kaayohan sa mga nahigugma kaniya.",
            Some("Roma 8:28"),
        ),
        text(
            "psalm",
            TemplateKind::Psalm,
            Some("Responsorial Psalm"),
            "Ang Ginoo mao ang akong magbalantay.",
            Some("Salmo 23:1"),
        ),
        text(
            "general-text",
            TemplateKind::GeneralText,
            Some("Announcements"),
            "Choir practice is on Saturday at four in the afternoon.",
            Some("Parish office"),
        ),
        image,
    ]
}
