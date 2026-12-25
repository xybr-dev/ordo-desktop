//! The outline over a plain item type, which knows nothing of templates.

use std::{cell::RefCell, rc::Rc, time::Duration};

use domain::{
    identity::{EntityId, MassItemId, MassSectionId},
    mass_sections::{MassItem, MassSections, SectionDraft},
};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, px, size,
};
use ui::environment::{InterfaceScale, UiEnvironment, UiPreferences};

use super::{
    Addition, Change, Described, Destination, Host, Outline, Step,
    moves::{destination, drop_on_item, drop_on_section, drop_section, step_item, step_section},
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Plain {
    id: MassItemId,
    name: String,
}

impl MassItem for Plain {
    fn id(&self) -> MassItemId {
        self.id
    }
}

fn entity(n: u8) -> EntityId {
    EntityId::from_random_bytes([n; 16])
}

fn section(n: u8) -> MassSectionId {
    MassSectionId::from_entity(entity(n))
}

fn item(n: u8) -> MassItemId {
    MassItemId::from_entity(entity(n + 100))
}

/// **Opening** holds One and Two, **Middle** is empty, **Closing** holds Three.
fn structure() -> MassSections<Plain> {
    let labels = ["Opening", "Middle", "Closing"];
    let drafts = (1..).zip(labels);
    let drafts = drafts.map(|(n, label)| SectionDraft::new(section(n), label));
    let mut sections = MassSections::new(drafts.collect()).expect("sections");
    for (n, at, index, name) in [(1, 1, 0, "One"), (2, 1, 1, "Two"), (3, 3, 0, "Three")] {
        let plain = Plain {
            id: item(n),
            name: name.to_owned(),
        };
        sections.add_item(section(at), index, plain).expect("added");
    }
    sections
}

fn names(sections: &MassSections<Plain>) -> Vec<(String, Vec<String>)> {
    let all = sections.sections().iter();
    all.map(|section| {
        let items = section.items().iter().map(|item| item.name.clone());
        (section.label().to_owned(), items.collect())
    })
    .collect()
}

fn holds(sections: &MassSections<Plain>, expected: [(&str, &[&str]); 3]) {
    let expected: Vec<(String, Vec<String>)> = expected
        .iter()
        .map(|(label, items)| {
            let items = items.iter().map(|item| (*item).to_owned());
            ((*label).to_owned(), items.collect())
        })
        .collect();
    assert_eq!(names(sections), expected);
}

#[test]
fn a_step_past_the_edge_of_a_section_crosses_into_the_next() {
    let sections = structure();
    let to = |n, index| {
        Some(Destination {
            section: section(n),
            index,
        })
    };
    assert_eq!(step_item(&sections, item(2), Step::Down), to(2, 0));
    assert_eq!(step_item(&sections, item(3), Step::Up), to(2, 0));
    assert_eq!(step_item(&sections, item(2), Step::Up), to(1, 0));
    assert_eq!(step_item(&sections, item(1), Step::Up), None);
    assert_eq!(step_item(&sections, item(3), Step::Down), None);
    assert_eq!(step_section(&sections, section(1), Step::Up), None);
    assert_eq!(step_section(&sections, section(1), Step::Down), Some(1));
    assert_eq!(step_section(&sections, section(3), Step::Down), None);
}

#[test]
fn a_drop_lands_before_or_after_what_it_is_dropped_on() {
    let sections = structure();
    let to = |n, index| {
        Some(Destination {
            section: section(n),
            index,
        })
    };
    assert_eq!(drop_on_item(&sections, item(1), item(2), true), to(1, 1));
    assert_eq!(drop_on_item(&sections, item(1), item(2), false), None);
    assert_eq!(drop_on_item(&sections, item(3), item(1), false), to(1, 0));
    assert_eq!(drop_on_section(&sections, item(1), section(1)), to(1, 1));
    assert_eq!(drop_on_section(&sections, item(2), section(1)), None);
    assert_eq!(drop_on_section(&sections, item(2), section(2)), to(2, 0));
    assert_eq!(
        drop_section(&sections, section(1), section(3), true),
        Some(2)
    );
    assert_eq!(
        drop_section(&sections, section(3), section(1), false),
        Some(0)
    );
    assert_eq!(drop_section(&sections, section(1), section(2), false), None);
}

#[test]
fn add_goes_after_the_selected_item_or_to_the_end_of_the_target() {
    let sections = structure();
    let to = |n, index| {
        Some(Destination {
            section: section(n),
            index,
        })
    };
    assert_eq!(destination(&sections, Some(item(1)), None), to(1, 1));
    assert_eq!(destination(&sections, None, Some(section(1))), to(1, 2));
    assert_eq!(destination(&sections, None, None), None);
}

/// An owner that keeps the structure in memory.
struct Owner {
    outline: Entity<Outline<Plain>>,
    content: Rc<RefCell<MassSections<Plain>>>,
    /// Every change the outline asked for, in words.
    asked: Rc<RefCell<Vec<String>>>,
    scale: InterfaceScale,
}

impl Render for Owner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let environment = UiEnvironment::new(
            UiPreferences {
                scale: self.scale,
                ..UiPreferences::default()
            },
            ui::environment::ResolvedAppearance::Light,
        );
        let pane: AnyElement = self
            .outline
            .update(cx, |outline, cx| outline.render(environment, window, cx));
        div()
            .w(px(420.0 * self.scale.percent() as f32 / 100.0))
            .h_full()
            .child(pane)
    }
}

