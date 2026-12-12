---
type: Behavior
title: validate
description: Expected behavior of okfq validate for checking OKF v0.3 bundle conformance and reporting errors and warnings under the bundle root specified with --bundle or the current working directory when --bundle is omitted.
tags: [okfq, behavior, validate, conformance]
---

# validate

`okfq validate [--bundle <path>]` checks an OKF v0.3 bundle under the bundle root without modifying files. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`).

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `omitted` | Always valid |
| `--bundle path` | `omitted (unresolvable current working directory)` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `Bundle content` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted` |
| `Bundle content` | `conformant` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformant with unknown type` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformant with extension keys` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformant with broken links` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformant with dot-path` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformant with external-target symbolic link` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `non-concept .md file` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `missing required entry key` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `malformed timestamp or field shape` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `unknown vocabulary value` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `invalid YAML frontmatter` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `duplicate frontmatter keys` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `invalid subdirectory index.md` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `invalid log.md` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle content` | `conformance error and warning` | `--bundle path` is `existing directory` or `omitted` |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `1` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Findings` | `not run` | Initial state before invocation |
| `Findings` | `no findings` | Output state after invocation |
| `Findings` | `warnings only` | Output state after invocation |
| `Findings` | `conformance errors` | Output state after invocation |
| `Findings` | `conformance errors and warnings` | Output state after invocation |
| `Findings` | `operational error` | Output state after invocation |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- Traversal boundary: dot-paths (files or directories whose names start with `.`, OKF v0.3 §3.2) are excluded from the bundle and not read; symbolic links pointing outside the bundle root (OKF v0.3 §3.2) are not followed and not read.
- Reserved filenames (`index.md` and `log.md`) are never classified as concepts regardless of any frontmatter they contain (OKF v0.3 §3.1).
- Conformance levels of `Bundle content`:
  - `conformant`: every frontmatter block in an in-bundle `.md` file (concepts and optional bundle-root `index.md`) starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys (OKF v0.3 §4, §11.1); every non-reserved `.md` file is a concept with a non-empty `type`, well-formed optional families, and defined vocabulary values; any present `index.md` or `log.md` conforms to OKF v0.3 §8 and §9; includes an empty directory, missing `index.md`, single-item values for list fields (`tags`, `sources`, `verified`, `parameters`), and null, empty string, or empty list values treated as absent (OKF v0.3 §11.2).
  - `conformant with unknown type`: `conformant` plus a concept whose `type` is an unregistered non-empty string (OKF v0.3 §4.1, §11.2).
  - `conformant with extension keys`: `conformant` plus unknown extension keys at top level or inside OKF mappings (`sources[]`, `generated`, `verified[]`, `executor`, `attester`, or bundle-root `index.md`) (OKF v0.3 §4.1, §8.1, §11.2).
  - `conformant with broken links`: `conformant` plus a Markdown link or OKF path field whose target does not exist in the bundle (OKF v0.3 §6.1, §11.2).
  - `conformant with dot-path`: `conformant` plus a dot-path file or directory (such as `.hidden/invalid.md`) containing invalid frontmatter or invalid reserved files.
  - `conformant with external-target symbolic link`: `conformant` plus a symbolic link under the bundle root pointing outside the bundle root to content with invalid frontmatter or invalid reserved files.
- Warning levels of `Bundle content` (bundle remains conformant per OKF v0.3 §11.1 and §11.2):
  - `non-concept .md file`: `conformant` plus a non-reserved `.md` file with no frontmatter (such as `README.md`) or frontmatter with absent or empty `type` (OKF v0.3 §3.2).
  - `missing required entry key`: `conformant` plus an optional family entry missing a required key (`sources[].resource`, `generated.by`, `verified[].by`, `verified[].at`, `parameters[].name`, `parameters[].type`, or `runtime` on `type: Attested Computation`) (OKF v0.3 §5.1, §5.2, §10.2, §11.2).
  - `malformed timestamp or field shape`: `conformant` plus an unparseable RFC 3339 timestamp (`stale_after`, `generated.at`, `verified[].at`, `sources[].last_modified`, `usage_window.from`, or `usage_window.to`, including a date-time without a timezone offset) or a malformed defined-field shape (such as unquoted non-string `okf_version`, non-integer `usage_count`, non-boolean `parameters[].required`, or non-mapping `generated`, `executor`, `attester`, or `usage_window`) (OKF v0.3 §5, §5.5, §8.1, §10.2, §11.2).
  - `unknown vocabulary value`: `conformant` plus a defined vocabulary field outside its OKF v0.3 vocabulary (such as `status` other than `draft`, `stable`, or `deprecated`) (OKF v0.3 §5.4, §11.2).
- Error levels of `Bundle content` (non-conformant per OKF v0.3 §4, §8, §9, §11.1):
  - `invalid YAML frontmatter`: an in-bundle `.md` file (concept or bundle-root `index.md`) with unclosed `---` delimiters, invalid YAML 1.2 syntax, or a non-mapping frontmatter root.
  - `duplicate frontmatter keys`: an in-bundle `.md` file (concept or bundle-root `index.md`) whose frontmatter YAML mapping contains duplicate keys.
  - `invalid subdirectory index.md`: a subdirectory `index.md` containing a frontmatter block.
  - `invalid log.md`: any `log.md` containing a frontmatter block or a date heading (`##`) not in valid ISO 8601 `YYYY-MM-DD` form.
  - `conformance error and warning`: a bundle containing at least one error level and at least one warning level simultaneously.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Findings` is `not run` (when invoked after an earlier command, `validate` overwrites `Exit status` and `Findings` solely from `--bundle path` and `Bundle content`).

## Expected Values

| Input: `--bundle path` | Input: `Bundle content` | Expected: `Exit status` | Expected: `Findings` |
| --- | --- | --- | --- |
| `missing path` | `not applicable` | `2` | `operational error` |
| `non-directory path` | `not applicable` | `2` | `operational error` |
| `omitted (unresolvable current working directory)` | `not applicable` | `2` | `operational error` |
| `existing directory` | `conformant` | `0` | `no findings` |
| `existing directory` | `conformant with unknown type` | `0` | `no findings` |
| `existing directory` | `conformant with extension keys` | `0` | `no findings` |
| `existing directory` | `conformant with broken links` | `0` | `no findings` |
| `existing directory` | `conformant with dot-path` | `0` | `no findings` |
| `existing directory` | `conformant with external-target symbolic link` | `0` | `no findings` |
| `existing directory` | `non-concept .md file` | `0` | `warnings only` |
| `existing directory` | `missing required entry key` | `0` | `warnings only` |
| `existing directory` | `malformed timestamp or field shape` | `0` | `warnings only` |
| `existing directory` | `unknown vocabulary value` | `0` | `warnings only` |
| `existing directory` | `invalid YAML frontmatter` | `1` | `conformance errors` |
| `existing directory` | `duplicate frontmatter keys` | `1` | `conformance errors` |
| `existing directory` | `invalid subdirectory index.md` | `1` | `conformance errors` |
| `existing directory` | `invalid log.md` | `1` | `conformance errors` |
| `existing directory` | `conformance error and warning` | `1` | `conformance errors and warnings` |
| `omitted` | `conformant` | `0` | `no findings` |
| `omitted` | `non-concept .md file` | `0` | `warnings only` |
| `omitted` | `invalid YAML frontmatter` | `1` | `conformance errors` |

- Every row starts from `Exit status` = `not run` and `Findings` = `not run`; in the expected state, `--bundle path` and `Bundle content` remain unchanged.
- For every in-bundle level of `Bundle content` (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status` and `Findings` as `existing directory`.
- Each conformance error or warning finding reports the bundle-relative file path, the severity (`error` or `warning`), and the specific frontmatter block, key, or reserved-file rule involved.
- For `malformed timestamp or field shape` involving `stale_after`, `validate` reports `stale_after` as malformed and does not treat the concept as fresh (OKF v0.3 §5.5).
- For `operational error` (`Exit status` = `2`), `validate` writes a diagnostic to standard error and reports no bundle findings: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory.
