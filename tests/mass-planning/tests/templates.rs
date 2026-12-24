//! T3.4 acceptance tests for Mass sections and Mass templates.
//!
//! Every test goes through the public Interface only.

use domain::identity::{
    ArrangementId, EntityId, GeneralPresentationId, MassItemId, MassSectionId, MassTemplateId,
    ResponseEntryId, RevisionId,
};
use domain::mass_planning::{
    CelebrationContext, ConditionalRule, CopiedItem, CopiedStructure, EmptyRule, HydrateReserved,
    HydrateTemplate, HydrationError, Inclusion, InstantiateError, LiturgicalDay, MassTemplate,
    MassTemplateDraft, MassTemplateError, MassTemplates, Outcome, Override, RankReason,
    ReadingExchanges, ReadingRole, Reason, Requirement, RuleMode, Season, TemplateDetails,
    TemplateField, TemplateItem, TemplateItemError, TemplateItemKind,
};
use domain::mass_sections::{
    MassSections, SectionDraft, SectionError, SectionPlacement, default_sections,
};

fn entity(n: u8) -> EntityId {
    EntityId::from_random_bytes([n; 16])
}

fn template_id(n: u8) -> MassTemplateId {
    MassTemplateId::from_entity(entity(n))
}

fn section_id(n: u8) -> MassSectionId {
    MassSectionId::from_entity(entity(n))
}

fn item_id(n: u8) -> MassItemId {
    MassItemId::from_entity(entity(n))
}

fn revision(n: u8) -> RevisionId {
    RevisionId::from_entity(entity(n))
}

fn source(start: u8) -> impl FnMut() -> EntityId {
    let mut next = start;
    move || {
        next += 1;
        entity(next)
    }
}

/// The identity number of section `position` (from 1) of template `n`'s
/// scaffold; identities are unique across a library.
fn section_of(n: u8, position: u8) -> u8 {
    (n - 1) * 6 + position
}

fn scaffold_of(n: u8) -> MassSections<TemplateItem> {
    default_sections([1, 2, 3, 4, 5, 6].map(|position| section_id(section_of(n, position))))
        .expect("scaffold")
}

fn scaffold() -> MassSections<TemplateItem> {
    scaffold_of(1)
}

fn item(n: u8, title: &str, requirement: Requirement, kind: TemplateItemKind) -> TemplateItem {
    TemplateItem::new(item_id(n), title, requirement, kind).expect("item")
}

fn hold(n: u8) -> TemplateItem {
    item(n, "Silence", Requirement::Always, TemplateItemKind::Hold)
}

fn song_slot(n: u8, title: &str, requirement: Requirement) -> TemplateItem {
    let kind = TemplateItemKind::SongSlot {
        moment: title.to_owned(),
    };
    item(n, title, requirement, kind)
}

fn rule(mode: RuleMode, days: &[LiturgicalDay], seasons: &[Season]) -> ConditionalRule {
    ConditionalRule::new(mode, days.iter().copied(), seasons.iter().copied()).expect("rule")
}

fn context(day: Option<LiturgicalDay>, season: Option<Season>) -> CelebrationContext {
    CelebrationContext { day, season }
}

fn labels<I: domain::mass_sections::MassItem>(sections: &MassSections<I>) -> Vec<&str> {
    sections.sections().iter().map(|s| s.label()).collect()
}

fn two_sections() -> MassSections<TemplateItem> {
    MassSections::new(vec![
        SectionDraft::new(section_id(1), "One"),
        SectionDraft::new(section_id(2), "Two"),
    ])
    .expect("sections")
}

fn item_ids(sections: &MassSections<TemplateItem>, section: u8) -> Vec<MassItemId> {
    sections
        .section(section_id(section))
        .expect("section")
        .items()
        .iter()
        .map(TemplateItem::id)
        .collect()
}

fn draft(name: &str, language: &str) -> MassTemplateDraft {
    MassTemplateDraft::new(name, language, scaffold())
}

fn applicable(days: &[LiturgicalDay], seasons: &[Season]) -> TemplateDetails {
    TemplateDetails {
        days: days.iter().copied().collect(),
        seasons: seasons.iter().copied().collect(),
        ..TemplateDetails::default()
    }
}

fn create(
    library: &mut MassTemplates,
    n: u8,
    name: &str,
    language: &str,
    details: TemplateDetails,
) {
    let mut draft = draft(name, language);
    draft.details = details;
    draft.sections = scaffold_of(n);
    library
        .create(template_id(n), revision(n), draft)
        .expect("template");
}

#[test]
fn the_default_scaffold_has_six_labelled_sections_with_the_callers_identities() {
    let sections = scaffold();
    assert_eq!(
        labels(&sections),
        [
            "Before Mass",
            "Introductory Rites",
            "Liturgy of the Word",
            "Liturgy of the Eucharist",
            "Concluding Rites",
            "After Mass",
        ]
    );
    let ids: Vec<_> = sections.sections().iter().map(|s| s.id()).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6].map(section_id));
    assert_eq!(
        default_sections::<TemplateItem>([1, 1, 3, 4, 5, 6].map(section_id)),
        Err(SectionError::DuplicateSection(section_id(1)))
    );
}

