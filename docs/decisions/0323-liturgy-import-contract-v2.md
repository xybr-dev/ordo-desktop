---
id: 323
title: Liturgy import contract v2
status: accepted
date: 2026-12-26
recorded: 2026-12-26
tags: [import, contracts]
supersedes: []
superseded_by: null
amends: []
amended_by: []
sources: [docs/contracts/README.md, contracts/liturgy-import/v1.schema.json, docs/plans/T3.14-implementation-plan.md]
---

# Liturgy import contract v2

## Context

`liturgy-import` v1 (T0.8 spike contract) carries neither a reading's proclamation title nor the words a
response answers. Without them a file can fill neither the title slide of a Reading nor an exchange of a
Mass plan. Decision [311](0311-presentation-snapshot-manifest-v2-in-json.md) keeps v1 contracts as
recorded, even when nothing has shipped in them. v1 also leaves the words for roles and languages open.

## Decision

- Define `liturgy-import` **v2** (`schema_version: 2`): the shape of v1 with two optional members,
  `readings[].title` and `responses[].prompt`. A v2 document without them is valid.
- v1 stays as recorded for the spike. Ordo reads v2 only and refuses any other version with the
  compatible-version message.
- **Roles** known by name are the five reading roles of a template, and `psalm-refrain`, `acclamation`,
  `opening` and `closing` for responses. Any other role is kept as written and needs a choice in the review.
- **Languages** belong to each entry. A value is an ISO 639 code from a fixed table or a name of one of
  Ordo's languages. Any other value is kept as written and counts as not understood; it does not make the
  file Invalid.

## Alternatives considered

- **Add the two members to v1.** It changes a recorded contract in place, which Decision 311 rejected.
- **Refuse unknown roles and languages.** One unfamiliar word would block a whole file whose text is good,
  and the operator can answer the question in the review.

## Consequences

- The spike CLI does not read v2 files, as with `song-import` v2.
- `docs/contracts/README.md` has the authoring guide, with the role and language tables.
