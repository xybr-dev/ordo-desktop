//! What the tab shows, and what its two dialogs make.

use ui::{
    environment::{EnvironmentChange, InterfaceScale, PreparationAppearance},
    overlay::Toast,
};

use super::*;
use crate::masses::templates::cards::archived_count;

#[gpui::test]
fn the_templates_tab_of_masses_shows_the_empty_list_and_no_fixture_rows(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-empty", Vec::new());
    shell.read_with(vcx, |shell, cx| {
        assert_eq!(shell.destination(), Destination::Masses);
        assert_eq!(shell.local_view(cx), Some("Templates"));
    });
    assert!(present(vcx, "templates-empty"));
    assert!(present(vcx, "templates-empty-create"));
    assert!(!present(vcx, "templates-tools"));
    assert!(!present(vcx, "viewer-title"));
    assert!(!present(vcx, "button-New Celebration"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn create_template_and_new_template_open_the_same_dialog(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-same-dialog", Vec::new());
    for opener in ["templates-empty-create", "templates-new"] {
        click(vcx, opener);
        settle(vcx);
        assert_eq!(dialog(&shell, vcx).as_deref(), Some("New template"));
        assert_eq!(refused(&shell, vcx).as_deref(), Some("Type a name first."));
        press(vcx, "escape");
        settle(vcx);
        assert_eq!(dialog(&shell, vcx), None);
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_new_template_has_the_chosen_language_and_the_six_default_sections(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-new", Vec::new());
    click(vcx, "templates-new");
    settle(vcx);
    click(vcx, "template-language");
    settle(vcx);
    // Another name of a language finds it.
    vcx.simulate_input("Ilonggo");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert!(!present(vcx, "template-picker-language"));
    click(vcx, "template-language");
    settle(vcx);
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("New template"));
    press(vcx, "shift-tab");
    name_it(vcx, "Misa sa Domingo");
    wait_toast(&shell, "Created Misa sa Domingo.", vcx);

    let made = stored(&shell, "Misa sa Domingo", vcx);
    assert_eq!(made.language(), "Hiligaynon");
    assert!(made.is_fallback(), "the first template of its language");
    let labels: Vec<_> = made
        .sections()
        .sections()
        .iter()
        .map(|section| (section.label().to_owned(), section.items().len()))
        .collect();
    assert_eq!(
        labels,
        [
            "Before Mass",
            "Introductory Rites",
            "Liturgy of the Word",
            "Liturgy of the Eucharist",
            "Concluding Rites",
            "After Mass",
        ]
        .map(|label| (label.to_owned(), 0))
    );
    assert!(focused(&shell, Some(made.id()), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_row_tells_its_role_language_slots_date_purpose_and_days_and_seasons(cx: &mut TestAppContext) {
    let mut sunday = draft("Sunday Mass", "Cebuano");
    sunday.details = TemplateDetails {
        purpose: Some("Every Sunday".to_owned()),
        days: BTreeSet::from([LiturgicalDay::Solemnity, LiturgicalDay::Sunday]),
        seasons: BTreeSet::from([Season::OrdinaryTime]),
        ..TemplateDetails::default()
    };
    let (dir, slot, shell, vcx) = parish(cx, "templates-row", vec![sunday]);
    let shown = row(&shell, "Sunday Mass", vcx);
    assert_eq!(shown.fallback.as_deref(), Some("Fallback for Cebuano"));
    assert_eq!(
        shown.detail,
        "Cebuano \u{b7} 2 slots \u{b7} edited today \u{b7} Every Sunday"
    );
    assert_eq!(shown.applies, ["Sunday", "Solemnity", "Ordinary Time"]);
    assert!(present(vcx, "chip-Fallback for Cebuano"));
    assert!(present(vcx, "chip-Ordinary Time"));
    assert!(!present(vcx, "chip-Archived"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn templates_are_ordered_by_name_ignoring_case(cx: &mut TestAppContext) {
    let drafts = ["beta", "Gamma", "Alpha"].map(|name| draft(name, "Cebuano"));
    let (dir, slot, shell, vcx) = parish(cx, "templates-order", drafts.into());
    assert_eq!(names(&shell, vcx), ["Alpha", "beta", "Gamma"]);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn archived_templates_show_only_when_asked_and_keep_duplicate_and_restore(cx: &mut TestAppContext) {
    let drafts = vec![draft("Kept", "Cebuano"), draft("Put away", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-archived", drafts);
    assert!(!present(vcx, "templates-show-archived"));
    choose(vcx, "Put away", 3);
    wait_toast(
        &shell,
        "Archived Put away. New Celebrations won\u{2019}t offer it.",
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Kept"]);
    let count = library(&shell, vcx).read_with(vcx, |library, cx| {
        archived_count(library.store().read(cx).list())
    });
    assert_eq!(count, 1);
    click(vcx, "templates-show-archived");
    settle(vcx);
    let away = row(&shell, "Put away", vcx);
    assert!(away.archived);
    let actions: Vec<_> = away.menu.iter().map(|(action, ..)| *action).collect();
    assert_eq!(
        actions,
        [
            RowAction::Edit,
            RowAction::Duplicate,
            RowAction::Restore,
            RowAction::History
        ]
    );
    assert!(present(vcx, "chip-Archived"));
    choose(vcx, "Put away", 2);
    wait_toast(&shell, "Restored Put away.", vcx);
    assert!(!present(vcx, "templates-show-archived"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_language_filter_lists_languages_in_use_and_says_when_it_hides_everything(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft("English Mass", "English"), draft("Misa", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-filter", drafts);
    archive_fallback(&shell, "Misa", vcx);
    click(vcx, "templates-language");
    settle(vcx);
    // All languages, then the two in use in Ordo's order.
    assert!(present(vcx, "choice-2"));
    assert!(!present(vcx, "choice-3"));
    click(vcx, "choice-1");
    settle(vcx);
    assert!(names(&shell, vcx).is_empty());
    assert!(present(vcx, "templates-none-in-language"));
    click(vcx, "templates-language");
    settle(vcx);
    click(vcx, "choice-2");
    settle(vcx);
    assert_eq!(names(&shell, vcx), ["English Mass"]);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_name_in_use_is_refused_while_typing(cx: &mut TestAppContext) {
    let drafts = vec![draft("Sunday Mass", "Cebuano"), draft("Other", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-names", drafts);
    // An archived template keeps its name.
    archive_fallback(&shell, "Sunday Mass", vcx);
    click(vcx, "templates-new");
    settle(vcx);
    vcx.simulate_input("  SUNDAY    mass ");
    settle(vcx);
    assert_eq!(
        refused(&shell, vcx).as_deref(),
        Some("That name is already used.")
    );
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("New template"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_offered_copy_name_is_selected_so_typing_replaces_it(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-offered-name", drafts);
    choose(vcx, "Misa", 1);

    vcx.simulate_input("Misa sa Gabii");
    settle(vcx);

    let typed = library(&shell, vcx).read_with(vcx, |library, cx| {
        library.naming().expect("dialog").read(cx).name(cx)
    });
    assert_eq!(typed, "Misa sa Gabii");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_duplicate_suggests_a_name_and_keeps_the_structure_in_another_language(
    cx: &mut TestAppContext,
) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Mass", "English")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-duplicate", drafts);
    choose(vcx, "Misa", 1);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Misa"));
    let (name, language) = library(&shell, vcx).read_with(vcx, |library, cx| {
        let dialog = library.naming().expect("dialog").read(cx);
        (dialog.name(cx), dialog.language())
    });
    assert_eq!((name.as_str(), language), ("Misa copy", "Cebuano"));
    let note = shell.read_with(vcx, |shell, cx| shell.overlays().top_description(cx));
    assert!(note.expect("a note").contains("keeps the structure"));
    click(vcx, "template-language");
    settle(vcx);
    vcx.simulate_input("English");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    press(vcx, "shift-tab");
    press(vcx, "enter");
    wait_toast(&shell, "Created Misa copy.", vcx);

    let (source, copy) = (
        stored(&shell, "Misa", vcx),
        stored(&shell, "Misa copy", vcx),
    );
    assert_eq!(copy.language(), "English");
    assert!(!copy.is_fallback(), "English had a template already");
    let shape = |template: &MassTemplate| {
        let sections = template.sections().sections().iter();
        sections
            .map(|section| {
                let items = section.items().iter().map(|item| item.title().to_owned());
                (section.label().to_owned(), items.collect::<Vec<_>>())
            })
            .collect::<Vec<_>>()
    };
    let ids = |template: &MassTemplate| {
        let sections = template.sections().sections().iter();
        sections.map(|section| section.id()).collect::<Vec<_>>()
    };
    assert_eq!(shape(&copy), shape(&source));
    assert!(ids(&copy).iter().all(|id| !ids(&source).contains(id)));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_fallback_cannot_be_chosen_again(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-menu", drafts);
    let held = row(&shell, "Misa", vcx).menu;
    assert_eq!(held[2].1, "Use as Cebuano fallback");
    assert!(held[2].2.is_disabled());
    assert!(row(&shell, "Other", vcx).menu[2].2.is_available());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_page_and_its_dialog_stay_inside_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let mut long = draft(
        "Sunday and Solemnity Mass in Cebuano for the whole parish",
        "Cebuano",
    );
    long.details.purpose = Some("Every Sunday and Solemnity, at all four Masses".to_owned());
    long.details.days = BTreeSet::from([LiturgicalDay::Sunday, LiturgicalDay::Solemnity]);
    let name = long.name.clone();
    let (dir, slot, shell, vcx) = parish(cx, "templates-narrow", vec![long]);
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    shell.read_with(vcx, |shell, _| {
        let scale = shell.environment().preferences().scale;
        assert_eq!(scale, InterfaceScale::Percent200);
    });
    let inside = |vcx: &mut VisualTestContext, selector: &'static str| {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(
            bounds.left() >= px(0.0) && bounds.top() >= px(0.0),
            "{selector}"
        );
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
        assert!(
            bounds.bottom() <= px(768.0),
            "{selector} is below the window"
        );
    };
    let trigger: &'static str = format!("button-More actions for {name}").leak();
    inside(vcx, "templates-new");
    inside(vcx, format!("template-row-{name}").leak());
    inside(vcx, trigger);
    click(vcx, trigger);
    settle(vcx);
    for selector in ["choice-0", "choice-1", "choice-2", "choice-3"] {
        inside(vcx, selector);
    }
    click(vcx, "choice-1");
    settle(vcx);
    inside(vcx, "button-Create copy");
    inside(vcx, "button-Cancel");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_copy_the_language_filter_would_hide_clears_the_filter(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Mass", "English")];
    let (dir, slot, shell, vcx) = parish(cx, "templates-filtered-copy", drafts);
    click(vcx, "templates-language");
    settle(vcx);
    click(vcx, "choice-1");
    settle(vcx);
    assert_eq!(names(&shell, vcx), ["Misa"]);
    choose(vcx, "Misa", 1);
    click(vcx, "template-language");
    settle(vcx);
    vcx.simulate_input("English");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    press(vcx, "shift-tab");
    press(vcx, "enter");
    wait_toast(&shell, "Created Misa copy.", vcx);
    assert_eq!(names(&shell, vcx), ["Mass", "Misa", "Misa copy"]);
    let copy = stored(&shell, "Misa copy", vcx).id();
    assert!(focused(&shell, Some(copy), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_arrow_keys_keep_the_highlighted_language_in_view(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-language-keys", Vec::new());
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    shell.read_with(vcx, |shell, _| {
        let scale = shell.environment().preferences().scale;
        assert_eq!(scale, InterfaceScale::Percent200);
    });
    click(vcx, "templates-new");
    settle(vcx);
    click(vcx, "template-language");
    settle(vcx);
    let in_view = |vcx: &mut VisualTestContext, at: usize| {
        let row = vcx
            .debug_bounds(format!("template-pick-row-{at}").leak())
            .expect("drawn");
        let body = vcx.debug_bounds("overlay-body-New template").expect("body");
        assert!(
            row.top() >= body.top() && row.bottom() <= body.bottom(),
            "row {at}: {row:?} inside {body:?}"
        );
    };
    let last = domain::song_library::languages().len() - 1;
    press(vcx, "up");
    settle(vcx);
    in_view(vcx, last);
    press(vcx, "down");
    settle(vcx);
    in_view(vcx, 0);
    for at in 1..=last {
        press(vcx, "down");
        settle(vcx);
        in_view(vcx, at);
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn both_appearances_draw_the_rows_and_the_dialog(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-looks", vec![draft("Misa", "Cebuano")]);
    for appearance in [PreparationAppearance::Light, PreparationAppearance::Dark] {
        shell.update(vcx, |shell, cx| {
            shell.change_from_settings(EnvironmentChange::SetAppearance(appearance), cx);
        });
        settle(vcx);
        assert!(present(vcx, "template-row-Misa"), "{appearance:?}");
        assert!(present(vcx, "templates-tools"), "{appearance:?}");
        choose(vcx, "Misa", 1);
        assert!(present(vcx, "template-name-dialog"), "{appearance:?}");
        press(vcx, "escape");
        settle(vcx);
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_confirmation_leaves_with_its_page_and_a_failure_stays(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Old", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "toast-page", drafts);
    let report = |shell: &Entity<ShellView>, cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| {
            let overlays = shell.overlays();
            overlays.notify(Toast::confirmation("Done."), cx);
            overlays.notify(Toast::failure("Not done."), cx);
        });
        settle(cx);
    };
    // Another local view.
    report(&shell, vcx);
    click(vcx, "tab-0");
    settle(vcx);
    assert_eq!(toasts(&shell, vcx), ["Not done."]);
    // Another destination.
    report(&shell, vcx);
    vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(Destination::Themes, window, cx))
    });
    settle(vcx);
    assert_eq!(toasts(&shell, vcx), ["Not done."]);
    close(vcx, &slot, &dir);
}
