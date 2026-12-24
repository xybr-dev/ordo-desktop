use super::{entity, noon, revision};
use crate::identity::{GeneralPresentationId, ManagedAssetId, PresentationSlideId};
use crate::reusable_content::{
    GeneralPresentation, PresentationContent, PresentationFinding, PresentationSlide,
    ReferenceKind, ReusableContentError, SlideContent,
};
use crate::song_library::ArchiveState;

fn entry_id(n: u8) -> GeneralPresentationId {
    GeneralPresentationId::from_entity(entity(n))
}

fn slide_id(n: u8) -> PresentationSlideId {
    PresentationSlideId::from_entity(entity(n))
}

fn text(n: u8, body: &str) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: Some("Notice".to_owned()),
            body: body.to_owned(),
            footer: None,
        },
    }
}

fn image(n: u8, image: Option<ManagedAssetId>) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: Some(20),
        content: SlideContent::Image {
            image,
            header: None,
            caption: Some("Fiesta".to_owned()),
            description: Some("Poster".to_owned()),
        },
    }
}

fn content(slides: Vec<PresentationSlide>) -> PresentationContent {
    PresentationContent {
        slides,
        ..PresentationContent::default()
    }
}

fn entry() -> GeneralPresentation {
    let content = content(vec![
        text(10, "Parish assembly"),
        image(11, Some(ManagedAssetId::from_entity(entity(30)))),
    ]);
    GeneralPresentation::new(entry_id(1), "Notices", content, revision(2)).unwrap()
}

/// Every content an entry refuses, with its refusal.
fn refused_content() -> Vec<(PresentationContent, ReusableContentError)> {
    let zero_default = PresentationContent {
        auto_play_seconds: 0,
        ..content(Vec::new())
    };
    let mut zero_slide = text(10, "a");
    zero_slide.auto_play_seconds = Some(0);
    let repeated = content(vec![text(10, "a"), image(10, None)]);
    vec![
        (zero_default, ReusableContentError::ZeroAutoPlay),
        (
            content(vec![zero_slide]),
            ReusableContentError::ZeroAutoPlay,
        ),
        (repeated, ReusableContentError::DuplicateSlide(slide_id(10))),
    ]
}

#[test]
fn a_new_entry_is_active_with_an_eight_second_default_and_no_purpose() {
    let content = PresentationContent::default();
    let entry = GeneralPresentation::new(entry_id(1), "  Notices ", content, revision(2)).unwrap();

    assert_eq!(entry.id(), entry_id(1));
    assert_eq!(entry.name(), "Notices");
    assert_eq!(entry.revision(), revision(2));
    assert_eq!(entry.archive_state(), ArchiveState::Active);
    assert_eq!(entry.content().auto_play_seconds, 8);
    assert_eq!(entry.content().purpose, None);
}

#[test]
fn a_blank_purpose_means_none() {
    let mut entry = entry();
    for (next, typed, kept) in [(3, " \n ", None), (4, "Donors", Some("Donors"))] {
        let mut changed = entry.content().clone();
        changed.purpose = Some(typed.to_owned());
        entry.edit(changed, revision(next)).unwrap();
        assert_eq!(entry.content().purpose.as_deref(), kept);
    }
}

#[test]
fn blank_optional_slide_texts_mean_none_and_the_body_stays_as_typed() {
    let blank = || Some(" \n".to_owned());
    let mut text = text(10, " \n");
    let mut image = image(11, None);
    text.content = SlideContent::Text {
        header: blank(),
        body: " \n".to_owned(),
        footer: blank(),
    };
    image.content = SlideContent::Image {
        image: None,
        header: blank(),
        caption: blank(),
        description: blank(),
    };
    let mut entry = entry();
    entry.edit(content(vec![text, image]), revision(3)).unwrap();

    let kept: Vec<_> = entry.content().slides.iter().map(|s| &s.content).collect();
    assert_eq!(
        kept,
        [
            &SlideContent::Text {
                header: None,
                body: " \n".to_owned(),
                footer: None,
            },
            &SlideContent::Image {
                image: None,
                header: None,
                caption: None,
                description: None,
            },
        ]
    );
}

#[test]
fn a_slide_applies_its_own_time_or_the_entrys() {
    let entry = entry();
    let content = entry.content();
    assert_eq!(content.auto_play_for(&content.slides[0]), 8);
    assert_eq!(content.auto_play_for(&content.slides[1]), 20);
}

#[test]
fn a_blank_name_and_invalid_content_make_no_entry() {
    assert_eq!(
        GeneralPresentation::new(entry_id(1), " ", content(Vec::new()), revision(2)),
        Err(ReusableContentError::BlankName)
    );
    for (content, refusal) in refused_content() {
        assert_eq!(
            GeneralPresentation::new(entry_id(1), "Notices", content.clone(), revision(2)),
            Err(refusal.clone())
        );
        assert_eq!(
            GeneralPresentation::hydrate(
                entry_id(1),
                "Notices",
                content,
                revision(2),
                ArchiveState::Archived(noon())
            ),
            Err(refusal)
        );
    }
}

