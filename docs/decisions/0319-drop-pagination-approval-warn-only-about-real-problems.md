---
id: 319
title: Drop pagination approval; warn only about real problems
status: accepted
date: 2026-12-24
recorded: 2026-12-24
tags: [songs, rendering]
supersedes: [315]
superseded_by: null
amends: [9, 18, 35, 40, 106, 113, 115, 119, 121, 122, 124, 129, 275]
amended_by: []
sources: [docs/decisions/0018-lyric-pagination.md, docs/decisions/0315-lyric-pagination-approval-is-per-section.md]
---

# Drop pagination approval; warn only about real problems

## Context

Decisions [18](0018-lyric-pagination.md) and [315](0315-lyric-pagination-approval-is-per-section.md)
have an operator approve each section's slides before an Arrangement is presentation-ready. Ordo has
one operator, who would only confirm their own work. Imported songs already carry their slide breaks.
Hundreds of routine confirmations would hide the warnings that matter.

## Decision

- **There is no pagination approval.** No Approve pagination action, no approval status on a section
  or an Arrangement, and no Needs Review for Song pagination. This includes imported Songs.
- **The automatic warnings stay.** A section reads **Empty** or **Doesn't fit**. An Arrangement whose
  referenced section is blank or cannot be drawn is **Incomplete**; one with a referenced slide that
  does not fit reads **Doesn't fit**. Otherwise it is **Ready**.
- **The import review stays.** It is where a person checks what an import brings in.
- Lyric edits, Split, Join and Suggest breaks change only the lyrics.
- Stored data is not rewritten. The section table's approval column is kept and unused. Old History
  payloads that carry a state still open, compare and restore, and the state is ignored. A revision
  whose only change was an approval reads **Saved without changes**.

This does not change the review of copied Readings in Mass plans
([259](0259-keep-celebration-defaults-small-and-make-reuse-review.md)).

## Alternatives considered

- **Keep per-section approval (Decision 315).** Rejected: the operator confirms only their own work.
- **Approve imported sections automatically.** Rejected: it keeps a state and an action that no
  longer tell the operator anything.

## Consequences

- A badly placed slide break that still fits is no longer flagged. The operator sees it in the
  thumbnails and the Preview.
- New History payloads of the current format still write the state field with a fixed value, so older
  builds can read them.
- Older builds opening a parish written by this one show those sections as not approved.
