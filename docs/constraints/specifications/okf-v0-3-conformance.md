---
type: Constraint
title: OKF v0.3 Conformance
description: Fixed external specification constraint requiring okfq to obey Open Knowledge Format (OKF) v0.3 for bundle structure, syntax, resolution, semantics, and consumer conformance.
tags:
  - constraint
  - specification
  - okf
  - okf-v0-3
  - conformance
sources:
  - resource: https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md
    title: Open Knowledge Format (OKF) v0.3 Specification
---

# OKF v0.3 Conformance

## Constraint

`okfq` obeys [Open Knowledge Format (OKF) v0.3 (`SPEC.md`)](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) as the authoritative external specification. `SPEC.md` is the single source of truth for all OKF v0.3 definitions, syntax, resolution, semantics, and conformance rules; as an OKF v0.3 consumer and validator, `okfq` cannot deviate from the obligations below.

### Bundle root, directory structure, and reserved filenames

- A bundle is a directory tree rooted at a single bundle root containing UTF-8 Markdown files (`.md`) and optional non-Markdown assets; only the directory tree defines implicit parent/child structure (`SPEC.md` §2, §3).
- `index.md` and `log.md` are reserved filenames at every directory level; `okfq` MUST NOT treat `index.md` or `log.md` as concepts regardless of any frontmatter they contain (`SPEC.md` §3.1, §11.2).
- `index.md` and `log.md` are optional at every directory level (`SPEC.md` §3, §8, §9, §11.2).
- A bundle-root `index.md` MAY contain frontmatter with optional bundle metadata keys (`okf_version`, `title`, `description`, `license`) and extension keys; these keys apply to the bundle and do not apply to concepts in the bundle (`SPEC.md` §8.1).
- Every subdirectory `index.md` MUST have no frontmatter (`SPEC.md` §8).
- Every `log.md` MUST have no frontmatter, and its date headings MUST use the ISO 8601 `YYYY-MM-DD` form (`SPEC.md` §9).

### Concept identification, dot-paths, and file system boundaries

- A file under the bundle root is a concept if and only if its filename ends in `.md`, it is not a reserved filename (`index.md` or `log.md`), it is not excluded as a dot-path, and it has frontmatter containing a non-empty `type` string (`SPEC.md` §3.2, §4.1).
- The concept ID of a concept is its path within the bundle with the `.md` suffix removed (`SPEC.md` §2).
- A `.md` file without frontmatter or without a non-empty `type` is not a concept; `okfq` skips it without failing bundle conformance and SHOULD warn about it (`SPEC.md` §3.2, §11.1).
- A file under the bundle root whose filename does not end in `.md` is an asset, not a concept, and MAY be the target of a link or a path field (`SPEC.md` §2, §3.2).
- Files and directories whose names start with `.` are excluded from the bundle (`SPEC.md` §3.2).
- `okfq` reads only files under the bundle root and MUST NOT follow symbolic links that resolve outside the bundle root (`SPEC.md` §3.2).

### Frontmatter syntax and Markdown body

- A file with frontmatter MUST start on line 1 with exact `---` and end its frontmatter block at the next line that is exact `---` (`SPEC.md` §4).
- Each frontmatter block in a `.md` file under the bundle root MUST parse as a YAML 1.2 mapping under the core schema (`SPEC.md` §4, §11.1).
- Duplicate keys in frontmatter are forbidden; `okfq` rejects frontmatter containing duplicate keys (`SPEC.md` §4).
- Under the YAML 1.2 core schema, values that look like numbers or booleans SHOULD be quoted when string values are intended (for example `okf_version: "0.3"`), and custom YAML tags SHOULD NOT be used (`SPEC.md` §4).
- `type` is the only always-required key in concept frontmatter; optional standard keys are `title`, `description`, `resource`, and `tags`, alongside provenance, trust, lifecycle, Attested Computation, and extension keys (`SPEC.md` §4.1).
- Concept bodies use CommonMark with GitHub Flavored Markdown (GFM) tables and `[^label]` footnotes (`SPEC.md` §4.2).

### Timestamps