fn host(content: Rc<RefCell<MassSections<Plain>>>, asked: Rc<RefCell<Vec<String>>>) -> Host<Plain> {
    let read = content.clone();
    Host {
        title: "Outline".into(),
        sections: Rc::new(move |_| read.borrow().clone()),
        describe: Rc::new(|item: &Plain| Described {
            title: item.name.clone().into(),
            kind: "Plain item",
            icon: ui::assets::icon::SQUARE,
            note: None,
            mark: None,
        }),
        retitle: Rc::new(|item: &Plain, name: &str| {
            if name.trim().is_empty() {
                return Err("An item needs a name".into());
            }
            Ok(Plain {
                name: name.to_owned(),
                ..item.clone()
            })
        }),
        additions: vec![
            Addition {
                label: "Thing",
                icon: ui::assets::icon::SQUARE,
                make: Ok(Rc::new(|id| {
                    Some(Plain {
                        id,
                        name: "Thing".to_owned(),
                    })
                })),
            },
            Addition {
                label: "Link",
                icon: ui::assets::icon::LINK,
                make: Err("Links arrive later".into()),
            },
        ],
        apply: Rc::new(move |change, _| {
            let (edit, words) = match change {
                Change::Settled => return true,
                Change::Structure { edit, done, .. } => (edit, done.to_string()),
                Change::Typing(edit) => (edit, "typing".to_owned()),
            };
            asked.borrow_mut().push(words);
            edit.apply(&mut content.borrow_mut()).is_ok()
        }),
    }
}

fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<Owner>,
    Entity<Outline<Plain>>,
    &mut VisualTestContext,
) {
    cx.update(crate::init_ui).expect("ui");
    let (owner, cx) = cx.add_window_view(|window, cx| {
        let content = Rc::new(RefCell::new(structure()));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let host = host(content.clone(), asked.clone());
        let outline = cx.new(|cx| Outline::new(host, cx));
        cx.observe(&outline, |_, _, cx| cx.notify()).detach();
        window.activate_window();
        Owner {
            outline,
            content,
            asked,
            scale: InterfaceScale::Percent100,
        }
    });
    cx.simulate_resize(size(px(1366.0), px(768.0)));
    settle(cx);
    let outline = owner.read_with(cx, |owner, _| owner.outline.clone());
    (owner, outline, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split_whitespace() {
        let keystroke = gpui::Keystroke::parse(key).expect("key");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> gpui::Bounds<gpui::Pixels> {
    let selector: &'static str = selector.to_owned().leak();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn drawn(cx: &mut VisualTestContext, selector: &str) -> bool {
    cx.debug_bounds(selector.to_owned().leak()).is_some()
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
}

/// Clicks the name of a row, clear of its handle, caret and menu.
fn click_row(cx: &mut VisualTestContext, selector: &str) {
    let mut at = bounds(cx, selector).center();
    at.x -= px(20.0);
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
}

fn drag(cx: &mut VisualTestContext, from: &str, to: gpui::Point<gpui::Pixels>, rest: Duration) {
    let start = bounds(cx, from).center();
    let held = Some(MouseButton::Left);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + gpui::point(px(12.0), px(12.0)),
        held,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(to, held, Modifiers::default());
    cx.run_until_parked();
    cx.executor().advance_clock(rest);
    settle(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    settle(cx);
}

fn content(owner: &Entity<Owner>, cx: &mut VisualTestContext) -> MassSections<Plain> {
    owner.read_with(cx, |owner, _| owner.content.borrow().clone())
}

fn focused(outline: &Entity<Outline<Plain>>, id: EntityId, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| outline.read(cx).is_focused(id, window))
}

#[gpui::test]
fn every_section_shows_and_a_header_takes_the_insertion_target(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    for label in ["Opening", "Middle", "Closing"] {
        assert!(drawn(vcx, &format!("outline-section-{label}")));
    }
    assert!(drawn(vcx, &format!("outline-empty-{}", entity(2))));
    click_row(vcx, "outline-item-One");
    assert_eq!(outline.read_with(vcx, |o, _| o.selected()), Some(item(1)));
    click_row(vcx, "outline-section-Closing");
    outline.read_with(vcx, |o, _| {
        assert_eq!(o.selected(), None);
        assert_eq!(o.target(), Some(section(3)));
    });
}

#[gpui::test]
fn the_caret_and_the_arrow_keys_only_open_and_close(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    click(vcx, "button-Collapse Opening");
    assert!(!drawn(vcx, "outline-item-One"));
    outline.read_with(vcx, |o, _| {
        assert!(o.is_closed(section(1)));
        assert_eq!(o.target(), None, "the caret chooses nothing");
    });
    assert!(focused(&outline, section(1).entity(), vcx));
    press(vcx, "right");
    assert!(drawn(vcx, "outline-item-One"));
    press(vcx, "left");
    assert!(!drawn(vcx, "outline-item-One"));
    click(vcx, "button-Expand all");
    assert!(drawn(vcx, "outline-item-One"));
    click(vcx, "button-Collapse all");
    assert!(!drawn(vcx, "outline-item-One") && !drawn(vcx, "outline-item-Three"));
}

#[gpui::test]
fn alt_arrows_move_the_focused_item_or_section_and_delete_removes_an_item(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-Two");
    press(vcx, "alt-down");
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One"]),
            ("Middle", &["Two"]),
            ("Closing", &["Three"]),
        ],
    );
    assert!(focused(&outline, item(2).entity(), vcx));
    press(vcx, "alt-up");
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One", "Two"]),
            ("Middle", &[]),
            ("Closing", &["Three"]),
        ],
    );
    press(vcx, "delete");
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One"]),
            ("Middle", &[]),
            ("Closing", &["Three"]),
        ],
    );
    assert!(
        focused(&outline, item(1).entity(), vcx),
        "the item above takes the keyboard"
    );
    press(vcx, "down");
    press(vcx, "alt-up");
    holds(
        &content(&owner, vcx),
        [
            ("Middle", &[]),
            ("Opening", &["One"]),
            ("Closing", &["Three"]),
        ],
    );
    press(vcx, "delete");
    assert_eq!(content(&owner, vcx).sections().len(), 3);
}

