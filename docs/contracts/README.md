# Ordo packaging contract (for AI and offline tool authors)

Status: T0.8 WP2 spike contract, version 1. The schemas live in
`contracts/<contract>/v1.schema.json`; the Rust validators that mirror them live
in `tools/artifact-container-spike/src/contracts/`; the fixture corpus lives in
`tests/fixtures/contracts/`.

An Ordo file (`.ordo`) is a standard ZIP archive. Nothing here needs Ordo to
create one: any ZIP tool and any JSON tool are enough. Ordo never trusts the
extension. The verified `manifest.json` decides what the file is.

## 1. ZIP layout

```
manifest.json      required, the root manifest (JSON object)
payload.json       required, the kind's structured JSON payload
assets/...         optional, binary or text files referenced by the payload
```

Rules enforced on every archive:

- Entry names are relative, use forward slashes, and contain no `..`, no
  backslash, no drive prefix, no NUL, and no empty segment. Names are compared
  case-insensitively for duplicates.
- Directory entries (names ending in `/`) are allowed and carry no content.
  Symlinks and other non-regular entries are rejected.
- Every archive file must be listed in the manifest, and every listed file must
  be present. Unlisted entries are rejected.

## 2. Manifest fields

`manifest.json` is an object with exactly these members (no others are allowed):

| Member | Type | Rule |
|---|---|---|
| `format` | string | must be `"ordo-container"` |
| `format_version` | integer | must be `1` |
| `kind` | string | one of `song-import`, `liturgy-import`, `celebration-package`, `parish-backup`, `diagnostic-report` |
| `schema_version` | integer | the payload contract version, at least `1`; the versions this build reads are listed per kind in section 4 |
| `artifact_id` | string | UUIDv4, lowercase, hyphenated; stable identity of this file |
| `created_at` | string | RFC 3339 UTC, `YYYY-MM-DDTHH:MM:SSZ` |
| `payload` | object | `{ "path": "payload.json", "sha256": "<hex>", "size": <bytes> }` |
| `assets` | array | one `{ "path": "assets/...", "sha256": "<hex>", "size": <bytes> }` per asset file; may be empty |

`recovery-journal` is a local file, not a container kind. Its manifest entry does
not exist.

## 3. Hashing rule

- `sha256` is the **lowercase hexadecimal** SHA-256 digest (64 characters) of the
  **exact uncompressed bytes** stored in the archive. Do not hash the compressed
  bytes, do not re-serialize JSON, and do not normalize line endings before
  hashing. The payload hash covers `payload.json` byte for byte.
- `size` is the exact uncompressed byte count of that file.
- Hashes appear in three places: the manifest (container checksum of each file),
  the payload (a content hash of data inside the payload, defined per contract in
  section 6), and nowhere else.

## 4. Kinds and contracts

| Kind | Payload contract | Supported payload versions | Notes |
|---|---|---|---|
| `song-import` | `song-import` | 2 | one Song work with Arrangements, sections and a Sequence (decisions 16, 40) |
| `liturgy-import` | `liturgy-import` | 2 | readings and responses for one Celebration |
| `celebration-package` | `celebration-package` | 1 | embeds `snapshot-manifest` v1 objects; embedding v2 is a later `celebration-package` bump |
| `parish-backup` | `parish-backup` | 1 | database file plus assets |
| `diagnostic-report` | `diagnostic-report` | 1 | always opened read-only |

`snapshot-manifest` and `recovery-journal` have schemas but are not container
kinds (`snapshot-manifest` v1 and v2, and `recovery-journal` v1 and v2, are
separate schemas, see section 5): the first is embedded in a Celebration Package,
the second is a local file. `recovery-journal` v1 is frozen and the application
never reads it; v2 (Decision 314) is the compact state record the application
writes and reads.

## 5. Versioning and unknown versions

- `format_version` and `schema_version` are integers. This build supports
  `format_version` `1` only; each kind's supported `schema_version`s are the
  "Supported payload versions" column of section 4.
- An archive whose `schema_version` is higher than this build supports, or whose
  `kind` this build does not know, is refused with the `Unsupported` outcome and a
  compatible-version message such as
  `requires an Ordo version supporting song-import v2; this build supports v1`.
  It is never guessed or partially read. The payload validator reports a
  supported-kind version mismatch as code `unsupported-version`.