#[test]
fn a_structure_needs_at_least_one_section_and_distinct_nonblank_labels() {
    let build = MassSections::<TemplateItem>::new;
    assert_eq!(build(vec![]), Err(SectionError::NoSections));
    assert_eq!(
        build(vec![SectionDraft::new(section_id(1), "  ")]),
        Err(SectionError::BlankLabel)
    );
    assert_eq!(
        build(vec![
            SectionDraft::new(section_id(1), "Gloria"),
            SectionDraft::new(section_id(2), "  GLORIA "),
        ]),
        Err(SectionError::DuplicateLabel)
    );
    assert_eq!(
        build(vec![
            SectionDraft::new(section_id(1), "One"),
            SectionDraft::new(section_id(1), "Two"),
        ]),
        Err(SectionError::DuplicateSection(section_id(1)))
    );
}

#[test]
fn sections_are_added_above_or_below_renamed_and_moved() {
    let mut sections = two_sections();
    sections
        .add_section(
            SectionPlacement::Above(section_id(1)),
            section_id(3),
            "Zero",
        )
        .expect("above");
    sections
        .add_section(
            SectionPlacement::Below(section_id(1)),
            section_id(4),
            "Half",
        )
        .expect("below");
    assert_eq!(labels(&sections), ["Zero", "One", "Half", "Two"]);

    sections
        .rename_section(section_id(1), "ONE")
        .expect("case only");
    sections.move_section(section_id(2), 0).expect("move");
    assert_eq!(labels(&sections), ["Two", "Zero", "ONE", "Half"]);

    let before = sections.clone();
    assert_eq!(
        sections.rename_section(section_id(1), "two "),
        Err(SectionError::DuplicateLabel)
    );
    assert_eq!(
        sections.rename_section(section_id(1), " "),
        Err(SectionError::BlankLabel)
    );
    assert_eq!(
        sections.add_section(SectionPlacement::Below(section_id(9)), section_id(5), "New"),
        Err(SectionError::UnknownSection(section_id(9)))
    );
    assert_eq!(
        sections.add_section(SectionPlacement::Below(section_id(1)), section_id(2), "New"),
        Err(SectionError::DuplicateSection(section_id(2)))
    );
    assert_eq!(
        sections.move_section(section_id(1), 4),
        Err(SectionError::PositionOutOfRange(4))
    );
    assert_eq!(sections, before);
}

#[test]
fn a_section_with_items_and_the_last_section_cannot_be_removed() {
    let mut sections = two_sections();
    sections.add_item(section_id(1), 0, hold(10)).expect("item");
    assert_eq!(
        sections.remove_section(section_id(1)),
        Err(SectionError::SectionNotEmpty(section_id(1)))
    );
    sections.remove_section(section_id(2)).expect("empty");
    sections.remove_item(item_id(10)).expect("item");
    assert_eq!(
        sections.remove_section(section_id(1)),
        Err(SectionError::LastSection)
    );
}

#[test]
fn every_item_stays_in_exactly_one_section_through_add_edit_move_and_remove() {
    let mut sections = two_sections();
    sections.add_item(section_id(1), 0, hold(10)).expect("add");
    sections.add_item(section_id(1), 0, hold(11)).expect("add");
    assert_eq!(item_ids(&sections, 1), [item_id(11), item_id(10)]);
    assert_eq!(
        sections.add_item(section_id(2), 0, hold(10)),
        Err(SectionError::DuplicateItem(item_id(10)))
    );
    assert_eq!(
        sections.add_item(section_id(2), 1, hold(12)),
        Err(SectionError::PositionOutOfRange(1))
    );

    sections
        .move_item(item_id(11), section_id(1), 1)
        .expect("within");
    assert_eq!(item_ids(&sections, 1), [item_id(10), item_id(11)]);
    sections
        .move_item(item_id(10), section_id(2), 0)
        .expect("across");
    assert_eq!(item_ids(&sections, 1), [item_id(11)]);
    assert_eq!(item_ids(&sections, 2), [item_id(10)]);
    let before = sections.clone();
    assert_eq!(
        sections.move_item(item_id(10), section_id(1), 2),
        Err(SectionError::PositionOutOfRange(2))
    );
    assert_eq!(sections, before);

    let renamed = item(10, "Pause", Requirement::Always, TemplateItemKind::Hold);
    sections.replace_item(renamed.clone()).expect("edit");
    assert_eq!(sections.item(item_id(10)), Some(&renamed));
    assert_eq!(
        sections.replace_item(hold(12)),
        Err(SectionError::UnknownItem(item_id(12)))
    );
    sections.remove_item(item_id(10)).expect("remove");
    assert_eq!(sections.item(item_id(10)), None);
}

#[test]
fn each_item_kind_accepts_only_its_own_requirements() {
    let conditional = Requirement::Conditional(rule(RuleMode::OmitOn, &[], &[Season::Lent]));
    let chooseable = [
        TemplateItemKind::SongSlot {
            moment: "Entrance".to_owned(),
        },
        TemplateItemKind::ReadingSlot {
            role: ReadingRole::Gospel,
            exchanges: ReadingExchanges::default(),
        },
        TemplateItemKind::Song {
            arrangement: ArrangementId::from_entity(entity(40)),
        },
        TemplateItemKind::GeneralPresentation {
            entry: GeneralPresentationId::from_entity(entity(41)),
        },
    ];
    let fixed = [
        TemplateItemKind::ResponsePrayer {
            entry: ResponseEntryId::from_entity(entity(42)),
        },
        TemplateItemKind::Hold,
    ];
    let attempt = |requirement: &Requirement, kind: &TemplateItemKind| {
        TemplateItem::new(item_id(1), "Item", requirement.clone(), kind.clone()).map(|_| ())
    };
    let refused = Err(TemplateItemError::RequirementNotAllowed);
    for kind in &chooseable {
        assert_eq!(attempt(&Requirement::Required, kind), Ok(()));
        assert_eq!(attempt(&Requirement::Optional, kind), Ok(()));
        assert_eq!(attempt(&conditional, kind), Ok(()));
        assert_eq!(attempt(&Requirement::Always, kind), refused);
    }
    for kind in &fixed {
        assert_eq!(attempt(&Requirement::Always, kind), Ok(()));
        assert_eq!(attempt(&conditional, kind), Ok(()));
        assert_eq!(attempt(&Requirement::Required, kind), refused);
        assert_eq!(attempt(&Requirement::Optional, kind), refused);
    }
}