#[gpui::test]
fn the_arrows_move_focus_without_choosing_anything(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-section-Opening");
    press(vcx, "down down");
    assert!(focused(&outline, item(2).entity(), vcx));
    assert_eq!(outline.read_with(vcx, |o, _| o.selected()), None);
    press(vcx, "enter");
    assert_eq!(outline.read_with(vcx, |o, _| o.selected()), Some(item(2)));
    press(vcx, "end");
    assert!(focused(&outline, item(3).entity(), vcx));
}

#[gpui::test]
fn renaming_is_in_place_and_refuses_a_blank_or_repeated_name(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-section-Middle");
    press(vcx, "f2");
    vcx.simulate_input("Closing");
    settle(vcx);
    assert_eq!(
        outline.read_with(vcx, |o, _| o.rename_refusal()).as_deref(),
        Some("Another section is already called Closing")
    );
    assert_eq!(content(&owner, vcx).sections()[1].label(), "Middle");
    press(vcx, "enter");
    assert!(drawn(vcx, "outline-rename"), "a refused name stays open");
    press(vcx, "ctrl-a delete");
    assert_eq!(
        outline.read_with(vcx, |o, _| o.rename_refusal()).as_deref(),
        Some("A section needs a name")
    );
    vcx.simulate_input("Word");
    settle(vcx);
    press(vcx, "enter");
    assert!(!drawn(vcx, "outline-rename"));
    assert_eq!(content(&owner, vcx).sections()[1].label(), "Word");
    assert!(focused(&outline, section(2).entity(), vcx));

    press(vcx, "f2");
    vcx.simulate_input("Wor");
    settle(vcx);
    press(vcx, "escape");
    assert_eq!(content(&owner, vcx).sections()[1].label(), "Word");
    assert!(focused(&outline, section(2).entity(), vcx));
}

#[gpui::test]
fn delete_and_alt_arrows_do_nothing_while_a_name_is_typed(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    press(vcx, "f2");
    press(vcx, "alt-down delete down");
    assert!(drawn(vcx, "outline-rename"));
    assert_eq!(content(&owner, vcx).sections()[0].items().len(), 2);
    assert_eq!(content(&owner, vcx).sections()[0].items()[0].id, item(1));
}

/// The item selected, then the section selected.
fn chosen(
    outline: &Entity<Outline<Plain>>,
    cx: &mut VisualTestContext,
) -> (Option<MassItemId>, Option<MassSectionId>) {
    outline.read_with(cx, |o, _| (o.selected(), o.target()))
}

/// Opens **Add** and takes the choice at `at`: 0 is a Thing, 1 a Link.
fn add(cx: &mut VisualTestContext, at: usize) {
    click(cx, "button-Add");
    click(cx, &format!("choice-{at}"));
}

/// Whether the mark of the new item's place is between these two rows.
fn marked_between(cx: &mut VisualTestContext, above: &str, below: &str) -> bool {
    let (place, above, below) = (
        bounds(cx, "outline-place"),
        bounds(cx, above),
        bounds(cx, below),
    );
    place.top() >= above.bottom() && place.bottom() <= below.top()
}

#[gpui::test]
fn the_first_section_is_selected_from_the_start(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    assert_eq!(chosen(&outline, vcx), (None, Some(section(1))));
}

