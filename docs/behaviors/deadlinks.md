---
type: Behavior
title: deadlinks
description: Expected behavior of okfq deadlinks for checking in-bundle Markdown links and OKF path fields under the bundle root specified with --bundle or the current working directory when --bundle is omitted, and reporting broken targets.
tags:
  - okfq
  - behavior
  - deadlinks
  - links
---

# deadlinks

`okfq deadlinks [--bundle <path> | <bundle>] [--quiet]` checks in-bundle Markdown links and OKF path fields under the bundle root without modifying files. When `--bundle <path>` or an optional positional `<bundle>` is provided, that path is used as the bundle root (passing both is a usage error); when neither is provided, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`). On every completed run (exit status `0` or `1`), `deadlinks` writes a one-line summary (`okfq deadlinks: <N> concepts, <D> dead links`) to standard error unless `--quiet` is passed.

## Factors and Levels

`deadlinks` operates on the shared system state (`--bundle path`, `bundle content`, `exit status`, `standard output`, `standard error`) defined in [Shared System State](index.md), and takes one argument factor: `deadlinks options`. Shared definitions for `--bundle path`, `exit status`, and the base levels `not applicable`, `not run`, and `empty` live in [Shared System State](index.md); the tables below define only the level narrowings and argument factor used by `deadlinks`.

### State factor: `--bundle path`

Includes all base levels from [Shared System State](index.md) and the following levels:

| Level                                          | Meaning                                                                                                                                     |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `positional existing directory`                | Positional `<bundle>` (without `--bundle`) resolves to an existing directory used as the bundle root (equivalent to `--bundle <path>`).     |
| `conflicting --bundle and positional <bundle>` | Both `--bundle <path>` and a positional `<bundle>` are provided (or more than one positional argument is provided), which is a usage error. |

### State factor: `bundle content`

Includes `not applicable` from [Shared System State](index.md) and the following in-bundle levels:

| Level                                                          | Meaning                                                                                                                                                                                                                                         |
| -------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `no references`                                                | Empty directory or in-bundle `.md` files containing no Markdown links and no OKF path fields.                                                                                                                                                   |
| `valid root-relative targets`                                  | In-bundle `/...` Markdown links and OKF path fields (with or without `#fragment`) resolving to existing concepts, non-concept `.md` files, assets, or directories inside the bundle root.                                                       |
| `valid file-relative targets`                                  | In-bundle relative Markdown links and OKF path fields (`other.md`, `./other.md`, `../tables/orders.md`, `subdir/`, or `#fragment`-only) resolving to existing concepts, non-concept `.md` files, assets, or directories inside the bundle root. |
| `valid percent-encoded targets`                                | In-bundle Markdown links or OKF path fields with RFC 3986 percent-encoding (such as `my%20concept.md`) whose percent-decoded path matches an existing entry case-sensitively.                                                                   |
| `external URLs`                                                | Markdown links or OKF path fields containing a URI scheme (such as `https://example.com/doc`).                                                                                                                                                  |
| `scope descriptors`                                            | `sources[].resource` entries containing population or scope descriptors (such as `all queries in BigQuery project X`).                                                                                                                          |
| `paths resolving outside bundle root`                          | Markdown links or OKF path fields resolving outside the bundle root via `..` or via a symbolic link pointing outside the bundle root.                                                                                                           |
| `excluded dot-path with broken reference`                      | A dot-path file or directory (such as `.hidden/broken.md`) containing a broken Markdown link or OKF path field, while all in-bundle references are valid.                                                                                       |
| `excluded external-target symbolic link with broken reference` | A symbolic link under the bundle root pointing outside the bundle root to content containing a broken Markdown link or OKF path field, while all in-bundle references are valid.                                                                |
| `broken Markdown link target`                                  | An in-bundle root-relative or file-relative Markdown link whose resolved target does not exist inside the bundle root.                                                                                                                          |
| `broken OKF path field target`                                 | An in-bundle root-relative or file-relative value in `resource`, `sources[].resource`, `computation`, `executor.resource`, `attester.resource`, or `superseded_by` whose resolved target does not exist inside the bundle root.                 |
| `case-mismatched target`                                       | An in-bundle Markdown link or OKF path field whose percent-decoded path differs in letter case from an existing entry inside the bundle root.                                                                                                   |
| `percent-decoded missing target`                               | An in-bundle percent-encoded Markdown link or OKF path field whose RFC 3986 percent-decoded path does not exist inside the bundle root.                                                                                                         |
| `target inside dot-path`                                       | An in-bundle Markdown link or OKF path field whose normalized path inside the bundle root contains a dot-path segment (such as `/.hidden/note.md`).                                                                                             |
| `mixed valid, external, and broken targets`                    | A bundle containing valid in-bundle targets, external references (`external URLs`, `scope descriptors`, or `paths resolving outside bundle root`), and at least one broken in-bundle target.                                                    |