- A `format_version` greater than `1` is refused with the `Unsupported` outcome,
  as kind `container`, supported `v1`, and the same compatible-version message
  style: `requires an Ordo version supporting container v2; this build supports v1`.
- A `format_version` that is not an integer, or is `0`, a wrong `format` string,
  or an unknown or missing manifest member is a bad manifest (`Invalid`).
- `snapshot-manifest` has two frozen versions. v1 (`schema_version` 1) is the T0.8
  spike shape and stays as recorded. v2 (`schema_version` 2, Decision 311,
  `contracts/snapshot-manifest/v2.schema.json`) is the on-disk `snapshot.json` of a
  Presentation snapshot: Themes, Mass sections, items, Cues, frames and assets. A
  v2 reader refuses a v1 document (and any other version) with the compatible-version
  message, for example `requires an Ordo version supporting snapshot-manifest v1;
  this build supports v2`; it never reads it as a v2 document.
- `song-import` also has two versions. v1 (`schema_version` 1,
  `contracts/song-import/v1.schema.json`) is the T0.8 spike shape, slide-centred, and
  stays as recorded for the spike. v2 (`schema_version` 2,
  `contracts/song-import/v2.schema.json`) carries sections, Song and Arrangement
  details and a Sequence of section ids. Nothing shipped in the v1 shape, so a v2 reader
  refuses a v1 document (and any other version) with the compatible-version message,
  for example `requires an Ordo version supporting song-import v1; this build supports
  v2`; it never reads it as a v2 document.
- `liturgy-import` also has two versions (Decision 323). v1 (`schema_version` 1,
  `contracts/liturgy-import/v1.schema.json`) is the T0.8 spike shape and stays as
  recorded for the spike. v2 (`schema_version` 2,
  `contracts/liturgy-import/v2.schema.json`) is that shape with four optional members: a
  reading's `title`, and a response's `prompt`, `prompt_speaker` and `speaker`. It also
  refuses text that is only white space. Nothing shipped in the v1 shape, so a v2
  reader refuses a v1 document (and any other version) with the compatible-version message.
- `recovery-journal` also has two versions. v1 (`schema_version` 1) is the frozen
  append-only action log; the application never reads it. v2 (`schema_version` 2,
  Decision 314, `contracts/recovery-journal/v2.schema.json`) is a compact state
  record that each write replaces whole. A v2 reader reports any other
  `schema_version` as an unknown version before it checks the rest of the shape,
  and rejects it rather than guessing.

## 6. Payload contracts: shape and references

Every payload object has a `schema_version` (the version its contract defines; 1 for every contract but `song-import` and `liturgy-import`, which are 2) and a stable `id` (a UUIDv4, or
UUIDv4 identities for the addressable records inside it). Every object forbids
unknown members. The shape is defined in the schema; the rules below are the
checks beyond shape.

| Contract | Internal references (`missing-reference`) | Hash rule (`hash-mismatch`) |
|---|---|---|
| `song-import` v2 | each Arrangement `sequence` entry names a section of the same Arrangement; ids are unique in the document | `arrangements[].content_sha256` = SHA-256 of every line in section order, then slide order within each section, each followed by a single LF |
| `liturgy-import` v2 | a response `follows` names a reading; ids are unique among readings and responses | `readings[].text_sha256` and `responses[].text_sha256` = SHA-256 of that text's exact UTF-8 bytes |
| `snapshot-manifest` v1 | each item `asset_ids` entry names an asset of the same snapshot | `assets_fingerprint` = fingerprint of all `assets[].sha256` |
| `snapshot-manifest` v2 | each Project Cue `behavior.frame_id` names a frame, every frame is shown by a Project Cue, every frame image names an asset, every asset is used, and ids are unique (checked by the Presentation snapshot reader, not by the spike validators) | `dependencies_fingerprint` = fingerprint of all `frames[].sha256` and `assets[].sha256` |
| `celebration-package` | every snapshot asset is listed in the package `assets` with identical path, size, and sha256 (a missing id is `missing-reference`, a difference is `hash-mismatch`) | `package_version.fingerprint` = fingerprint of the snapshot `id`s |
| `parish-backup` | `parish.logo_asset_id`, when present, names an asset | `assets_fingerprint` = fingerprint of `database.sha256` and all `assets[].sha256` |
| `diagnostic-report` | each log `asset_id` names an asset of the report | `assets_fingerprint` = fingerprint of all `assets[].sha256` |
| `recovery-journal` v2 | none beyond shape; `cue_id` and snapshot identity are checked against the loaded snapshot by the journal module, not by the schema | `record_sha256` = SHA-256 of the record's canonical JSON with the `record_sha256` member removed. Canonical is the codec's own serialization: members in schema order, no whitespace, `serde_json` string escaping |
| `recovery-journal` v1 (frozen) | `cue_position.last_entry_seq` equals the last entry `seq` (0 when there are none) | `entries_fingerprint` = SHA-256 of one line per entry, in order: `seq`, TAB, `kind`, TAB, `cue_index`, LF |

