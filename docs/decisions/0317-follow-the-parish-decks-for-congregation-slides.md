---
id: 317
title: Follow the parish decks for congregation slides
status: accepted
date: 2026-12-24
recorded: 2026-12-24
tags: [themes, rendering]
supersedes: []
superseded_by: null
amends: [22, 255, 262, 265]
amended_by: []
sources: [docs/plans/T3.2-slide-style-plan.md]
---

# Follow the parish decks for congregation slides

## Context

The parish already projects PowerPoint decks set in Arial Black capitals. The parish priest asked for
capitals and a heavy face so that people with poor eyesight can read the responses from the pews.
Decision [22](0022-guaranteed-fallback-theme.md) had retired Arial Black because it is not bundled,
and Decisions [255](0255-use-fixed-semantic-congregation-slide-layouts.md) and
[265](0265-content-size-psalm-and-response-bodies-and-keep-authored.md) kept authored case and put
labels in the top-left corner. The owner compared pictures of both styles and chose the decks'.

## Decision

- **Responses, psalm refrains and lyrics use Arial Black in capitals.** Responses and refrains take
  the largest size that fits, from `160` down to `96`; lyrics start at `96`.
- **Capitals are drawn, not stored.** Typed text keeps its case, and a Theme can turn capitals off.
- **Arial Black comes from the PC.** Ordo doesn't ship it. When it is missing or damaged, bundled
  Atkinson Hyperlegible Next at weight `800` stands in and a finding says so. Line breaks may then
  differ from another PC.
- **Titles, labels and references use EB Garamond**, bundled under the SIL Open Font License.
- **The label sits centered above the text**, in the Theme's accent color, and the block sits slightly
  above the middle. Readings show label, source and a large reference. The celebration title and date
  stay on the left.
- **A Theme owns three text colors:** text, accent and muted. Ordo Black uses cream, gold and grey-blue
  on plain black.

The owner decided this on 2026-12-24.

## Alternatives considered

- **Atkinson Hyperlegible Next ExtraBold in capitals.** Recommended for identical output on every PC;
  the owner preferred Arial Black.
- **A bundled look-alike of Arial Black.** Not chosen.
- **Start with a colored Theme.** Rejected for now: plain black needs nothing else to work.

## Consequences

- The canonical path is still deterministic for the same faces. Golden tests run without installed
  faces, so they cover the stand-in; separate tests cover an injected face.
- Decision 22 still guarantees a Theme that needs no asset: a missing Arial Black never stops a slide.
- Reading identification no longer follows Decision 262's left-aligned title, and may show a label
  when the content carries one.
