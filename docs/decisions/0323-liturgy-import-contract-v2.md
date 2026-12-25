---
id: 323
title: Liturgy import contract v2
status: accepted
date: 2026-12-26
recorded: 2026-12-26
tags: [import, contracts]
supersedes: []
superseded_by: null
amends: [289]
amended_by: []
sources: [docs/contracts/README.md, contracts/liturgy-import/v1.schema.json, docs/plans/T3.14-implementation-plan.md]
---

# Liturgy import contract v2

## Context

`liturgy-import` v1 (T0.8 spike contract) carries neither a reading's proclamation title, nor the words a
response answers, nor who says either. Without them a file can fill neither the title slide of a Reading nor an exchange of a
Mass plan. Decision [311](0311-presentation-snapshot-manifest-v2-in-json.md) keeps v1 contracts as
recorded, even when nothing has shipped in them. v1 also leaves the words for roles and languages open.

## Decision

- Define `liturgy-import` **v2** (`schema_version: 2`): the shape of v1 with four optional members:
  `readings[].title`, and `responses[].prompt`, `prompt_speaker` and `speaker`. A v2 document without them
  is valid. v2 also refuses text that is only white space.
- v1 stays as recorded for the spike. Ordo reads v2 only and refuses any other version with the
  compatible-version message.
- **Roles** known by name are the five reading roles of a template, and `psalm-refrain`, `acclamation`,
  `opening` and `closing` for responses. Any other role is kept as written and needs a choice in the review.
- **Speakers** have the names of the exchange editor: `priest`, `deacon`, `lector`, `cantor` or
  `commentator` for a prompt, and `all`, `choir` or `cantor` for a response. Any other value is kept as
  written and asked in the review. When one is omitted, the review uses the editor's defaults, `priest` and
  `all`.
- An entry that is valid but does not fit a Mass, such as a refrain that follows no Psalm, is asked in the
  review. It never makes the file Invalid and is never dropped silently.
- **Languages** belong to each entry. A value is an ISO 639 code from a fixed table or a name of one of
  Ordo's languages. Any other value is kept as written and counts as not understood; it does not make the
  file Invalid. This amends Decision
  [289](0289-liturgy-import-review-copies-into-a-celebration-s-mass-plans.md): an entry's target plans are
  those in the entry's language, not in one language of the file.

## Alternatives considered

- **Add the new members to v1.** It changes a recorded contract in place, which Decision 311 rejected.
- **Refuse unknown roles, speakers and languages.** One unfamiliar word would block a whole file whose text is good,
  and the operator can answer the question in the review.

## Consequences

- The spike CLI does not read v2 files, as with `song-import` v2.
- `docs/contracts/README.md` has the authoring guide, with the role, speaker and language
  tables and the combinations that the review asks about.
