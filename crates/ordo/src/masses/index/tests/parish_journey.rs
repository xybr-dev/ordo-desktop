//! T3.10's E2E: the Parish's defaults, Mass details and a reviewed change to a
//! Celebration, with a Mass and a template from before that stay as they were.

use domain::mass_planning::{ConditionalRule, RuleMode, Season};
use storage::MassTemplateList;

use super::{
    details::{name, open_details, rename},
    forms::{pick, shown, surface, typed},
    planner::{content, open_early, opened, revisions, wait_saved},
    *,
};
use crate::masses::details::NameSlot;

const BISHOP: &str = "Bishop Visitor";
const VENUE: &str = "Plaza Rizal";

/// Stores a template with an Entrance Song and a Gloria that Advent omits.
fn template_with_a_rule(parish: &mut Parish<'_>) {
    let ids = std::array::from_fn(|_| MassSectionId::from_entity(fresh_entity()));
    let mut sections = default_sections::<TemplateItem>(ids).expect("sections");
    let rule = ConditionalRule::new(RuleMode::OmitOn, [], [Season::Advent]).expect("rule");
    let items = [
        ("Entrance", Requirement::Required),
        ("Gloria", Requirement::Conditional(rule)),
    ];
    for (at, (title, requirement)) in items.into_iter().enumerate() {
        let id = MassItemId::from_entity(fresh_entity());
        let kind = TemplateItemKind::SongSlot {
            moment: title.to_owned(),
        };
        let item = TemplateItem::new(id, title, requirement, kind).expect("item");
        sections.add_item(ids[0], at, item).expect("added");
    }
    let draft = MassTemplateDraft::new("Sunday", "Cebuano", sections);
    let made = parish
        .slot
        .with(|storage| storage.create_mass_template(draft));
    let executor = parish.cx.foreground_executor();
    executor.block_test(made.expect("open")).expect("template");
}

fn templates(page: &mut Opened<'_>) -> MassTemplateList {
    let read = page.slot.with(|storage| storage.mass_templates());
    let executor = page.vcx.foreground_executor();
    executor.block_test(read.expect("open")).expect("templates")
}

fn defaults(page: &mut Opened<'_>) -> MassDefaults {
    let read = page.slot.with(|storage| storage.mass_defaults());
    let executor = page.vcx.foreground_executor();
    executor.block_test(read.expect("open")).expect("defaults")
}

fn celebration(page: &mut Opened<'_>, id: CelebrationId) -> CelebrationDetails {
    let read = page.slot.list();
    let list = page.vcx.foreground_executor().block_test(read);
    let mut found = list.expect("list").celebrations.celebrations.into_iter();
    let found = found.find(|found| found.celebration.id() == id);
    found.expect("stored").celebration.details().clone()
}

