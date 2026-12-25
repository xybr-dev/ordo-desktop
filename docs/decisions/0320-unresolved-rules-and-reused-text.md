---
id: 320
title: Unresolved rules and reused text
status: accepted
date: 2026-12-25
recorded: 2026-12-25
tags: [mass-plan]
supersedes: []
superseded_by: null
amends: [75, 86, 259]
amended_by: []
sources: []
---

# Unresolved rules and reused text

## Context

Readiness (T3.13) works out what in a Mass plan cannot be shown and what deserves a look. Two rules
were open.

Decisions [75](0075-conditional-template-items.md) and [86](0086-metadata-validation-boundary.md)
call an unresolved template rule a readiness warning. Until someone decides, though, Ordo does not
know whether the item is part of the Mass, and its Cue is unavailable. Decision
[35](0035-incomplete-mass-readiness.md) calls that Incomplete.

Decision [259](0259-keep-celebration-defaults-small-and-make-reuse-review.md) marks only copied
Readings on Reuse. An announcement written for last year's Mass then comes along unnoticed, and the
new plan cannot tell that it is old.

## Decision

- **An unresolved rule makes the plan Incomplete** until the operator includes or omits the item, or
  the Celebration gets what the rule needs.
- **Reuse for another Celebration marks Needs Review every item with something written or changed for
  one Mass:**
  - a Song's own lyrics, its changed copy of an Arrangement, or its own identification title or
    credits;
  - a response or General Presentation with content of its own or a changed copy of an entry, a header
    text of its own, or a delivery context;
  - a Reading's own exchanges (every Reading and Psalm is marked anyway);
  - a Custom sequence with Cues;
  - a title of its own.
- **One exception for the title.** An item the operator adds always has a title of its own, so that
  title does not mark an item that shows an Arrangement or entry and that the operator may have added.
  A Song slot always comes from the template, so a renamed one is marked. Any other Library item with a
  title of its own counts as added, also when it is a renamed one of the template.
- An item that only points at an Arrangement or a Library entry stays unmarked, unless another rule
  marks it, such as a seasonal rule in another season. A Theme, a hidden header and an Include or
  Omit choice are not text and do not mark.
- Reviewing the item clears the mark, as before. Reusing the new plan marks its items again.
- Duplicate for another Mass of the same Celebration adds no marks for this.

## Alternatives considered

- **Keep an unresolved rule a warning.** Rejected: a plan could read Ready with warnings while an item
  has nothing to show.
- **Store the Celebration each text was written for, and compare.** Rejected: it stores more to say
  the same thing, and the existing mark can already be cleared.
- **Mark every item with a title of its own.** Rejected: every Song the operator added would be marked,
  which hides the texts that matter.

## Consequences

- Nothing new is stored. Plans reused before this keep the marks they have.
- **Mark all readings reviewed** still clears Readings only. The other marks are cleared one at a time.
- An added Hold, Blackout or Custom sequence is always marked, because its title is its private label.
