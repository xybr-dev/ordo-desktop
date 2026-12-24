---
id: 316
title: Suggest breaks starts proposed lyric slide breaks
status: accepted
date: 2026-12-24
recorded: 2026-12-24
tags: [songs, rendering]
supersedes: []
superseded_by: null
amends: [18]
amended_by: []
sources: [docs/decisions/0018-lyric-pagination.md, docs/mockups/ordo-songs.js]
---

# Suggest breaks starts proposed lyric slide breaks

## Context

Decision [18](0018-lyric-pagination.md) says newly encoded or imported lyrics begin with
automatically proposed slide boundaries. Lyrics are stored as authored text whose blank lines are the
slide boundaries, so writing a proposal means changing the operator's text. Done on its own at
encoding or import time, that change would arrive unasked and without an Undo step.

## Decision

- **The operator asks for breaks.** The Lyrics editor has a **Suggest breaks** button beside Split and
  Join, which acts on the selected section.
- **Import writes no breaks itself.** Imported and typed lyrics stay exactly as given.
- **A suggestion is an ordinary lyric edit.** It adds blank lines at the proposed boundaries (inside a
  line, in place of the space), is one Undo step and one History point, and moves the section to Needs
  review.
- A proposal for lyrics or a section name that changed while it was measured is dropped.
- **A verse of up to four lines stays on one slide when it fits**, as the owner's own decks do. This
  replaces Decision 18's target of two phrases per slide. A line fits when it renders in four lines or
  fewer at the largest size, so a wrapped line counts as two, and type is never reduced to keep lines
  together. A longer run of fitting lines goes on the fewest slides that fit, then with the fewest
  one-line slides, then with the fuller slide first: 5 lines give 3+2, 6 give 4+2, 7 give 4+3, 9 give
  4+3+2. When four lines do not fit, 2+2 beats 3+1. Blank lines and lines that must be divided still
  end a run.

The owner decided this on 2026-12-24.

## Alternatives considered

- **Write breaks on import and encoding, as Decision 18 reads.** Rejected: it rewrites source text
  before the operator has seen it.
- **Show proposed boundaries without writing them.** Rejected: the stored blank lines would no longer
  say where slides start.

## Consequences

- This completes Decision 18's "lyrics start from proposed boundaries": they start when the operator
  asks, and can be undone. Apart from the two-phrase target, the other parts of Decision 18 are
  unchanged.
- A section nobody has asked about keeps its authored slides; one that does not fit is flagged as
  before.