#[test]
fn an_item_needs_a_title_and_a_song_slot_needs_a_moment() {
    assert_eq!(
        TemplateItem::new(item_id(1), " ", Requirement::Always, TemplateItemKind::Hold),
        Err(TemplateItemError::BlankTitle)
    );
    let kind = TemplateItemKind::SongSlot {
        moment: " ".to_owned(),
    };
    assert_eq!(
        TemplateItem::new(item_id(1), "Song", Requirement::Required, kind),
        Err(TemplateItemError::BlankMoment)
    );
}

#[test]
fn an_empty_conditional_rule_is_refused() {
    assert_eq!(
        ConditionalRule::new(RuleMode::OmitOn, [], []),
        Err(EmptyRule)
    );
}

#[test]
fn a_rule_includes_or_omits_on_its_days_and_seasons_and_says_why() {
    use LiturgicalDay::{Sunday, Weekday};
    let omit = rule(RuleMode::OmitOn, &[], &[Season::Lent]);
    let lent = omit.evaluate(context(None, Some(Season::Lent)));
    assert_eq!(lent.outcome, Outcome::Omitted);
    assert_eq!(
        lent.reason,
        Reason::Matched {
            day: None,
            season: Some(Season::Lent)
        }
    );
    let easter = omit.evaluate(context(None, Some(Season::Easter)));
    assert_eq!(
        (easter.outcome, easter.reason),
        (Outcome::Included, Reason::NotMatched)
    );

    let include = rule(RuleMode::IncludeOnlyOn, &[Sunday], &[]);
    assert_eq!(
        include.evaluate(context(Some(Sunday), None)).outcome,
        Outcome::Included
    );
    assert_eq!(
        include.evaluate(context(Some(Weekday), None)).outcome,
        Outcome::Omitted
    );
}

#[test]
fn the_gloria_is_omitted_on_weekdays_and_through_advent_and_lent() {
    use LiturgicalDay::{Sunday, Weekday};
    let gloria = rule(
        RuleMode::OmitOn,
        &[Weekday],
        &[Season::Advent, Season::Lent],
    );
    let result = |day, season| gloria.evaluate(context(Some(day), Some(season)));
    for (day, season, reason) in [
        (Sunday, Season::Lent, (None, Some(Season::Lent))),
        (Weekday, Season::Easter, (Some(Weekday), None)),
        (
            Weekday,
            Season::Advent,
            (Some(Weekday), Some(Season::Advent)),
        ),
    ] {
        let judged = result(day, season);
        assert_eq!(judged.outcome, Outcome::Omitted, "{day:?} {season:?}");
        let (day, season) = reason;
        assert_eq!(judged.reason, Reason::Matched { day, season });
    }
    let easter = result(Sunday, Season::Easter);
    assert_eq!(easter.outcome, Outcome::Included);
    assert_eq!(easter.reason, Reason::NotMatched);
}

#[test]
fn a_missing_value_is_unresolved_unless_the_known_value_already_decides() {
    use LiturgicalDay::{Sunday, Weekday};
    let both = rule(RuleMode::OmitOn, &[Weekday], &[Season::Advent]);
    let unknown = both.evaluate(context(Some(Sunday), None));
    assert_eq!(unknown.outcome, Outcome::Unresolved);
    assert_eq!(
        unknown.reason,
        Reason::Missing {
            day: false,
            season: true
        }
    );
    assert_eq!(
        both.evaluate(context(None, None)).reason,
        Reason::Missing {
            day: true,
            season: true
        }
    );
    assert_eq!(
        both.evaluate(context(Some(Weekday), None)).outcome,
        Outcome::Omitted
    );
    assert_eq!(
        both.evaluate(context(None, Some(Season::Advent))).outcome,
        Outcome::Omitted
    );
}

#[test]
fn an_include_only_rule_is_unresolved_when_what_it_needs_is_missing() {
    use LiturgicalDay::{Sunday, Weekday};
    let day_rule = rule(RuleMode::IncludeOnlyOn, &[Sunday], &[]);
    let season_rule = rule(RuleMode::IncludeOnlyOn, &[], &[Season::Advent]);
    let both = rule(RuleMode::IncludeOnlyOn, &[Sunday], &[Season::Advent]);
    for (rule, celebration, day, season) in [
        (&day_rule, context(None, Some(Season::Advent)), true, false),
        (&season_rule, context(Some(Sunday), None), false, true),
        (&both, context(Some(Weekday), None), false, true),
        (&both, context(None, Some(Season::Lent)), true, false),
    ] {
        let judged = rule.evaluate(celebration);
        assert_eq!(judged.outcome, Outcome::Unresolved, "{celebration:?}");
        assert_eq!(judged.reason, Reason::Missing { day, season });
    }
}

