---
type: Behavior
title: format
description: "Expected behavior of okfq format for normalizing YAML 1.2 frontmatter and Markdown bodies with UAX #11-aligned GFM tables, or checking formatting read-only with --check, under the bundle root specified with --bundle or the current working directory when --bundle is omitted."
tags:
  - okfq
  - behavior
  - format
  - markdown
  - yaml
---

# format

`okfq format [--bundle <path>] [--check]` formats all in-bundle `.md` files under the bundle root in `write` mode (`--check` absent), or verifies formatting without modifying files in `check` mode (`--check` present). When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`).

## Factors and Levels

| Factor          | Level                                                  | Guard                                                         |
| --------------- | ------------------------------------------------------ | ------------------------------------------------------------- |
| `--bundle path` | `existing directory`                                   | Always valid                                                  |
| `--bundle path` | `omitted`                                              | Always valid                                                  |
| `--bundle path` | `omitted (unresolvable current working directory)`     | Always valid                                                  |
| `--bundle path` | `missing path`                                         | Always valid                                                  |
| `--bundle path` | `non-directory path`                                   | Always valid                                                  |
| `Mode`          | `write`                                                | Always valid                                                  |
| `Mode`          | `check`                                                | Always valid                                                  |
| `Bundle files`  | `not applicable`                                       | `--bundle path` is neither `existing directory` nor `omitted` |
| `Bundle files`  | `already formatted`                                    | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `needs frontmatter formatting`                         | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `needs Markdown body formatting`                       | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `needs GFM table alignment`                            | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `needs frontmatter and GFM table formatting`           | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `already formatted with non-Markdown asset`            | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `already formatted with dot-path`                      | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `already formatted with external-target symbolic link` | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `invalid YAML frontmatter`                             | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `duplicate frontmatter keys`                           | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `illegal reserved-file frontmatter`                    | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `needs formatting and invalid YAML frontmatter`        | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `unreadable file`                                      | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle files`  | `unwritable file needing formatting`                   | `--bundle path` is `existing directory` or `omitted`          |
| `Exit status`   | `not run`                                              | Initial state before invocation                               |
| `Exit status`   | `0`                                                    | Output state after invocation                                 |
| `Exit status`   | `1`                                                    | Output state after invocation                                 |
| `Exit status`   | `2`                                                    | Output state after invocation                                 |
| `Findings`      | `not run`                                              | Initial state before invocation                               |
| `Findings`      | `no findings`                                          | Output state after invocation                                 |
| `Findings`      | `unformatted files`                                    | Output state after invocation                                 |
| `Findings`      | `formatting errors`                                    | Output state after invocation                                 |
| `Findings`      | `unformatted files and formatting errors`              | Output state after invocation                                 |
| `Findings`      | `operational error`                                    | Output state after invocation                                 |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- `Mode`: `write` runs when `--check` is absent and overwrites only in-bundle `.md` files whose formatted output differs from their existing bytes; `check` runs when `--check` is present and inspects all in-bundle `.md` files strictly read-only without creating, modifying, or deleting any file.
- Scope and traversal boundary:
  - `format` processes every in-bundle `.md` file (concepts, reserved files `index.md` and `log.md`, and non-concept `.md` files such as `README.md`).
  - Dot-paths (files or directories whose names start with `.`, OKF v0.3 §3.2) are excluded from the bundle and are neither read nor written; symbolic links pointing outside the bundle root (OKF v0.3 §3.2) are not followed and are neither read nor written; non-`.md` assets (OKF v0.3 §3.2) are excluded from formatting and are never modified.
  - Files without frontmatter (such as subdirectory `index.md`, `log.md`, and `README.md`) have only their Markdown body formatted and never gain frontmatter.
