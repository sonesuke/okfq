---
type: Behavior
title: validate
description: Expected behavior of okfq validate for checking OKF v0.3 bundle conformance and optional per-type JSON Schema frontmatter validation via bundle-root .schema/, reporting errors and warnings under the bundle root specified with --bundle or the current working directory when --bundle is omitted.
tags:
  - okfq
  - behavior
  - validate
  - conformance
  - json-schema
---

# validate

`okfq validate [--bundle <path>]` checks an OKF v0.3 bundle under the bundle root for OKF v0.3 conformance and optional per-`type` JSON Schema (Draft 2020-12) frontmatter validation via a bundle-root `.schema/` directory without modifying files. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`).

## Factors and Levels

| Factor           | Level                                              | Guard                                                         |
| ---------------- | -------------------------------------------------- | ------------------------------------------------------------- |
| `--bundle path`  | `existing directory`                               | Always valid                                                  |
| `--bundle path`  | `omitted`                                          | Always valid                                                  |
| `--bundle path`  | `omitted (unresolvable current working directory)` | Always valid                                                  |
| `--bundle path`  | `missing path`                                     | Always valid                                                  |
| `--bundle path`  | `non-directory path`                               | Always valid                                                  |
| `Bundle content` | `not applicable`                                   | `--bundle path` is neither `existing directory` nor `omitted` |
| `Bundle content` | `conformant`                                       | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with unknown type`                     | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with extension keys`                   | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with broken links`                     | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with dot-path`                         | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with external-target symbolic link`    | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with matching schema`                  | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with unmatched type under .schema/`    | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with subdirectory .schema/`            | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformant with non-JSON file in .schema/`        | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `non-concept .md file`                             | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `missing required entry key`                       | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `malformed timestamp or field shape`               | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `unknown vocabulary value`                         | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `invalid YAML frontmatter`                         | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `duplicate frontmatter keys`                       | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `invalid subdirectory index.md`                    | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `invalid log.md`                                   | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `frontmatter schema violation`                     | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `unrepresentable YAML frontmatter value`           | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `invalid JSON schema file`                         | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `invalid Draft 2020-12 schema`                     | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `schema missing or invalid x-okf-type`             | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `duplicate schema x-okf-type`                      | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `schema with external or out-of-bundle $ref`       | `--bundle path` is `existing directory` or `omitted`          |
| `Bundle content` | `conformance error and warning`                    | `--bundle path` is `existing directory` or `omitted`          |
| `Exit status`    | `not run`                                          | Initial state before invocation                               |
| `Exit status`    | `0`                                                | Output state after invocation                                 |
| `Exit status`    | `1`                                                | Output state after invocation                                 |
| `Exit status`    | `2`                                                | Output state after invocation                                 |
| `Findings`       | `not run`                                          | Initial state before invocation                               |
| `Findings`       | `no findings`                                      | Output state after invocation                                 |
| `Findings`       | `warnings only`                                    | Output state after invocation                                 |
| `Findings`       | `conformance errors`                               | Output state after invocation                                 |
| `Findings`       | `conformance errors and warnings`                  | Output state after invocation                                 |
| `Findings`       | `operational error`                                | Output state after invocation                                 |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- Traversal boundary: dot-paths (files or directories whose names start with `.`, OKF v0.3 §3.2) are excluded from the bundle (never treated as concepts, assets, reserved files, or link/path-field targets) and are not read, with the sole exception that `validate` reads direct `.json` files under a bundle-root `.schema/` directory for optional per-`type` JSON Schema validation; symbolic links pointing outside the bundle root (OKF v0.3 §3.2), including `.schema` or any entry inside `.schema/`, are not followed and not read.
- Reserved filenames (`index.md` and `log.md`) are never classified as concepts regardless of any frontmatter they contain (OKF v0.3 §3.1).
- Optional per-`type` JSON Schema validation via bundle-root `.schema/`:
  - Schema discovery: when `--bundle path` is `existing directory` or `omitted`, `validate` reads only direct `.json` regular files (or in-bundle symbolic links to regular files) directly under the bundle-root `.schema/` directory (exact case-sensitive `.json` suffix); `.schema/` directories in subdirectories, nested directories inside `.schema/`, and non-`.json` files inside `.schema/` are ignored. When no bundle-root `.schema/` directory exists (or it contains no direct `.json` files), no schema validation is performed and `validate` checks only OKF v0.3 conformance and warnings. Entries under `.schema/` are never treated as concepts, assets, reserved files, or link/path-field targets, and symbolic links escaping the bundle root are never followed.
  - Type mapping via `"x-okf-type"`: each direct `.schema/*.json` file MUST declare its target concept `type` as a non-empty string under the `"x-okf-type"` keyword (Draft 2020-12 treats unknown keywords as annotations). A concept (a non-reserved in-bundle `.md` file with valid YAML 1.2 mapping frontmatter and a non-empty `type` string) is validated against the schema whose `"x-okf-type"` exactly matches (case-sensitive) the concept's frontmatter `type`. Concepts whose `type` has no matching schema pass through with no schema findings; non-concept `.md` files, reserved files (`index.md` and `log.md`), and files with `invalid YAML frontmatter` or `duplicate frontmatter keys` are not matched against `.schema/*.json`.
  - Schema definition errors (`error` severity): a direct `.schema/*.json` file is reported as a schema definition error when it is not valid JSON; is not a valid Draft 2020-12 schema (including an invalid, non-Draft-2020-12, or unsupported `$schema` meta-schema declaration; when `$schema` is omitted, Draft 2020-12 is assumed, and when present, only the Draft 2020-12 meta-schema `https://json-schema.org/draft/2020-12/schema` is accepted locally without network access); lacks `"x-okf-type"` or has an empty or non-string `"x-okf-type"` value (including boolean schemas); declares an `"x-okf-type"` value duplicated (case-sensitive) by another `.schema/*.json` file in the same bundle; or contains a `$ref` targeting an external URL (any URI scheme, such as `http:`, `https:`, or `file:`) or resolving lexically or via symbolic link outside the bundle root. Network access is never performed. Invalid or duplicated schema files do not validate concepts; other valid, unambiguous schemas in `.schema/` continue to validate their matching concepts.
  - Frontmatter validation: for each concept matching a valid, unambiguous `.schema/*.json` schema, `validate` converts the concept's raw YAML 1.2 frontmatter mapping without OKF v0.3 §11.2 normalization (single scalar values stay scalar; empty strings, `null`, and empty lists remain present with their raw values) to JSON data and validates only that frontmatter data against the mapped schema using Draft 2020-12 (no formats or vocabulary extensions beyond Draft 2020-12, and Markdown bodies are not validated). YAML-native dates and timestamps are converted to RFC 3339 strings; values not representable in JSON (such as non-string mapping keys, `.inf`, `-.inf`, or `.nan`) are reported as schema validation errors (`error` severity) rather than panicking.
  - Exit status integration: schema definition errors, frontmatter schema violations, and unrepresentable YAML frontmatter values on matching concepts are `error`-severity findings that cause `Exit status` `1` (`conformance errors`, or `conformance errors and warnings` when OKF warnings coexist). `operational error` (`Exit status` `2`) is limited to `--bundle path` resolution failures and filesystem I/O failures.
