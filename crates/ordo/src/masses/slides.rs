//! What a Mass Slide is drawn from, shared by the readiness check and the
//! Inspector so that both show what the congregation will see.
//!
//! Nothing here takes private text.

use std::sync::Arc;

use domain::{
    civil::CivilDate,
    identity::{EntityId, ManagedAssetId, ThemeId},
    mass_planning::Projected,
    themes::{Background, DegradedCause, Theme},
};
use gpui::{AppContext as _, AsyncApp};
use rendering::{
    BackgroundSource, DecodedImage, ForegroundImage, MAXIMUM_IMAGE_PIXELS, TemplateContent,
    TemplateKind,
};
use storage::{AssetReport, StorageError};

use super::readiness::{ReadinessSource, passing};
use crate::themes::runtime::decode_within;

/// What one Cue shows, apart from its Theme.
#[derive(Clone)]
pub(super) struct Content {
    pub(super) kind: TemplateKind,
    pub(super) header: Option<String>,
    pub(super) body: String,
    pub(super) footer: Option<String>,
    pub(super) image: Option<ManagedAssetId>,
}

impl Content {
    /// What the renderer is given. `size` tells how large a picture that can be
    /// used is; one without a size is left out.
    pub(super) fn template(
        &self,
        size: impl Fn(ManagedAssetId) -> Option<(u32, u32)>,
    ) -> TemplateContent {
        let image = self.image.and_then(|id| Some((id, size(id)?)));
        TemplateContent {
            kind: self.kind,
            header: self.header.clone(),
            body: self.body.clone(),
            footer: self.footer.clone(),
            image: image.map(|(id, (natural_width, natural_height))| ForegroundImage {
                id: id.to_string(),
                natural_width,
                natural_height,
            }),
        }
    }
}

/// The date of a title Cue. No other language has its month names yet.
fn written(date: CivilDate) -> String {
    format!("{} {} {}", date.day(), date.month_name(), date.year())
}

pub(super) fn content(projected: &Projected<'_>) -> Content {
    let owned = |text: Option<&str>| text.map(str::to_owned);
    let slide = |kind, header: Option<&str>, body: String, footer: Option<&str>| Content {
        kind,
        header: owned(header),
        body,
        footer: owned(footer),
        image: None,
    };
    match *projected {
        Projected::CelebrationTitle { title, date } => Content {
            footer: Some(written(date)),
            ..slide(TemplateKind::CelebrationTitle, None, title.to_owned(), None)
        },
        Projected::SongIdentification { title, credits } => slide(
            TemplateKind::SongIdentification,
            None,
            title.to_owned(),
            credits,
        ),
        Projected::Lyrics { label, text } => slide(TemplateKind::Lyrics, label, text.body(), None),
        Projected::Response { header, text, .. } => {
            slide(TemplateKind::Response, header, text.body(), None)
        }
        Projected::ReadingIdentification { title, reference } => slide(
            TemplateKind::ReadingIdentification,
            None,
            title.unwrap_or_default().to_owned(),
            reference,
        ),
        Projected::ReadingPassage { reference, text } => {
            slide(TemplateKind::ReadingPassage, None, text.body(), reference)
        }
        Projected::Psalm {
            header,
            reference,
            text,
        } => slide(TemplateKind::Psalm, header, text.body(), reference),
        Projected::GeneralText {
            header,
            text,
            footer,
        } => slide(TemplateKind::GeneralText, header, text.body(), footer),
        Projected::GeneralImage {
            image,
            header,
            caption,
        } => Content {
            image: Some(image),
            ..slide(TemplateKind::GeneralImage, header, String::new(), caption)
        },
    }
}

pub(super) fn asset_of(background: &Background) -> Option<ManagedAssetId> {
    match background {
        Background::Image { asset, .. } => Some(*asset),
        Background::Solid(_) => None,
    }
}

/// `theme`, or with `over` as its background when a title Cue has its own.
pub(super) fn over_background(theme: &Theme, over: Option<&Background>) -> Option<Theme> {
    let Some(over) = over else {
        return Some(theme.clone());
    };
    // Only the look is used, so the Theme's identity is a stand-in.
    Theme::new(
        ThemeId::from_entity(EntityId::from_random_bytes([7; 16])),
        "Title Cue",
        theme.settings().with_background(over.clone()),
        theme.revision(),
    )
    .ok()
}

/// The one picture behind a Theme's text.
pub(super) struct OnePicture(pub(super) Option<Arc<DecodedImage>>);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        self.0.clone().ok_or(DegradedCause::Missing)
    }
}

/// What asking for one picture gave.
pub(super) enum PictureRead {
    /// Its pixels, or why it cannot be used.
    Seen(Result<Arc<DecodedImage>, DegradedCause>),
    /// The store could not say now.
    Later,
    /// The store cannot say, and asking again would not help.
    Never,
}

fn failed_read(error: &StorageError) -> PictureRead {
    if passing(error) {
        return PictureRead::Later;
    }
    eprintln!("a picture of a Mass could not be read: {error}");
    PictureRead::Never
}

/// Reads and decodes one picture off the GPUI thread. `report` keeps the check
/// of the stored files, which is made at most once for the pictures that need
/// it.
pub(super) async fn read_picture(
    source: &dyn ReadinessSource,
    asset: ManagedAssetId,
    report: &mut Option<Arc<AssetReport>>,
    cx: &mut AsyncApp,
) -> PictureRead {
    let seen = match source.picture(asset).await {
        Ok(bytes) => {
            cx.background_spawn(
                async move { decode_within(&bytes, MAXIMUM_IMAGE_PIXELS).map(Arc::new) },
            )
            .await
        }
        Err(StorageError::NotFound { .. }) => Err(DegradedCause::Missing),
        // Storage reports an absent and a changed file alike, so only the
        // check of the files tells them apart.
        Err(StorageError::AssetIntegrity { .. }) => {
            let checked = match report {
                Some(report) => report.clone(),
                None => match source.verify().await {
                    Ok(made) => report.insert(Arc::new(made)).clone(),
                    Err(error) => return failed_read(&error),
                },
            };
            Err(if checked.missing.contains(&asset) {
                DegradedCause::Missing
            } else {
                DegradedCause::Corrupt
            })
        }
        Err(error) => return failed_read(&error),
    };
    PictureRead::Seen(seen)
}