- YAML frontmatter formatting (canonical YAML 1.2 output, OKF v0.3 §4, §4.1, §8, §9, §11.1):
  - Valid YAML 1.2 core-schema frontmatter mappings in concepts and bundle-root `index.md` are parsed and emitted as normalized YAML 1.2 with exact `---` opening and closing delimiters (starting on line 1, with a single blank line between the closing `---` and a non-empty Markdown body), 2-space indentation, preserved mapping key order, preserved string quoting for values that look like numbers, booleans, or timestamps (such as `okf_version: "0.3"` and RFC 3339 timestamps), and all unknown and extension keys (`x-*`) preserved.
  - Unclosed `---` delimiters, invalid YAML 1.2 syntax, non-mapping frontmatter roots, duplicate frontmatter keys, and frontmatter on a subdirectory `index.md` or any `log.md` are rejected as `formatting errors` without modifying those files.
- Markdown body and GFM table formatting (OKF v0.3 §4.2, §10.3):
  - GFM table columns are aligned by display width using Unicode UAX #11 standard East Asian Width: `Wide (W)` and `Fullwidth (F)` characters (for example, `日本語`) count as width `2`; ASCII, half-width, and `Ambiguous (A)` characters (such as `§` and `—`) count as width `1`. Table formatting preserves alignment markers (`---`, `:---`, `:---:`, `---:`), escaped pipes (`\|`), inline code spans, Markdown links, and `[^label]` footnotes, and pads short rows to the header column count.
  - Safe minimal Markdown body normalization enforces LF line endings, trims trailing whitespace, allows at most one consecutive blank line between blocks, normalizes ATX headings (`# Heading`) with consistent surrounding blank lines, and ensures a single trailing newline at EOF, while preserving original unordered and ordered list markers (`-` / `*`), fenced and indented code blocks verbatim (including `# Computation` blocks), link URLs, and footnote definitions and references.
  - Formatting is strictly idempotent (`format(format(doc)) == format(doc)`).
