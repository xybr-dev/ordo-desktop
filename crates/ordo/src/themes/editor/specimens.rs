//! The sample slides of the Theme Editor, at least one for each canonical
//! template. The words are invented. Choosing a sample changes no Theme value.

use std::sync::{Arc, LazyLock};

use gpui::RenderImage;
use rendering::{ForegroundImage, TemplateContent, TemplateKind};

/// The width and height of the drawn stand-in for a slide's own picture.
const PICTURE: (u32, u32) = (320, 180);

/// Built once: GPUI keeps every image it draws until it is told to drop it.
static PICTURE_IMAGE: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let (width, height) = PICTURE;
    // Plain greys, which read the same in either channel order.
    let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
        let grey = if y > height / 2 + x % 40 / 4 { 96 } else { 150 };
        image::Rgba([grey, grey, grey, 255])
    });
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
});

pub(in crate::themes) struct Sample {
    /// What the sample bar calls it.
    pub(super) name: &'static str,
    kind: TemplateKind,
    header: Option<&'static str>,
    body: &'static str,
    footer: Option<&'static str>,
}

const fn sample(
    name: &'static str,
    kind: TemplateKind,
    header: Option<&'static str>,
    body: &'static str,
    footer: Option<&'static str>,
) -> Sample {
    Sample {
        name,
        kind,
        header,
        body,
        footer,
    }
}

pub(in crate::themes) const SAMPLES: [Sample; 11] = [
    sample(
        "Lyrics",
        TemplateKind::Lyrics,
        Some("Bersikulo 1"),
        "Daygon ta ang Ginoo\nsa tanang kasingkasing\nkay ang iyang kaayo\nmoabot sa tanan",
        None,
    ),
    sample(
        "Response",
        TemplateKind::Response,
        Some("TUBAG"),
        "Ginoo, dungga ang among pag-ampo.",
        None,
    ),
    // Long enough that the sizes of a response show.
    sample(
        "Long response",
        TemplateKind::Response,
        Some("TUBAG"),
        "Ginoo, paminawa ang imong katawhan nga nagtigom karong adlawa, hatagi kami \
         og kusog sa pag-alagad sa usag usa, ug tudloi kami sa pagpasalamat sa \
         tanang butang nga imong gihatag kanamo.",
        None,
    ),
    sample(
        "Psalm",
        TemplateKind::Psalm,
        Some("SALMO"),
        "Mag-awit kami kanimo, Ginoo,\nsa tanang adlaw sa among kinabuhi.",
        Some("Salmo 96"),
    ),
    sample(
        "Reading",
        TemplateKind::ReadingIdentification,
        None,
        "Pagbasa gikan sa Sulat ngadto sa mga Managtutuo",
        Some("Pananglitan 3:7-9"),
    ),
    sample(
        "Passage",
        TemplateKind::ReadingPassage,
        None,
        "Mga igsoon, ang matag usa kaninyo adunay gasa nga magamit alang sa \
         kaayohan sa tanan, ug walay gasa nga gamay ra aron ipaambit.",
        Some("Pananglitan 3:7"),
    ),
    sample(
        "Song title",
        TemplateKind::SongIdentification,
        None,
        "Maghiusa Kita sa Pagdayeg",
        Some("Juan dela Cruz\nKoro sa Parokya"),
    ),
    sample(
        "Title",
        TemplateKind::CelebrationTitle,
        Some("Domingo"),
        "Pista sa Patron sa Parokya",
        Some("Oktubre 12"),
    ),
    sample(
        "Text",
        TemplateKind::GeneralText,
        Some("Mga Pahibalo"),
        "Ang praktis sa koro karong Sabado, alas kwatro sa hapon.",
        Some("Opisina sa Parokya"),
    ),
    sample(
        "Picture",
        TemplateKind::GeneralImage,
        Some("Pista sa Parokya"),
        "",
        Some("Prosisyon human sa Misa"),
    ),
    sample("Black", TemplateKind::Black, None, "", None),
];

impl Sample {
    pub(in crate::themes) fn content(&self) -> TemplateContent {
        let (natural_width, natural_height) = PICTURE;
        TemplateContent {
            kind: self.kind,
            header: self.header.map(str::to_owned),
            body: self.body.to_owned(),
            footer: self.footer.map(str::to_owned),
            image: (self.kind == TemplateKind::GeneralImage).then(|| ForegroundImage {
                id: "theme-sample".to_owned(),
                natural_width,
                natural_height,
            }),
        }
    }

    /// The stand-in picture, for the sample that has one.
    pub(in crate::themes) fn picture(&self) -> Option<Arc<RenderImage>> {
        (self.kind == TemplateKind::GeneralImage).then(|| PICTURE_IMAGE.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_sample_hands_out_one_image() {
        let pictures: Vec<_> = SAMPLES.iter().filter_map(Sample::picture).collect();
        let again: Vec<_> = SAMPLES.iter().filter_map(Sample::picture).collect();
        assert_eq!(pictures.len(), 1);
        assert!(Arc::ptr_eq(&pictures[0], &again[0]));
    }
}
