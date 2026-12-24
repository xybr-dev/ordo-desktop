use super::{entity, noon, revision};
use crate::identity::{ExchangeId, ResponseEntryId};
use crate::projected_header::HeaderChoice;
use crate::reusable_content::{
    Exchange, LiturgicalRole, Prompt, PromptSpeaker, ReferenceKind, Response, ResponseContent,
    ResponseEntry, ResponseFinding, ResponseSpeaker, ReusableContentError,
};
use crate::song_library::ArchiveState;

fn entry_id(n: u8) -> ResponseEntryId {
    ResponseEntryId::from_entity(entity(n))
}

fn exchange_id(n: u8) -> ExchangeId {
    ExchangeId::from_entity(entity(n))
}

fn exchange(n: u8, response: &str) -> Exchange {
    Exchange {
        id: exchange_id(n),
        prompt: Some(Prompt {
            speaker: PromptSpeaker::default(),
            text: "The Lord be with you.".to_owned(),
        }),
        response: Response {
            speaker: ResponseSpeaker::default(),
            text: response.to_owned(),
        },
    }
}

fn content(exchanges: Vec<Exchange>) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Inherit,
        exchanges,
    }
}

fn entry() -> ResponseEntry {
    let content = content(vec![
        exchange(10, "And with your spirit."),
        exchange(11, "Amen."),
    ]);
    ResponseEntry::new(entry_id(1), "Greeting", content, revision(2)).unwrap()
}

/// Every content an entry refuses, with its refusal.
fn refused_content() -> Vec<(ResponseContent, ReusableContentError)> {
    let unlisted = ResponseContent {
        language: "Ilonggo".to_owned(),
        ..content(Vec::new())
    };
    let blank_header = ResponseContent {
        header: HeaderChoice::Own(" \n".to_owned()),
        ..content(Vec::new())
    };
    let mut blank_prompt = exchange(10, "Amen.");
    blank_prompt.prompt = Some(Prompt {
        speaker: PromptSpeaker::Deacon,
        text: "  ".to_owned(),
    });
    vec![
        (
            unlisted,
            ReusableContentError::UnlistedLanguage("Ilonggo".to_owned()),
        ),
        (blank_header, ReusableContentError::BlankHeader),
        (
            content(vec![blank_prompt]),
            ReusableContentError::BlankPrompt(exchange_id(10)),
        ),
        (
            content(vec![exchange(10, "a"), exchange(10, "b")]),
            ReusableContentError::DuplicateExchange(exchange_id(10)),
        ),
    ]
}

#[test]
fn a_new_entry_is_active_and_keeps_a_trimmed_name_and_text_as_typed() {
    let mut typed = content(vec![exchange(10, "  AMEN.\n\namen  ")]);
    typed.language = "cebuano".to_owned();
    typed.header = HeaderChoice::Own(" Tubag: ".to_owned());
    let entry = ResponseEntry::new(entry_id(1), "  Amen  ", typed, revision(2)).unwrap();

    assert_eq!(entry.id(), entry_id(1));
    assert_eq!(entry.name(), "Amen");
    assert_eq!(entry.revision(), revision(2));
    assert_eq!(entry.archive_state(), ArchiveState::Active);
    assert_eq!(entry.content().language, "Cebuano");
    assert_eq!(
        entry.content().header,
        HeaderChoice::Own(" Tubag: ".to_owned())
    );
    assert_eq!(
        entry.content().exchanges[0].response.text,
        "  AMEN.\n\namen  "
    );
}

#[test]
fn speakers_default_to_priest_and_all_and_lists_are_in_display_order() {
    assert_eq!(PromptSpeaker::default(), PromptSpeaker::Priest);
    assert_eq!(ResponseSpeaker::default(), ResponseSpeaker::All);
    assert_eq!(PromptSpeaker::ALL[0], PromptSpeaker::Priest);
    assert_eq!(PromptSpeaker::ALL[4], PromptSpeaker::Commentator);
    assert_eq!(ResponseSpeaker::ALL[0], ResponseSpeaker::All);
    assert_eq!(LiturgicalRole::ALL[0], LiturgicalRole::Greeting);
    assert_eq!(LiturgicalRole::ALL[6], LiturgicalRole::Other);
}

#[test]
fn a_blank_name_and_invalid_content_make_no_entry() {
    assert_eq!(
        ResponseEntry::new(entry_id(1), " \t", content(Vec::new()), revision(2)),
        Err(ReusableContentError::BlankName)
    );
    for (content, refusal) in refused_content() {
        assert_eq!(
            ResponseEntry::new(entry_id(1), "Amen", content.clone(), revision(2)),
            Err(refusal.clone())
        );
        assert_eq!(
            ResponseEntry::hydrate(
                entry_id(1),
                "Amen",
                content,
                revision(2),
                ArchiveState::Archived(noon())
            ),
            Err(refusal)
        );
    }
}

#[test]
fn a_stored_entry_is_rebuilt_with_its_archive_state() {
    let stored = ResponseEntry::hydrate(
        entry_id(1),
        "Greeting",
        entry().content().clone(),
        revision(2),
        ArchiveState::Archived(noon()),
    )
    .unwrap();
    assert_eq!(stored.archive_state(), ArchiveState::Archived(noon()));
}

