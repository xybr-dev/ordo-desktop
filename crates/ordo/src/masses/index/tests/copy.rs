//! Duplicate a Mass here, Reuse an earlier plan and Reuse for another
//! Celebration, through the shell and over a real parish store.

use std::time::Duration;

use domain::{
    civil::CivilTime,
    identity::{CelebrationId, HistorySessionId, MassPlanId, RevisionId},
    mass_planning::{NewPlan, NewValue, ParishDefaults, PlanRecord, Schedule},
};
use gpui::{TestAppContext, px, size};
use storage::MassPlanContent;
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    super::{Key, Tab, forms::Form},
    Opened, SAINTS, Week,
    forms::{shown, surface, typed, wait_for},
    open, open_at, settle, week,
};
use crate::songs::store::fresh_entity;

const SOULS: &str = "All Souls on Mon 2 Nov 2026";
/// Confirms the evening before of the 18:00 Mass.
const CONFIRM: &str = "button-Anticipated Mass of this Celebration";

/// Saves a change to a plan behind the lists' back.
fn change_plan(page: &mut Opened<'_>, plan: MassPlanId) {
    let masses = page.masses();
    let (revision, mut content) = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let found = records.plans.plan(plan).expect("plan");
        (found.revision(), MassPlanContent::from(found))
    });
    content.details.presider = Some("Fr. Changed".to_owned());
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_mass_plan(plan, content, session, revision));
    page.vcx
        .foreground_executor()
        .block_test(saved.expect("open"))
        .expect("saved");
}

/// Adds an empty Mass to `celebration` behind the lists' back.
fn add_behind(page: &mut Opened<'_>, celebration: CelebrationId) {
    let masses = page.masses();
    let content = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let mut plans = records.plans.clone();
        let found = plans.celebration(celebration).expect("celebration");
        let new = NewPlan {
            id: MassPlanId::from_entity(fresh_entity()),
            revision: RevisionId::from_entity(fresh_entity()),
            schedule: Schedule {
                date: found.details().date,
                time: CivilTime::parse("10:00").expect("time"),
                anticipated: false,
            },
            choir: NewValue::Keep,
            presider: NewValue::Keep,
            location: NewValue::Keep,
        };
        let defaults = ParishDefaults::default();
        let made = plans.create_empty(celebration, new, "Cebuano", &defaults, fresh_entity);
        MassPlanContent::from(made.expect("plan"))
    });
    let added = page
        .slot
        .with(|storage| storage.create_mass_plan(celebration, content));
    page.vcx
        .foreground_executor()
        .block_test(added.expect("open"))
        .expect("added");
}

/// Types the new Celebration of the reuse slideover.
fn new_celebration(page: &mut Opened<'_>, date: &str, title: &str) {
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let form = masses.read(cx).form.clone();
        if let Some(Form::Reuse(form)) = form {
            form.update(cx, |form, cx| {
                form.begin_new(window, cx);
                cx.notify();
            });
        }
    });
    settle(page.vcx);
    typed(page, date);
    page.press("tab");
    typed(page, title);
}

/// Reads the summary dialog and lets it go.
fn done(page: &mut Opened<'_>) {
    wait_for(page, "masses-copied");
    page.click("button-Done");
}

#[gpui::test]
fn a_mass_is_duplicated_reused_for_another_celebration_undone_and_kept_after_a_restart(
    cx: &mut TestAppContext,
) {
    let (mut page, ()) = open(cx, "copy-e2e", |_| {});
    page.press("ctrl-n");
    typed(&mut page, "22 Nov 2026");
    page.press("tab");
    typed(&mut page, "Christ the King");
    page.press("enter");
    page.wait_toast("Saved Christ the King.");
    shown(&mut page);
    typed(&mut page, "6 pm");
    page.press("enter");
    let evening = "the 18:00 Mass of Christ the King on Sun 22 Nov 2026";
    page.wait_toast(&format!("Added {evening}."));

    let first = page.group(Tab::Upcoming, "Christ the King").rows[0].key;
    assert_eq!(page.focused(), Some(first));
    page.choose(evening, 2);
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    assert!(page.present("add-mass-kept"));
    typed(&mut page, "8 am");
    page.press("enter");
    done(&mut page);
    let morning = "the 08:00 Mass of Christ the King on Sun 22 Nov 2026";
    page.wait_toast(&format!("Added {morning}."));
    assert_eq!(
        page.times(Tab::Upcoming, "Christ the King"),
        ["08:00", "18:00"]
    );

    // The earlier toasts go, so that the one Undo left is the reuse's.
    page.vcx.executor().advance_clock(Duration::from_secs(10));
    settle(page.vcx);
    page.choose("Christ the King on Sun 22 Nov 2026", 2);
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Reuse for another Celebration")
    );
    new_celebration(&mut page, "29 Nov 2026", "First Sunday of Advent");
    assert!(page.present("reuse-kept"));
    page.press("enter");
    done(&mut page);
    page.wait_toast("Reused 2 plans into First Sunday of Advent.");
    assert_eq!(
        page.times(Tab::Upcoming, "First Sunday of Advent"),
        ["08:00", "18:00"]
    );
    let masses = page.masses();
    let selected = masses.read_with(page.vcx, |masses, _| masses.selected.len());
    assert_eq!(selected, 2);
    assert!(matches!(page.focused(), Some(Key::Plan(_))));

    page.click("button-Undo");
    page.wait_toast("Removed the plans reused into First Sunday of Advent.");
    assert_eq!(page.titles(Tab::Upcoming), ["Christ the King"]);

    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    assert_eq!(page.titles(Tab::Upcoming), ["Christ the King"]);
    assert_eq!(
        page.times(Tab::Upcoming, "Christ the King"),
        ["08:00", "18:00"]
    );
    page.close();
}