#[gpui::test]
fn add_opens_a_menu_that_says_below_which_item_and_marks_the_place(cx: &mut TestAppContext) {
    let (_, _, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    assert!(!drawn(vcx, "outline-place"));
    click(vcx, "button-Add");
    assert!(drawn(vcx, "selection-heading-Below One"));
    assert!(marked_between(vcx, "outline-item-One", "outline-item-Two"));
    press(vcx, "escape");
    assert!(!drawn(vcx, "choice-0") && !drawn(vcx, "outline-place"));
    // The keyboard is back on **Add**.
    press(vcx, "enter");
    assert!(drawn(vcx, "selection-heading-Below One"));
}

#[gpui::test]
fn each_new_item_goes_below_the_selected_one_and_is_selected(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    for name in ["Bell", "Chime"] {
        add(vcx, 0);
        vcx.simulate_input(name);
        settle(vcx);
        press(vcx, "enter");
        let selected = chosen(&outline, vcx).0.expect("selected");
        assert!(focused(&outline, selected.entity(), vcx));
    }
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One", "Bell", "Chime", "Two"]),
            ("Middle", &[]),
            ("Closing", &["Three"]),
        ],
    );
    let asked = owner.read_with(vcx, |owner, _| owner.asked.borrow().clone());
    assert_eq!(asked[0], "Thing added to Opening");
}

#[gpui::test]
fn with_a_section_selected_the_new_item_goes_to_its_end(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    click_row(vcx, "outline-section-Opening");
    click(vcx, "button-Collapse Opening");
    click(vcx, "button-Add");
    assert!(drawn(vcx, "selection-heading-At the end of Opening"));
    assert!(marked_between(
        vcx,
        "outline-item-Two",
        "outline-section-Middle"
    ));
    click(vcx, "choice-0");
    press(vcx, "enter");
    click_row(vcx, "outline-section-Middle");
    click(vcx, "button-Add");
    let empty = format!("outline-empty-{}", entity(2));
    assert!(marked_between(vcx, &empty, "outline-section-Closing"));
    click(vcx, "choice-0");
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One", "Two", "Thing"]),
            ("Middle", &["Thing"]),
            ("Closing", &["Three"]),
        ],
    );
}

#[gpui::test]
fn the_add_menu_is_used_from_the_keyboard_and_a_kind_not_ready_adds_nothing(
    cx: &mut TestAppContext,
) {
    let (owner, _, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    click(vcx, "button-Add");
    assert!(drawn(vcx, "choice-unavailable"), "it says why");
    press(vcx, "down enter");
    assert!(drawn(vcx, "choice-1"), "nothing was chosen");
    assert_eq!(content(&owner, vcx).sections()[0].items().len(), 2);
    press(vcx, "up enter");
    assert!(!drawn(vcx, "choice-0"));
    assert_eq!(content(&owner, vcx).sections()[0].items().len(), 3);
}

#[gpui::test]
fn after_a_removal_the_nearest_row_is_selected_and_what_comes_back_is(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    press(vcx, "delete");
    assert_eq!(chosen(&outline, vcx), (Some(item(2)), None));
    change(&owner, vcx, |content| {
        let one = Plain {
            id: item(1),
            name: "One".to_owned(),
        };
        content.add_item(section(1), 0, one).expect("back");
    });
    assert_eq!(chosen(&outline, vcx), (Some(item(1)), None));
    assert!(focused(&outline, item(1).entity(), vcx), "the keyboard too");
    // From another row's menu: the item above, and at last the header.
    click(vcx, "button-Actions for Two");
    press(vcx, "end enter");
    assert_eq!(chosen(&outline, vcx), (Some(item(1)), None));
    press(vcx, "delete");
    assert_eq!(chosen(&outline, vcx), (None, Some(section(1))));
}

#[gpui::test]
fn what_comes_back_leaves_a_keyboard_that_had_walked_away(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    press(vcx, "delete");
    press(vcx, "down");
    change(&owner, vcx, |content| {
        let one = Plain {
            id: item(1),
            name: "One".to_owned(),
        };
        content.add_item(section(1), 0, one).expect("back");
    });
    assert_eq!(chosen(&outline, vcx), (Some(item(1)), None));
    assert!(focused(&outline, section(2).entity(), vcx));
}

#[gpui::test]
fn after_an_addition_is_undone_adding_again_lands_in_the_same_place(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    add(vcx, 0);
    press(vcx, "enter");
    let added = chosen(&outline, vcx).0.expect("selected");
    change(&owner, vcx, |content| {
        content.remove_item(added).expect("undone");
    });
    assert_eq!(chosen(&outline, vcx), (Some(item(1)), None));
    add(vcx, 0);
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One", "Thing", "Two"]),
            ("Middle", &[]),
            ("Closing", &["Three"]),
        ],
    );
}

