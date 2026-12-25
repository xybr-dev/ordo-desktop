//! Duplicate a Mass here, Reuse an earlier plan and Reuse for another
//! Celebration, through the shell and over a real parish store.

use std::time::Duration;

use domain::{
    civil::CivilTime,
    identity::{CelebrationId, HistorySessionId, MassPlanId, RevisionId},
    mass_planning::{NewPlan, NewValue, ParishDefaults, PlanRecord, Schedule},
};
use gpui::{App, TestAppContext, Window, px, size};
use storage::MassPlanContent;
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    super::{
        Key, Tab,
        forms::{AddMassForm, Fields as _, Form},
    },
    Opened, Parish, Planned, SAINTS, Week, at,
    forms::{pick, shown, surface, typed, wait_for},
    open, open_at, settle, week,
};
use crate::songs::store::fresh_entity;

const SOULS: &str = "All Souls on Mon 2 Nov 2026";
/// Confirms the evening before of the 18:00 Mass.
const CONFIRM: &str = "button-Anticipated Mass of this Celebration";

/// Does something to the open **Add Mass** form.
fn in_add_mass(page: &mut Opened<'_>, act: impl FnOnce(&AddMassForm, &mut Window, &mut App)) {
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let Some(Form::AddMass(form)) = masses.read(cx).form.clone() else {
            panic!("no Add Mass form");
        };
        form.update(cx, |form, cx| act(form, window, cx));
    });
    settle(page.vcx);
}

/// Why the open form says it could not save.
fn refusal(page: &mut Opened<'_>) -> String {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let said = match &masses.form {
            Some(Form::Reuse(form)) => form.read(cx).saving().error.clone(),
            Some(Form::AddMass(form)) => form.read(cx).saving().error.clone(),
            _ => None,
        };
        said.expect("a refusal").to_string()
    })
}