- The defined timestamp keys are `generated.at`, `verified[].at`, `stale_after`, `sources[].last_modified`, `usage_window.from`, and `usage_window.to` (`SPEC.md` §5).
- Valid timestamp values use only two RFC 3339 forms: `date-time` with a timezone offset (for example `"2026-06-30T14:00:00Z"`) or `full-date` (for example `"2026-06-30"`, meaning `00:00:00Z` on that UTC date); date-time values without a timezone offset and all other forms are invalid (`SPEC.md` §5).
- `okfq` MUST accept both quoted timestamp strings and YAML-native timestamps and dates (`SPEC.md` §5).

### Links and path fields

- Links are standard Markdown inline `[text](target)` and reference-style links; non-OKF syntaxes such as `[[wikilinks]]` are not OKF links (`SPEC.md` §6.1).
- The defined path fields are `resource`, `sources[].resource`, `computation`, `executor.resource`, `attester.resource`, and `superseded_by` (`SPEC.md` §6.2). A `sources[].resource` value MAY be an unfollowable scope descriptor rather than a path or URL (`SPEC.md` §5.1, §6.2).
- Link targets and path field values are RFC 3986 URI references with percent-encoding for spaces and reserved characters; bundle paths are case-sensitive (`SPEC.md` §6).
- `okfq` resolves both link targets (after stripping any `#fragment`) and path field values with the same three rules (`SPEC.md` §6, §11.2):
  1. A value with a URI scheme (for example `https:`) is an absolute URL.
  2. A value starting with `/` resolves from the bundle root.
  3. Any other value resolves from the directory of the file that contains it.
- `okfq` MUST resolve both in-bundle forms (bundle-root-relative `/` and file-relative) (`SPEC.md` §6, §11.2).
- Any link target or path field value resolving outside the bundle root is external and MUST NOT be read from the local file system (`SPEC.md` §6, §11.2).
- A link refers to a concept only when its target without `#fragment` resolves to a concept file; links to assets, directories, or non-concept files are valid non-concept links (`SPEC.md` §6.1).
- Concept-to-concept links and path fields resolving to concepts form the directed edges of the bundle graph (`SPEC.md` §6.4).

### Actor convention

- Identity fields (`generated.by`, `verified[].by`, `sources[].author`) use one of two actor forms (`SPEC.md` §7):
  - `<producer>/<version>` for agents and tools.
  - `<scheme>:<id>` with an opaque `<id>`, using defined schemes `human:`, `team:`, and `process:`.
- `okfq` MUST accept unknown `<scheme>:<id>` schemes and treat them as non-human (`SPEC.md` §7).
- Only `human:<id>` grants the `human-reviewed` trust tier; `team:` and all other actor forms are non-human (`SPEC.md` §7).

### Provenance, verification, and trust tiers

- Each `sources` entry requires `resource` and accepts optional `id`, `title`, credibility signals (`author`, `usage_count`, `last_modified`), and per-entry or sibling `usage_window` (`{ from, to }`) (`SPEC.md` §5.1).
- `generated` requires `by` and accepts optional `at` recording the last meaningful change to concept content (`SPEC.md` §5.2).
- Each `verified` event requires both `by` and `at`; a bare `{ by, at }` mapping MUST be treated as a single-item list, and an event missing `by` or `at` is ignored (`SPEC.md` §5.2, §11.2).
- A verification event is current when its `at` is equal to or later than `generated.at`, or when `generated` is absent (`SPEC.md` §5.3).
- `okfq` MUST compute trust tiers solely from current verification events (`SPEC.md` §5.3, §11.2):
  - no current event: `unverified`
  - current events from non-`human:` actors only: `machine-confirmed`
  - at least one current event from a `human:<id>` actor: `human-reviewed`
- Missing provenance or trust fields do not make a concept invalid; `okfq` MUST NOT reject an unverified concept (`SPEC.md` §5, §5.3, §11.2).

### Lifecycle fields

