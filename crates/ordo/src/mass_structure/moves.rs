//! Where things go: after a key, a drop or **Add**. The domain still checks
//! every result.

use domain::{
    identity::{MassItemId, MassSectionId},
    mass_sections::{MassItem, MassSections},
};

/// A direction through the outline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Up,
    Down,
}

/// A place for an item: a section and a position in it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Destination {
    pub section: MassSectionId,
    pub index: usize,
}

/// The section and position of an item.
pub(crate) fn place_of<I: MassItem>(
    sections: &MassSections<I>,
    id: MassItemId,
) -> Option<(usize, usize)> {
    let all = sections.sections().iter().enumerate();
    all.flat_map(|(at, section)| {
        let items = section.items().iter().enumerate();
        items.map(move |(index, item)| (at, index, item.id()))
    })
    .find_map(|(at, index, item)| (item == id).then_some((at, index)))
}

/// Where an item lands one step away. At the edge of a section it crosses into
/// the next one (Decision 176). `None` at either end of the structure.
pub(crate) fn step_item<I: MassItem>(
    sections: &MassSections<I>,
    id: MassItemId,
    step: Step,
) -> Option<Destination> {
    let (at, index) = place_of(sections, id)?;
    let all = sections.sections();
    let section = all.get(at)?;
    match step {
        Step::Up if index > 0 => Some(Destination {
            section: section.id(),
            index: index - 1,
        }),
        Step::Up => {
            let before = all.get(at.checked_sub(1)?)?;
            Some(Destination {
                section: before.id(),
                index: before.items().len(),
            })
        }
        Step::Down if index + 1 < section.items().len() => Some(Destination {
            section: section.id(),
            index: index + 1,
        }),
        Step::Down => Some(Destination {
            section: all.get(at + 1)?.id(),
            index: 0,
        }),
    }
}

/// The position a section takes one step away, if there is one.
pub(crate) fn step_section<I: MassItem>(
    sections: &MassSections<I>,
    id: MassSectionId,
    step: Step,
) -> Option<usize> {
    let at = section_index(sections, id)?;
    let to = match step {
        Step::Up => at.checked_sub(1)?,
        Step::Down => at + 1,
    };
    (to < sections.sections().len()).then_some(to)
}

pub(crate) fn section_index<I: MassItem>(
    sections: &MassSections<I>,
    id: MassSectionId,
) -> Option<usize> {
    sections.sections().iter().position(|s| s.id() == id)
}

/// Where **Add** puts a new item: after the selected item, else at the end of
/// the target section (Decision 175). `None` until a section is chosen.
pub(crate) fn destination<I: MassItem>(
    sections: &MassSections<I>,
    selected: Option<MassItemId>,
    target: Option<MassSectionId>,
) -> Option<Destination> {
    if let Some((at, index)) = selected.and_then(|id| place_of(sections, id)) {
        return Some(Destination {
            section: sections.sections().get(at)?.id(),
            index: index + 1,
        });
    }
    let section = sections.section(target?)?;
    Some(Destination {
        section: section.id(),
        index: section.items().len(),
    })
}
