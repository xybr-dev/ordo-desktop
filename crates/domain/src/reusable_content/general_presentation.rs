//! A General Presentation entry of the Library.

use crate::identity::{GeneralPresentationId, PresentationSlideId, RevisionId, Timestamp};
use crate::reusable_content::error::ReusableContentError;
use crate::reusable_content::saved::{ReferenceKind, Saved, check_copy_ids};
use crate::reusable_content::slide::{PresentationContent, SlideContent};
use crate::song_library::ArchiveState;

/// What an incomplete General Presentation is missing. It never blocks saving.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentationFinding {
    /// The entry has no Slide.
    NoSlide,
    /// This text Slide's body is blank.
    BlankBody(PresentationSlideId),
    /// This image Slide has no image.
    NoImage(PresentationSlideId),
}

/// One saved state of a General Presentation. The name is trimmed and not
/// blank, and the content is valid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeneralPresentation {
    id: GeneralPresentationId,
    saved: Saved,
    content: PresentationContent,
}

impl GeneralPresentation {
    /// A new active entry.
    pub fn new(
        id: GeneralPresentationId,
        name: &str,
        content: PresentationContent,
        revision: RevisionId,
    ) -> Result<Self, ReusableContentError> {
        Self::hydrate(id, name, content, revision, ArchiveState::Active)
    }

    /// Rebuilds a stored entry, under the same rules as a new one.
    pub fn hydrate(
        id: GeneralPresentationId,
        name: &str,
        content: PresentationContent,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self, ReusableContentError> {
        Ok(Self {
            id,
            saved: Saved::new(name, revision, archive)?,
            content: content.checked()?,
        })
    }

    pub fn id(&self) -> GeneralPresentationId {
        self.id
    }

    pub fn name(&self) -> &str {
        self.saved.name()
    }

    pub fn content(&self) -> &PresentationContent {
        &self.content
    }

    /// Identifies this saved state of the name and content.
    pub fn revision(&self) -> RevisionId {
        self.saved.revision()
    }

    pub fn archive_state(&self) -> ArchiveState {
        self.saved.archive_state()
    }

    /// Replaces the content, as a new revision.
    pub fn edit(
        &mut self,
        content: PresentationContent,
        revision: RevisionId,
    ) -> Result<(), ReusableContentError> {
        self.saved.check_change(revision)?;
        self.content = content.checked()?;
        self.saved.set_revision(revision);
        Ok(())
    }

    /// Renames the entry, as a new revision.
    pub fn rename(&mut self, name: &str, revision: RevisionId) -> Result<(), ReusableContentError> {
        self.saved.rename(name, revision)
    }

    /// Retires the entry without changing its revision.
    pub fn archive(&mut self, at: Timestamp) -> Result<(), ReusableContentError> {
        self.saved.archive(at)
    }

    /// Returns an archived entry to use without changing its revision.
    pub fn restore(&mut self) -> Result<(), ReusableContentError> {
        self.saved.restore()
    }

    /// Whether the entry may be permanently deleted: it is archived and nothing
    /// refers to it. `references` are the kinds of record that name it in any
    /// retained revision.
    pub fn check_delete(&self, references: &[ReferenceKind]) -> Result<(), ReusableContentError> {
        self.saved.check_delete(references)
    }

    /// An independent active copy. `slides` gives each Slide, in order, its new
    /// identity.
    pub fn duplicate(
        &self,
        id: GeneralPresentationId,
        revision: RevisionId,
        name: &str,
        slides: &[PresentationSlideId],
    ) -> Result<Self, ReusableContentError> {
        if id == self.id {
            return Err(ReusableContentError::DuplicateIdentity);
        }
        let saved = self.saved.copy(name, revision)?;
        check_copy_ids(
            self.content.slides.iter().map(|slide| slide.id),
            slides,
            ReusableContentError::DuplicateSlide,
        )?;
        let mut content = self.content.clone();
        for (slide, new) in content.slides.iter_mut().zip(slides) {
            slide.id = *new;
        }
        Ok(Self { id, saved, content })
    }

    /// What is missing, in Slide order.
    pub fn findings(&self) -> Vec<PresentationFinding> {
        if self.content.slides.is_empty() {
            return vec![PresentationFinding::NoSlide];
        }
        self.content
            .slides
            .iter()
            .filter_map(|slide| match &slide.content {
                SlideContent::Text { body, .. } if body.trim().is_empty() => {
                    Some(PresentationFinding::BlankBody(slide.id))
                }
                SlideContent::Image { image: None, .. } => {
                    Some(PresentationFinding::NoImage(slide.id))
                }
                _ => None,
            })
            .collect()
    }
}