#[test]
fn an_override_is_kept_beside_the_automatic_result() {
    let automatic =
        rule(RuleMode::OmitOn, &[], &[Season::Lent]).evaluate(context(None, Some(Season::Lent)));
    let mut inclusion = Inclusion::new(automatic);
    assert_eq!(inclusion.effective(), Outcome::Omitted);
    inclusion.set_override(Some(Override::Include));
    assert_eq!(inclusion.effective(), Outcome::Included);
    assert_eq!(inclusion.automatic(), automatic);
    assert_eq!(inclusion.operator(), Some(Override::Include));
    inclusion.set_override(Some(Override::Omit));
    assert_eq!(inclusion.effective(), Outcome::Omitted);
    inclusion.set_override(None);
    assert_eq!(inclusion.effective(), automatic.outcome);
}

fn single(library: &mut MassTemplates, sections: MassSections<TemplateItem>) -> &MassTemplate {
    let mut draft = draft("Sunday", "cebuano");
    draft.sections = sections;
    library
        .create(template_id(1), revision(1), draft)
        .expect("template")
}

#[test]
fn a_copy_has_new_identities_headers_links_and_provenance_and_keeps_omitted_items() {
    let mut library = MassTemplates::new();
    let mut sections = scaffold();
    let arrangement = ArrangementId::from_entity(entity(40));
    let song = item(
        10,
        "Gloria",
        Requirement::Conditional(rule(RuleMode::OmitOn, &[], &[Season::Lent])),
        TemplateItemKind::Song { arrangement },
    );
    sections
        .add_item(section_id(2), 0, song.clone())
        .expect("item");
    let mut draft = draft("Sunday", "cebuano");
    draft.sections = sections;
    draft.details.response_header = Some("Tubag".to_owned());
    draft.details.psalm_header = Some("Salmo".to_owned());
    let template = library
        .create(template_id(1), revision(1), draft)
        .expect("template");

    let copy = template
        .instantiate(context(None, Some(Season::Lent)), source(100))
        .expect("copy");

    assert_eq!(copy.template, template_id(1));
    assert_eq!(copy.revision, revision(1));
    assert_eq!(copy.response_header.as_deref(), Some("Tubag"));
    assert_eq!(copy.psalm_header.as_deref(), Some("Salmo"));
    assert_eq!(labels(&copy.sections), labels(template.sections()));
    for (copied, original) in copy
        .sections
        .sections()
        .iter()
        .zip(template.sections().sections())
    {
        assert_ne!(copied.id(), original.id());
    }
    let items = copy.sections.sections()[1].items();
    assert_eq!(items.len(), 1);
    assert_ne!(items[0].id(), song.id());
    assert_eq!(items[0].item().title(), "Gloria");
    assert_eq!(items[0].item().requirement(), song.requirement());
    assert_eq!(items[0].item().kind(), song.kind());
    assert_eq!(items[0].inclusion.effective(), Outcome::Omitted);
}

#[test]
fn a_stored_copy_can_be_rebuilt_from_its_public_parts() {
    let mut library = MassTemplates::new();
    let mut sections = scaffold();
    let omit = rule(RuleMode::OmitOn, &[], &[Season::Lent]);
    let gloria = song_slot(10, "Gloria", Requirement::Conditional(omit));
    sections.add_item(section_id(2), 0, gloria).expect("item");
    sections.add_item(section_id(2), 1, hold(11)).expect("item");
    let template = single(&mut library, sections);
    let mut copy = template
        .instantiate(context(None, Some(Season::Lent)), source(100))
        .expect("copy");
    let first = &copy.sections.sections()[1].items()[0];
    let mut overridden = first.clone();
    overridden.inclusion.set_override(Some(Override::Include));
    copy.sections.replace_item(overridden).expect("override");

    let drafts = copy
        .sections
        .sections()
        .iter()
        .map(|section| SectionDraft::new(section.id(), section.label()))
        .collect();
    let mut rebuilt_sections = MassSections::<CopiedItem>::new(drafts).expect("sections");
    for section in copy.sections.sections() {
        for (index, copied) in section.items().iter().enumerate() {
            let mut inclusion = Inclusion::new(copied.inclusion.automatic());
            inclusion.set_override(copied.inclusion.operator());
            let item = CopiedItem::new(copied.item().clone(), inclusion);
            rebuilt_sections
                .add_item(section.id(), index, item)
                .expect("add");
        }
    }
    let rebuilt = CopiedStructure {
        template: copy.template,
        revision: copy.revision,
        response_header: copy.response_header.clone(),
        psalm_header: copy.psalm_header.clone(),
        sections: rebuilt_sections,
    };

    assert_eq!(rebuilt, copy);
}

#[test]
fn a_copy_refuses_a_source_that_repeats_an_identity() {
    let mut library = MassTemplates::new();
    let template = single(&mut library, scaffold());
    assert_eq!(
        template.instantiate(context(None, None), || entity(100)),
        Err(InstantiateError::DuplicateIdentity(entity(100)))
    );
    assert_eq!(
        template.instantiate(context(None, None), || entity(1)),
        Err(InstantiateError::DuplicateIdentity(entity(1)))
    );
}

