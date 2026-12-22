---
type: Quality Assurance
title: Validate an OKF Bundle
description: Quality assurance for use-cases/validate-bundle.md, pairing ranked specification checks with a recorded persona trial for Validate an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - validate
---

# Validate an OKF Bundle

## Target

[use-cases/validate-bundle.md](../use-cases/validate-bundle.md): the `Validate an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and unchanged `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                               | Method     | Status    | Check                                                                                                                                                                                                                                           |
| ------------------------------------------------------------------------------------------------------ | ---------- | --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Validate a conformant bundle with `--bundle`                                                           | `e2e (CI)` | automated | `conformant_empty_missing_index_and_full_bundle_exit_0_with_no_findings` (`tests/validate_cli.rs`)                                                                                                                                              |
| Validate a conformant bundle with matching `.schema/` schemas                                          | `e2e (CI)` | automated | `conformant_with_matching_schema_exits_0_with_no_findings` (`tests/validate_cli.rs`)                                                                                                                                                            |
| Validate a conformant bundle with an unmatched type under `.schema/`                                   | `e2e (CI)` | automated | `conformant_with_unmatched_type_under_schema_exits_0_with_no_findings` (`tests/validate_cli.rs`)                                                                                                                                                |
| Validate a bundle with warnings only                                                                   | `e2e (CI)` | automated | `non_concept_markdown_files_exit_0_with_warnings_only` (`tests/validate_cli.rs`)                                                                                                                                                                |
| Fail on warnings with `--strict`                                                                       | `e2e (AI)` | planned   | Planned independent AI execution of `okfq validate --bundle <bundle> --strict` on a `non-concept .md file` fixture, checking `exit status` `1`, `warnings only` on `standard output`, `summary line` on `standard error`, and unchanged bundle. |
| Pass a clean conformant bundle with `--strict`                                                         | `e2e (CI)` | automated | `repository_docs_bundle_passes_with_explicit_bundle_and_omitted_cwd` (`tests/validate_cli.rs`)                                                                                                                                                  |
| Suppress the stderr summary with `--strict --quiet` while still failing on warnings                    | `e2e (AI)` | planned   | Planned independent AI execution of `okfq validate --bundle <bundle> --strict --quiet` on a `non-concept .md file` fixture, checking `exit status` `1`, `warnings only` on `standard output`, `empty` `standard error`, and unchanged bundle.   |
| Validate a bundle and emit a JSON report with `--format json`                                          | `e2e (AI)` | planned   | Planned independent AI execution of `okfq validate --bundle <bundle> --format json` (without `--quiet`) on a `conformance error and warning` fixture, checking `exit status` `1`, `JSON report`, `summary line`, and unchanged bundle.          |
| Validate a bundle with invalid YAML frontmatter                                                        | `e2e (CI)` | automated | `invalid_yaml_frontmatter_exits_1_with_conformance_errors` (`tests/validate_cli.rs`)                                                                                                                                                            |
| Validate a bundle with duplicate frontmatter keys                                                      | `e2e (CI)` | automated | `duplicate_frontmatter_keys_exits_1_with_conformance_errors` (`tests/validate_cli.rs`)                                                                                                                                                          |
| Validate a bundle with a frontmatter schema violation                                                  | `e2e (CI)` | automated | `frontmatter_schema_violation_exits_1_with_concept_schema_and_keyword_paths` (`tests/validate_cli.rs`)                                                                                                                                          |
| Validate a bundle with a schema definition error                                                       | `e2e (CI)` | automated | `duplicate_schema_x_okf_type_exits_1_naming_duplicate_and_conflicting_file` (`tests/validate_cli.rs`)                                                                                                                                           |
| Validate a bundle with both conformance errors and warnings                                            | `e2e (CI)` | automated | `conformance_error_and_warning_exits_1_reporting_both` (`tests/validate_cli.rs`)                                                                                                                                                                |
| Validate a conformant bundle using a positional `<bundle>`                                             | `e2e (CI)` | automated | `positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic` (`tests/validate_cli.rs`)                                                                                                                             |
| Validate the current working directory when `--bundle` is omitted                                      | `e2e (CI)` | automated | `conformant_with_matching_schema_exits_0_with_no_findings` (`tests/validate_cli.rs`)                                                                                                                                                            |
| Fail with an operational error when `--bundle path` is missing                                         | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/validate_cli.rs`)                                                                                                                                                                   |
| Fail with an operational error when `--bundle` is omitted in an unresolvable current working directory | `e2e (CI)` | automated | `omitted_bundle_with_removed_current_working_directory_exits_2` (`tests/validate_cli.rs`)                                                                                                                                                       |
| Repeat validation against an unchanged conformant bundle                                               | `e2e (CI)` | automated | `read_only_and_repeatable_execution_leaves_bundle_unchanged` (`tests/validate_cli.rs`)                                                                                                                                                          |

For every planned `e2e (AI)` check, an executor independent of the implementer runs `okfq validate` from the scenario's exact starting state with the scenario's exact arguments and records the executed command, observed `exit status`, `standard output`, `standard error`, and bundle state, the matched scenario, and the verdict.

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                                                                                         | Status   | Success basis                                                                                                                                                                                                                                                                                 |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Validate an OKF bundle for OKF v0.3 conformance and optional `.schema/` frontmatter validation using `okfq`, distinguish errors from warnings, and decide whether to treat warnings as failing without modifying the bundle. | achieved | Given only a prepared OKF bundle with conformance errors, warnings, and `.schema/` schemas and the goal (without command scripts or flag names), `alice` independently validates the bundle, distinguishes errors from warnings, enforces a warning-free check, and leaves the bundle intact. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted bundle with a frontmatter block in subdirectory `concepts/index.md`, a duplicated `title` key in `concepts/release.md`, an unknown status `wip` in `guides/deploy.md`, and `.schema/Guide.json` (`x-okf-type: Guide`) requiring `owner`, which both Guides lack.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help validate` (exit `0`)
  3. `okfq validate handbook` (exit `1`)
  4. `okfq validate --strict handbook` (exit `1`)
  5. `okfq validate --format json handbook` (exit `1`)
  6. `okfq validate --strict --format json handbook` (exit `1`)
  7. `okfq validate handbook/guides` (exit `0`)
  8. `okfq validate --strict handbook/guides` (exit `1`)
  9. `okfq validate handbook/reference` (exit `0`)
  10. `okfq validate --strict handbook/reference` (exit `0`)