#[test]
fn a_refused_edit_or_rename_leaves_the_entry_as_it_was() {
    let before = entry();
    let mut entry = before.clone();

    assert_eq!(
        entry.edit(content(Vec::new()), revision(2)),
        Err(ReusableContentError::RevisionUnchanged)
    );
    assert_eq!(
        entry.rename("Other", revision(2)),
        Err(ReusableContentError::RevisionUnchanged)
    );
    assert_eq!(
        entry.rename("", revision(3)),
        Err(ReusableContentError::BlankName)
    );
    for (content, refusal) in refused_content() {
        assert_eq!(entry.edit(content, revision(3)), Err(refusal));
    }
    assert_eq!(entry, before);
}

#[test]
fn edit_and_rename_each_save_a_new_revision() {
    let mut entry = entry();
    let changed = content(vec![text(12, "")]);

    entry.edit(changed.clone(), revision(3)).unwrap();
    assert_eq!(entry.content(), &changed);
    assert_eq!(entry.revision(), revision(3));

    entry.rename("Donors", revision(4)).unwrap();
    assert_eq!(entry.name(), "Donors");
    assert_eq!(entry.revision(), revision(4));
}

#[test]
fn an_archived_entry_refuses_changes_until_it_is_restored() {
    let mut entry = entry();
    entry.archive(noon()).unwrap();
    let archived = entry.clone();
    assert_eq!(archived.archive_state(), ArchiveState::Archived(noon()));
    assert_eq!(archived.revision(), revision(2));

    assert_eq!(
        entry.edit(content(Vec::new()), revision(3)),
        Err(ReusableContentError::Archived)
    );
    assert_eq!(
        entry.rename("Other", revision(3)),
        Err(ReusableContentError::Archived)
    );
    assert_eq!(
        entry.archive(noon()),
        Err(ReusableContentError::AlreadyArchived)
    );
    assert_eq!(entry, archived);

    entry.restore().unwrap();
    assert_eq!(entry, self::entry());
    assert_eq!(entry.restore(), Err(ReusableContentError::NotArchived));
}

#[test]
fn duplicating_gives_the_entry_and_its_slides_new_identities() {
    let mut source = entry();
    source.archive(noon()).unwrap();
    let before = source.clone();

    let new = [slide_id(20), slide_id(21)];
    let copy = source
        .duplicate(entry_id(3), revision(4), "Copy", &new)
        .unwrap();

    assert_eq!(copy.id(), entry_id(3));
    assert_eq!(copy.name(), "Copy");
    assert_eq!(copy.revision(), revision(4));
    assert_eq!(copy.archive_state(), ArchiveState::Active);
    let mut expected = source.content().clone();
    expected.slides[0].id = slide_id(20);
    expected.slides[1].id = slide_id(21);
    assert_eq!(copy.content(), &expected);
    assert_eq!(source, before);
}

#[test]
fn a_duplicate_needs_its_own_identities_revision_and_name() {
    let source = entry();
    let new = [slide_id(20), slide_id(21)];
    let copy = |id, rev, name, slides: &[PresentationSlideId]| {
        source.duplicate(id, rev, name, slides).unwrap_err()
    };

    assert_eq!(
        copy(entry_id(1), revision(4), "Copy", &new),
        ReusableContentError::DuplicateIdentity
    );
    assert_eq!(
        copy(entry_id(3), revision(2), "Copy", &new),
        ReusableContentError::DuplicateRevision
    );
    assert_eq!(
        copy(entry_id(3), revision(4), "", &new),
        ReusableContentError::BlankName
    );
    assert_eq!(
        copy(entry_id(3), revision(4), "Copy", &[]),
        ReusableContentError::IdentityCount {
            expected: 2,
            given: 0
        }
    );
    let repeated = [slide_id(20), slide_id(20)];
    assert_eq!(
        copy(entry_id(3), revision(4), "Copy", &repeated),
        ReusableContentError::DuplicateSlide(slide_id(20))
    );
    let taken = [slide_id(11), slide_id(21)];
    assert_eq!(
        copy(entry_id(3), revision(4), "Copy", &taken),
        ReusableContentError::DuplicateSlide(slide_id(11))
    );
}

#[test]
fn only_an_archived_and_unreferenced_entry_may_be_permanently_deleted() {
    let mut entry = entry();
    assert_eq!(
        entry.check_delete(&[]),
        Err(ReusableContentError::NotArchived)
    );
    entry.archive(noon()).unwrap();
    assert_eq!(entry.check_delete(&[]), Ok(()));
    let kinds = vec![ReferenceKind::MassTemplate];
    assert_eq!(
        entry.check_delete(&kinds),
        Err(ReusableContentError::Referenced(kinds.clone()))
    );
}

#[test]
fn findings_name_what_is_missing_in_slide_order() {
    let mut entry = entry();
    assert_eq!(entry.findings(), Vec::new());

    entry.edit(content(Vec::new()), revision(3)).unwrap();
    assert_eq!(entry.findings(), vec![PresentationFinding::NoSlide]);

    let slides = vec![image(12, None), text(10, "Read"), text(11, " \n")];
    entry.edit(content(slides), revision(4)).unwrap();
    assert_eq!(
        entry.findings(),
        vec![
            PresentationFinding::NoImage(slide_id(12)),
            PresentationFinding::BlankBody(slide_id(11)),
        ]
    );
}