/// All Saints with a Mass at each of the times in ours, and another Celebration.
fn two_celebrations(parish: &mut Parish<'_>, ours: &[&'static str], theirs: &[&'static str]) {
    let all_saints = parish.celebration("All Saints", "2026-11-01");
    let next = parish.celebration("Christ the King", "2026-11-22");
    for time in ours {
        parish.plan(&all_saints, at(time));
    }
    for time in theirs {
        parish.plan(&next, at(time));
    }
}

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
pub(super) fn new_celebration(page: &mut Opened<'_>, date: &str, title: &str) {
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
pub(super) fn done(page: &mut Opened<'_>) {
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
    page.click("masses-plan-back");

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
    page.click("masses-plan-back");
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
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let early = format!("the 06:00 Mass of {SAINTS}");
    page.choose(&early, 2);
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    typed(&mut page, "7 am");
    change_plan(&mut page, week.early);

    page.press("enter");
    wait_for(&mut page, "masses-form-error");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 3);
    // The reason is in view, however long the form is.
    let said = page.vcx.debug_bounds("masses-form-error").expect("drawn");
    assert!(said.top() >= px(0.0) && said.bottom() <= px(768.0));

    // It has now been shown as it is.
    page.press("enter");
    done(&mut page);
    page.wait_toast(&format!("Added the 07:00 Mass of {SAINTS}."));
    let rows = page.group(Tab::Upcoming, "All Saints").rows;
    let made = rows.iter().find(|row| row.time == "07:00").expect("made");
    assert_eq!(made.presider.as_deref(), Some("Fr. Changed"));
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
    assert_eq!(
        refusal(&mut page),
        format!(
            "The 09:00 Mass of {SAINTS} has changed since it was shown. \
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

#[gpui::test]
fn an_evening_before_stays_asked_for_while_a_new_date_is_typed(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-evening", week);
    page.choose(SAINTS, 2);
    // Saturday 28 November is the evening before.
    new_celebration(&mut page, "29 Nov 2026", "First Sunday of Advent");
    page.click(CONFIRM);
    page.click("button-Reuse 3 plans");
    done(&mut page);
    page.wait_toast("Reused 3 plans into First Sunday of Advent.");
    let rows = page.group(Tab::Upcoming, "First Sunday of Advent").rows;
    let evening: Vec<_> = rows.iter().filter(|row| row.anticipated).collect();
    assert_eq!(evening.len(), 1);
    assert_eq!(evening[0].time, "18:00");
    page.close();
}

#[gpui::test]
fn an_evening_before_is_asked_for_with_no_other_celebration_upcoming(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "copy-evening-alone", |parish| {
        let all_saints = parish.celebration("All Saints", "2026-11-01");
        let planned = Planned {
            anticipated: true,
            ..at("18:00")
        };
        parish.plan(&all_saints, planned);
    });
    page.choose(SAINTS, 2);
    new_celebration(&mut page, "29 Nov 2026", "First Sunday of Advent");
    page.click(CONFIRM);
    page.click("button-Reuse 1 plan");
    done(&mut page);
    page.wait_toast("Added the 18:00 Mass of First Sunday of Advent on Sat 28 Nov 2026.");
    let rows = page.group(Tab::Upcoming, "First Sunday of Advent").rows;
    assert!(rows[0].anticipated);
    page.close();
}

#[gpui::test]
fn enter_in_the_search_for_an_earlier_plan_saves_nothing(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-enter", week);
    page.click("add-first-mass-All Souls");
    typed(&mut page, "7 am");
    page.click("radio-add-mass-start-1");
    page.click("radio-add-mass-source-0");
    in_add_mass(&mut page, |form, window, cx| form.focus_search(window, cx));
    page.press("enter");
    assert_eq!(surface(&mut page).as_deref(), Some("Add a Mass"));
    assert!(page.times(Tab::Upcoming, "All Souls").is_empty());
    page.close();
}

#[gpui::test]
fn going_back_to_a_template_restores_what_a_source_filled_and_keeps_what_was_typed(
    cx: &mut TestAppContext,
) {
    let (mut page, _) = open(cx, "copy-switch", week);
    page.click("add-first-mass-All Souls");
    in_add_mass(&mut page, |form, window, cx| {
        form.focus_presider(window, cx)
    });
    typed(&mut page, "Fr. Typed");
    page.click("radio-add-mass-start-1");
    // The 09:00 Mass, with its Presider, Location and Choir.
    page.click("radio-add-mass-source-0");
    page.click("radio-add-mass-start-0");
    shown(&mut page);
    in_add_mass(&mut page, |form, window, cx| form.focus_time(window, cx));
    typed(&mut page, "7 am");
    page.press("enter");
    page.wait_toast(&format!("Added the 07:00 Mass of {SOULS}."));
    let rows = page.group(Tab::Upcoming, "All Souls").rows;
    assert_eq!(rows[0].presider.as_deref(), Some("Fr. Typed"));
    assert_eq!(rows[0].choir, None);
    assert_eq!(rows[0].language, Some("Cebuano"));
    page.close();
}

#[gpui::test]
fn the_chosen_plan_keeps_its_place_until_the_search_changes(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-pin", week);
    page.click("add-first-mass-All Souls");
    page.click("radio-add-mass-start-1");
    page.click("radio-add-mass-source-0");
    in_add_mass(&mut page, |form, window, cx| form.focus_search(window, cx));
    typed(&mut page, "thirtieth");
    page.click("radio-add-mass-source-1");
    assert!(page.present("radio-add-mass-source-1"));
    page.close();
}

#[gpui::test]
fn a_duplicate_says_what_is_kept_and_what_is_left_to_fill(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-kept", week);
    page.choose(&format!("the 06:00 Mass of {SAINTS}"), 2);
    in_add_mass(&mut page, |form, _, _| {
        let said = form.kept().expect("a preview");
        let language = "The language, Choir, Presider, Location and private notes";
        assert!(said.kept.iter().any(|line| line == language));
        assert!(
            said.left
                .iter()
                .any(|line| line == "To fill: Entrance Song")
        );
    });
    page.close();
}

#[gpui::test]
fn a_mass_is_duplicated_into_another_language_from_its_template(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "copy-language", |parish| {
        parish.template("Sunday Mass", "English");
        two_celebrations(parish, &["06:00"], &[]);
    });
    page.choose(&format!("the 06:00 Mass of {SAINTS}"), 2);
    // Languages are listed Cebuano, English, Tagalog.
    pick(&mut page, "button-Language: Cebuano", 1);
    assert_eq!(shown(&mut page), "Sunday Mass");
    in_add_mass(&mut page, |form, window, cx| form.focus_time(window, cx));
    typed(&mut page, "7 am");
    page.press("enter");
    done(&mut page);
    page.wait_toast(&format!("Added the 07:00 Mass of {SAINTS}."));
    let rows = page.group(Tab::Upcoming, "All Saints").rows;
    let made = rows.iter().find(|row| row.time == "07:00").expect("made");
    assert_eq!(made.language, Some("English"));
    page.close();
}

#[gpui::test]
fn a_double_press_duplicates_once_and_reuses_once(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-double", week);
    page.choose(&format!("the 06:00 Mass of {SAINTS}"), 2);
    typed(&mut page, "7 am");
    let gate = page.source.hold_writes();
    page.click("button-Duplicate Mass");
    page.click("button-Duplicate Mass");
    drop(gate);
    done(&mut page);
    page.wait_toast(&format!("Added the 07:00 Mass of {SAINTS}."));
    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 4);
    page.click("masses-plan-back");

    // The toast goes, as it would cover the foot of the taller dialog.
    page.vcx.executor().advance_clock(Duration::from_secs(10));
    settle(page.vcx);
    page.choose(SAINTS, 2);
    page.click(CONFIRM);
    let gate = page.source.hold_writes();
    page.click("button-Reuse 4 plans");
    page.click("button-Reuse 4 plans");
    drop(gate);
    done(&mut page);
    page.wait_toast("Reused 4 plans into All Souls.");
    assert_eq!(page.times(Tab::Upcoming, "All Souls").len(), 4);
    page.close();
}