- **Gave up:** no.
- **Observed result:** `validate handbook` exited `1` with four errors (subdirectory `index.md` frontmatter, duplicate key, two schema violations) and one warning (`wip`), which the executor classified correctly. To show `--strict` failing on warnings alone without editing the bundle, the executor validated `handbook/guides` (exit `0`, one warning) and the same with `--strict` (exit `1`). The bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 2.7, started 5.2, achieved 18.0 (action 8).
- **Friction observed:**
  - `okfq help validate` never mentions JSON Schema or `.schema/`; the executor expected a schema flag and learned of automatic `.schema/` matching only from the output.
  - `validate handbook/guides` accepted a directory without a root `index.md` as the bundle root and silently dropped the root `.schema/` rules, so a mistaken root can yield a falsely clean schema result.

## Judgement

Fifteen of the eighteen scenarios are checked by `e2e (CI)` integration tests in `tests/validate_cli.rs` that invoke the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle state together. These tests cover explicit `--bundle`, positional `<bundle>`, and `omitted` `--bundle`, optional `.schema/` matching and unmatched types, warning-only vs error findings, schema violations and schema definition errors, operational errors, and byte-identical repeatability across two processes (`alice` then `bob`) with before/after tree fingerprints. On Unix (including the Linux CI target), `omitted_bundle_with_removed_current_working_directory_exits_2` removes the working directory before executing `okfq validate`; non-Unix hosts do not execute that `#[cfg(unix)]` test.

Three scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/validate_cli.rs` test currently executes their exact input combinations: `strict_fails_on_warnings_only_passes_on_clean_and_quiet_suppresses_summary_only` passes a positional `<bundle>` (and mixes `non-concept .md file` with `unknown vocabulary value`) instead of `--bundle <path>` (`existing directory`) with `non-concept .md file` for `--strict` and `--strict --quiet`; and `format_json_fixture_round_trips_counts_and_emits_structured_errors` passes a positional `<bundle>` and `--quiet` on its `conformance error and warning` fixture instead of `--bundle <path>` with `validate options` `default` (without `--quiet`). None of those existing tests are double-counted on the three descended rows. The three combinations are rows 36, 41 and 45 under `## Uncovered` of [validate.md](validate.md), which records them as gaps in `tests/validate_cli.rs` under the behaviour-design policy; the planned `e2e (AI)` rows here and those rows are the same gaps, and one follow-up `e2e (CI)` test closes both (see [index.md](index.md)). Because `okfq validate` is a non-interactive CLI command, an independent AI executor can observe exit status, both streams, and bundle state directly, making `e2e (AI)` the highest remaining reachable e2e method above `e2e (human)` and `unit (CI)` until follow-up `e2e (CI)` tests are added.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can validate a bundle, interpret conformance and schema diagnostics, and enforce warning-free validation without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/validate.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
