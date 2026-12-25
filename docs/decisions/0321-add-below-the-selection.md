---
id: 321
title: Add puts a new item below the selection
status: accepted
date: 2026-12-25
recorded: 2026-12-25
tags: [mass-plan]
supersedes: []
superseded_by: null
amends: [175]
amended_by: []
sources: [docs/mockups/ordo-templates.js]
---

# Add puts a new item below the selection

## Context

Decision [175](0175-section-aware-mass-item-insertion.md) says a new item goes after the selected one, and
that a section must be chosen first when nothing is selected. In use that first step was the odd part: other
programs simply add below the cursor. The built screen also showed the choices inside the outline, where the
approved design has a menu under the button.

## Decision

- **One row of the outline is always selected**, an item or a section. Opening a template or plan selects its
  first section. After a removal, or an Undo of an adding, the item above in the same section is selected,
  else the one below in it, else the section's header. Closing the section of the selected item selects its
  header.
- **Add** opens a small menu under its button with the kinds of item. Its first line says where the new one
  goes, and the outline marks the place while the menu is open.
  - An item is selected: right below it.
  - A section is selected: at the end of that section.
- The menu has no choice of section. To add elsewhere, select another row first.
- The new item is selected, so several added in a row keep their order. Undo and dragging correct a mistake.
- Kinds that can't be added yet are shown as unavailable, with a short reason.
- Mass Planning uses the same outline and the same rule.

The owner decided this on 2026-12-25.

## Alternatives considered

- **A pop-up that also shows every section and its items** to choose the place from. It repeats the outline that
  is already on screen beside it.
- **Keep "Choose a section first".** One more step that no other program asks for.

## Consequences

- Nothing can be selected only when the outline is empty of sections, which the domain does not allow.
- The rest of Decision 175 stays: the new item's section opens, the item is saved by itself, and Undo works.