#[gpui::test]
fn undo_is_refused_once_a_made_plan_was_edited(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-undo-edited", week);
    page.choose(SAINTS, 2);
    page.click(CONFIRM);
    page.click("button-Reuse 3 plans");
    done(&mut page);
    page.wait_toast("Reused 3 plans into All Souls.");
    let Key::Plan(made) = page.group(Tab::Upcoming, "All Souls").rows[0].key else {
        panic!("a plan");
    };
    change_plan(&mut page, made);
    page.click("button-Undo");
    page.wait_toast(
        "Nothing was undone to the plans reused into All Souls. \
         What was made has been changed since.",
    );
    assert_eq!(page.times(Tab::Upcoming, "All Souls").len(), 3);
    page.close();
}

#[gpui::test]
fn undo_pressed_while_another_change_saves_is_offered_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-undo-busy", week);
    // Several Masses, so that the list stays up.
    page.choose(SAINTS, 2);
    page.click(CONFIRM);
    page.click("button-Reuse 3 plans");
    done(&mut page);
    page.wait_toast("Reused 3 plans into All Souls.");
    let gate = page.source.hold_writes();
    page.choose(&format!("the 09:00 Mass of {SAINTS}"), 3);
    page.click("button-Undo");
    let said = "Ordo is still saving the last change. Undo once it has.".to_owned();
    assert!(page.toasts().contains(&said));
    drop(gate);
    page.close();
}

#[gpui::test]
fn two_masses_at_one_hour_are_told_apart_in_a_refusal(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "copy-alike", |parish| {
        two_celebrations(parish, &["06:00", "06:00"], &[]);
    });
    page.choose(SAINTS, 2);
    let masses = page.masses();
    let plan = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let plan = records.plans.plans().next().expect("plan");
        plan.id()
    });
    change_plan(&mut page, plan);
    page.click("button-Reuse 2 plans");
    wait_for(&mut page, "masses-form-error");
    let said = refusal(&mut page);
    assert!(said.contains(" of 2) has changed since"), "{said}");
    page.close();
}

#[gpui::test]
fn reuse_warns_of_a_mass_already_at_that_time(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "copy-same-time", |parish| {
        two_celebrations(parish, &["06:00"], &["06:00"]);
    });
    page.choose(SAINTS, 2);
    assert!(page.present("reuse-0-same-time"));
    page.close();
}

#[gpui::test]
fn quitting_and_presenting_ask_about_a_copy_not_yet_saved(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "copy-quit", week);
    page.choose(SAINTS, 2);
    page.click(CONFIRM);
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Discard what you typed?")
    );
    page.press("enter");

    let closed = page
        .vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    assert!(!closed);
    let said = page.shell.read_with(page.vcx, |shell, cx| {
        shell
            .overlays()
            .top_description(cx)
            .map(|text| text.to_string())
    });
    assert_eq!(
        said.as_deref(),
        Some("The plans reused from All Saints aren\u{2019}t saved. Quitting discards it.")
    );
    page.close();
}
