//! The editor of the Responsorial Psalm: its reference, refrain and verses,
//! whether the congregation is shown the verses, and the header above them.

use domain::{
    identity::{MassItemId, PsalmVerseId},
    mass_planning::{HeaderChoice, ItemContent, MassPlans, PsalmContent, PsalmVerse},
    pagination::slides,
    private_text::PrivateText,
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement, SharedString, Styled, Window, prelude::*, rgb,
};
use ui::primitives::{
    Availability,
    selection::{Choice, SelectionState},
};

use super::{Planner, Slot, shown};
use crate::{
    library::rows::{Row, step_within},
    masses::editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    songs::store::fresh_entity,
    three_panes::{Look, PaneOwner as _},
};

/// One typed text of the Psalm.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) enum PsalmText {
    Reference,
    Refrain,
    Verse(PsalmVerseId),
}

impl PsalmText {
    pub(super) fn read(self, psalm: &PsalmContent) -> String {
        let found = match self {
            Self::Reference => psalm.reference.as_deref(),
            Self::Refrain => psalm.refrain.as_deref(),
            Self::Verse(id) => psalm
                .verses
                .iter()
                .find(|held| held.id == id)
                .map(|held| held.text.for_operator()),
        };
        found.unwrap_or_default().to_owned()
    }

    fn write(self, psalm: &mut PsalmContent, typed: &str) {
        match self {
            Self::Reference => psalm.reference = Some(typed.to_owned()),
            Self::Refrain => psalm.refrain = Some(typed.to_owned()),
            Self::Verse(id) => {
                if let Some(held) = psalm.verses.iter_mut().find(|held| held.id == id) {
                    held.text = PrivateText::from(typed);
                }
            }
        }
    }
}

impl Planner {
    fn psalm(&self, id: MassItemId, cx: &App) -> Option<PsalmContent> {
        let content = self.draft().session.read(cx).content();
        match content.sections.item(id)?.content() {
            ItemContent::Psalm { psalm, .. } => Some(psalm.clone()),
            _ => None,
        }
    }

    pub(super) fn psalm_typed(
        &mut self,
        id: MassItemId,
        text: PsalmText,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(mut psalm) = self.psalm(id, cx) else {
            return;
        };
        text.write(&mut psalm, typed);
        self.type_in(
            move |plans, plan, next| plans.set_psalm(plan, next, id, psalm),
            cx,
        );
    }

    /// An own header may not be blank, so until it has words the choice falls
    /// back.
    pub(super) fn header_typed(&mut self, id: MassItemId, typed: &str, cx: &mut Context<Self>) {
        let header = if typed.trim().is_empty() {
            HeaderChoice::Inherit
        } else {
            HeaderChoice::Own(typed.to_owned())
        };
        // Its field stays while it is cleared to be typed again.
        self.editors.own_header = Some(id);
        self.type_in(
            move |plans, plan, next| plans.set_header_choice(plan, next, id, header),
            cx,
        );
    }

