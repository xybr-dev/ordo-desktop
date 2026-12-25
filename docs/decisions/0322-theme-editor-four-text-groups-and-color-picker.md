---
id: 322
title: Four text groups and a color pop-up in the Theme Editor
status: accepted
date: 2026-12-25
recorded: 2026-12-25
tags: [themes]
supersedes: []
superseded_by: null
amends: [96, 284]
amended_by: []
sources: [docs/plans/T3.3-implementation-plan.md]
---

# Four text groups and a color pop-up in the Theme Editor

## Context

Decision [284](0284-theme-library-cards-the-layout-group-and-a-shared-save.md) gives the Theme Editor one size, one weight and a fixed typeface.
Decision [317](0317-follow-the-parish-decks-for-congregation-slides.md) since gave Themes two typefaces, capitals, and
three text colors, set for eleven kinds of text. Colors had only a small sample and a code to type.

## Decision

- **Typography has four groups:** **Responses and psalm**, **Lyrics**, **Readings and other text**, and **Titles and
  labels**. Each has its typeface (Atkinson or EB Garamond), **As typed** or **Capitals**, weight (Regular, Bold or
  ExtraBold) and size. Line spacing is one choice for the whole Theme.
- The kinds of text inside a group change together. Sizes keep the proportions they have in Ordo Black.
  Labels are always drawn in capitals; **Titles and labels** decides the case of titles only.
- **Colors** are **Text**, **Labels** and **Quiet text**, then the background. Each opens a pop-up with up to eight
  suggested colors, a field to mix one, and its code. Only colors that read well against what they are used
  with are suggested.
- The slide and the contrast result change while a color is picked. The thresholds of Decision 284 stay. A low
  contrast warns and never blocks saving.

The owner decided this on 2026-12-25.

## Alternatives considered

- **Eleven separate rows.** Full control, but crowded, and easy to make inconsistent.
- **Size and weight only, as first designed.** It can't make what the parish already uses.

## Consequences

- A Theme whose kinds of text differ inside a group shows the values of the group's main kind. Nothing changes
  until the operator sets that group.
- The stored form of a Theme does not change.
