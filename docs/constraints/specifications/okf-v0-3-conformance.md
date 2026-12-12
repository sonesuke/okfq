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