**Fingerprint rule.** Used by `snapshot-manifest` (v1 and v2), `celebration-package`,
`parish-backup`, and `diagnostic-report`: take the listed values, sort them by
their bytes, write each followed by a single LF, and take the SHA-256 of that text
(lowercase hex). An empty list hashes the empty string
(`e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`).

Payload hashes cover data the payload itself carries. The bytes of a referenced
asset or database file are checked by the container layer against the manifest
entry and the payload's `sha256`.

Identifiers: UUIDs must be lowercase, hyphenated, and version 4. Any other form is
a `schema` error.

## 7. Error codes

| Code | Meaning |
|---|---|
| `schema` | missing, unknown, or mistyped member; malformed UUID, hash, date, or path; empty required array |
| `unsupported-version` | `schema_version` is not supported by this build |
| `missing-reference` | an internal reference names no record in the document |
| `hash-mismatch` | a recorded hash or fingerprint differs from the recomputed value |

Each finding carries a JSON Pointer (RFC 6901) to the offending value. Every
problem is collected in one pass. Semantic rules run only after the shape is
clean.

## 8. Limits

The spike's inspection limits (`InspectLimits::default()` in `src/inspect.rs`,
used for every import and for reopen verification in `create`):

| Limit | Value |
|---|---|
| archive size (`max_archive`) | 64 MiB |
| entries (`max_entries`) | 4096 |
| one uncompressed entry (`max_entry`) | 1 GiB |
| total uncompressed (`max_total`) | 4 GiB |
| compression ratio (`max_ratio`) | 200 |

The ZIP format constants (`lib.rs`): `FORMAT` = `ordo-container`,
`FORMAT_VERSION` = 1, `MANIFEST_PATH` = `manifest.json`, `PAYLOAD_PATH` =
`payload.json`, `ASSETS_PREFIX` = `assets/`, `SUPPORTED_VERSIONS` = `[1]`.

Parish Backups are temporarily capped at 64 MiB like every other kind. This
is an owner decision; revisit it when a per-kind archive limit is needed.

Exceeding a limit is an `Invalid` outcome, not a partial read. Entry content is
read through a bounded reader that stops one byte past the declared size.

The application's song-import and liturgy-import readers have the same limits except two: one
uncompressed entry is at most 64 MiB, and `payload.json` at most 8 MiB. They also refuse, as
`Invalid`, a JSON member with duplicate object keys, a list or object of more than 4096 items, or
more than 200,000 values in all. A read lists at most 200 findings and says when there
are more.

## 9. Invalid versus Needs decision

- **Invalid** (`Inspection::Invalid`): the file fails its required container
  rules, integrity, dependency closure, or supported-version check, so it cannot
  take part in any import. Examples: a missing manifest, a bad path, a hash
  mismatch, a payload that fails its contract. Fix the file and try again.
- **Needs decision** (reconciliation layer only): the file is structurally valid
  but its identity or reconciliation outcome needs an operator choice, such as a
  duplicate Song work. The container layer never produces this outcome. It is a
  separate type so that Invalid is never confused with a judgement call.

## 10. Make a song-import `.ordo` by hand

Start from `contracts/song-import/examples/minimal-v2.json`, which is a valid
v2 payload (`schema_version` 2; `examples/minimal.json` is the frozen v1 example). Replace its UUIDs with fresh UUIDv4 values (any UUID generator works,
for example `python -c "import uuid; print(uuid.uuid4())"`).

1. Write `payload.json`. Keep the file as UTF-8 without a BOM. Compute each
   Arrangement's `content_sha256` with the rule in section 6: write every lyric line
   of the Arrangement in section order, then slide order, each followed by one LF,
   and take the SHA-256 of that text (lowercase hex).
