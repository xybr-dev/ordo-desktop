//! T3.8 end to end: a Mass is filled, put in order by mouse and by keyboard,
//! and kept through every layout and a reopening of the parish.

use domain::{
    identity::MassPlanId,
    mass_planning::{ItemContent, PlanItem},
    private_text::PrivateText,
};
use gpui::{SharedString, TestAppContext, px};
use storage::MassPlanContent;
use ui::environment::InterfaceScale;

use super::{
    forms::typed,
    planner::{
        LAYOUTS, content, drag, goes_round_the_regions, lay_out, open_early, revisions,
        save_elsewhere, wait_saved,
    },
    *,
};
use crate::{library::binding::Input, masses::item_editors::Slot};

/// Sections and the names of their items, in order.
type Expected<'a> = &'a [(&'a str, &'a [&'a str])];

fn held(content: &MassPlanContent) -> Vec<(String, Vec<String>)> {
    let sections = content.sections.sections().iter();
    sections
        .map(|section| {
            let items = section.items().iter();
            let items = items.map(|item| item.title().for_operator().to_owned());
            (section.label().to_owned(), items.collect())
        })
        .collect()
}

fn owned(expected: Expected<'_>) -> Vec<(String, Vec<String>)> {
    let sections = expected.iter();
    sections
        .map(|(label, items)| {
            let items = items.iter().map(|item| (*item).to_owned());
            ((*label).to_owned(), items.collect())
        })
        .collect()
}

#[track_caller]
fn top(page: &mut Opened<'_>, selector: String) -> gpui::Pixels {
    let bounds = page.vcx.debug_bounds(selector.clone().leak());
    bounds.unwrap_or_else(|| panic!("no {selector}")).top()
}

/// Waits until the plan is stored as `expected`, then checks that the outline
/// shows the same, in the same order, with each section's count.
#[track_caller]
fn check(page: &mut Opened<'_>, plan: MassPlanId, expected: Expected<'_>) {
    let wanted = owned(expected);
    let mut seen = Vec::new();
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        seen = held(&content(page, plan));
        if seen == wanted {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(seen, wanted);
    wait_saved(page);
    let mut above = px(0.0);
    for (section, items) in expected {
        let count = format!("outline-items-{section}-{}", items.len());
        assert!(page.present(&count), "{count}");
        let header = format!("outline-section-{section}");
        let rows = items.iter().map(|item| format!("outline-item-{item}"));
        for row in std::iter::once(header).chain(rows) {
            let at = top(page, row.clone());
            assert!(at > above, "{row} is out of order");
            above = at;
        }
    }
}

/// Toasts go, so that none covers what is pressed next.
fn clear_toasts(page: &mut Opened<'_>) {
    page.vcx.executor().advance_clock(Duration::from_secs(10));
    settle(page.vcx);
}

/// Adds a Hold to `section` and types its name over.
fn add_named(page: &mut Opened<'_>, section: &str, name: &str) {
    page.click(&format!("outline-section-{section}"));
    page.click("button-Add");
    page.click("choice-5");
    typed(page, name);
    wait_saved(page);
    clear_toasts(page);
}

fn name_input(page: &mut Opened<'_>, plan: MassPlanId, title: &str) -> Input {
    let stored = content(page, plan);
    let mut items = stored.sections.sections().iter().flat_map(|at| at.items());
    let found = items.find(|item| item.title().for_operator() == title);
    let id = found.expect("item").id();
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        let input = planner.read(cx).editors.input_of(Slot::Name(id));
        input.expect("drawn")
    })
}

fn value(page: &mut Opened<'_>, input: &Input) -> SharedString {
    page.vcx.update(|_, cx| input.value(cx))
}

/// Looks for `selector` in the outline, opening its slideover if it has none
/// of its own place.
#[track_caller]
fn in_outline(page: &mut Opened<'_>, outline: bool, selector: &str) {
    if !outline {
        page.click("plan-open-Outline");
    }
    assert!(page.present(selector), "no {selector}");
    if !outline {
        page.press("escape");
    }
}

/// How far the middle pane's and the outline's content is scrolled.
#[track_caller]
fn scrolled(page: &mut Opened<'_>) -> [gpui::Pixels; 2] {
    let middle = top(page, "plan-item-pane".to_owned()) - top(page, "plan-middle".to_owned());
    let outline = top(page, "outline-scroller".to_owned()) - top(page, "outline-lead".to_owned());
    [middle, outline]
}

const FILLED: Expected<'static> = &[
    ("Before Mass", &["Entrance Song"]),
    ("Introductory Rites", &["Gather"]),
    ("Liturgy of the Word", &["Word"]),
    ("Liturgy of the Eucharist", &["Table"]),
    ("Concluding Rites", &["Send"]),
    ("After Mass", &["Close"]),
];

const ORDERED: Expected<'static> = &[
    ("Before Mass", &["Entrance Song"]),
    ("After Mass", &["Close"]),
    ("Introductory Rites", &["Word"]),
    ("Liturgy of the Word", &[]),
    ("Concluding Rites", &[]),
    ("Liturgy of the Eucharist", &["Send", "Gather", "Table"]),
];