#[test]
fn a_template_keeps_one_listed_language_and_refuses_blank_text() {
    let mut library = MassTemplates::new();
    let refuse = |library: &mut MassTemplates, draft| {
        library
            .create(template_id(1), revision(1), draft)
            .map(|_| ())
            .expect_err("refused")
    };
    assert_eq!(
        refuse(&mut library, draft(" ", "English")),
        MassTemplateError::BlankName
    );
    assert_eq!(
        refuse(&mut library, draft("A", "Klingon")),
        MassTemplateError::UnlistedLanguage("Klingon".to_owned())
    );
    for field in [
        TemplateField::Purpose,
        TemplateField::ResponseHeader,
        TemplateField::PsalmHeader,
    ] {
        let mut bad = draft("A", "English");
        let blank = Some(" ".to_owned());
        match field {
            TemplateField::Purpose => bad.details.purpose = blank,
            TemplateField::ResponseHeader => bad.details.response_header = blank,
            TemplateField::PsalmHeader => bad.details.psalm_header = blank,
        }
        assert_eq!(
            refuse(&mut library, bad),
            MassTemplateError::BlankField(field)
        );
    }
    assert_eq!(library.templates().count(), 0);

    create(&mut library, 1, "A", "cebuano", TemplateDetails::default());
    let template = library.template(template_id(1)).expect("template");
    assert_eq!(template.language(), "Cebuano");
    assert_eq!(
        refuse(&mut library, draft("B", "English")),
        MassTemplateError::DuplicateTemplate(template_id(1))
    );
}

#[test]
fn template_names_are_unique_ignoring_case_and_spacing() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday Mass",
        "English",
        TemplateDetails::default(),
    );
    create(
        &mut library,
        2,
        "Lent",
        "Cebuano",
        TemplateDetails::default(),
    );
    assert_eq!(
        library
            .create(
                template_id(3),
                revision(3),
                draft(" sunday   MASS ", "Latin")
            )
            .map(|_| ()),
        Err(MassTemplateError::DuplicateName)
    );
    assert_eq!(
        library.rename(template_id(2), revision(4), "SUNDAY MASS"),
        Err(MassTemplateError::DuplicateName)
    );
    library
        .rename(template_id(1), revision(5), "SUNDAY MASS")
        .expect("its own name");
}

#[test]
fn edits_take_a_new_revision_and_are_all_or_nothing() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    let id = template_id(1);
    assert_eq!(
        library.rename(id, revision(1), "B"),
        Err(MassTemplateError::RevisionUnchanged)
    );
    let before = library.clone();
    let refused = library.edit_sections(id, revision(2), |sections| {
        sections.add_item(section_id(1), 0, hold(10))?;
        sections.remove_section(section_id(1))
    });
    assert_eq!(
        refused,
        Err(MassTemplateError::Section(SectionError::SectionNotEmpty(
            section_id(1)
        )))
    );
    assert_eq!(library, before);

    library
        .edit_details(id, revision(3), applicable(&[LiturgicalDay::Sunday], &[]))
        .expect("details");
    library
        .edit_sections(id, revision(4), |sections| {
            sections.add_item(section_id(1), 0, hold(10))
        })
        .expect("sections");
    let template = library.template(id).expect("template");
    assert_eq!(template.revision(), revision(4));
    assert!(template.details().days.contains(&LiturgicalDay::Sunday));
    assert!(template.sections().item(item_id(10)).is_some());
    assert_eq!(
        library.rename(template_id(9), revision(5), "B"),
        Err(MassTemplateError::UnknownTemplate(template_id(9)))
    );
}

fn fallbacks(library: &MassTemplates) -> Vec<MassTemplateId> {
    library
        .templates()
        .filter(|t| t.is_fallback())
        .map(MassTemplate::id)
        .collect()
}

#[test]
fn the_first_template_of_a_language_is_its_fallback_and_choosing_another_moves_it() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    create(&mut library, 2, "B", "English", TemplateDetails::default());
    create(&mut library, 3, "C", "Cebuano", TemplateDetails::default());
    assert_eq!(fallbacks(&library), [template_id(1), template_id(3)]);

    assert_eq!(
        library.choose_fallback(template_id(2)),
        Ok(Some(template_id(1)))
    );
    assert_eq!(fallbacks(&library), [template_id(2), template_id(3)]);
    assert_eq!(library.choose_fallback(template_id(2)), Ok(None));
}

#[test]
fn an_archived_template_loses_the_fallback_and_is_read_only_until_restored() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    let id = template_id(1);
    library.archive(id).expect("archive");
    assert!(library.template(id).expect("kept").is_archived());
    assert_eq!(fallbacks(&library), []);
    let archived = Err(MassTemplateError::Archived(id));
    assert_eq!(library.rename(id, revision(2), "B"), archived);
    assert_eq!(library.choose_fallback(id).map(|_| ()), archived);
    assert_eq!(
        library.archive(id),
        Err(MassTemplateError::AlreadyArchived(id))
    );

    create(&mut library, 2, "B", "English", TemplateDetails::default());
    assert_eq!(fallbacks(&library), []);
    library.restore(id).expect("restore");
    assert_eq!(fallbacks(&library), []);
    assert_eq!(library.restore(id), Err(MassTemplateError::NotArchived(id)));
}

fn ranked(
    library: &MassTemplates,
    day: LiturgicalDay,
    season: Option<Season>,
) -> Vec<MassTemplateId> {
    library
        .rank("English", context(Some(day), season))
        .entries
        .iter()
        .map(|entry| entry.template)
        .collect()
}

