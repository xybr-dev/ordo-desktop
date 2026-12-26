//! The ordered Mass sections shared by Mass templates and Mass plans.
//!
//! A section owns its items, so every item is in exactly one section. A
//! structure has at least one section. Section labels are not blank and are
//! unique ignoring case and spacing. A label never changes behavior
//! (Decisions 172, 173 and 177).

use std::collections::BTreeSet;
use std::fmt;

use crate::identity::{EntityId, MassItemId, MassSectionId};
use crate::song_library::match_key;

/// The labels of the editable starting scaffold. No rule depends on them; an
/// editor may read them to offer a starting choice.
pub const DEFAULT_LABELS: [&str; 6] = [
    "Before Mass",
    "Introductory Rites",
    "Liturgy of the Word",
    "Liturgy of the Eucharist",
    "Concluding Rites",
    "After Mass",
];

/// Anything a Mass section can hold.
pub trait MassItem {
    /// Stable identity, unique within its structure.
    fn id(&self) -> MassItemId;
}

/// What the caller supplies to create a section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectionDraft {
    /// Identity of the new section.
    pub id: MassSectionId,
    /// Display name.
    pub label: String,
}

impl SectionDraft {
    /// A draft of one section.
    pub fn new(id: MassSectionId, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
        }
    }
}

/// One Mass section and the items it owns, in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassSection<I> {
    id: MassSectionId,
    label: String,
    items: Vec<I>,
}

impl<I> MassSection<I> {
    /// Stable identity.
    pub fn id(&self) -> MassSectionId {
        self.id
    }

    /// The display name, as authored.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The items in order.
    pub fn items(&self) -> &[I] {
        &self.items
    }
}

/// Where a new section goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectionPlacement {
    /// Before this section.
    Above(MassSectionId),
    /// After this section.
    Below(MassSectionId),
}

/// The ordered Mass sections of one structure.
///
/// Every operation either succeeds or leaves the structure unchanged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassSections<I> {
    sections: Vec<MassSection<I>>,
}

/// The six-section starting scaffold, in order, with the caller's identities.
pub fn default_sections<I: MassItem>(
    ids: [MassSectionId; 6],
) -> Result<MassSections<I>, SectionError> {
    MassSections::new(
        ids.into_iter()
            .zip(DEFAULT_LABELS)
            .map(|(id, label)| SectionDraft::new(id, label))
            .collect(),
    )
}

impl<I: MassItem> MassSections<I> {
    /// Empty sections in the given order.
    pub fn new(drafts: Vec<SectionDraft>) -> Result<Self, SectionError> {
        if drafts.is_empty() {
            return Err(SectionError::NoSections);
        }
        let mut built = Self {
            sections: Vec::with_capacity(drafts.len()),
        };
        for draft in drafts {
            let end = built.sections.len();
            built.insert_section(end, draft.id, &draft.label)?;
        }
        Ok(built)
    }

    /// The sections in order.
    pub fn sections(&self) -> &[MassSection<I>] {
        &self.sections
    }

    /// One section.
    pub fn section(&self, id: MassSectionId) -> Option<&MassSection<I>> {
        self.sections.iter().find(|section| section.id == id)
    }

    /// One item, wherever it is.
    pub fn item(&self, id: MassItemId) -> Option<&I> {
        self.sections
            .iter()
            .flat_map(|section| &section.items)
            .find(|item| item.id() == id)
    }

    /// Adds an empty section above or below another.
    pub fn add_section(
        &mut self,
        placement: SectionPlacement,
        id: MassSectionId,
        label: &str,
    ) -> Result<(), SectionError> {
        let index = match placement {
            SectionPlacement::Above(other) => self.section_index(other)?,
            SectionPlacement::Below(other) => self.section_index(other)? + 1,
        };
        self.insert_section(index, id, label)
    }

    /// Changes a section's label; its items stay.
    pub fn rename_section(&mut self, id: MassSectionId, label: &str) -> Result<(), SectionError> {
        let index = self.section_index(id)?;
        self.check_label(label, Some(id))?;
        self.sections[index].label = label.to_owned();
        Ok(())
    }