2. Compute the payload hash and size from the exact bytes on disk:
   - `sha256sum payload.json` (Git Bash) or
     `(Get-FileHash payload.json -Algorithm SHA256).Hash.ToLower()` (PowerShell)
   - `wc -c < payload.json` (Git Bash) or `(Get-Item payload.json).Length`
3. Write `manifest.json`:

   ```json
   {
     "format": "ordo-container",
     "format_version": 1,
     "kind": "song-import",
     "schema_version": 2,
     "artifact_id": "<fresh UUIDv4>",
     "created_at": "2026-10-10T09:00:00Z",
     "payload": { "path": "payload.json", "sha256": "<hash>", "size": <bytes> },
     "assets": []
   }
   ```

4. Zip the two files so that `manifest.json` and `payload.json` sit at the root of
   the archive, with forward-slash names. Any ZIP tool does this:
   - Info-ZIP: `zip -X -D song.ordo manifest.json payload.json`
   - Python: `python -c "import zipfile; z=zipfile.ZipFile('song.ordo','w',zipfile.ZIP_DEFLATED); z.write('manifest.json','manifest.json'); z.write('payload.json','payload.json'); z.close()"`

   Do not use Windows PowerShell 5.1 `Compress-Archive`: it can write backslash
   entry names, which the inspector rejects.
5. Check the file with the spike CLI from the repository root:

   ```
   cargo run -p artifact-container-spike -- inspect song.ordo
   ```

   The spike CLI still validates the frozen v1 payload shape, so it refuses a v2
   payload. Check a v2 file by importing it in Ordo (Songs, Import .ordo): Review Song
   import lists each failure with its JSON Pointer under View technical details.

A song-import container carries no assets: keep `assets` empty; a non-empty list is
invalid ("song-import v2 carries no assets").

A `liturgy-import` file is made the same way: start from
`contracts/liturgy-import/examples/minimal-v2.json`, compute each `text_sha256` with the rule in
section 6, and write `"kind": "liturgy-import"` in the manifest. It carries no assets either.

## 11. The spike CLI

The spike CLI works with the frozen v1 payload shapes; it does not read song-import v2
or liturgy-import v2.

```
cargo run -p artifact-container-spike -- create song-import contracts/song-import/examples/minimal.json out.ordo
cargo run -p artifact-container-spike -- inspect out.ordo
```

`create` validates the payload, writes `manifest.json` and the payload into a
temporary sibling of `out.ordo`, reopens and verifies it, and only then renames it
into place. A failure leaves any existing `out.ordo` untouched. The CLI takes no
asset arguments; the library `create` function does.

`inspect` extracts only into a temporary staging directory. It never writes
anywhere else, and it has no Parish argument.

## 12. Fixtures for authors

For each contract, `contracts/<contract>/examples/minimal.json` is a copy of the
minimal valid fixture (`song-import` also has `examples/minimal-v2.json`, a copy of
`tests/fixtures/song-import/contract/minimal.valid.json`, and `liturgy-import` the same from
`tests/fixtures/liturgy-import/contract/`; `examples/minimal.json` stays
the frozen v1 example, as `snapshot-manifest` and `recovery-journal` do). The full corpus is in
`tests/fixtures/contracts/<contract>/` (for `song-import` v2:
`tests/fixtures/song-import/contract/`, with the batch and Markdown fixtures beside it; for
`liturgy-import` v2: `tests/fixtures/liturgy-import/contract/`):

- `minimal.valid.json`, `representative.valid.json`, `boundary.valid.json`
- `invalid.reject.json`, `unknown-version.reject.json`,
  `missing-reference.reject.json`, `tampered-hash.reject.json`, each with a sibling
  `.expect` file naming the expected code

Run `cargo test -p artifact-container-spike contracts` to check the corpus and the
schemas.

## 13. Song import for AI authors

A tool that extracts songs (for example from a scanned binder) can produce a
`song-import` v2 payload for people to review in Ordo. Nothing is saved until a
person approves it. The schema is `contracts/song-import/v2.schema.json`; start from
`contracts/song-import/examples/minimal-v2.json`.

**Song fields** (the document is one Song work):