#[test]
fn ranking_puts_the_more_specific_applicable_templates_first_then_the_fallback_then_names() {
    use LiturgicalDay::{Sunday, Weekday};
    let mut library = MassTemplates::new();
    let none = TemplateDetails::default;
    create(&mut library, 1, "Plain", "English", none());
    create(&mut library, 2, "Zulu", "English", none());
    create(&mut library, 3, "alpha", "English", none());
    create(
        &mut library,
        4,
        "Sunday",
        "English",
        applicable(&[Sunday], &[]),
    );
    let lent = applicable(&[Sunday], &[Season::Lent]);
    create(&mut library, 5, "Lent Sunday", "English", lent);
    create(
        &mut library,
        6,
        "Weekday",
        "English",
        applicable(&[Weekday], &[]),
    );
    create(
        &mut library,
        7,
        "Cebuano",
        "Cebuano",
        applicable(&[Sunday], &[]),
    );
    create(
        &mut library,
        8,
        "Old",
        "English",
        applicable(&[Sunday], &[]),
    );
    library.archive(template_id(8)).expect("archive");

    let ranking = library.rank("english", context(Some(Sunday), Some(Season::Lent)));
    let order: Vec<_> = ranking.entries.iter().map(|e| e.template).collect();
    assert_eq!(order, [5, 4, 1, 3, 6, 2].map(template_id));
    let reasons: Vec<_> = ranking.entries.iter().map(|e| e.reason).collect();
    assert_eq!(
        reasons[..3],
        [
            RankReason::Applicable {
                day: Some(Sunday),
                season: Some(Season::Lent)
            },
            RankReason::Applicable {
                day: Some(Sunday),
                season: None
            },
            RankReason::Fallback,
        ]
    );
    assert_eq!(reasons[3], RankReason::SameLanguage);
    assert_eq!(ranking.preselected, Some(template_id(5)));
    // A missing season cannot satisfy a template that names one.
    assert_eq!(ranked(&library, Sunday, None)[0], template_id(4));
}

#[test]
fn an_applicable_template_that_names_fewer_values_ranks_higher() {
    use LiturgicalDay::{Solemnity, Sunday};
    let mut library = MassTemplates::new();
    let broad = applicable(&[Sunday, Solemnity], &[]);
    create(&mut library, 1, "Alpha", "English", broad);
    let narrow = applicable(&[Sunday], &[]);
    create(&mut library, 2, "Zulu", "English", narrow);
    assert_eq!(ranked(&library, Sunday, None), [2, 1].map(template_id));
}

#[test]
fn ranking_by_name_ignores_case_and_spacing() {
    let mut library = MassTemplates::new();
    let none = TemplateDetails::default;
    create(&mut library, 1, "Fallback", "English", none());
    create(&mut library, 2, " Zulu", "English", none());
    create(&mut library, 3, "alpha", "English", none());
    assert_eq!(
        ranked(&library, LiturgicalDay::Sunday, None),
        [1, 3, 2].map(template_id)
    );
}

#[test]
fn section_and_item_identities_are_unique_across_the_library() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    library
        .edit_sections(template_id(1), revision(11), |sections| {
            sections.add_item(section_id(1), 0, hold(10))
        })
        .expect("item");
    library.archive(template_id(1)).expect("archive");
    let section_taken = Err(MassTemplateError::Section(SectionError::DuplicateSection(
        section_id(1),
    )));
    let item_taken = Err(MassTemplateError::Section(SectionError::DuplicateItem(
        item_id(10),
    )));

    let before = library.clone();
    let create_with = |library: &mut MassTemplates, sections| {
        let mut draft = draft("B", "English");
        draft.sections = sections;
        library
            .create(template_id(2), revision(2), draft)
            .map(|_| ())
    };
    assert_eq!(create_with(&mut library, scaffold()), section_taken);
    let mut sections = scaffold_of(2);
    sections
        .add_item(section_id(section_of(2, 1)), 0, hold(10))
        .expect("item");
    assert_eq!(create_with(&mut library, sections), item_taken);
    assert_eq!(library, before);

    create(&mut library, 2, "B", "English", TemplateDetails::default());
    let first = section_id(section_of(2, 1));
    let before = library.clone();
    assert_eq!(
        library.edit_sections(template_id(2), revision(12), |sections| {
            sections.add_section(SectionPlacement::Below(first), section_id(1), "More")
        }),
        section_taken
    );
    assert_eq!(
        library.edit_sections(template_id(2), revision(12), |sections| {
            sections.add_item(first, 0, hold(10))
        }),
        item_taken
    );
    assert_eq!(library, before);
}

#[test]
fn an_identity_a_template_dropped_stays_reserved_for_that_template() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    create(&mut library, 2, "B", "English", TemplateDetails::default());
    library
        .edit_sections(template_id(1), revision(11), |sections| {
            sections.add_item(section_id(2), 0, hold(10))?;
            sections.remove_item(item_id(10))?;
            sections.add_item(section_id(2), 0, hold(11))
        })
        .expect("item");
    library
        .edit_sections(template_id(1), revision(12), |sections| {
            sections.remove_item(item_id(11))?;
            sections.remove_section(section_id(1))
        })
        .expect("drop");
    let other = section_id(section_of(2, 1));
    assert_eq!(
        library.edit_sections(template_id(2), revision(13), |sections| {
            sections.add_item(other, 0, hold(11))
        }),
        Err(MassTemplateError::Section(SectionError::DuplicateItem(
            item_id(11)
        )))
    );
    assert_eq!(
        library.edit_sections(template_id(2), revision(13), |sections| {
            sections.add_section(SectionPlacement::Below(other), section_id(1), "More")
        }),
        Err(MassTemplateError::Section(SectionError::DuplicateSection(
            section_id(1)
        )))
    );
    library
        .edit_sections(template_id(1), revision(14), |sections| {
            sections.add_section(
                SectionPlacement::Above(section_id(2)),
                section_id(1),
                "Again",
            )?;
            sections.add_item(section_id(1), 0, hold(11))
        })
        .expect("its own identities");
}