    /// One action on the Psalm of `id`.
    fn change_psalm(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut PsalmContent),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut psalm) = self.psalm(id, cx) else {
            return false;
        };
        apply(&mut psalm);
        self.act(
            move |plans, plan, next| plans.set_psalm(plan, next, id, psalm),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments, reason = "one editor's content and frame")]
    pub(super) fn psalm_editor(
        &mut self,
        id: MassItemId,
        header: &HeaderChoice,
        psalm: &PsalmContent,
        absent: Option<&'static str>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let reference = self.psalm_text(
            (id, PsalmText::Reference),
            psalm,
            ("psalm-reference", "Reference (projected)".to_owned()),
            look,
            window,
            cx,
        );
        let below = self
            .draft()
            .session
            .read(cx)
            .content()
            .details
            .psalm_header
            .clone();
        let place = absent.is_none().then_some(["the refrain"; 2]);
        let header = self.header_part(id, header, (below, false), place, look, window, cx);
        let refrain = self.psalm_text(
            (id, PsalmText::Refrain),
            psalm,
            ("psalm-refrain", "Refrain (projected)".to_owned()),
            look,
            window,
            cx,
        );
        let divided = psalm
            .refrain
            .as_deref()
            .is_some_and(|said| slides(said).len() > 1);
        let warning = (divided && !psalm.projected).then(|| {
            look.meta(
                "The refrain has a blank line, so only its last Slide stays up during the \
                 verses.",
            )
            .debug_selector(|| "psalm-refrain-divided".into())
            .text_color(rgb(look.palette.warning))
        });
        let projection = self.psalm_projection(id, psalm, absent, look, cx);
        let verses = self.verses(id, psalm, look, window, cx);
        look.column()
            .child(reference)
            .child(header)
            .child(look.stack().child(refrain).children(warning))
            .child(projection)
            .child(verses)
    }

    fn psalm_text(
        &mut self,
        (id, text): (MassItemId, PsalmText),
        psalm: &PsalmContent,
        (key, label): (&str, String),
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stored = text.read(psalm);
        if !self.editable() {
            return shown(label, stored, look).into_any_element();
        }
        let key = SharedString::from(key.to_owned());
        self.input(Slot::Psalm(id, text), stored, key, label, look, window, cx)
    }

    /// **Project the verses**, and what the congregation then sees.
    fn psalm_projection(
        &mut self,
        id: MassItemId,
        psalm: &PsalmContent,
        absent: Option<&'static str>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let projected = psalm.projected;
        let refrain = psalm.refrain.as_deref();
        let unwritten = refrain.is_none_or(|said| said.trim().is_empty());
        let said = absent.unwrap_or(match (unwritten, projected, psalm.verses.is_empty()) {
            (true, false, _) => "There is no refrain to show before and after the verses yet.",
            (true, true, true) => "There is no refrain or verse to show yet.",
            (true, true, false) => {
                "The congregation sees each verse; there is no refrain to show around them yet."
            }
            (false, true, true) => "There are no verses to project yet.",
            (false, true, false) => {
                "The congregation sees the refrain, then each verse and the refrain again."
            }
            (false, false, _) => {
                "The congregation sees the refrain while the verses are sung; only you see them."
            }
        });
        let selector = format!("psalm-shows-{said}");
        let mut part = look.stack();
        if self.editable() {
            let flip = move |planner: &mut Self, cx: &mut Context<Self>| {
                planner.change_psalm(id, |psalm| psalm.projected = !projected, cx);
            };
            let label = "Project the verses";
            part = part.child(self.project_chip("psalm-project", label, projected, look, flip, cx));
        }
        let part = part.child(look.meta(said).debug_selector(move || selector));
        self.part("psalm-projection", look, part, cx)
    }

    fn verses(
        &mut self,
        id: MassItemId,
        psalm: &PsalmContent,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = psalm.verses.len();
        let seen = if psalm.projected {
            "projected"
        } else {
            "operator only"
        };
        let mut list = look.stack().child(look.strong("Verses"));
        for (at, verse) in psalm.verses.iter().enumerate() {
            let (verse, number) = (verse.id, at + 1);
            let text = self.psalm_text(
                (id, PsalmText::Verse(verse)),
                psalm,
                (
                    &format!("psalm-verse-{number}"),
                    format!("Verse {number} ({seen})"),
                ),
                look,
                window,
                cx,
            );
            if !self.editable() {
                list = list.child(text);
                continue;
            }
            let row = Row {
                key: verse.entity().to_string().into(),
                named: format!("verse {number}"),
                number,
                count,
            };
            let buttons = self.row_buttons(
                &row,
                Availability::Available,
                look,
                move |planner, up, window, cx| planner.move_verse(id, verse, up, window, cx),
                move |planner, window, cx| planner.remove_verse(id, verse, window, cx),
                cx,
            );
            let selector = format!("psalm-verse-row-{number}");
            let framed = self.row_frame(&row.key, selector, format!("Verse {number}"), look);
            list = list.child(framed.child(buttons).child(text));
        }
        if !self.editable() {
            return list.children((count == 0).then(|| look.meta("None.")));
        }
        let add = self.action(
            "psalm-add-verse",
            "Add verse",
            look,
            move |planner, _, cx| planner.add_verse(id, cx),
            cx,
        );
        list.child(add)
    }

    fn add_verse(&mut self, id: MassItemId, cx: &mut Context<Self>) {
        let verse = PsalmVerseId::from_entity(fresh_entity());
        let added = self.change_psalm(
            id,
            |psalm| {
                psalm.verses.push(PsalmVerse {
                    id: verse,
                    text: PrivateText::from(""),
                });
            },
            cx,
        );
        if added {
            self.editors.focus_next = Some(Slot::Psalm(id, PsalmText::Verse(verse)));
            cx.notify();
        }
    }

    fn move_verse(
        &mut self,
        id: MassItemId,
        verse: PsalmVerseId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(psalm) = self.psalm(id, cx) else {
            return;
        };
        let Some(at) = psalm.verses.iter().position(|held| held.id == verse) else {
            return;
        };
        let home = self.panes().middle_focus().clone();
        let Some(to) = step_within(at, up, psalm.verses.len(), &home, window, cx) else {
            return;
        };
        self.change_psalm(id, |psalm| psalm.verses.swap(at, to), cx);
    }

    /// Removes a verse; its toast has **Undo**.
    fn remove_verse(
        &mut self,
        id: MassItemId,
        verse: PsalmVerseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut psalm) = self.psalm(id, cx) else {
            return;
        };
        let Some(at) = psalm.verses.iter().position(|held| held.id == verse) else {
            return;
        };
        psalm.verses.remove(at);
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let operation =
            move |plans: &mut MassPlans, plan, next| plans.set_psalm(plan, next, id, psalm);
        let Some(next) = self.after(operation, cx) else {
            return;
        };
        let done = format!("Removed verse {}.", at + 1);
        self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
    }

    /// Which header is above the Slides. `below` is what the first choice
    /// gives, and whether the Library's entry sets it. `place` names what the
    /// header shows above, with and without one; `None` when the item isn't
    /// known to be in the Mass.
    #[allow(clippy::too_many_arguments, reason = "one header's place and frame")]
    pub(super) fn header_part(
        &mut self,
        id: MassItemId,
        choice: &HeaderChoice,
        (below, by_entry): (Option<String>, bool),
        place: Option<[&'static str; 2]>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut said = match (choice.over(below.as_deref()), place) {
            (Some(header), Some([above, _])) => {
                format!("\u{201c}{header}\u{201d} shows above {above}.")
            }
            (None, Some([_, above])) => format!("No header shows above {above}."),
            (Some(header), None) => format!("Its header is \u{201c}{header}\u{201d}."),
            (None, None) => "It has no header.".to_owned(),
        };
        if by_entry && *choice == HeaderChoice::Inherit {
            said.push_str(" The Library\u{2019}s entry sets this.");
        }
        let selector = format!("header-shows-{said}");
        let said = look.meta(said).debug_selector(move || selector);
        let mut part = look.stack();
        if !self.editable() {
            return part
                .child(look.label("Header"))
                .child(said)
                .into_any_element();
        }
        let own = matches!(choice, HeaderChoice::Own(_)) || self.editors.own_header == Some(id);
        let selected = match choice {
            _ if own => 2,
            HeaderChoice::Hide => 1,
            _ => 0,
        };
        let picker = self.editors.header_picker.get_or_insert_with(|| {
            let names = ["The Mass\u{2019}s header", "No header", "Its own words"];
            SelectionState::new(names.map(Choice::new).into(), None, cx)
        });
        let state = picker.clone();
        let choose = move |planner: &mut Self, at, cx: &mut Context<Self>| {
            planner.choose_header(id, at, cx);
        };
        part = part.child(self.picker(
            "item-header".to_owned(),
            "Header".to_owned(),
            &state,
            selected,
            look,
            choose,
            cx,
        ));
        if own {
            let stored = match choice {
                HeaderChoice::Own(text) => text.clone(),
                _ => String::new(),
            };
            let label = "Header text (projected)".to_owned();
            let key = "item-header-text".into();
            part = part.child(self.input(Slot::Header(id), stored, key, label, look, window, cx));
        }
        part.child(said).into_any_element()
    }

    /// **Its own words** stores nothing until it has some.
    fn choose_header(&mut self, id: MassItemId, at: usize, cx: &mut Context<Self>) {
        self.editors.own_header = (at == 2).then_some(id);
        let header = match at {
            0 => HeaderChoice::Inherit,
            1 => HeaderChoice::Hide,
            _ => {
                self.editors.focus_next = Some(Slot::Header(id));
                cx.notify();
                return;
            }
        };
        self.act(
            move |plans, plan, next| plans.set_header_choice(plan, next, id, header),
            cx,
        );
        cx.notify();
    }
}