#[gpui::test]
fn a_mass_is_filled_ordered_and_kept_through_every_layout(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "structure", week);
    let plan = week.early;
    open_early(&mut page);

    for (section, name) in [
        ("Introductory Rites", "Gather"),
        ("Liturgy of the Word", "Word"),
        ("Liturgy of the Eucharist", "Table"),
        ("Concluding Rites", "Send"),
        ("After Mass", "Close"),
    ] {
        add_named(&mut page, section, name);
    }
    check(&mut page, plan, FILLED);

    // By mouse: an item into another section, then a section.
    drag(&mut page, "outline-item-Gather", "outline-item-Table");
    check(
        &mut page,
        plan,
        &[
            ("Before Mass", &["Entrance Song"]),
            ("Introductory Rites", &[]),
            ("Liturgy of the Word", &["Word"]),
            ("Liturgy of the Eucharist", &["Gather", "Table"]),
            ("Concluding Rites", &["Send"]),
            ("After Mass", &["Close"]),
        ],
    );
    clear_toasts(&mut page);
    drag(
        &mut page,
        "outline-grip-After Mass",
        "outline-section-Introductory Rites",
    );
    check(
        &mut page,
        plan,
        &[
            ("Before Mass", &["Entrance Song"]),
            ("After Mass", &["Close"]),
            ("Introductory Rites", &[]),
            ("Liturgy of the Word", &["Word"]),
            ("Liturgy of the Eucharist", &["Gather", "Table"]),
            ("Concluding Rites", &["Send"]),
        ],
    );
    clear_toasts(&mut page);

    // By keyboard: an item up into the section before, a section up, and an
    // item down into the section after.
    page.click("outline-item-Word");
    page.press("alt-up");
    wait_saved(&mut page);
    clear_toasts(&mut page);
    page.click("outline-section-Concluding Rites");
    page.press("alt-up");
    wait_saved(&mut page);
    clear_toasts(&mut page);
    page.click("outline-item-Send");
    page.press("alt-down");
    check(&mut page, plan, ORDERED);
    clear_toasts(&mut page);

    // Removed, and brought back by the toast's Undo.
    page.click("outline-item-Table");
    page.press("delete");
    check(
        &mut page,
        plan,
        &[
            ("Before Mass", &["Entrance Song"]),
            ("After Mass", &["Close"]),
            ("Introductory Rites", &["Word"]),
            ("Liturgy of the Word", &[]),
            ("Concluding Rites", &[]),
            ("Liturgy of the Eucharist", &["Send", "Gather"]),
        ],
    );
    page.click("button-Undo");
    check(&mut page, plan, ORDERED);
    assert!(page.present("outline-selected-Table"));
    clear_toasts(&mut page);

    for (width, height, scale, outline, inspector) in LAYOUTS {
        lay_out(&mut page, width, height, scale);
        goes_round_the_regions(&mut page, outline, inspector);
    }

    // A name typed just before the window changes is kept and saved once.
    lay_out(&mut page, 1920.0, 1080.0, InterfaceScale::Percent100);
    page.click("outline-item-Table");
    let input = name_input(&mut page, plan, "Table");
    let before = revisions(&mut page, plan);
    page.vcx.update(|window, cx| input.focus(window, cx));
    settle(page.vcx);
    page.press("end");
    typed(&mut page, " set");
    for (width, height, scale, outline, inspector) in LAYOUTS {
        lay_out(&mut page, width, height, scale);
        let held = value(&mut page, &input);
        assert_eq!(held.as_ref(), "Table set", "{width} {scale:?}");
        in_outline(&mut page, outline, "outline-selected-Table set");
        if !inspector {
            page.click("plan-open-Inspector");
            assert!(page.present("plan-inspector"));
            page.press("escape");
        }
    }
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, plan), before + 1);

    let stored = content(&mut page, plan);
    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    lay_out(&mut page, 1920.0, 1080.0, InterfaceScale::Percent100);
    open_early(&mut page);
    assert_eq!(content(&mut page, plan), stored);
    check(
        &mut page,
        plan,
        &[
            ("Before Mass", &["Entrance Song"]),
            ("After Mass", &["Close"]),
            ("Introductory Rites", &["Word"]),
            ("Liturgy of the Word", &[]),
            ("Concluding Rites", &[]),
            ("Liturgy of the Eucharist", &["Send", "Gather", "Table set"]),
        ],
    );

    // Far more than fits, so that both panes scroll.
    let mut long = content(&mut page, plan);
    let first = long.sections.sections()[0].id();
    for _ in 0..100 {
        let id = MassItemId::from_entity(fresh_entity());
        let item = PlanItem::added(id, PrivateText::from("Hold"), ItemContent::Hold);
        let added = long.sections.add_item(first, 1, item.expect("item"));
        added.expect("added");
    }
    save_elsewhere(&mut page, plan, long);
    let before = revisions(&mut page, plan);
    page.click("outline-section-Before Mass");
    page.press("end");
    page.click("plan-item-pane");
    page.press("pagedown");
    let kept = scrolled(&mut page);
    assert!(kept.iter().all(|by| *by > px(0.0)), "{kept:?}");

    for (width, height, scale, outline, _) in LAYOUTS {
        lay_out(&mut page, width, height, scale);
        let middle = top(&mut page, "plan-middle".to_owned());
        assert!(
            middle < top(&mut page, "plan-item-pane".to_owned()),
            "the middle pane went back to its top at {width} {scale:?}"
        );
        in_outline(&mut page, outline, "outline-selected-Before Mass");
    }
    lay_out(&mut page, 1920.0, 1080.0, InterfaceScale::Percent100);
    assert_eq!(scrolled(&mut page), kept);
    assert_eq!(revisions(&mut page, plan), before);
    page.close();
}