- Conformance levels of `Bundle content`:
  - `conformant`: every frontmatter block in an in-bundle `.md` file (concepts and optional bundle-root `index.md`) starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys (OKF v0.3 §4, §11.1); every non-reserved `.md` file is a concept with a non-empty `type`, well-formed optional families, and defined vocabulary values; any present `index.md` or `log.md` conforms to OKF v0.3 §8 and §9; includes an empty directory, missing `index.md`, single-item values for list fields (`tags`, `sources`, `verified`, `parameters`), and null, empty string, or empty list values treated as absent (OKF v0.3 §11.2); and has no bundle-root `.schema/` directory (the no-`.schema/` baseline, where no schema validation is performed).
  - `conformant with unknown type`: `conformant` plus a concept whose `type` is an unregistered non-empty string (OKF v0.3 §4.1, §11.2).
  - `conformant with extension keys`: `conformant` plus unknown extension keys at top level or inside OKF mappings (`sources[]`, `generated`, `verified[]`, `executor`, `attester`, or bundle-root `index.md`) (OKF v0.3 §4.1, §8.1, §11.2).
  - `conformant with broken links`: `conformant` plus a Markdown link or OKF path field whose target does not exist in the bundle (OKF v0.3 §6.1, §11.2).
  - `conformant with dot-path`: `conformant` plus a dot-path file or directory other than bundle-root `.schema/*.json` (such as `.hidden/invalid.md`) containing invalid frontmatter or invalid reserved files.
  - `conformant with external-target symbolic link`: `conformant` plus a symbolic link under the bundle root (including `.schema` or an entry inside `.schema/`) pointing outside the bundle root to content with invalid frontmatter, invalid reserved files, or invalid JSON schemas.
  - `conformant with matching schema`: `conformant` plus a bundle-root `.schema/` directory containing valid Draft 2020-12 `.json` schema(s) with unique non-empty string `"x-okf-type"` values where every matching concept's raw YAML 1.2 frontmatter (with YAML-native dates and timestamps converted to RFC 3339 strings and without OKF v0.3 §11.2 normalization) satisfies its mapped schema.
  - `conformant with unmatched type under .schema/`: `conformant` plus a valid bundle-root `.schema/*.json` schema and at least one concept whose frontmatter `type` does not exactly match (case-sensitive) any schema's `"x-okf-type"` value, so the unmatched concept passes through with no schema findings.
  - `conformant with subdirectory .schema/`: `conformant` plus a `.schema/` directory inside a subdirectory (such as `sub/.schema/broken.json`), even containing invalid JSON or invalid schema definitions, which is ignored.
  - `conformant with non-JSON file in .schema/`: `conformant` plus a bundle-root `.schema/` directory containing non-`.json` files (such as `.schema/README.md` or `.schema/notes.txt`, or nested subdirectories inside `.schema/`), which are ignored.