#[test]
fn edit_and_rename_each_save_a_new_revision() {
    let mut entry = entry();
    let mut changed = content(Vec::new());
    changed.role = LiturgicalRole::Dismissal;
    changed.header = HeaderChoice::Hide;

    entry.edit(changed.clone(), revision(3)).unwrap();
    assert_eq!(entry.content(), &changed);
    assert_eq!(entry.revision(), revision(3));

    entry.rename("  Sending forth ", revision(4)).unwrap();
    assert_eq!(entry.name(), "Sending forth");
    assert_eq!(entry.revision(), revision(4));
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
        entry.rename("  ", revision(3)),
        Err(ReusableContentError::BlankName)
    );
    for (content, refusal) in refused_content() {
        assert_eq!(entry.edit(content, revision(3)), Err(refusal));
    }
    assert_eq!(entry, before);
}

#[test]
fn an_archived_entry_refuses_changes_until_it_is_restored() {
    let mut entry = entry();
    entry.archive(noon()).unwrap();
    assert_eq!(entry.archive_state(), ArchiveState::Archived(noon()));
    assert_eq!(entry.revision(), revision(2));

    let archived = entry.clone();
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
    entry.rename("Other", revision(3)).unwrap();
}

#[test]
fn duplicating_an_archived_entry_makes_an_independent_active_copy() {
    let mut source = entry();
    source.archive(noon()).unwrap();
    let before = source.clone();

    let copy = source
        .duplicate(
            entry_id(3),
            revision(4),
            " Copy ",
            &[exchange_id(20), exchange_id(21)],
        )
        .unwrap();

    assert_eq!(copy.id(), entry_id(3));
    assert_eq!(copy.name(), "Copy");
    assert_eq!(copy.revision(), revision(4));
    assert_eq!(copy.archive_state(), ArchiveState::Active);
    let mut expected = source.content().clone();
    expected.exchanges[0].id = exchange_id(20);
    expected.exchanges[1].id = exchange_id(21);
    assert_eq!(copy.content(), &expected);
    assert_eq!(source, before);
}

#[test]
fn a_duplicate_needs_its_own_identities_revision_and_name() {
    let source = entry();
    let new = [exchange_id(20), exchange_id(21)];
    let copy = |id, rev, name, exchanges: &[ExchangeId]| {
        source.duplicate(id, rev, name, exchanges).unwrap_err()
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
        copy(entry_id(3), revision(4), " ", &new),
        ReusableContentError::BlankName
    );
    let too_many = [exchange_id(20), exchange_id(21), exchange_id(22)];
    for given in [&new[..1], &too_many[..]] {
        assert_eq!(
            copy(entry_id(3), revision(4), "Copy", given),
            ReusableContentError::IdentityCount {
                expected: 2,
                given: given.len()
            }
        );
    }
    let repeated = [exchange_id(20), exchange_id(20)];
    assert_eq!(
        copy(entry_id(3), revision(4), "Copy", &repeated),
        ReusableContentError::DuplicateExchange(exchange_id(20))
    );
    let taken = [exchange_id(20), exchange_id(10)];
    assert_eq!(
        copy(entry_id(3), revision(4), "Copy", &taken),
        ReusableContentError::DuplicateExchange(exchange_id(10))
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
    assert_eq!(
        entry.check_delete(&[
            ReferenceKind::PresentationSnapshot,
            ReferenceKind::MassPlan,
            ReferenceKind::PresentationSnapshot,
            ReferenceKind::MassTemplate,
        ]),
        Err(ReusableContentError::Referenced(vec![
            ReferenceKind::MassPlan,
            ReferenceKind::MassTemplate,
            ReferenceKind::PresentationSnapshot,
        ]))
    );
}

#[test]
fn findings_name_what_is_missing_in_exchange_order() {
    let mut entry = entry();
    assert_eq!(entry.findings(), Vec::new());

    entry.edit(content(Vec::new()), revision(3)).unwrap();
    assert_eq!(entry.findings(), vec![ResponseFinding::NoExchange]);

    let exchanges = vec![exchange(12, " "), exchange(10, "Amen."), exchange(11, "")];
    entry.edit(content(exchanges), revision(4)).unwrap();
    assert_eq!(
        entry.findings(),
        vec![
            ResponseFinding::BlankResponse(exchange_id(12)),
            ResponseFinding::BlankResponse(exchange_id(11)),
        ]
    );
}

#[test]
fn refusals_name_the_repeated_identity_and_the_referring_records() {
    let repeated = ReusableContentError::DuplicateExchange(exchange_id(10)).to_string();
    assert!(repeated.contains(&entity(10).to_string()), "{repeated}");
    let kinds = vec![ReferenceKind::MassPlan, ReferenceKind::MassTemplate];
    assert_eq!(
        ReusableContentError::Referenced(kinds).to_string(),
        "the entry is still referred to by Mass plans, Mass templates"
    );
}