#[gpui::test]
fn an_earlier_plan_is_found_by_title_and_reused_with_its_presider(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-earlier", |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Plan(week.evening));
    });
    page.click("add-first-mass-All Souls");
    page.click("radio-add-mass-start-1");
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let form = masses.read(cx).form.clone();
        if let Some(Form::AddMass(form)) = form {
            form.update(cx, |form, cx| form.focus_search(window, cx));
        }
    });
    settle(page.vcx);
    typed(&mut page, "thirtieth");
    assert!(page.present("radio-add-mass-source-0"));
    assert!(!page.present("radio-add-mass-source-1"));
    page.press("ctrl-a backspace");

    // The latest first: 09:00, 06:00, then the archived evening before.
    page.click("radio-add-mass-source-2");
    assert!(page.present("add-mass-kept"));
    page.vcx.update(|window, cx| {
        let form = masses.read(cx).form.clone();
        if let Some(Form::AddMass(form)) = form {
            form.update(cx, |form, cx| form.focus_time(window, cx));
        }
    });
    settle(page.vcx);
    typed(&mut page, "7 pm");
    page.press("enter");
    done(&mut page);
    page.wait_toast(&format!("Added the 19:00 Mass of {SOULS}."));

    let rows = page.group(Tab::Upcoming, "All Souls").rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].presider.as_deref(), Some("Fr. Ramon Abellana"));
    assert_eq!(rows[0].choir.as_deref(), Some("Koro San Roque"));
    page.close();
}

#[gpui::test]
fn a_source_changed_since_it_was_shown_stops_the_duplicate_and_keeps_the_form(
    cx: &mut TestAppContext,
) {
    let (mut page, week) = open(cx, "copy-stale", week);
    let early = format!("the 06:00 Mass of {SAINTS}");
    page.choose(&early, 2);
    typed(&mut page, "7 am");
    change_plan(&mut page, week.early);

    page.press("enter");
    wait_for(&mut page, "masses-form-error");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 3);

    // It has now been shown as it is.
    page.press("enter");
    done(&mut page);
    page.wait_toast(&format!("Added the 07:00 Mass of {SAINTS}."));
    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 4);
    page.close();
}

#[gpui::test]
fn a_reuse_refused_for_one_plan_names_it_and_writes_nothing(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "copy-refused", week);
    page.choose(SAINTS, 2);
    change_plan(&mut page, week.late);

    // Into All Souls, which has no Mass yet.
    page.click(CONFIRM);
    page.click("button-Reuse 3 plans");
    wait_for(&mut page, "masses-form-error");
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Reuse for another Celebration")
    );
    assert!(page.times(Tab::Upcoming, "All Souls").is_empty());
    let masses = page.masses();
    let said = masses.read_with(page.vcx, |masses, cx| match &masses.form {
        Some(Form::Reuse(form)) => {
            use super::super::forms::Fields as _;
            form.read(cx).saving().error.clone()
        }
        _ => None,
    });
    assert_eq!(
        said.as_deref(),
        Some(
            "The 09:00 English Mass of All Saints has changed since it was shown. \
             Check it, then press the button again."
        )
    );
    page.close();
}

#[gpui::test]
fn a_refused_undo_says_why_and_removes_nothing(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-undo", week);
    page.choose(SAINTS, 2);
    new_celebration(&mut page, "29 Nov 2026", "First Sunday of Advent");
    page.click(CONFIRM);
    page.click("button-Reuse 3 plans");
    done(&mut page);
    page.wait_toast("Reused 3 plans into First Sunday of Advent.");

    let made = page.group(Tab::Upcoming, "First Sunday of Advent").key;
    let Key::Celebration(made) = made else {
        panic!("a Celebration");
    };
    add_behind(&mut page, made);

    page.click("button-Undo");
    page.wait_toast(
        "Nothing was undone to the plans reused into First Sunday of Advent. \
         The new Celebration has another Mass now.",
    );
    assert_eq!(page.times(Tab::Upcoming, "First Sunday of Advent").len(), 4);
    page.close();
}

#[gpui::test]
fn the_reuse_actions_stay_in_reach_at_double_size(cx: &mut TestAppContext) {
    let (mut page, _): (_, Week) = open(cx, "copy-scale", week);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.choose(SAINTS, 2);
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);

    for selector in ["button-Reuse 3 plans", "button-Cancel"] {
        let bounds = page.vcx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(bounds.bottom() <= px(768.0), "{selector} is cut off");
    }
    page.close();
}