/// The second click of a double click, on the name in `selector`.
fn second_click(cx: &mut VisualTestContext, selector: &str) {
    let mut at = bounds(cx, selector).center();
    at.x = bounds(cx, selector).left() + px(100.0);
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    settle(cx);
}

#[gpui::test]
fn the_second_click_on_a_kind_leaves_the_row_under_it_alone(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    add(vcx, 0);
    let added = chosen(&outline, vcx).0.expect("selected");
    for row in ["outline-item-Three", "outline-section-Closing"] {
        second_click(vcx, row);
        assert_eq!(chosen(&outline, vcx), (Some(added), None), "{row}");
    }
    // The new item's name is still being typed.
    assert!(drawn(vcx, "outline-rename"));
    vcx.simulate_input("Bell");
    settle(vcx);
    press(vcx, "enter");
    assert_eq!(content(&owner, vcx).sections()[0].items()[1].name, "Bell");
}

#[gpui::test]
fn closing_the_section_of_the_selected_item_selects_its_header(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    click(vcx, "button-Collapse Closing");
    assert_eq!(chosen(&outline, vcx), (Some(item(1)), None), "another one");
    click(vcx, "button-Collapse Opening");
    assert_eq!(chosen(&outline, vcx), (None, Some(section(1))));
    click(vcx, "button-Expand all");
    click_row(vcx, "outline-item-Three");
    click(vcx, "button-Collapse all");
    assert_eq!(chosen(&outline, vcx), (None, Some(section(3))));
}

#[gpui::test]
fn cancelling_add_closes_a_section_that_add_opened(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-section-Opening");
    click(vcx, "button-Collapse Opening");
    click(vcx, "button-Add");
    assert!(drawn(vcx, "outline-item-Two"));
    press(vcx, "escape");
    assert!(!drawn(vcx, "outline-item-Two"));
    // A press on a row it opened is no cancel: the row stays to be chosen.
    click(vcx, "button-Add");
    let row = bounds(vcx, "outline-item-Two");
    let at = gpui::point(row.left() + px(100.0), row.center().y);
    vcx.simulate_click(at, Modifiers::default());
    settle(vcx);
    assert!(!drawn(vcx, "choice-0"));
    assert!(drawn(vcx, "outline-item-Two"));
    // The list held still under the press, so the click reached the row.
    assert_eq!(chosen(&outline, vcx), (Some(item(2)), None));
}

#[gpui::test]
fn the_row_menu_opens_from_the_keyboard_and_the_right_button(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    click_row(vcx, "outline-section-Opening");
    press(vcx, "shift-f10");
    assert!(drawn(vcx, "choice-5"));
    assert!(
        drawn(vcx, "choice-unavailable"),
        "a section with items says why it stays"
    );
    press(vcx, "escape");
    let at = bounds(vcx, "outline-section-Middle").center();
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    settle(vcx);
    click(vcx, "choice-1");
    vcx.simulate_input("Prelude");
    settle(vcx);
    press(vcx, "enter");
    let labels: Vec<_> = content(&owner, vcx)
        .sections()
        .iter()
        .map(|section| section.label().to_owned())
        .collect();
    assert_eq!(labels, ["Opening", "Prelude", "Middle", "Closing"]);
}