- Traversal boundary: dot-paths (files or directories whose names start with `.`, OKF v0.3 §3.2) are excluded from the bundle and not scanned; symbolic links pointing outside the bundle root (OKF v0.3 §3.2) are not followed and not scanned.
- Checked reference sources:
  - Markdown links: CommonMark inline links (`[text](target)`) and reference-style links across every in-bundle `.md` file (concepts, reserved files `index.md` and `log.md`, and non-concept `.md` files); non-OKF syntaxes such as `[[wikilinks]]` and code spans are not Markdown links (OKF v0.3 §6.1).
  - OKF path fields: `resource`, `sources[].resource` (including single-item bare-mapping `sources` per OKF v0.3 §11.2), `computation`, `executor.resource`, `attester.resource`, and `superseded_by` in concept frontmatter (OKF v0.3 §6.2).
- Resolution rules (OKF v0.3 §6, §6.1, §6.2):
  - Strip any `#fragment` suffix from a URI reference before resolving the path; a `#fragment`-only Markdown link resolves to the containing file.
  - A value with a URI scheme (such as `https:` or `mailto:`) is an external URL and is not read from the local filesystem.
  - A `sources[].resource` value that is a non-followable population or scope descriptor (a free-text description such as `all queries in BigQuery project X`, rather than a percent-encoded RFC 3986 URI reference, OKF v0.3 §5.1, §6) is not checked against the local filesystem.
  - A remaining URI reference starting with `/` resolves from the bundle root; any other URI reference resolves from the directory of the containing file.
  - Normalize RFC 3986 relative dot-segments (`.` and `..`) and percent-decode path segments per RFC 3986.
  - If the resolved path lies outside the bundle root (lexically via `..` or through a symbolic link pointing outside the bundle root), it is external, is not read from the local filesystem, and is not reported as a broken in-bundle target (OKF v0.3 §3.2, §6).
  - For paths staying inside the bundle root, match every path segment case-sensitively against actual directory entries under the bundle root; valid targets include concepts, non-concept `.md` files, assets, and directories (OKF v0.3 §3.2, §6, §6.1).
  - A normalized in-bundle path containing any dot-path segment (a segment starting with `.` other than `.` or `..`) has no in-bundle target because dot-paths are excluded from the bundle (OKF v0.3 §3.2).

### State factor: `standard output`

Includes `not run` and `empty` from [Shared System State](index.md) and the following level:

| Level                | Meaning                                                                                                                                                                                                                                                     |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `dead-link findings` | LF-terminated lines in `<path>:<line>: <kind>: <target>` format reporting each broken in-bundle target with bundle-relative source file path, 1-based line number (including frontmatter; LF and CRLF each end one line), reference kind, and target value. |

### State factor: `standard error`

Includes `not run` and `empty` from [Shared System State](index.md) and the following levels:

| Level                          | Meaning                                                                                                                                                                                                                                                                                                                   |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `summary line`                 | Single LF-terminated UTF-8 line `okfq deadlinks: <N> concepts, <D> dead links`, where `<N>` is the number of valid in-bundle concepts and `<D>` is the number of broken in-bundle targets reported.                                                                                                                       |
| `operational error diagnostic` | LF-terminated UTF-8 diagnostic naming `--bundle path` for `missing path` or `non-directory path`, identifying the unresolvable current working directory when `--bundle` is omitted, or a two-line usage diagnostic for `conflicting --bundle and positional <bundle>` or `invalid usage`. Never suppressed by `--quiet`. |

### Argument factor: `deadlinks options`

| Level            | Meaning                                                                                                                                                                                                 |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `not applicable` | Not evaluated because `--bundle path` is not `existing directory`, `positional existing directory`, or `omitted`.                                                                                       |
| `default`        | `--quiet` omitted; writes `summary line` to standard error on every completed run (`exit status` `0` or `1`).                                                                                           |
| `--quiet`        | Single `--quiet` flag (before or after `--bundle` / `<bundle>`); suppresses `summary line` (`standard error` `empty`) while leaving `standard output` findings and exit-`2` diagnostics unchanged.      |
| `invalid usage`  | Unsupported flag (such as `--strict`, `-q`, or `--quiet=...`), missing value for `--bundle`, extra positional argument beyond `<bundle>`, or repeated single-occurrence flag (`--bundle` or `--quiet`). |