- `status` defines `draft`, `stable`, and `deprecated`; an absent `status` defaults to `stable` (`SPEC.md` §5.4).
- A `status` value outside that vocabulary is not `stable`: `okfq` excludes the concept when filtering to current knowledge while retaining the raw value (`SPEC.md` §5.4, §11.2).
- `superseded_by` is an optional single path field (`SPEC.md` §6.2) that has meaning only with `status: deprecated` (`SPEC.md` §5.4).
- `stale_after` is an optional RFC 3339 timestamp; a concept is stale when `now >= stale_after`, and `okfq` SHOULD determine staleness solely from `stale_after` (`SPEC.md` §5.5, §11.2).
- An empty or null `stale_after` is equivalent to an absent key; `okfq` MUST NOT treat an unparseable `stale_after` value as fresh and SHOULD report it as malformed (`SPEC.md` §5.5, §11.2).

### Attested Computation contract

- An Attested Computation is a standalone concept with `type: Attested Computation` (`SPEC.md` §10.1).
- `runtime` is required for `type: Attested Computation` (`SPEC.md` §10.2).
- `parameters` is an optional list of `{ name, type, required }` entries in which `name` and `type` are required and `required` defaults to `false` (`SPEC.md` §10.2).
- `computation` is an optional path field to a file containing the computation; `executor` (`resource` path field and `receipt` list) and `attester` (`resource` path field) are optional (`SPEC.md` §10.2).
- Computation resolution follows `SPEC.md` §10.3: if `computation` is present, it locates the computation file; otherwise the computation is the first fenced code block in the section headed `Computation` at any ATX heading level. When the referenced file does not exist or the `Computation` section has no fenced code block, the computation is missing and `okfq` MUST treat the concept as not attestable (`SPEC.md` §10.3).
- `okfq` MUST NOT show a value as attested when `runtime` or `attester` is absent (`SPEC.md` §10.2, §11.2).

### Conformance and consumer rules

- A bundle is conformant with OKF v0.3 when: (1) every frontmatter block in a `.md` file under the bundle root parses as a YAML mapping (`SPEC.md` §4), and (2) every present reserved file (`index.md`, `log.md`) conforms to `SPEC.md` §8 and §9 (`SPEC.md` §11.1).
- Value-normalization and tolerance rules (`SPEC.md` §11.2):
  - A null value, an empty string, and an empty list are equivalent to an absent key.
  - List fields (`tags`, `sources`, `verified`, `parameters`) MUST accept a single item as a one-item list; a scalar `tags` value is one tag and MUST NOT be split at commas.
  - Family entries missing a required key are ignored (and `okfq` SHOULD warn) without failing bundle conformance.
  - Defined keys with values outside their defined vocabulary are retained (and `okfq` MAY warn) without failing bundle conformance.
- Extension keys are permitted at any mapping level; keys starting with `x-` (conventionally `x-<producer>-<name>`) are reserved for producer-defined extensions (`SPEC.md` §4.1).
- `okfq` MUST NOT fail bundle conformance for (`SPEC.md` §4.1, §6.1, §11.2):
  - missing optional frontmatter fields,
  - unknown `type` values,
  - unknown extension keys at any mapping level,
  - broken links, or
  - missing `index.md` files.
- When a bundle-root `index.md` declares an unknown `okf_version` (`<major>.<minor>`), `okfq` SHOULD apply best-effort consumption rather than refusing the bundle (`SPEC.md` §12).

## Origin

- [Open Knowledge Format (OKF) v0.3 `SPEC.md`](https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md) (Version 0.3), the self-contained normative specification that `okfq` consumes and validates against; this constraint relies on the following sections:
  - §2 Terminology: bundle, bundle root, concept, concept ID, asset, frontmatter, link, path field, actor, trust tier, Attested Computation, extension key.
  - §3 Bundle structure, §3.1 Reserved filenames, §3.2 Concepts, assets, and other files: the bundle-root directory tree, `index.md` and `log.md`, concept identification, dot-paths, and symbolic links that go out of the bundle root.
  - §4 Concept documents, §4.1 Frontmatter, §4.2 Body: frontmatter delimiters, YAML 1.2 core schema, duplicate keys, required and optional keys, extension keys, and CommonMark with GFM tables and footnotes.
  - §5 Provenance, trust, and lifecycle (§5.1 `sources`, §5.2 `generated` and `verified`, §5.3 Trust tiers, §5.4 `status` and `superseded_by`, §5.5 `stale_after`), including the timestamp forms.
  - §6 Links and paths, §6.1 Links between concepts, §6.2 Path fields, §6.4 The bundle graph: URI references, percent-encoding, case-sensitivity, the three resolution rules, external values, and the directed edges of the bundle graph.
  - §7 Actor convention: `<producer>/<version>`, `<scheme>:<id>`, the defined schemes, and which scheme grants the `human-reviewed` trust tier.
  - §8 Index files and §8.1 Bundle metadata, §9 Log files: reserved-file frontmatter rules and `YYYY-MM-DD` date headings.
  - §10 Attested computations, §10.1, §10.2 Contract fields, §10.3 The computation: `type: Attested Computation`, `runtime`, `parameters`, `computation`, `executor`, `attester`, and computation resolution.
  - §11 Conformance, §11.1 Bundle conformance, §11.2 Consumer rules: the two conformance conditions, the consumer MUST and SHOULD rules, value normalization and tolerance, and the conditions that MUST NOT fail bundle conformance.
  - §12 Versioning: `<major>.<minor>` versions and best-effort consumption of an unknown `okf_version`.