/// Waits until the Parish defaults are stored and the lists have read them.
#[track_caller]
fn wait_defaults(page: &mut Opened<'_>, expected: &MassDefaults) {
    let masses = page.masses();
    let mut seen = None;
    for _ in 0..200 {
        settle(page.vcx);
        seen = masses.read_with(page.vcx, |masses, cx| {
            masses.store.read(cx).records().defaults.clone()
        });
        if seen.as_ref() == Some(expected) && defaults(page) == *expected {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never read; the lists hold {seen:?}");
}

/// Makes the Mass at `time` from the template, which opens in its planner.
fn make(page: &mut Opened<'_>, button: &str, time: &str) -> MassPlanId {
    page.click(button);
    assert_eq!(shown(page), "Sunday");
    typed(page, time);
    page.click("button-Create Mass plan");
    page.wait_toast(&format!(
        "Added the {time} Mass of All Saints on Sun 1 Nov 2026."
    ));
    opened(page).expect("the new Mass opens")
}

#[gpui::test]
fn t3_10_e2e_defaults_a_guest_and_a_reviewed_change_leave_older_masses_and_the_template_alone(
    cx: &mut TestAppContext,
) {
    let (mut page, saints) = open(cx, "t3-10-e2e", |parish| {
        template_with_a_rule(parish);
        let saints = parish.celebration("All Saints", "2026-11-01");
        saints.celebration.id()
    });
    let template = templates(&mut page);
    let older = make(&mut page, "add-first-mass-All Saints", "06:00");
    assert!(page.present("masses-plan-Presider-No presider"));
    assert!(page.present("masses-plan-Location-No location"));
    page.click("masses-plan-back");
    let older_content = content(&mut page, older);
    let older_revisions = revisions(&mut page, older);

    // Parish Settings: two Regular Presiders, the second one the default. The
    // location is the last field, two stops after the one for a new name.
    page.click("button-Settings");
    page.click("field-control");
    page.press("shift-tab shift-tab");
    for presider in ["Fr. Reyes", "Fr. Cruz"] {
        typed(&mut page, presider);
        page.press("enter");
    }
    page.click("button-Make default");
    page.click("field-control");
    typed(&mut page, "Main church");
    page.click("button-Masses");
    let mut expected = MassDefaults::default();
    expected.add_presider("Fr. Reyes").expect("name");
    expected.add_presider("Fr. Cruz").expect("name");
    expected.choose_default(Some(1)).expect("default");
    expected
        .set_location(Some("Main church"))
        .expect("location");
    wait_defaults(&mut page, &expected);

    // A new Mass starts with both.
    let newer = make(&mut page, "add-mass-All Saints", "09:00");
    assert!(page.present("masses-plan-Presider-Fr. Cruz"));
    assert!(page.present("masses-plan-Location-Main church"));
    let made = content(&mut page, newer).details;
    assert_eq!(made.presider.as_deref(), Some("Fr. Cruz"));
    assert_eq!(made.location.as_deref(), Some("Main church"));

    // The other Regular Presider is offered, and a guest is typed over it.
    open_details(&mut page);
    rename(&mut page, NameSlot::Presider, "Fr. Rey");
    page.press("enter");
    wait_saved(&mut page);
    let offered = content(&mut page, newer).details.presider;
    assert_eq!(offered.as_deref(), Some("Fr. Reyes"));
    rename(&mut page, NameSlot::Presider, BISHOP);
    rename(&mut page, NameSlot::Location, VENUE);
    page.press("tab");
    wait_saved(&mut page);
    let newer_content = content(&mut page, newer);
    assert_eq!(newer_content.details.presider.as_deref(), Some(BISHOP));
    assert_eq!(newer_content.details.location.as_deref(), Some(VENUE));
    let newer_revisions = revisions(&mut page, newer);

    // The Celebration's season and color, read before they are saved.
    page.click("button-Edit the Celebration");
    pick(&mut page, "button-Season: Not set", 1);
    pick(&mut page, "button-Liturgical color: White", 4);
    page.click("button-Save");
    assert_eq!(surface(&mut page).as_deref(), Some("Save these details?"));
    for said in [
        "review-Season: from Not set to Advent",
        "review-Liturgical color: from White to Violet",
        "review-Gloria: the rule says Unresolved, because this Celebration has no season the \
         rule needs. It would say Omitted, because this Celebration is Advent. It stays \
         Unresolved until you change it on the Mass.",
    ] {
        assert!(page.present(said), "{said}");
    }
    let before = celebration(&mut page, saints);
    assert_eq!(before.season, None, "nothing is saved yet");
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    let changed = CelebrationDetails {
        season: Some(Season::Advent),
        color: Some(LiturgicalColor::Violet),
        ..before
    };

    let check = |page: &mut Opened<'_>| {
        assert_eq!(celebration(page, saints), changed);
        assert_eq!(content(page, older), older_content, "the older Mass");
        assert_eq!(revisions(page, older), older_revisions);
        assert_eq!(templates(page), template, "the template");
        assert_eq!(content(page, newer), newer_content, "the new Mass");
        assert_eq!(revisions(page, newer), newer_revisions);
        assert_eq!(defaults(page), expected, "a guest is no Regular Presider");
    };
    check(&mut page);

    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    check(&mut page);
    assert_eq!(page.times(Tab::Upcoming, "All Saints"), ["06:00", "09:00"]);
    page.click("mass-row-All Saints-09:00");
    page.press("enter");
    open_details(&mut page);
    assert!(page.present("mass-details-Season-Advent"));
    assert!(page.present("mass-details-Liturgical color-Violet"));
    assert_eq!(name(&mut page, NameSlot::Presider), BISHOP);
    assert_eq!(name(&mut page, NameSlot::Location), VENUE);
    page.press("escape");
    page.click("masses-plan-back");
    open_early(&mut page);
    open_details(&mut page);
    assert_eq!(name(&mut page, NameSlot::Presider), "");
    assert_eq!(name(&mut page, NameSlot::Location), "");
    page.close();
}