#[gpui::test]
fn dragging_moves_items_and_sections_and_opens_a_closed_section(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    let header = bounds(vcx, "outline-section-Middle").center();
    drag(vcx, "outline-item-One", header, Duration::ZERO);
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["Two"]),
            ("Middle", &["One"]),
            ("Closing", &["Three"]),
        ],
    );

    click(vcx, "button-Collapse Closing");
    let closed = bounds(vcx, "outline-section-Closing").center();
    let start = bounds(vcx, "outline-item-Two").center();
    let held = Some(MouseButton::Left);
    vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        start + gpui::point(px(12.0), px(12.0)),
        held,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(closed, held, Modifiers::default());
    vcx.run_until_parked();
    assert!(outline.read_with(vcx, |o, _| o.is_closed(section(3))));
    vcx.executor().advance_clock(Duration::from_millis(700));
    settle(vcx);
    assert!(!outline.read_with(vcx, |o, _| o.is_closed(section(3))));
    let above = bounds(vcx, "outline-item-Three");
    let above = gpui::point(above.center().x, above.top() + px(3.0));
    vcx.simulate_mouse_move(above, held, Modifiers::default());
    vcx.simulate_mouse_up(above, MouseButton::Left, Modifiers::default());
    settle(vcx);
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &[]),
            ("Middle", &["One"]),
            ("Closing", &["Two", "Three"]),
        ],
    );

    let top = bounds(vcx, "outline-section-Opening");
    let top = gpui::point(top.center().x, top.top() + px(3.0));
    drag(vcx, "outline-grip-Closing", top, Duration::ZERO);
    holds(
        &content(&owner, vcx),
        [
            ("Closing", &["Two", "Three"]),
            ("Opening", &[]),
            ("Middle", &["One"]),
        ],
    );
}

#[gpui::test]
fn rows_stay_inside_their_pane_at_200_percent(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    owner.update(vcx, |owner, cx| {
        owner.scale = InterfaceScale::Percent200;
        cx.notify();
    });
    settle(vcx);
    click(vcx, "button-Add");
    for selector in [
        "button-Expand all",
        "button-Collapse all",
        "button-Add",
        "outline-section-Opening",
        "outline-item-One",
    ] {
        let part = bounds(vcx, selector);
        assert!(part.right() <= px(840.0), "{selector} is cut off");
    }
    // The menu floats over the window, not the pane.
    let choice = bounds(vcx, "choice-0");
    assert!(choice.right() <= px(1366.0), "the menu is cut off");
}

/// Two clicks as a double click sends them.
fn double_click(cx: &mut VisualTestContext, selector: &str) {
    click_row(cx, selector);
    let mut at = bounds(cx, selector).center();
    at.x -= px(20.0);
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    settle(cx);
}

/// Changes the content as an Undo would: from outside the outline.
fn change(
    owner: &Entity<Owner>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut MassSections<Plain>),
) {
    owner.update(cx, |owner, cx| {
        change(&mut owner.content.borrow_mut());
        owner.outline.update(cx, |_, cx| cx.notify());
    });
    settle(cx);
}

#[gpui::test]
fn a_double_click_renames_an_item_and_a_section(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    double_click(vcx, "outline-item-One");
    assert!(drawn(vcx, "outline-rename"), "the field stays open");
    vcx.simulate_input("Bell");
    settle(vcx);
    press(vcx, "enter");
    double_click(vcx, "outline-section-Middle");
    assert!(drawn(vcx, "outline-rename"), "the field stays open");
    vcx.simulate_input("Word");
    settle(vcx);
    press(vcx, "enter");
    let content = content(&owner, vcx);
    assert_eq!(content.sections()[0].items()[0].name, "Bell");
    assert_eq!(content.sections()[1].label(), "Word");
}

