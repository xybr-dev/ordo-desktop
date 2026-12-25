//! The outline of a Mass structure: its sections and items (Decisions 170 to
//! 177). Mass templates and Mass plans use it.
//!
//! It works on any [`MassSections`] and knows nothing of who owns it. The
//! owner hands it a [`Host`] that reads the content, describes an item, says
//! what may be added and applies each [`Change`]. Every structural rule stays
//! in the domain: the outline asks it by trying an [`Edit`] on a copy.
//!
//! What is selected, which sections are closed and where focus is belong to
//! the outline and are never saved. One row, an item, a section header or the
//! owner's [`Lead`], is always selected, and **Add** goes below it (Decision
//! 321).
//!
//! A read-only outline keeps the rows, folding and keyboard movement, and has
//! no control that would change anything.

mod moves;
mod outline;
#[cfg(test)]
mod tests;
mod view;

use std::rc::Rc;

use domain::{
    identity::{MassItemId, MassSectionId},
    mass_sections::{MassItem, MassSections, SectionError, SectionPlacement},
};
use gpui::{App, SharedString};

pub(crate) use moves::{Destination, Step};
pub(crate) use outline::Outline;

/// One change to a structure, as the outline asks its owner to make it.
#[derive(Clone, Debug)]
pub(crate) enum Edit<I> {
    AddSection {
        placement: SectionPlacement,
        id: MassSectionId,
        label: String,
    },
    RenameSection {
        id: MassSectionId,
        label: String,
    },
    MoveSection {
        id: MassSectionId,
        index: usize,
    },
    RemoveSection(MassSectionId),
    AddItem {
        section: MassSectionId,
        index: usize,
        item: I,
    },
    ReplaceItem(I),
    MoveItem {
        id: MassItemId,
        section: MassSectionId,
        index: usize,
    },
    RemoveItem(MassItemId),
}

impl<I: MassItem> Edit<I> {
    /// Makes the change, or leaves `sections` as it was.
    pub(crate) fn apply(self, sections: &mut MassSections<I>) -> Result<(), SectionError> {
        match self {
            Self::AddSection {
                placement,
                id,
                label,
            } => sections.add_section(placement, id, &label),
            Self::RenameSection { id, label } => sections.rename_section(id, &label),
            Self::MoveSection { id, index } => sections.move_section(id, index),
            Self::RemoveSection(id) => sections.remove_section(id),
            Self::AddItem {
                section,
                index,
                item,
            } => sections.add_item(section, index, item),
            Self::ReplaceItem(item) => sections.replace_item(item),
            Self::MoveItem { id, section, index } => sections.move_item(id, section, index),
            Self::RemoveItem(id) => sections.remove_item(id).map(drop),
        }
    }
}

/// What an addition made, so an Undo can find it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Added {
    Section(MassSectionId),
    Item(MassItemId),
}

/// A change the owner is to save.
#[derive(Clone, Debug)]
pub(crate) enum Change<I> {
    /// One discrete change to the structure, with the words that report it.
    Structure {
        edit: Edit<I>,
        done: SharedString,
        added: Option<Added>,
    },
    /// Part of a typing session.
    Typing(Edit<I>),
    /// The typing session is over.
    Settled,
}

/// How one item reads in the outline.
#[derive(Clone, Debug)]
pub(crate) struct Described {
    pub title: SharedString,
    /// What kind of item it is, in words.
    pub kind: &'static str,
    pub icon: &'static str,
    /// A short word beside the title, such as **Optional**.
    pub note: Option<&'static str>,
    /// What a trial its owner runs says of it.
    pub mark: Option<Mark>,
}

/// A line under an item that says what a trial would do with it.
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    /// Why, in words.
    pub reason: SharedString,
    /// Whether the item would be left out, which also strikes its title
    /// through.
    pub omitted: bool,
}

/// A row above the first section that is not part of the structure: it can be
/// selected, and nothing else is done to it.
#[derive(PartialEq)]
pub(crate) struct Lead {
    pub title: SharedString,
    pub icon: &'static str,
    /// It is turned off, which the row says in words.
    pub off: bool,
}

/// Makes a new item under the identity given.
pub(crate) type Make<I> = Rc<dyn Fn(MassItemId) -> Option<I>>;

/// One thing the Add menu offers.
pub(crate) struct Addition<I> {
    pub label: &'static str,
    pub icon: &'static str,
    /// The maker, or why it can't be added here yet.
    pub make: Result<Make<I>, SharedString>,
}

/// Returns `item` under a new title, or why it can't have it.
pub(crate) type Retitle<I> = Rc<dyn Fn(&I, &str) -> Result<I, SharedString>>;

/// Reads the structure as it stands.
pub(crate) type Sections<I> = Rc<dyn Fn(&App) -> MassSections<I>>;

/// Saves a change. `false` when it was refused, having said why.
pub(crate) type Apply<I> = Rc<dyn Fn(Change<I>, &mut App) -> bool>;

/// What the outline asks of whoever owns the structure.
pub(crate) struct Host<I> {
    /// The pane's heading and accessible name.
    pub title: SharedString,
    pub sections: Sections<I>,
    pub describe: Rc<dyn Fn(&I) -> Described>,
    pub retitle: Retitle<I>,
    pub additions: Vec<Addition<I>>,
    pub apply: Apply<I>,
}
