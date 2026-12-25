# Liturgy import fixtures

Fixtures for the liturgy-import v2 contract (T3.14). `contract/` holds the payload corpus in the seven categories of the T0.8 corpus (`unknown-version.reject` is a v1 payload) plus `duplicate-id`, `null-member`, `impossible-date` and `blank-text`. Each `.reject` has a `.expect` file naming the finding code. The JSON Schema cannot see a duplicate id, a date the calendar lacks, a blank text, a missing reference or a wrong hash; only the reader can. The v1 corpus stays in `tests/fixtures/contracts/liturgy-import/`.