#[gpui::test]
fn focus_stays_in_the_outline_when_a_row_is_removed_from_its_menu(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    press(vcx, "shift-f10");
    press(vcx, "end enter");
    assert!(!drawn(vcx, "outline-item-One"));
    assert!(focused(&outline, item(2).entity(), vcx));
    press(vcx, "down");
    assert!(focused(&outline, section(2).entity(), vcx));
    press(vcx, "shift-f10");
    press(vcx, "end enter");
    assert!(!drawn(vcx, "outline-section-Middle"));
    assert!(focused(&outline, section(3).entity(), vcx));
    press(vcx, "down");
    assert!(focused(&outline, item(3).entity(), vcx));
}

#[gpui::test]
fn an_item_brought_back_to_a_closed_section_opens_it_and_keeps_focus(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-Two");
    press(vcx, "alt-down");
    click(vcx, "button-Collapse Opening");
    click_row(vcx, "outline-item-Two");
    change(&owner, vcx, |content| {
        content.move_item(item(2), section(1), 1).expect("back");
    });
    assert!(drawn(vcx, "outline-item-Two"), "its section opened");
    assert!(focused(&outline, item(2).entity(), vcx));
}

#[gpui::test]
fn after_a_removal_focus_lands_on_a_row_that_shows(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click(vcx, "button-Collapse Opening");
    click_row(vcx, "outline-section-Closing");
    change(&owner, vcx, |content| {
        content.remove_item(item(3)).expect("removed");
        content.remove_section(section(3)).expect("removed");
        content.remove_section(section(2)).expect("removed");
    });
    assert!(focused(&outline, section(1).entity(), vcx));
}

#[gpui::test]
fn escape_with_nothing_typed_asks_for_no_change(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    press(vcx, "f2");
    press(vcx, "escape");
    assert!(!drawn(vcx, "outline-rename"));
    let asked = owner.read_with(vcx, |owner, _| owner.asked.borrow().clone());
    assert_eq!(asked, Vec::<String>::new());
}

#[gpui::test]
fn a_section_dropped_among_items_goes_by_that_sections_half(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    // The top of Two is the lower half of Opening.
    let two = bounds(vcx, "outline-item-Two");
    let at = gpui::point(two.center().x, two.top() + px(3.0));
    drag(vcx, "outline-grip-Closing", at, Duration::ZERO);
    holds(
        &content(&owner, vcx),
        [
            ("Opening", &["One", "Two"]),
            ("Closing", &["Three"]),
            ("Middle", &[]),
        ],
    );
}

#[gpui::test]
fn escape_cancels_a_drag(cx: &mut TestAppContext) {
    let (owner, _, vcx) = open(cx);
    let start = bounds(vcx, "outline-item-One").center();
    let over = bounds(vcx, "outline-section-Middle").center();
    let held = Some(MouseButton::Left);
    vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        start + gpui::point(px(12.0), px(12.0)),
        held,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(over, held, Modifiers::default());
    settle(vcx);
    assert!(vcx.update(|_, cx| cx.has_active_drag()));
    press(vcx, "escape");
    assert!(!vcx.update(|_, cx| cx.has_active_drag()));
    vcx.simulate_mouse_up(over, MouseButton::Left, Modifiers::default());
    settle(vcx);
    assert_eq!(names(&content(&owner, vcx)), names(&structure()));
}

#[gpui::test]
fn the_selection_leaves_a_section_that_is_gone(cx: &mut TestAppContext) {
    let (owner, outline, vcx) = open(cx);
    click_row(vcx, "outline-section-Middle");
    change(&owner, vcx, |content| {
        content.remove_section(section(2)).expect("removed");
    });
    assert_eq!(chosen(&outline, vcx), (None, Some(section(3))));
}

#[gpui::test]
fn collapse_all_leaves_focus_on_its_button(cx: &mut TestAppContext) {
    let (_, outline, vcx) = open(cx);
    click_row(vcx, "outline-item-One");
    click(vcx, "button-Collapse all");
    assert!(!drawn(vcx, "outline-item-One"));
    for n in [1, 2, 3] {
        assert!(!focused(&outline, section(n).entity(), vcx));
    }
}