## Guard

| Operation   | `--bundle path`                                                                                                                          | `bundle content`                                                               | `deadlinks options`  | `exit status`            | `standard output`             | `standard error`             |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ | -------------------- | ------------------------ | ----------------------------- | ---------------------------- |
| `deadlinks` | `missing path`, `non-directory path`, `omitted (unresolvable current working directory)`, `conflicting --bundle and positional <bundle>` | `not applicable`                                                               | `not applicable`     | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |
| `deadlinks` | `existing directory`, `positional existing directory`, `omitted`                                                                         | `not applicable`                                                               | `invalid usage`      | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |
| `deadlinks` | `existing directory`, `positional existing directory`, `omitted`                                                                         | any in-bundle level (every `bundle content` level other than `not applicable`) | `default`, `--quiet` | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |

- Combinations outside this table do not satisfy the guard and have no expected value.
- `deadlinks` may run from initial state (`exit status` = `not run`, `standard output` = `not run`, `standard error` = `not run`) or after an earlier operation; it overwrites `exit status`, `standard output`, and `standard error` solely from `--bundle path`, `bundle content`, and `deadlinks options`.

## Expected Values

### Operation: `deadlinks`

| Input: `--bundle path`                             | Input: `bundle content`                                        | Input: `deadlinks options` | Expected: `exit status` | Expected: `standard output` | Expected: `standard error`     |
| -------------------------------------------------- | -------------------------------------------------------------- | -------------------------- | ----------------------- | --------------------------- | ------------------------------ |
| `missing path`                                     | `not applicable`                                               | `not applicable`           | `2`                     | `empty`                     | `operational error diagnostic` |
| `non-directory path`                               | `not applicable`                                               | `not applicable`           | `2`                     | `empty`                     | `operational error diagnostic` |
| `omitted (unresolvable current working directory)` | `not applicable`                                               | `not applicable`           | `2`                     | `empty`                     | `operational error diagnostic` |
| `conflicting --bundle and positional <bundle>`     | `not applicable`                                               | `not applicable`           | `2`                     | `empty`                     | `operational error diagnostic` |
| `existing directory`                               | `not applicable`                                               | `invalid usage`            | `2`                     | `empty`                     | `operational error diagnostic` |
| `existing directory`                               | `no references`                                                | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `valid root-relative targets`                                  | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `valid file-relative targets`                                  | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `valid percent-encoded targets`                                | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `external URLs`                                                | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `scope descriptors`                                            | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `paths resolving outside bundle root`                          | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `excluded dot-path with broken reference`                      | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `excluded external-target symbolic link with broken reference` | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `existing directory`                               | `broken Markdown link target`                                  | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `broken OKF path field target`                                 | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `case-mismatched target`                                       | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `percent-decoded missing target`                               | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `target inside dot-path`                                       | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `mixed valid, external, and broken targets`                    | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `existing directory`                               | `valid file-relative targets`                                  | `--quiet`                  | `0`                     | `empty`                     | `empty`                        |
| `existing directory`                               | `broken Markdown link target`                                  | `--quiet`                  | `1`                     | `dead-link findings`        | `empty`                        |
| `omitted`                                          | `valid root-relative targets`                                  | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `omitted`                                          | `valid file-relative targets`                                  | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `omitted`                                          | `broken Markdown link target`                                  | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |
| `positional existing directory`                    | `valid file-relative targets`                                  | `default`                  | `0`                     | `empty`                     | `summary line`                 |
| `positional existing directory`                    | `broken Markdown link target`                                  | `default`                  | `1`                     | `dead-link findings`        | `summary line`                 |

