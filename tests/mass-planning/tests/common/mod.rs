//! Fixtures shared by the Celebration and Mass plan tests.

// Each test binary uses its own part of these fixtures.
#![allow(dead_code)]

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{
    ArrangementId, CelebrationId, ChoirId, EntityId, GeneralPresentationId, MassItemId, MassPlanId,
    MassSectionId, MassTemplateId, ResponseEntryId, RevisionId, ThemeId,
};
use domain::mass_planning::{
    CelebrationDetails, ConditionalRule, EntryRevisions, ItemContent, LinkedEntry, LiturgicalDay,
    MassPlan, MassPlans, MassTemplate, MassTemplateDraft, MassTemplates, NewPlan, NewText,
    NewValue, ParishDefaults, PlanItem, ReadingContent, ReadingExchanges, ReadingRole, Requirement,
    RuleMode, Schedule, Season, TemplateItem, TemplateItemKind,
};
use domain::mass_sections::{MassSections, SectionDraft};

pub fn entity(n: u16) -> EntityId {
    let mut bytes = [0; 16];
    bytes[..2].copy_from_slice(&n.to_be_bytes());
    EntityId::from_random_bytes(bytes)
}

/// Fresh identities counting up from start.
pub fn source(start: u16) -> impl FnMut() -> EntityId {
    let mut next = start;
    move || {
        next += 1;
        entity(next)
    }
}

pub fn celebration_id(n: u16) -> CelebrationId {
    CelebrationId::from_entity(entity(n))
}

pub fn plan_id(n: u16) -> MassPlanId {
    MassPlanId::from_entity(entity(n))
}

pub fn revision(n: u16) -> RevisionId {
    RevisionId::from_entity(entity(n))
}

pub fn item_id(n: u16) -> MassItemId {
    MassItemId::from_entity(entity(n))
}

pub fn section_id(n: u16) -> MassSectionId {
    MassSectionId::from_entity(entity(n))
}

pub fn choir(n: u16) -> ChoirId {
    ChoirId::from_entity(entity(n))
}

pub fn theme(n: u16) -> ThemeId {
    ThemeId::from_entity(entity(n))
}

pub fn arrangement(n: u16) -> ArrangementId {
    ArrangementId::from_entity(entity(n))
}

pub fn date(text: &str) -> CivilDate {
    CivilDate::parse(text).expect("date")
}

pub fn schedule(day: &str, time: &str, anticipated: bool) -> Schedule {
    Schedule {
        date: date(day),
        time: CivilTime::parse(time).expect("time"),
        anticipated,
    }
}

/// A Sunday.
pub const SUNDAY: &str = "2026-12-27";
pub const SATURDAY: &str = "2026-12-26";

pub fn sunday_morning() -> Schedule {
    schedule(SUNDAY, "09:00", false)
}

pub fn new_plan(n: u16, schedule: Schedule) -> NewPlan {
    NewPlan {
        id: plan_id(n),
        revision: revision(n),
        schedule,
        choir: NewValue::Set(None),
        presider: NewText::Keep,
        location: NewText::Keep,
    }
}

pub fn details(day: &str, title: &str, season: Option<Season>) -> CelebrationDetails {
    CelebrationDetails {
        season,
        ..CelebrationDetails::new(date(day), title)
    }
}

pub fn parish() -> ParishDefaults {
    ParishDefaults {
        presider: Some("Fr. Ramon".into()),
        location: Some("Main church".into()),
    }
}

/// A library holding one Celebration, number 1, on a Sunday of Christmas.
pub fn plans_with_a_sunday() -> MassPlans {
    let mut plans = MassPlans::new();
    plans
        .create_celebration(
            celebration_id(1),
            revision(1),
            details(SUNDAY, "Holy Family", Some(Season::Christmas)),
        )
        .expect("celebration");
    plans
}

fn item(n: u16, title: &str, requirement: Requirement, kind: TemplateItemKind) -> TemplateItem {
    TemplateItem::new(item_id(n), title, requirement, kind).expect("item")
}

pub fn song_slot(n: u16, moment: &str, requirement: Requirement) -> TemplateItem {
    let kind = TemplateItemKind::SongSlot {
        moment: moment.to_owned(),
    };
    item(n, moment, requirement, kind)
}

pub fn reading_slot(n: u16, title: &str, role: ReadingRole) -> TemplateItem {
    let kind = TemplateItemKind::ReadingSlot {
        role,
        exchanges: ReadingExchanges::default(),
    };
    item(n, title, Requirement::Required, kind)
}