    /// Moves a section so that it ends up at `index`.
    pub fn move_section(&mut self, id: MassSectionId, index: usize) -> Result<(), SectionError> {
        let from = self.section_index(id)?;
        if index >= self.sections.len() {
            return Err(SectionError::PositionOutOfRange(index));
        }
        let section = self.sections.remove(from);
        self.sections.insert(index, section);
        Ok(())
    }

    /// Why [`Self::remove_section`] would refuse this section, without removing
    /// it.
    pub fn can_remove_section(&self, id: MassSectionId) -> Result<(), SectionError> {
        let index = self.section_index(id)?;
        if !self.sections[index].items.is_empty() {
            return Err(SectionError::SectionNotEmpty(id));
        }
        if self.sections.len() == 1 {
            return Err(SectionError::LastSection);
        }
        Ok(())
    }

    /// Removes an empty section that is not the last one.
    pub fn remove_section(&mut self, id: MassSectionId) -> Result<(), SectionError> {
        self.can_remove_section(id)?;
        let index = self.section_index(id)?;
        self.sections.remove(index);
        Ok(())
    }

    /// Inserts an item at `index` of a section.
    pub fn add_item(
        &mut self,
        section: MassSectionId,
        index: usize,
        item: I,
    ) -> Result<(), SectionError> {
        let target = self.section_index(section)?;
        if self.item(item.id()).is_some() {
            return Err(SectionError::DuplicateItem(item.id()));
        }
        if index > self.sections[target].items.len() {
            return Err(SectionError::PositionOutOfRange(index));
        }
        self.sections[target].items.insert(index, item);
        Ok(())
    }

    /// Replaces the item that has the same identity, keeping its place.
    pub fn replace_item(&mut self, item: I) -> Result<(), SectionError> {
        let (section, index) = self.item_position(item.id())?;
        self.sections[section].items[index] = item;
        Ok(())
    }

    /// Moves an item to `index` of a section, counted after it has left its
    /// old place.
    pub fn move_item(
        &mut self,
        id: MassItemId,
        section: MassSectionId,
        index: usize,
    ) -> Result<(), SectionError> {
        let (from, position) = self.item_position(id)?;
        let target = self.section_index(section)?;
        let length = self.sections[target].items.len() - usize::from(from == target);
        if index > length {
            return Err(SectionError::PositionOutOfRange(index));
        }
        let item = self.sections[from].items.remove(position);
        self.sections[target].items.insert(index, item);
        Ok(())
    }

    /// Removes an item and returns it.
    pub fn remove_item(&mut self, id: MassItemId) -> Result<I, SectionError> {
        let (section, index) = self.item_position(id)?;
        Ok(self.sections[section].items.remove(index))
    }

    /// The same structure with new identities from `new_id`. `item` builds each
    /// copy. An identity this structure uses, or one offered twice, is refused
    /// and returned.
    pub(crate) fn copy_with<J>(
        &self,
        mut new_id: impl FnMut() -> EntityId,
        mut item: impl FnMut(&I, MassItemId) -> J,
    ) -> Result<MassSections<J>, EntityId> {
        let mut used = BTreeSet::new();
        for section in &self.sections {
            used.insert(section.id.entity());
            used.extend(section.items.iter().map(|item| item.id().entity()));
        }
        let mut fresh = || {
            let id = new_id();
            if used.insert(id) { Ok(id) } else { Err(id) }
        };
        let mut sections = Vec::with_capacity(self.sections.len());
        for section in &self.sections {
            let id = MassSectionId::from_entity(fresh()?);
            let mut items = Vec::with_capacity(section.items.len());
            for source in &section.items {
                items.push(item(source, MassItemId::from_entity(fresh()?)));
            }
            sections.push(MassSection {
                id,
                label: section.label.clone(),
                items,
            });
        }
        Ok(MassSections { sections })
    }

