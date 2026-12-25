//! The Response, prayer and General Presentation operations of [`Storage`].

use std::future::Future;

use domain::identity::{
    GeneralPresentationId, HistorySessionId, PresentationSlideId, ResponseEntryId, RevisionId,
};
use domain::reusable_content::{PresentationContent, ReferenceKind, ResponseContent};

use super::presentations::Presentations;
use super::responses::Responses;
use super::{
    EntryLinked, EntryUses, GeneralPresentationContent, GeneralPresentationHistoryEntry,
    GeneralPresentationList, GeneralPresentationRecord, GeneralPresentationRevision, NamedContent,
    ResponseEntryContent, ResponseEntryHistoryEntry, ResponseEntryList, ResponseEntryRecord,
    ResponseEntryRevision,
};
use crate::worker::{self, Core};
use crate::{AssetUpload, Storage, StorageError};

impl Storage {
    /// Every Response or prayer, archived ones included; a damaged one is listed apart and
    /// hides no other.
    pub fn response_entries(
        &self,
    ) -> impl Future<Output = Result<ResponseEntryList, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entries::<Responses>()
        })
    }

    /// One Response or prayer in its current state, or `NotFound`.
    pub fn response_entry(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<ResponseEntryRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry::<Responses>(id)
        })
    }

    /// One named revision of a Response or prayer and the entry it belongs to.
    pub fn response_entry_revision(
        &self,
        revision: RevisionId,
    ) -> impl Future<Output = Result<(ResponseEntryId, ResponseEntryRevision), StorageError>> + use<>
    {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_revision::<Responses>(revision)
        })
    }

    /// Creates a Response or prayer with its creation revision. A duplicate is stored
    /// this way too.
    pub fn create_response_entry(
        &self,
        state: ResponseEntryContent,
    ) -> impl Future<Output = Result<ResponseEntryRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.create_reusable_entry::<Responses>(state)
        })
    }

    /// Saves new content over `expected_parent` as an edit of `session`.
    /// Unchanged content writes no revision.
    pub fn save_response_entry(
        &self,
        id: ResponseEntryId,
        content: ResponseContent,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<ResponseEntryRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.change_reusable_entry::<Responses>(id, session, expected_parent, |state| {
                NamedContent { content, ..state }
            })
        })
    }

    /// Saves a new name over `expected_parent`, under the same rules as a save.
    pub fn rename_response_entry(
        &self,
        id: ResponseEntryId,
        name: String,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<ResponseEntryRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.change_reusable_entry::<Responses>(id, session, expected_parent, |state| {
                NamedContent { name, ..state }
            })
        })
    }

    /// A Response or prayer's revisions, oldest first. A damaged revision is listed with
    /// its error; a chain that is not one line fails the call.
    pub fn response_entry_history(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<Vec<ResponseEntryHistoryEntry>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_history::<Responses>(id)
        })
    }

    /// Saves an earlier revision's name and content as a new `restoration`
    /// revision, under the same conflict rule as a save.
    pub fn restore_response_entry_revision(
        &self,
        revision: RevisionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<ResponseEntryRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.restore_reusable_revision::<Responses>(revision, expected_parent)
        })
    }

    /// Archives a Response or prayer without writing a revision.
    pub fn archive_response_entry(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_reusable_archived::<Responses>(id, true)
        })
    }

    /// Returns an archived Response or prayer to use.
    pub fn unarchive_response_entry(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_reusable_archived::<Responses>(id, false)
        })
    }

    /// Permanently deletes an archived Response or prayer and its revisions, unless a
    /// Mass plan or template links it in any revision.
    pub fn delete_response_entry(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.delete_reusable_entry::<Responses>(id)
        })
    }

    /// What links the Response or prayer in any revision, so what would refuse
    /// its deletion.
    pub fn response_entry_references(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<Vec<ReferenceKind>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry_references::<Responses>(id)
        })
    }

    /// What links each of the Responses and prayers, in their order.
    pub fn response_entries_linked(
        &self,
        ids: Vec<ResponseEntryId>,
    ) -> impl Future<Output = Result<Vec<EntryLinked>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entries_linked::<Responses>(&ids)
        })
    }

    /// How many Mass plans and templates link the Response or prayer now.
    pub fn response_entry_uses(
        &self,
        id: ResponseEntryId,
    ) -> impl Future<Output = Result<EntryUses, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry_uses::<Responses>(id)
        })
    }

    /// Every General Presentation, archived ones included; a damaged one is listed apart and
    /// hides no other.
    pub fn general_presentations(
        &self,
    ) -> impl Future<Output = Result<GeneralPresentationList, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entries::<Presentations>()
        })
    }

    /// One General Presentation in its current state, or `NotFound`.
    pub fn general_presentation(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry::<Presentations>(id)
        })
    }

    /// One named revision of a General Presentation and the entry it belongs to.
    pub fn general_presentation_revision(
        &self,
        revision: RevisionId,
    ) -> impl Future<
        Output = Result<(GeneralPresentationId, GeneralPresentationRevision), StorageError>,
    > + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_revision::<Presentations>(revision)
        })
    }

    /// Creates a General Presentation with its creation revision. A duplicate is stored
    /// this way too.
    pub fn create_general_presentation(
        &self,
        state: GeneralPresentationContent,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.create_reusable_entry::<Presentations>(state)
        })
    }

    /// Saves new content over `expected_parent` as an edit of `session`.
    /// Unchanged content writes no revision.
    pub fn save_general_presentation(
        &self,
        id: GeneralPresentationId,
        content: PresentationContent,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.change_reusable_entry::<Presentations>(id, session, expected_parent, |state| {
                NamedContent { content, ..state }
            })
        })
    }

    /// Saves `content` over `expected_parent` as [`Self::save_general_presentation`]
    /// does, with `picture` stored as the image of the image Slide `slide`. The
    /// picture and the revision naming it are written together or not at all.
    pub fn save_general_presentation_picture(
        &self,
        id: GeneralPresentationId,
        content: PresentationContent,
        slide: PresentationSlideId,
        picture: AssetUpload,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.save_presentation_picture(id, content, slide, picture, session, expected_parent)
        })
    }

    /// Saves a new name over `expected_parent`, under the same rules as a save.
    pub fn rename_general_presentation(
        &self,
        id: GeneralPresentationId,
        name: String,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.change_reusable_entry::<Presentations>(id, session, expected_parent, |state| {
                NamedContent { name, ..state }
            })
        })
    }

    /// A General Presentation's revisions, oldest first. A damaged revision is listed with
    /// its error; a chain that is not one line fails the call.
    pub fn general_presentation_history(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<Vec<GeneralPresentationHistoryEntry>, StorageError>> + use<>
    {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_history::<Presentations>(id)
        })
    }

    /// Saves an earlier revision's name and content as a new `restoration`
    /// revision, under the same conflict rule as a save.
    pub fn restore_general_presentation_revision(
        &self,
        revision: RevisionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<GeneralPresentationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.restore_reusable_revision::<Presentations>(revision, expected_parent)
        })
    }

    /// Archives a General Presentation without writing a revision.
    pub fn archive_general_presentation(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_reusable_archived::<Presentations>(id, true)
        })
    }

    /// Returns an archived General Presentation to use.
    pub fn unarchive_general_presentation(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_reusable_archived::<Presentations>(id, false)
        })
    }

    /// Permanently deletes an archived General Presentation and its revisions, unless a
    /// Mass plan or template links it in any revision.
    pub fn delete_general_presentation(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.delete_reusable_entry::<Presentations>(id)
        })
    }

    /// What links the General Presentation in any revision, so what would
    /// refuse its deletion.
    pub fn general_presentation_references(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<Vec<ReferenceKind>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry_references::<Presentations>(id)
        })
    }

    /// What links each of the General Presentations, in their order.
    pub fn general_presentations_linked(
        &self,
        ids: Vec<GeneralPresentationId>,
    ) -> impl Future<Output = Result<Vec<EntryLinked>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entries_linked::<Presentations>(&ids)
        })
    }

    /// How many Mass plans and templates link the General Presentation now.
    pub fn general_presentation_uses(
        &self,
        id: GeneralPresentationId,
    ) -> impl Future<Output = Result<EntryUses, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reusable_entry_uses::<Presentations>(id)
        })
    }
}