pub fn response(n: u16, title: &str, entry: u16) -> TemplateItem {
    let kind = TemplateItemKind::ResponsePrayer {
        entry: ResponseEntryId::from_entity(entity(entry)),
    };
    item(n, title, Requirement::Always, kind)
}

pub fn response_entry(n: u16) -> LinkedEntry {
    LinkedEntry::Response(ResponseEntryId::from_entity(entity(n)))
}

pub fn presentation_entry(n: u16) -> LinkedEntry {
    LinkedEntry::Presentation(GeneralPresentationId::from_entity(entity(n)))
}

pub fn presentation(n: u16, title: &str, entry: u16) -> TemplateItem {
    let kind = TemplateItemKind::GeneralPresentation {
        entry: GeneralPresentationId::from_entity(entity(entry)),
    };
    item(n, title, Requirement::Optional, kind)
}

/// The latest revision of every entry the fixtures link: entry 900 is at
/// revision 9000, 901 at 9010, 902 at 9020 and 950 at 9500.
pub fn latest() -> EntryRevisions {
    [
        (response_entry(900), revision(9000)),
        (response_entry(901), revision(9010)),
        (response_entry(902), revision(9020)),
        (presentation_entry(950), revision(9500)),
    ]
    .into()
}

pub fn omit_in_lent() -> Requirement {
    let rule = ConditionalRule::new(RuleMode::OmitOn, [], [Season::Lent]).expect("rule");
    Requirement::Conditional(rule)
}

pub fn only_on_sundays() -> Requirement {
    let rule =
        ConditionalRule::new(RuleMode::IncludeOnlyOn, [LiturgicalDay::Sunday], []).expect("rule");
    Requirement::Conditional(rule)
}

/// A template with the items in one section.
pub fn template(n: u16, language: &str, items: Vec<TemplateItem>) -> MassTemplate {
    let mut sections =
        MassSections::new(vec![SectionDraft::new(section_id(n), "Mass")]).expect("sections");
    for (index, item) in items.into_iter().enumerate() {
        sections.add_item(section_id(n), index, item).expect("add");
    }
    let mut draft = MassTemplateDraft::new(format!("Template {n}"), language, sections);
    draft.details.response_header = Some(format!("{language} response"));
    draft.details.psalm_header = Some(format!("{language} psalm"));
    let id = MassTemplateId::from_entity(entity(n));
    let mut library = MassTemplates::new();
    library.create(id, revision(n), draft).expect("template");
    library.template(id).expect("template").clone()
}

/// The positions of the items of the two usual templates.
pub const ENTRANCE: usize = 0;
pub const GLORIA: usize = 1;
pub const KYRIE: usize = 2;
pub const FIRST_READING: usize = 3;
pub const PSALM: usize = 4;
pub const GOSPEL: usize = 5;

fn usual_items(start: u16, entry: u16) -> Vec<TemplateItem> {
    vec![
        song_slot(start, "Entrance", Requirement::Required),
        song_slot(start + 1, "Gloria", omit_in_lent()),
        response(start + 2, "Kyrie", entry),
        reading_slot(start + 3, "First Reading", ReadingRole::FirstReading),
        reading_slot(start + 4, "Psalm", ReadingRole::ResponsorialPsalm),
        reading_slot(start + 5, "Gospel", ReadingRole::Gospel),
    ]
}

pub fn cebuano() -> MassTemplate {
    template(500, "Cebuano", usual_items(510, 900))
}

pub fn english() -> MassTemplate {
    template(600, "English", usual_items(610, 901))
}

/// The plan's items in order.
pub fn items(plan: &MassPlan) -> Vec<&PlanItem> {
    plan.sections()
        .sections()
        .iter()
        .flat_map(|section| section.items())
        .collect()
}

pub fn ids(plan: &MassPlan) -> Vec<MassItemId> {
    items(plan).iter().map(|item| item.id()).collect()
}

/// A Reading with only a reference and a passage.
pub fn passage(reference: Option<&str>, text: Option<&str>) -> ReadingContent {
    ReadingContent {
        reference: reference.map(str::to_owned),
        text: text.map(Into::into),
        ..ReadingContent::default()
    }
}

/// What a Reading item holds.
pub fn reading_of(item: &PlanItem) -> &ReadingContent {
    match item.content() {
        ItemContent::Reading { reading, .. } => reading,
        other => panic!("not a Reading: {other:?}"),
    }
}

/// Makes plan n of Celebration 1 from a template.
pub fn from_template(plans: &mut MassPlans, n: u16, template: &MassTemplate) {
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(n, sunday_morning()),
            template,
            &parish(),
            &latest(),
            source(n * 1000),
        )
        .expect("plan");
}