| Field | Required | What Ordo does with it |
|---|---|---|
| `schema_version` | yes | `2` |
| `id` | yes | UUIDv4 of the Song work. Use the same id every time the same song is exported again: Ordo recognises it as the same Song and never duplicates it |
| `title` | yes | the primary title; also matched, ignoring case and spacing, against existing titles and aliases |
| `aliases` | no | alternative titles |
| `composer` | no | the attribution (who the work is credited to) |
| `source` | no | where the song came from |
| `rights` | no | rights notes |
| `liturgical_moments` | no | for example `Entrance` |
| `occasions` | no | occasion tags |
| `arrangements` | yes | at least one |

**Arrangement fields:**

| Field | Required | What Ordo does with it |
|---|---|---|
| `id` | yes | UUIDv4, stable like the Song id; the same id again means "the same Arrangement" |
| `title` | no | the Arrangement title |
| `languages` | yes | at least one, from the list below |
| `choirs` | no | Choir names; matched to existing Choirs (case and spacing ignored), created when missing |
| `translator`, `adapter` | no | stored together as the rendition attribution ("translator; adapter") |
| `occasions` | no | occasion tags |
| `notes` | no | notes |
| `extraction_warnings` | no | doubts you want the reviewer to see; shown during review, never stored |
| `content_sha256` | yes | hash of the lyrics (section 6) |
| `sections` | yes | at least one: `id` (UUIDv4, unique in the document; Ordo mints its own local ids), optional `label`, and `slides`, each `{ "lines": [...] }` with at least one line |
| `sequence` | yes | at least one section `id`; repeat an id to repeat a section |

Omit optional members; never write `null`. A line is one lyric line: no line break and
at least one visible character. Ordo keeps the slide breaks as written; the import review is
where a person checks what comes in.

**Languages.** A value must be the name, or another name, of one of Ordo's built-in
languages (matched ignoring case, exactly, not as a fragment); Ordo stores the name:

| Name | Other names |
|---|---|
| Cebuano | Bisaya, Binisaya, Sinugbuanon, Visayan |
| English | |
| Tagalog | Filipino, Pilipino |
| Latin | |
| Hiligaynon | Ilonggo |
| Waray | Winaray, Samar-Leyte |
| Ilocano | Iloko |
| Kapampangan | Pampango |
| Bikol | Bicolano |
| Pangasinan | |
| Chavacano | Chabacano, Zamboangueño |
| Spanish | Español |
| Italian | |
| Korean | |
| Chinese (Mandarin) | |

**What makes a document Invalid.** The whole document is refused, never partly read,
and stays in the review list with the reason: not an Ordo file; another kind than
`song-import`; contents that don't match the manifest; JSON that doesn't follow the
schema (including a duplicate id or a `null` member); a `sequence` entry that names no
section of its Arrangement; a `content_sha256` that doesn't match the lyrics; a
language that isn't one of Ordo's; a newer `schema_version` than this build reads (the
message asks to update Ordo); an Arrangement id used by another document in the same
import; a non-empty `assets` list.

**Markdown is the human route.** A person who does not use JSON writes a `.md` or
`.txt` song: YAML front matter between `---` lines, then the words. The front matter
keys are the same words as the fields above (`title`, `aliases`, `composer`,
`source`, `rights`, `arrangement`, `language`, `choirs`, `translator`, `adapter`,
`liturgical_moments`, `occasions`, `notes`); only `title` and `language` are
required. `[Label]` alone on a line starts a section, a blank line is a slide boundary,
and `[Repeat: Label]` repeats a section in the Sequence:

```
---
title: Salamat, Ginoo
language: Cebuano
choirs: [Koro San Roque]
---
[Koro]
Salamat, Ginoo,
sa imong gugma

[Bersikulo 1]
Sa kabuntagon ako moawit
sa imong dakong gugma
[Repeat: Koro]
```

## 14. Liturgy import for AI authors

A tool that prepares the readings and responses of one Celebration can produce a
`liturgy-import` v2 payload for people to review in Ordo. Nothing is copied into a Mass until a
person approves it. The schema is `contracts/liturgy-import/v2.schema.json`; start from
`contracts/liturgy-import/examples/minimal-v2.json`.

**Document fields:**