- Warning levels of `Bundle content` (bundle remains conformant per OKF v0.3 §11.1 and §11.2):
  - `non-concept .md file`: `conformant` plus a non-reserved `.md` file with no frontmatter (such as `README.md`) or frontmatter with absent or empty `type` (OKF v0.3 §3.2).
  - `missing required entry key`: `conformant` plus an optional family entry missing a required key (`sources[].resource`, `generated.by`, `verified[].by`, `verified[].at`, `parameters[].name`, `parameters[].type`, or `runtime` on `type: Attested Computation`) (OKF v0.3 §5.1, §5.2, §10.2, §11.2).
  - `malformed timestamp or field shape`: `conformant` plus an unparseable RFC 3339 timestamp (`stale_after`, `generated.at`, `verified[].at`, `sources[].last_modified`, `usage_window.from`, or `usage_window.to`, including a date-time without a timezone offset) or a malformed defined-field shape (such as unquoted non-string `okf_version`, non-integer `usage_count`, non-boolean `parameters[].required`, or non-mapping `generated`, `executor`, `attester`, or `usage_window`) (OKF v0.3 §5, §5.5, §8.1, §10.2, §11.2).
  - `unknown vocabulary value`: `conformant` plus a defined vocabulary field outside its OKF v0.3 vocabulary (such as `status` other than `draft`, `stable`, or `deprecated`) (OKF v0.3 §5.4, §11.2).