#[test]
fn nothing_is_preselected_without_an_applicable_template_or_a_fallback() {
    let mut library = MassTemplates::new();
    create(&mut library, 1, "A", "English", TemplateDetails::default());
    create(&mut library, 2, "B", "English", TemplateDetails::default());
    assert_eq!(
        library.rank("English", context(None, None)).preselected,
        Some(template_id(1))
    );
    library.archive(template_id(1)).expect("archive");
    let ranking = library.rank("English", context(None, None));
    assert_eq!(ranking.preselected, None);
    assert_eq!(ranking.entries.len(), 1);
    assert!(
        library
            .rank("Latin", context(None, None))
            .entries
            .is_empty()
    );
    assert_eq!(library.templates().count(), 2);
}

#[test]
fn ordinary_lent_and_fallback_templates_copy_independently_of_later_edits() {
    use LiturgicalDay::Sunday;
    let gloria = |n| {
        let omit = rule(RuleMode::OmitOn, &[], &[Season::Advent, Season::Lent]);
        song_slot(n, "Gloria", Requirement::Conditional(omit))
    };
    let mut library = MassTemplates::new();
    for (n, name, details) in [
        (1, "Parish fallback", TemplateDetails::default()),
        (
            2,
            "Ordinary Sunday",
            applicable(&[Sunday], &[Season::OrdinaryTime]),
        ),
        (3, "Lent", applicable(&[], &[Season::Lent])),
    ] {
        create(&mut library, n, name, "English", details);
        library
            .edit_sections(template_id(n), revision(n + 10), |sections| {
                sections.add_item(section_id(section_of(n, 2)), 0, gloria(n * 20))?;
                let reading = item(
                    n * 20 + 1,
                    "Gospel",
                    Requirement::Required,
                    TemplateItemKind::ReadingSlot {
                        role: ReadingRole::Gospel,
                        exchanges: ReadingExchanges::default(),
                    },
                );
                sections.add_item(section_id(section_of(n, 3)), 0, reading)
            })
            .expect("items");
    }

    let matching = [
        (
            2,
            context(Some(Sunday), Some(Season::OrdinaryTime)),
            Outcome::Included,
        ),
        (
            3,
            context(Some(Sunday), Some(Season::Lent)),
            Outcome::Omitted,
        ),
        (
            1,
            context(Some(Sunday), Some(Season::Easter)),
            Outcome::Included,
        ),
    ];
    let ambiguous = context(Some(Sunday), None);
    let mut copies = Vec::new();
    for (n, celebration, expected) in matching {
        let chosen = library.rank("English", celebration).preselected;
        assert_eq!(chosen, Some(template_id(n)));
        let template = library.template(template_id(n)).expect("template");
        for (celebration, expected) in [(celebration, expected), (ambiguous, Outcome::Unresolved)] {
            let copy = template
                .instantiate(celebration, source(100))
                .expect("copy");
            let gloria: &CopiedItem = &copy.sections.sections()[1].items()[0];
            assert_eq!(gloria.inclusion.effective(), expected);
            assert!(matches!(
                gloria.item().kind(),
                TemplateItemKind::SongSlot { .. }
            ));
            assert!(matches!(
                copy.sections.sections()[2].items()[0].item().kind(),
                TemplateItemKind::ReadingSlot {
                    role: ReadingRole::Gospel,
                    ..
                }
            ));
            copies.push(copy);
        }
    }

    let before = copies.clone();
    for n in 1..=3 {
        library
            .rename(template_id(n), revision(n + 20), &format!("Changed {n}"))
            .expect("rename");
        library
            .edit_sections(template_id(n), revision(n + 30), |sections| {
                sections.remove_item(item_id(n * 20))?;
                sections.rename_section(section_id(section_of(n, 3)), "Changed")
            })
            .expect("edit");
    }
    assert_eq!(copies, before);

    // Editing a copy leaves the template alone too.
    let source_before = library.clone();
    let first = copies[0].sections.sections()[2].items()[0].id();
    copies[0].sections.remove_item(first).expect("remove");
    assert_eq!(library, source_before);
}

fn stored(library: &MassTemplates) -> Vec<HydrateTemplate> {
    library.templates().map(HydrateTemplate::from).collect()
}

fn reserved(n: u8, section: u8, item: u8) -> HydrateReserved {
    HydrateReserved {
        template: template_id(n),
        sections: vec![section_id(section)],
        items: vec![item_id(item)],
    }
}

fn refused(n: u8, cause: MassTemplateError) -> Result<MassTemplates, HydrationError> {
    Err(HydrationError {
        template: template_id(n),
        cause,
    })
}

#[test]
fn a_library_is_rebuilt_from_its_stored_templates() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday",
        "English",
        TemplateDetails::default(),
    );
    create(
        &mut library,
        2,
        "Weekday",
        "English",
        TemplateDetails::default(),
    );
    create(
        &mut library,
        3,
        "Linggo",
        "Tagalog",
        TemplateDetails::default(),
    );
    library.archive(template_id(2)).expect("archive");
    assert_eq!(
        MassTemplates::hydrate(stored(&library), vec![]),
        Ok(library)
    );
}