- `Bundle files` levels:
  - `already formatted`: every in-bundle `.md` file (or an empty directory) already matches its formatted output byte-for-byte.
  - `needs frontmatter formatting`: at least one concept or bundle-root `index.md` has valid YAML 1.2 frontmatter (including any unknown or `x-*` extension keys and quoted scalar values) whose bytes differ from canonical YAML 1.2 output, and no file has a formatting error.
  - `needs Markdown body formatting`: at least one in-bundle `.md` file (concept, reserved file `index.md` or `log.md`, or non-concept `.md` file such as `README.md`, including files without frontmatter) needs safe minimal Markdown body normalization, and no file has a formatting error.
  - `needs GFM table alignment`: at least one in-bundle `.md` file contains a GFM table not aligned by Unicode UAX #11 display width (including `Wide (W)`/`Fullwidth (F)` characters, `Ambiguous (A)` characters such as `§` and `—`, alignment markers, escaped pipes, inline code spans, Markdown links, `[^label]` footnotes, or short rows), and no file has a formatting error.
  - `needs frontmatter and GFM table formatting`: at least one in-bundle `.md` file needs frontmatter formatting and at least one in-bundle `.md` file needs GFM table alignment (including full-width and half-width cells), and no file has a formatting error.
  - `already formatted with non-Markdown asset`: `already formatted` plus a non-`.md` asset under the bundle root (such as `diagram.svg` or `schema.json`).
  - `already formatted with dot-path`: `already formatted` plus a dot-path file or directory (such as `.hidden/unformatted.md`) containing unformatted or invalid content.
  - `already formatted with external-target symbolic link`: `already formatted` plus a symbolic link under the bundle root pointing outside the bundle root to unformatted or invalid content.
  - `invalid YAML frontmatter`: an in-bundle `.md` file (concept or bundle-root `index.md`) with unclosed `---` delimiters, invalid YAML 1.2 syntax, or a non-mapping frontmatter root, while all other in-bundle `.md` files are already formatted.
  - `duplicate frontmatter keys`: an in-bundle `.md` file (concept or bundle-root `index.md`) whose frontmatter YAML mapping contains duplicate keys, while all other in-bundle `.md` files are already formatted.
  - `illegal reserved-file frontmatter`: a subdirectory `index.md` or any `log.md` containing a frontmatter block (OKF v0.3 §8, §9), while all other in-bundle `.md` files are already formatted.
  - `needs formatting and invalid YAML frontmatter`: at least one valid in-bundle `.md` file needing formatting and at least one concept or bundle-root `index.md` with `invalid YAML frontmatter`, with no other formatting errors.
  - `unreadable file`: an in-bundle `.md` file cannot be read due to an I/O error (such as unreadable permissions).
  - `unwritable file needing formatting`: an in-bundle `.md` file needing formatting is readable but cannot be written due to an I/O error (such as read-only permissions), while all other in-bundle `.md` files are already formatted.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Findings` is `not run` (when invoked after an earlier command, `format` overwrites `Exit status` and `Findings` solely from `--bundle path`, `Mode`, and `Bundle files`).

## Expected Values

| Input: `--bundle path`                             | Input: `Mode` | Input: `Bundle files`                                  | Expected: `Bundle files`                               | Expected: `Exit status` | Expected: `Findings`                      |
| -------------------------------------------------- | ------------- | ------------------------------------------------------ | ------------------------------------------------------ | ----------------------- | ----------------------------------------- |
| `missing path`                                     | `write`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `non-directory path`                               | `write`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `omitted (unresolvable current working directory)` | `write`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `missing path`                                     | `check`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `non-directory path`                               | `check`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `omitted (unresolvable current working directory)` | `check`       | `not applicable`                                       | `not applicable`                                       | `2`                     | `operational error`                       |
| `existing directory`                               | `write`       | `already formatted`                                    | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `needs frontmatter formatting`                         | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `needs Markdown body formatting`                       | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `needs GFM table alignment`                            | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `needs frontmatter and GFM table formatting`           | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `already formatted with non-Markdown asset`            | `already formatted with non-Markdown asset`            | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `already formatted with dot-path`                      | `already formatted with dot-path`                      | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `already formatted with external-target symbolic link` | `already formatted with external-target symbolic link` | `0`                     | `no findings`                             |
| `existing directory`                               | `write`       | `invalid YAML frontmatter`                             | `invalid YAML frontmatter`                             | `1`                     | `formatting errors`                       |
| `existing directory`                               | `write`       | `duplicate frontmatter keys`                           | `duplicate frontmatter keys`                           | `1`                     | `formatting errors`                       |
| `existing directory`                               | `write`       | `illegal reserved-file frontmatter`                    | `illegal reserved-file frontmatter`                    | `1`                     | `formatting errors`                       |
| `existing directory`                               | `write`       | `needs formatting and invalid YAML frontmatter`        | `invalid YAML frontmatter`                             | `1`                     | `formatting errors`                       |
| `existing directory`                               | `write`       | `unreadable file`                                      | `unreadable file`                                      | `2`                     | `operational error`                       |
| `existing directory`                               | `write`       | `unwritable file needing formatting`                   | `unwritable file needing formatting`                   | `2`                     | `operational error`                       |
| `existing directory`                               | `check`       | `already formatted`                                    | `already formatted`                                    | `0`                     | `no findings`                             |
| `existing directory`                               | `check`       | `needs frontmatter formatting`                         | `needs frontmatter formatting`                         | `1`                     | `unformatted files`                       |
| `existing directory`                               | `check`       | `needs Markdown body formatting`                       | `needs Markdown body formatting`                       | `1`                     | `unformatted files`                       |
| `existing directory`                               | `check`       | `needs GFM table alignment`                            | `needs GFM table alignment`                            | `1`                     | `unformatted files`                       |
| `existing directory`                               | `check`       | `needs frontmatter and GFM table formatting`           | `needs frontmatter and GFM table formatting`           | `1`                     | `unformatted files`                       |
| `existing directory`                               | `check`       | `already formatted with non-Markdown asset`            | `already formatted with non-Markdown asset`            | `0`                     | `no findings`                             |
| `existing directory`                               | `check`       | `already formatted with dot-path`                      | `already formatted with dot-path`                      | `0`                     | `no findings`                             |
| `existing directory`                               | `check`       | `already formatted with external-target symbolic link` | `already formatted with external-target symbolic link` | `0`                     | `no findings`                             |
| `existing directory`                               | `check`       | `invalid YAML frontmatter`                             | `invalid YAML frontmatter`                             | `1`                     | `formatting errors`                       |
| `existing directory`                               | `check`       | `duplicate frontmatter keys`                           | `duplicate frontmatter keys`                           | `1`                     | `formatting errors`                       |
| `existing directory`                               | `check`       | `illegal reserved-file frontmatter`                    | `illegal reserved-file frontmatter`                    | `1`                     | `formatting errors`                       |
| `existing directory`                               | `check`       | `needs formatting and invalid YAML frontmatter`        | `needs formatting and invalid YAML frontmatter`        | `1`                     | `unformatted files and formatting errors` |
| `existing directory`                               | `check`       | `unreadable file`                                      | `unreadable file`                                      | `2`                     | `operational error`                       |
| `existing directory`                               | `check`       | `unwritable file needing formatting`                   | `unwritable file needing formatting`                   | `1`                     | `unformatted files`                       |
| `omitted`                                          | `write`       | `already formatted`                                    | `already formatted`                                    | `0`                     | `no findings`                             |
| `omitted`                                          | `write`       | `needs frontmatter and GFM table formatting`           | `already formatted`                                    | `0`                     | `no findings`                             |
| `omitted`                                          | `write`       | `invalid YAML frontmatter`                             | `invalid YAML frontmatter`                             | `1`                     | `formatting errors`                       |
| `omitted`                                          | `check`       | `already formatted`                                    | `already formatted`                                    | `0`                     | `no findings`                             |
| `omitted`                                          | `check`       | `needs GFM table alignment`                            | `needs GFM table alignment`                            | `1`                     | `unformatted files`                       |

- Every row starts from `Exit status` = `not run` and `Findings` = `not run`; in the expected state, `--bundle path` and `Mode` remain unchanged.
- For every in-bundle level of `Bundle files` and both `Mode` levels (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Bundle files`, `Exit status`, and `Findings` as `existing directory`.
- In `write` mode, `format` overwrites only in-bundle `.md` files whose pure formatting succeeds and whose formatted bytes differ from their existing bytes; files that are already formatted, files with `invalid YAML frontmatter`, `duplicate frontmatter keys`, or `illegal reserved-file frontmatter`, dot-paths, external-target symbolic links, and non-`.md` assets are never modified. When valid unformatted files appear alongside `duplicate frontmatter keys` or `illegal reserved-file frontmatter`, `write` mode likewise formats only the valid unformatted files, leaves invalid files untouched, and exits with `1` and `formatting errors`.
- In `check` mode (`--check`), `format` is strictly read-only: no file is created, modified, or deleted under the bundle root, and `Bundle files` remains unchanged in every row.
- Each finding in `unformatted files` reports the bundle-relative file path of an in-bundle `.md` file needing formatting; each finding in `formatting errors` reports the bundle-relative file path and the cause (unclosed `---` delimiter, invalid YAML 1.2 syntax, non-mapping frontmatter root, duplicate frontmatter key, or illegal frontmatter on subdirectory `index.md` or `log.md`).
- For `operational error` (`Exit status` = `2`), `format` writes a diagnostic to standard error and reports no bundle findings: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `unreadable file` and `unwritable file needing formatting`, the diagnostic names `--bundle path` and the failing bundle-relative file path.
- Repeated `write` mode invocations against an unchanged bundle after `Exit status` = `0` write zero files and exit with `0` and `no findings` (`format(format(doc)) == format(doc)`).