- Error levels of `Bundle content` (non-conformant per OKF v0.3 §4, §8, §9, §11.1 or failing bundle-root `.schema/` validation):
  - `invalid YAML frontmatter`: an in-bundle `.md` file (concept or bundle-root `index.md`) with unclosed `---` delimiters, invalid YAML 1.2 syntax, or a non-mapping frontmatter root.
  - `duplicate frontmatter keys`: an in-bundle `.md` file (concept or bundle-root `index.md`) whose frontmatter YAML mapping contains duplicate keys.
  - `invalid subdirectory index.md`: a subdirectory `index.md` containing a frontmatter block.
  - `invalid log.md`: any `log.md` containing a frontmatter block or a date heading (`##`) not in valid ISO 8601 `YYYY-MM-DD` form.
  - `frontmatter schema violation`: `conformant` plus a valid bundle-root `.schema/*.json` schema and a matching concept whose raw YAML 1.2 frontmatter (without OKF v0.3 §11.2 normalization) violates the mapped Draft 2020-12 schema.
  - `unrepresentable YAML frontmatter value`: `conformant` plus a valid bundle-root `.schema/*.json` schema and a matching concept whose raw YAML 1.2 frontmatter contains a value not representable in JSON (such as a non-string mapping key, `.inf`, `-.inf`, or `.nan`).
  - `invalid JSON schema file`: `conformant` plus a direct bundle-root `.schema/*.json` file that is not valid JSON.
  - `invalid Draft 2020-12 schema`: `conformant` plus a direct bundle-root `.schema/*.json` file that is valid JSON but is not a valid JSON Schema Draft 2020-12 schema (including invalid or unsupported `$schema` meta-schema use).
  - `schema missing or invalid x-okf-type`: `conformant` plus a direct bundle-root `.schema/*.json` file lacking `"x-okf-type"` or declaring an empty or non-string `"x-okf-type"` value (including a boolean schema).
  - `duplicate schema x-okf-type`: `conformant` plus two or more direct bundle-root `.schema/*.json` files declaring the same `"x-okf-type"` string (exact, case-sensitive match).
  - `schema with external or out-of-bundle $ref`: `conformant` plus a direct bundle-root `.schema/*.json` file containing a `$ref` to an external URL or to a path resolving outside the bundle root.
  - `conformance error and warning`: a bundle containing at least one error level (OKF conformance error, schema definition error, or frontmatter schema validation error) and at least one warning level simultaneously.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Findings` is `not run` (when invoked after an earlier command, `validate` overwrites `Exit status` and `Findings` solely from `--bundle path` and `Bundle content`).

## Expected Values

| Input: `--bundle path`                             | Input: `Bundle content`                         | Expected: `Exit status` | Expected: `Findings`              |
| -------------------------------------------------- | ----------------------------------------------- | ----------------------- | --------------------------------- |
| `missing path`                                     | `not applicable`                                | `2`                     | `operational error`               |
| `non-directory path`                               | `not applicable`                                | `2`                     | `operational error`               |
| `omitted (unresolvable current working directory)` | `not applicable`                                | `2`                     | `operational error`               |
| `existing directory`                               | `conformant`                                    | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with unknown type`                  | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with extension keys`                | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with broken links`                  | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with dot-path`                      | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with external-target symbolic link` | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with matching schema`               | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with unmatched type under .schema/` | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with subdirectory .schema/`         | `0`                     | `no findings`                     |
| `existing directory`                               | `conformant with non-JSON file in .schema/`     | `0`                     | `no findings`                     |
| `existing directory`                               | `non-concept .md file`                          | `0`                     | `warnings only`                   |
| `existing directory`                               | `missing required entry key`                    | `0`                     | `warnings only`                   |
| `existing directory`                               | `malformed timestamp or field shape`            | `0`                     | `warnings only`                   |
| `existing directory`                               | `unknown vocabulary value`                      | `0`                     | `warnings only`                   |
| `existing directory`                               | `invalid YAML frontmatter`                      | `1`                     | `conformance errors`              |
| `existing directory`                               | `duplicate frontmatter keys`                    | `1`                     | `conformance errors`              |
| `existing directory`                               | `invalid subdirectory index.md`                 | `1`                     | `conformance errors`              |
| `existing directory`                               | `invalid log.md`                                | `1`                     | `conformance errors`              |
| `existing directory`                               | `frontmatter schema violation`                  | `1`                     | `conformance errors`              |
| `existing directory`                               | `unrepresentable YAML frontmatter value`        | `1`                     | `conformance errors`              |
| `existing directory`                               | `invalid JSON schema file`                      | `1`                     | `conformance errors`              |
| `existing directory`                               | `invalid Draft 2020-12 schema`                  | `1`                     | `conformance errors`              |
| `existing directory`                               | `schema missing or invalid x-okf-type`          | `1`                     | `conformance errors`              |
| `existing directory`                               | `duplicate schema x-okf-type`                   | `1`                     | `conformance errors`              |
| `existing directory`                               | `schema with external or out-of-bundle $ref`    | `1`                     | `conformance errors`              |
| `existing directory`                               | `conformance error and warning`                 | `1`                     | `conformance errors and warnings` |
| `omitted`                                          | `conformant`                                    | `0`                     | `no findings`                     |
| `omitted`                                          | `conformant with matching schema`               | `0`                     | `no findings`                     |
| `omitted`                                          | `non-concept .md file`                          | `0`                     | `warnings only`                   |
| `omitted`                                          | `invalid YAML frontmatter`                      | `1`                     | `conformance errors`              |
| `omitted`                                          | `frontmatter schema violation`                  | `1`                     | `conformance errors`              |

- Every row starts from `Exit status` = `not run` and `Findings` = `not run`; in the expected state, `--bundle path` and `Bundle content` remain unchanged.
- For every in-bundle level of `Bundle content` (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status` and `Findings` as `existing directory`.
- Each OKF conformance error or warning finding reports the bundle-relative file path, the severity (`error` or `warning`), and the specific frontmatter block, key, or reserved-file rule involved.
- Each schema definition error finding reports the bundle-relative `.schema/` file path, the severity (`error`), and the specific schema definition rule involved (invalid JSON, invalid Draft 2020-12 schema or meta-schema, missing/empty/non-string `"x-okf-type"`, duplicate `"x-okf-type"` naming the duplicate value and conflicting `.schema/` file path, or external/out-of-bundle `$ref`).
- Each frontmatter schema violation finding reports the bundle-relative concept file path, the severity (`error`), the bundle-relative `.schema/` file path, and the failing keyword path; each unrepresentable YAML frontmatter value finding reports the bundle-relative concept file path, the severity (`error`), the bundle-relative `.schema/` file path, and the failing frontmatter path and cause.
- For `malformed timestamp or field shape` involving `stale_after`, `validate` reports `stale_after` as malformed and does not treat the concept as fresh (OKF v0.3 §5.5).
- For `operational error` (`Exit status` = `2`), `validate` writes a diagnostic to standard error and reports no bundle findings: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for filesystem I/O failures reading the bundle or `.schema/`, the diagnostic names `--bundle path` and the failing path.