    fn insert_section(
        &mut self,
        index: usize,
        id: MassSectionId,
        label: &str,
    ) -> Result<(), SectionError> {
        if self.section(id).is_some() {
            return Err(SectionError::DuplicateSection(id));
        }
        self.check_label(label, None)?;
        self.sections.insert(
            index,
            MassSection {
                id,
                label: label.to_owned(),
                items: Vec::new(),
            },
        );
        Ok(())
    }

    fn check_label(&self, label: &str, own: Option<MassSectionId>) -> Result<(), SectionError> {
        let key = match_key(label);
        if key.is_empty() {
            return Err(SectionError::BlankLabel);
        }
        let taken = self
            .sections
            .iter()
            .any(|section| Some(section.id) != own && match_key(&section.label) == key);
        if taken {
            return Err(SectionError::DuplicateLabel);
        }
        Ok(())
    }

    fn section_index(&self, id: MassSectionId) -> Result<usize, SectionError> {
        self.sections
            .iter()
            .position(|section| section.id == id)
            .ok_or(SectionError::UnknownSection(id))
    }

    fn item_position(&self, id: MassItemId) -> Result<(usize, usize), SectionError> {
        self.sections
            .iter()
            .enumerate()
            .find_map(|(section, entry)| {
                let index = entry.items.iter().position(|item| item.id() == id)?;
                Some((section, index))
            })
            .ok_or(SectionError::UnknownItem(id))
    }
}

/// Why a section or item operation was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectionError {
    /// A structure needs at least one section.
    NoSections,
    /// The label is empty or only whitespace.
    BlankLabel,
    /// Another section already has this label, ignoring case and spacing.
    DuplicateLabel,
    /// A section already has this identity.
    DuplicateSection(MassSectionId),
    /// An item already has this identity.
    DuplicateItem(MassItemId),
    /// No section has this identity.
    UnknownSection(MassSectionId),
    /// No item has this identity.
    UnknownItem(MassItemId),
    /// The section still holds items.
    SectionNotEmpty(MassSectionId),
    /// The last section cannot be removed.
    LastSection,
    /// There is no such position.
    PositionOutOfRange(usize),
}

impl fmt::Display for SectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSections => f.write_str("a Mass structure needs at least one section"),
            Self::BlankLabel => f.write_str("the section name is blank"),
            Self::DuplicateLabel => f.write_str("another section already has this name"),
            Self::DuplicateSection(id) => write!(f, "a section with identity {id} already exists"),
            Self::DuplicateItem(id) => write!(f, "an item with identity {id} already exists"),
            Self::UnknownSection(id) => write!(f, "no section has identity {id}"),
            Self::UnknownItem(id) => write!(f, "no item has identity {id}"),
            Self::SectionNotEmpty(id) => write!(f, "section {id} still holds items"),
            Self::LastSection => f.write_str("the last section cannot be removed"),
            Self::PositionOutOfRange(index) => write!(f, "there is no position {index}"),
        }
    }
}

impl std::error::Error for SectionError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::EntityId;

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct Item(MassItemId);

    impl MassItem for Item {
        fn id(&self) -> MassItemId {
            self.0
        }
    }

    fn entity(n: u8) -> EntityId {
        EntityId::from_random_bytes([n; 16])
    }

    #[test]
    fn a_section_can_be_removed_only_when_empty_and_not_the_last() {
        let first = MassSectionId::from_entity(entity(1));
        let second = MassSectionId::from_entity(entity(2));
        let drafts = vec![
            SectionDraft::new(first, "First"),
            SectionDraft::new(second, "Second"),
        ];
        let mut sections = MassSections::new(drafts).expect("sections");
        let item = Item(MassItemId::from_entity(entity(3)));
        sections.add_item(first, 0, item).expect("added");
        assert_eq!(
            sections.can_remove_section(first),
            Err(SectionError::SectionNotEmpty(first))
        );
        assert_eq!(sections.can_remove_section(second), Ok(()));
        assert_eq!(sections.sections().len(), 2, "asking removes nothing");
        sections.remove_section(second).expect("removed");
        sections
            .remove_item(MassItemId::from_entity(entity(3)))
            .expect("removed");
        assert_eq!(
            sections.can_remove_section(first),
            Err(SectionError::LastSection)
        );
    }
}