## Requirements

- **`REQ-OKF-01` (Bundle-root read boundary and external-path exclusion):** For every command that reads a bundle, `okfq` reads files only under the selected bundle root. `okfq` classifies a link target or path field value as external, without any local file system read, when the value has a URI scheme, or when the bundle-root-relative (`/`-prefixed) or file-relative resolution of the value (after stripping `#fragment`, normalizing `.` and `..` dot-segments, and percent-decoding path segments per RFC 3986) resolves above the bundle root; `okfq` never follows an external value. As the sole exception, the direct `index.md` of an ancestor directory is read solely for the bundle-root ancestor note (see the `Bundle-root ancestor note` requirement of each behavior document and `docs/rules/bundle-root-path-isolation.md`).
- **`REQ-OKF-02` (Dot-path exclusion):** `okfq` excludes every file and directory whose name starts with `.` from bundle traversal and never treats a dot-path as a concept, a reserved file, an asset, a link target, or a path field target; a link target or path field value that resolves into a dot-path has no in-bundle target.
- **`REQ-OKF-03` (Symbolic link containment):** `okfq` reads or descends into a symbolic link under the bundle root only when its resolved target lies inside the canonical bundle root; `okfq` neither reads nor descends into a symbolic link whose resolved target lies outside the bundle root or cannot be resolved, and terminates traversal in the presence of symbolic link cycles.
- **`REQ-OKF-04` (Case-sensitive resolution of both in-bundle forms):** `okfq` resolves every link target and path field value with the three resolution rules (URI scheme, `/`-prefixed bundle-root-relative, file-relative), MUST resolve both in-bundle forms, and matches every path segment case-sensitively against the entry names enumerated under the bundle root, so that a case-mismatched target has no in-bundle target identically on case-sensitive and case-insensitive file systems.
- **`REQ-OKF-05` (Reserved filenames, concepts, and assets):** `okfq` never treats `index.md` or `log.md` as a concept, whatever frontmatter it contains. `okfq` identifies a concept exactly as a file whose name ends in `.md`, that is not a reserved filename, that is not a dot-path, and that has frontmatter containing a non-empty `type` string, and uses the concept ID (path within the bundle with the `.md` suffix removed) as the concept's identity. `okfq` skips a `.md` file without frontmatter or without a non-empty `type` without failing bundle conformance and warns about it. `okfq` treats a file whose name does not end in `.md` as an asset that MAY be the target of a link or a path field and is never a concept.
- **`REQ-OKF-06` (Bundle graph edges):** `okfq` forms the directed edges of the bundle graph only from concept-to-concept links and from path field values that resolve to concepts; a link whose target without `#fragment` resolves to an asset, a directory, or a non-concept file is a valid non-concept link that forms no edge; only `[text](target)` and reference-style links are OKF links; `okfq` accepts a broken link without failing bundle conformance.
- **`REQ-OKF-07` (Reserved-file conformance):** `okfq` reports a conformance error when a subdirectory `index.md` has frontmatter, when any `log.md` has frontmatter, or when a `log.md` date heading is not in the ISO 8601 `YYYY-MM-DD` form; `okfq` accepts an absent `index.md` or `log.md` at any directory level, accepts a bundle-root `index.md` without frontmatter or with frontmatter, and applies the bundle-root `index.md` frontmatter keys (`okf_version`, `title`, `description`, `license`, extension keys) to the bundle and never to concepts.
- **`REQ-OKF-08` (Frontmatter parsing and duplicate keys):** `okfq` recognizes frontmatter only when line 1 is exact `---` and the block ends at the next line that is exact `---`; `okfq` parses each frontmatter block as a YAML 1.2 mapping under the core schema, preserves unknown and extension (`x-`) keys at any mapping level, and reports frontmatter that is not a YAML mapping or that contains duplicate keys as a conformance error identifying the file and the cause, without panicking.
- **`REQ-OKF-09` (Timestamp parsing):** `okfq` accepts a timestamp value (`generated.at`, `verified[].at`, `stale_after`, `sources[].last_modified`, `usage_window.from`, `usage_window.to`) only as an RFC 3339 `date-time` with a timezone offset or `full-date` (meaning `00:00:00Z` on that UTC date), in quoted string form and in YAML-native timestamp or date form; `okfq` reports any other form as malformed without panicking, treats an unparseable `stale_after` as not fresh, and treats an empty or null `stale_after` as an absent key.
- **`REQ-OKF-10` (Value normalization and tolerance):** `okfq` treats a null value, an empty string, and an empty list as an absent key; accepts a single item for a list field (`tags`, `sources`, `verified`, `parameters`) as a one-item list; treats a scalar `tags` value as one tag without splitting it at commas; treats a bare `{ by, at }` mapping as a single-item `verified` list; ignores a family entry that lacks its required key (`sources` entry without `resource`, `verified` event without `by` or `at`, parameter without `name` or `type`, `generated` without `by`) with a warning; and retains the raw value of a defined key whose value is outside its defined vocabulary, in every case without panicking and without failing bundle conformance.
- **`REQ-OKF-11` (Actor convention and trust tier):** `okfq` accepts an identity value (`generated.by`, `verified[].by`, `sources[].author`) in the form `<producer>/<version>` or `<scheme>:<id>`; accepts an unknown `<scheme>:` and treats it as non-human; treats only `human:<id>` as human; and computes the trust tier solely from current verification events (an event is current when its `at` is equal to or later than `generated.at`, or when `generated` is absent): `unverified` with no current event, `machine-confirmed` with current events from non-`human:` actors only, and `human-reviewed` with at least one current event from a `human:<id>` actor. Missing provenance or trust fields never make a concept invalid, and `okfq` never rejects an unverified concept.
- **`REQ-OKF-12` (Lifecycle):** `okfq` treats an absent `status` as `stable`, accepts `draft`, `stable`, and `deprecated`, and excludes a concept whose `status` is outside that vocabulary when filtering to current knowledge while retaining the raw value; `okfq` resolves `superseded_by` as a path field; `okfq` determines staleness solely from `stale_after` (a concept is stale when `now >= stale_after`) with the current UTC time supplied as explicit `now`.
- **`REQ-OKF-13` (Attested Computation contract):** `okfq` treats a concept with `type: Attested Computation` as a standalone concept, requires `runtime` for it, accepts `parameters` as a list of `{ name, type, required }` entries in which `required` defaults to `false`, and resolves the computation from the `computation` path field when present and otherwise from the first fenced code block in the section headed `Computation` at any ATX heading level; when the referenced file does not exist or the `Computation` section has no fenced code block, `okfq` treats the concept as not attestable, and `okfq` never shows a value as attested when `runtime` or `attester` is absent.
- **`REQ-OKF-14` (Conformance verdict and non-rejection):** `okfq` reports a bundle as conformant with OKF v0.3 exactly when every frontmatter block in a `.md` file under the bundle root parses as a YAML mapping and every present reserved file conforms to the reserved-file conformance requirement `REQ-OKF-07`; `okfq` never fails bundle conformance for missing optional frontmatter fields, unknown `type` values, unknown extension keys at any mapping level, broken links, or missing `index.md` files.
- **`REQ-OKF-15` (Unknown `okf_version`):** when a bundle-root `index.md` declares an `okf_version` (`<major>.<minor>`) that `okfq` does not know, `okfq` applies best-effort consumption and does not refuse the bundle.