| Field | Required | What Ordo does with it |
|---|---|---|
| `schema_version` | yes | `2` |
| `id` | yes | UUIDv4 of this document |
| `source` | no | where the text came from; information only |
| `celebration` | yes | `id` (UUIDv4), `date` (`YYYY-MM-DD`, a day that exists) and `title` |
| `readings` | yes | at least one, in order |
| `responses` | yes | in order; may be empty |

**Reading fields:** `id`, `role`, `text` and `text_sha256` are required; `language`, `citation`
and `title` (the proclamation title) are optional.

**Response fields:** `id`, `role`, `text` and `text_sha256` are required; these are optional:

| Field | What Ordo does with it |
|---|---|
| `language` | see **Languages** below |
| `follows` | the `id` of the reading it belongs to |
| `prompt` | the words it answers; only the operator sees them |
| `prompt_speaker` | who says the prompt: `priest`, `deacon`, `lector`, `cantor` or `commentator` |
| `speaker` | who says the response: `all`, `choir` or `cantor` |

Speakers are matched exactly as written here. Any other value is kept as written, and the reviewer is
asked. When one is omitted, the review uses the editor's defaults: `priest` for a prompt and `all` for
a response. For example:

```json
{
  "id": "00000000-0000-4000-8000-000000000122",
  "role": "opening",
  "language": "tl",
  "follows": "00000000-0000-4000-8000-000000000114",
  "prompt_speaker": "deacon",
  "prompt": "Sumainyo ang Panginoon.",
  "speaker": "all",
  "text": "At sumaiyo rin.",
  "text_sha256": "b84f929505c07e32345d4eec5f0b58a686f488831aad0ff2f865e1fa7557e5a6"
}
```

Omit optional members; never write `null`. Text is kept byte for byte, line endings included.

**Roles** are matched exactly as written here. Any other role is kept as written, and the reviewer
chooses where the entry goes.

| Entry | Role | Meaning |
|---|---|---|
| reading | `first-reading`, `responsorial-psalm`, `second-reading`, `gospel-acclamation`, `gospel` | the reading of that name |
| response | `psalm-refrain` | the refrain of the Psalm it follows |
| response | `acclamation` | said between the title and the passage of the reading it follows |
| response | `opening`, `closing` | said before or after the passage of the reading it follows |

The verses of a `responsorial-psalm` are the paragraphs of its text: one or more blank lines
separate two verses. Lines end at LF or CRLF.

**Combinations.** Several `opening` or `closing` entries for one reading are its exchanges, in list
order. Whatever does not fit is asked in the review. It never makes the file Invalid and is never
dropped silently:

- a response with one of the four roles and no `follows`;
- a response of a kind that does not go with the reading it follows, such as a `psalm-refrain` after a
  Gospel;
- a second `psalm-refrain` or `acclamation` for one reading;
- a `prompt` or `title` with no place, such as a prompt on a refrain or a title on a Psalm;
- a reading role that comes twice;
- a response without a language that follows a reading with one.

`celebration.id` is the file's own and names nothing in Ordo: a file is matched to a Celebration by its
date. Later versions of Ordo may know more roles and languages without a new contract version.

**Languages.** Each entry has its own, so one document can hold several. A value is a name or other
name from the table in section 13, or one of these ISO 639 codes, ignoring case, without a region such as `en-PH`. Any other value is
kept as written, and the reviewer is asked, as for an entry without a language.

| Language | Codes | Language | Codes |
|---|---|---|---|
| Cebuano | `ceb` | Bikol | `bik`, `bcl` |
| English | `en`, `eng` | Pangasinan | `pag` |
| Tagalog | `tl`, `tgl`, `fil` | Chavacano | `cbk` |
| Latin | `la`, `lat` | Spanish | `es`, `spa` |
| Hiligaynon | `hil` | Italian | `it`, `ita` |
| Waray | `war` | Korean | `ko`, `kor` |
| Ilocano | `ilo` | Chinese (Mandarin) | `zh`, `zho`, `cmn` |
| Kapampangan | `pam` | | |

**What makes a document Invalid.** The whole document is refused with its reasons: not an Ordo file;
another kind than `liturgy-import`; contents that don't match the manifest; JSON that doesn't follow
the schema; a text, role or other value that is only white space; a date the calendar doesn't have;
two entries with one `id`; a `follows` that names no reading; a `text_sha256` that doesn't match
its text; a non-empty `assets` list. A file in another version is refused with the
compatible-version message.
