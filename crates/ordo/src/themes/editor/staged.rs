//! What the editor holds and has not saved: the settings, and the picture that
//! goes with them.

use std::sync::Arc;

use domain::{
    identity::ManagedAssetId,
    themes::{Background, FocalPoint, ThemeSettings},
};
use storage::AssetUpload;

use super::picture::PickedFile;

#[derive(Clone, PartialEq)]
pub(super) struct Staged {
    pub(super) settings: ThemeSettings,
    /// The picture background while a color is chosen instead, so that it
    /// comes back.
    parked: Option<Background>,
    /// The last picture chosen here and not saved yet.
    pub(super) file: Option<Arc<PickedFile>>,
}

impl Staged {
    pub(super) fn new(settings: ThemeSettings) -> Self {
        Self {
            settings,
            parked: None,
            file: None,
        }
    }

    pub(super) fn with_settings(&self, settings: ThemeSettings) -> Self {
        Self {
            settings,
            ..self.clone()
        }
    }

    pub(super) fn with_background(&self, background: Background) -> Self {
        self.with_settings(self.settings.with_background(background))
    }

    /// The picture the settings show now.
    pub(super) fn picture(&self) -> Option<ManagedAssetId> {
        match self.settings.background() {
            Background::Image { asset, .. } => Some(*asset),
            Background::Solid(_) => None,
        }
    }

    /// The fallback color as the background, the picture kept aside.
    pub(super) fn color_instead(&self) -> Self {
        let background = self.settings.background();
        if self.picture().is_none() {
            return self.clone();
        }
        let mut next = self.with_background(Background::Solid(background.fallback_color()));
        next.parked = Some(background.clone());
        next
    }

    /// The picture kept aside, over the color chosen since; `None` when there
    /// is none.
    pub(super) fn picture_again(&self) -> Option<Self> {
        let color = self.settings.background().fallback_color();
        let mut next = self.with_background(self.parked.as_ref()?.with_fallback(color));
        next.parked = None;
        Some(next)
    }

    /// Another picture, centred, darkened as the one before it was.
    pub(super) fn with_file(&self, file: PickedFile) -> Self {
        let before = self.parked.as_ref().unwrap_or(self.settings.background());
        let overlay = match before {
            Background::Image { overlay, .. } => *overlay,
            Background::Solid(_) => None,
        };
        let mut next = self.with_background(Background::Image {
            asset: file.asset,
            focal: FocalPoint::CENTER,
            overlay,
            fallback: self.settings.background().fallback_color(),
        });
        next.parked = None;
        next.file = Some(Arc::new(file));
        next
    }

    /// The fallback color, with no picture to come back to.
    pub(super) fn without_picture(&self) -> Self {
        let color = self.settings.background().fallback_color();
        let mut next = self.with_background(Background::Solid(color));
        next.parked = None;
        next.file = None;
        next
    }

    /// The new picture a save has to store.
    pub(super) fn upload(&self) -> Option<AssetUpload> {
        self.unsaved_file().map(|file| file.upload())
    }

    /// The chosen file, while the settings show it.
    pub(super) fn unsaved_file(&self) -> Option<&Arc<PickedFile>> {
        self.file
            .as_ref()
            .filter(|file| self.picture() == Some(file.asset))
    }

    /// The picture `chosen` here is now stored as `asset`.
    pub(super) fn stored(&mut self, chosen: ManagedAssetId, asset: ManagedAssetId) {
        if self.file.as_ref().is_none_or(|file| file.asset != chosen) {
            return;
        }
        self.file = None;
        let renamed = |background: &Background| match background {
            Background::Image {
                asset: held,
                focal,
                overlay,
                fallback,
            } if *held == chosen => Some(Background::Image {
                asset,
                focal: *focal,
                overlay: *overlay,
                fallback: *fallback,
            }),
            _ => None,
        };
        if let Some(background) = renamed(self.settings.background()) {
            self.settings = self.settings.with_background(background);
        }
        if let Some(background) = self.parked.as_ref().and_then(renamed) {
            self.parked = Some(background);
        }
    }
}