- In every row, `--bundle path`, `bundle content`, and `deadlinks options` remain unchanged because `deadlinks` is strictly read-only.
- For every in-bundle level of `bundle content` and both `default` and `--quiet` (not only the representative rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and `positional existing directory` uses the positional `<bundle>` as the bundle root (equivalent to `--bundle <path>`), yielding the same `exit status`, `standard output`, and `standard error` as `existing directory`; passing `--quiet` suppresses `summary line` (`standard error` `empty`) while keeping `exit status` and `standard output` unchanged.
- Each finding in `dead-link findings` on `standard output` uses `<path>:<line>: <kind>: <target>`, where `<path>` is the bundle-relative source file path, `<line>` is the 1-based line number counted from the beginning of the file including frontmatter (LF and CRLF each end one line), `<kind>` is the reference kind (`markdown link` or the specific OKF path field name), and `<target>` is the unresolved target value.
- Each finding value records both a mandatory 1-based `line` and a 1-based `column` counting Unicode scalar values from the start of the line (located from `pulldown-cmark` byte offsets plus the frontmatter line offset for Markdown links and from `saphyr` markers for OKF path-field keys); default text output prints the line only and omits the column.
- For `mixed valid, external, and broken targets`, `dead-link findings` reports only the broken in-bundle targets and omits valid in-bundle targets, `external URLs`, `scope descriptors`, and `paths resolving outside bundle root`.
- For `operational error diagnostic` (`exit status` = `2`), `deadlinks` writes only the diagnostic to `standard error` (no `summary line`, even when `--quiet` is absent, and never suppressed when `--quiet` is passed) and `empty` to `standard output`.

## Requirements

- **`REQ-DL-01` (Bundle root selection via `--bundle` or positional `<bundle>`):** `okfq deadlinks [--bundle <path> | <bundle>] [--quiet]` accepts an optional `--bundle <path>` or equivalent positional `<bundle>` selecting `<path>` as the bundle root, or omits both to use the current working directory (`.`) as the bundle root (equivalent to `--bundle .`); when `--bundle path` is `missing path`, `non-directory path`, `omitted (unresolvable current working directory)`, or `conflicting --bundle and positional <bundle>`, or when `deadlinks options` is `invalid usage`, `deadlinks` produces `exit status` `2`, `standard output` `empty`, and `standard error` `operational error diagnostic`.
- **`REQ-DL-02` (In-bundle link and path-field verification):** When `--bundle path` is `existing directory`, `positional existing directory`, or `omitted`, `deadlinks` checks all in-bundle Markdown links and OKF path fields in `bundle content`, producing `exit status` `0` and `standard output` `empty` when no in-bundle target is broken, and `exit status` `1` and `standard output` `dead-link findings` when any in-bundle target is broken (with `standard error` `summary line` on `default` or `empty` on `--quiet`).
- **`REQ-DL-03` (In-bundle target resolution and case sensitivity):** `deadlinks` resolves in-bundle references per OKF v0.3 §6, §6.1, and §6.2 with case-sensitive path matching and RFC 3986 normalization and percent-decoding, reporting `broken Markdown link target`, `broken OKF path field target`, `case-mismatched target`, `percent-decoded missing target`, and `target inside dot-path` in `dead-link findings`.
- **`REQ-DL-04` (Exclusion of external and non-path references):** `deadlinks` never reads paths outside the bundle root from the local filesystem and omits `external URLs`, `scope descriptors`, and `paths resolving outside bundle root` from `dead-link findings`.
- **`REQ-DL-05` (Actionable dead-link reporting):** Every line in `dead-link findings` on `standard output` uses `<path>:<line>: <kind>: <target>` identifying the bundle-relative source file path, 1-based line number, reference kind, and unresolved target value without printing the column, and every `operational error diagnostic` on `standard error` identifies `--bundle path` (or the unresolvable current working directory when `--bundle` is omitted, or the offending argument for `invalid usage`).
- **`REQ-DL-06` (Bundle-root read boundary):** `deadlinks` scans only in-bundle files under `--bundle path` and excludes dot-paths (`excluded dot-path with broken reference`) and symbolic links pointing outside the bundle root (`excluded external-target symbolic link with broken reference`).
- **`REQ-DL-07` (Read-only and repeatable execution):** `deadlinks` never creates, modifies, or deletes any file under `--bundle path`, and repeated invocations against unchanged `--bundle path` and `bundle content` produce identical `exit status`, `standard output`, and `standard error`.
- **`REQ-DL-08` (Finding line and column definitions):** Every finding in `dead-link findings` carries a mandatory 1-based `line` counted from the beginning of the file including frontmatter (where LF and CRLF each end one line) and a 1-based `column` counting Unicode scalar values from the start of the line, computed from `pulldown-cmark` byte offsets plus frontmatter line offset for Markdown links and from `saphyr` markers for frontmatter path-field keys; default text output prints `<path>:<line>: <kind>: <target>` and omits the column.
- **`REQ-DL-09` (One-line stderr summary and `--quiet` suppression):** On every completed run (`exit status` `0` or `1`), `deadlinks` writes `summary line` (`okfq deadlinks: <N> concepts, <D> dead links`) to `standard error` while keeping `standard output` unchanged; passing single-occurrence `--quiet` suppresses `summary line` (`standard error` `empty`) without suppressing `dead-link findings` on `standard output` or `operational error diagnostic` on `exit status` `2`, and repeating `--quiet` or passing `--quiet=...` or `--strict` is `invalid usage` (`exit status` `2`).