#[test]
fn a_language_may_have_active_templates_and_no_fallback() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday",
        "English",
        TemplateDetails::default(),
    );
    let mut templates = stored(&library);
    templates[0].fallback = false;
    let rebuilt = MassTemplates::hydrate(templates, vec![]).expect("hydrate");
    assert_eq!(fallbacks(&rebuilt), []);
}

#[test]
fn hydration_checks_every_rule_again_and_names_the_template_at_fault() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday",
        "English",
        TemplateDetails::default(),
    );
    create(
        &mut library,
        2,
        "Weekday",
        "English",
        TemplateDetails::default(),
    );
    let breach = |change: fn(&mut Vec<HydrateTemplate>)| {
        let mut templates = stored(&library);
        change(&mut templates);
        MassTemplates::hydrate(templates, vec![])
    };
    assert_eq!(
        breach(|t| t[1].id = template_id(1)),
        refused(1, MassTemplateError::DuplicateTemplate(template_id(1)))
    );
    assert_eq!(
        breach(|t| t[1].draft.name = " SUNDAY ".to_owned()),
        refused(2, MassTemplateError::DuplicateName)
    );
    assert_eq!(
        breach(|t| t[1].draft.name = " ".to_owned()),
        refused(2, MassTemplateError::BlankName)
    );
    assert_eq!(
        breach(|t| t[1].draft.language = "Klingon".to_owned()),
        refused(2, MassTemplateError::UnlistedLanguage("Klingon".to_owned()))
    );
    assert_eq!(
        breach(|t| t[1].draft.details.purpose = Some(" ".to_owned())),
        refused(2, MassTemplateError::BlankField(TemplateField::Purpose))
    );
    assert_eq!(
        breach(|t| t[1].fallback = true),
        refused(2, MassTemplateError::SecondFallback)
    );
    assert_eq!(
        breach(|t| t[0].archived = true),
        refused(1, MassTemplateError::ArchivedFallback)
    );
    assert_eq!(
        breach(|t| t[1].draft.sections = scaffold_of(1)),
        refused(
            2,
            MassTemplateError::Section(SectionError::DuplicateSection(section_id(1)))
        )
    );
}

#[test]
fn identities_that_earlier_revisions_used_stay_reserved_after_hydration() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday",
        "English",
        TemplateDetails::default(),
    );
    let mut rebuilt =
        MassTemplates::hydrate(stored(&library), vec![reserved(1, 100, 101)]).expect("hydrate");
    let mut other = draft("Weekday", "English");
    other.sections =
        MassSections::new(vec![SectionDraft::new(section_id(100), "Old")]).expect("sections");
    assert_eq!(
        rebuilt
            .create(template_id(2), revision(2), other)
            .map(|_| ()),
        Err(MassTemplateError::Section(SectionError::DuplicateSection(
            section_id(100)
        )))
    );
    rebuilt
        .edit_sections(template_id(1), revision(9), |sections| {
            sections.add_item(section_id(1), 0, hold(101))
        })
        .expect("its own identity");

    // A template that is not handed over, such as a damaged one, still
    // reserves its identities against the others.
    assert_eq!(
        MassTemplates::hydrate(stored(&library), vec![reserved(7, 1, 101)]),
        refused(
            1,
            MassTemplateError::Section(SectionError::DuplicateSection(section_id(1)))
        )
    );
}

#[test]
fn a_duplicate_has_the_same_structure_under_new_identities() {
    let mut library = MassTemplates::new();
    let mut original = draft("Sunday", "English");
    original.details = applicable(&[LiturgicalDay::Sunday], &[]);
    original
        .sections
        .add_item(
            section_id(1),
            0,
            song_slot(50, "Entrance", Requirement::Required),
        )
        .expect("item");
    library
        .create(template_id(1), revision(1), original)
        .expect("template");
    let copy = library
        .duplicate(
            template_id(1),
            template_id(2),
            revision(2),
            "Sunday copy",
            "English",
            source(60),
        )
        .expect("duplicate")
        .clone();
    let original = library.template(template_id(1)).expect("original");
    assert!(!copy.is_fallback());
    assert_eq!(copy.details(), original.details());
    assert_eq!(labels(copy.sections()), labels(original.sections()));
    let copied = &copy.sections().sections()[0];
    assert_ne!(copied.id(), section_id(1));
    assert_ne!(copied.items()[0].id(), item_id(50));
    assert_eq!(copied.items()[0].title(), "Entrance");

    let tagalog = library
        .duplicate(
            template_id(1),
            template_id(3),
            revision(3),
            "Linggo",
            "Tagalog",
            source(90),
        )
        .expect("duplicate");
    assert!(tagalog.is_fallback());
    assert_eq!(tagalog.language(), "Tagalog");
}

#[test]
fn a_refused_duplicate_leaves_the_library_unchanged() {
    let mut library = MassTemplates::new();
    create(
        &mut library,
        1,
        "Sunday",
        "English",
        TemplateDetails::default(),
    );
    let before = library.clone();
    let duplicate = |library: &mut MassTemplates, name: &str, first: u8| {
        library
            .duplicate(
                template_id(1),
                template_id(2),
                revision(2),
                name,
                "English",
                source(first),
            )
            .map(|_| ())
    };
    assert_eq!(
        duplicate(&mut library, "sunday", 60),
        Err(MassTemplateError::DuplicateName)
    );
    assert_eq!(
        duplicate(&mut library, "Copy", 0),
        Err(MassTemplateError::DuplicateIdentity(entity(1)))
    );
    assert_eq!(library, before);
}
