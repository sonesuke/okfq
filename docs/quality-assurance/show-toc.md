---
type: Quality Assurance
title: Show a Table of Contents for an OKF Bundle
description: Quality assurance for use-cases/show-toc.md, pairing ranked specification checks with a recorded persona trial for Show a Table of Contents for an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - toc
---

# Show a Table of Contents for an OKF Bundle

## Target

[use-cases/show-toc.md](../use-cases/show-toc.md): the `Show a Table of Contents for an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and unchanged `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                   | Method     | Status    | Check                                                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------ | ---------- | --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Display the full table of contents for a nested bundle                                     | `e2e (CI)` | automated | `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Display the table of contents for concepts without title or description                    | `e2e (CI)` | automated | `handles_title_fallbacks_description_omissions_whitespace_collapsing_and_unicode_sorting` (`tests/toc_cli.rs`)                                                                                                                                        |
| Display an empty table of contents for concept-free subdirectories only                    | `e2e (CI)` | automated | `empty_and_concept_free_target_directories_exit_0_with_empty_stdout` (`tests/toc_cli.rs`)                                                                                                                                                             |
| Scope the table of contents to an existing subdirectory                                    | `e2e (CI)` | automated | `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Limit expansion to top-level entries with `--depth 0`                                      | `e2e (CI)` | automated | `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Expand one level beneath a target subdirectory with `--depth 1`                            | `e2e (CI)` | automated | `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Scope the table of contents to a subdirectory given as a host path inside the bundle       | `e2e (CI)` | automated | `host_path_resolution_inside_and_outside_bundle_preserves_containment_and_case_sensitivity` (`tests/toc_cli.rs`)                                                                                                                                      |
| Display the table of contents quietly with `--quiet`                                       | `e2e (AI)` | planned   | Planned independent AI execution of `okfq toc --bundle <bundle> --quiet` with `<subdir>` `omitted` on a `nested hierarchy` fixture, checking `exit status` `0`, `nested table of contents`, `empty` `standard error`, and unchanged `bundle content`. |
| Display the table of contents as a nested JSON tree with `--format json`                   | `e2e (CI)` | automated | `format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Display the table of contents for the current working directory when `--bundle` is omitted | `e2e (CI)` | automated | `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order` (`tests/toc_cli.rs`)                                                                                                                                                 |
| Fail with an operational error when the target subdirectory is missing                     | `e2e (CI)` | automated | `invalid_target_subdirectories_exit_2_naming_subdir_and_reason` (`tests/toc_cli.rs`)                                                                                                                                                                  |
| Fail with an operational error on an invalid `--depth` argument                            | `e2e (CI)` | automated | `invalid_depth_and_usage_exit_2_for_explicit_and_omitted_bundle` (`tests/toc_cli.rs`)                                                                                                                                                                 |
| Fail with an operational error when `--bundle path` is missing                             | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/toc_cli.rs`)                                                                                                                                                                              |
| Fail with an operational error on an unreadable file                                       | `e2e (CI)` | automated | `unreadable_bundle_root_files_and_inaccessible_cwd_exit_2_while_dot_and_external_are_unread` (`tests/toc_cli.rs`)                                                                                                                                     |
| Repeat a depth-bounded subdirectory table of contents against an unchanged bundle          | `e2e (CI)` | automated | `repeated_invocations_are_deterministic_and_leave_bundle_and_outside_unchanged` (`tests/toc_cli.rs`)                                                                                                                                                  |

For the planned `e2e (AI)` check, an executor independent of the implementer runs `okfq toc --bundle <bundle>` and `okfq toc --bundle <bundle> --quiet` on a `nested hierarchy` bundle with `<subdir>` omitted and records the executed command, observed `exit status`, `standard output`, `standard error`, and bundle state, the matched scenario, and the verdict.

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                           | Status   | Success basis                                                                                                                                                                                                                                                    |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Inspect the structure of an OKF bundle and a specific subdirectory down to a chosen expansion depth using `okfq` without modifying the bundle. | achieved | Given only a prepared nested OKF bundle and the goal (without command scripts or flag names), `alice` independently generates a full overview, narrows it to a subdirectory at a chosen depth, accurately describes the hierarchy, and leaves the bundle intact. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted six-concept bundle with three top-level sections and one nested subsection `reference/cli/`.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help toc` (exit `0`)
  3. `okfq toc --bundle handbook` (exit `0`)
  4. `okfq toc --bundle handbook reference --depth 0` (exit `0`)
  5. `okfq toc --bundle handbook reference --depth 0 --format json` (exit `0`)
- **Gave up:** no.
- **Observed result:** `toc --bundle handbook` printed the full hierarchy and `toc --bundle handbook reference --depth 0` printed only `- cli/`; the executor's described hierarchy matched the expected output, and the bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 3.0, started 6.7, achieved 6.9 (action 4).
- **Friction observed:**
  - The positional argument of `toc` is the subdirectory, not the bundle, unlike `find`, `search`, `index`, `validate`, `deadlinks` and `format`; the executor avoided `okfq toc handbook` only because the help warns about it.
  - At `--depth 0` the summary `okfq toc: 1 concepts` counts a concept inside the unexpanded `cli/` while showing no concept.

## Judgement

Fourteen of the fifteen scenarios are checked by `e2e (CI)` integration tests in `tests/toc_cli.rs` that invoke the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle fingerprints together. The tests verify full and depth-bounded Markdown trees, title fallbacks and omitted descriptions, empty output for concept-free subdirectories, host-path containment, nested JSON trees, operational errors, and byte-identical repeatability across `alice` and `bob`. On Unix where permission bits are enforced (including the Linux CI target), `unreadable_bundle_root_files_and_inaccessible_cwd_exit_2_while_dot_and_external_are_unread` places an unreadable file below `--depth 0` to verify that read errors are still reported; environments without enforced permission bits skip that `#[cfg(unix)]` test.

One scenario descends from `e2e (CI)` to planned `e2e (AI)`: `quiet_suppresses_stderr_summary_and_counts_all_concepts_under_target_dir` runs `okfq toc --quiet --bundle docs behaviors` with `<subdir>` set to `behaviors` rather than `<subdir>` `omitted`. That existing test is not double-counted on the descended row. Because `okfq toc` is a non-interactive CLI command, an independent AI executor can run `okfq toc --bundle <bundle> --quiet` with `<subdir>` omitted and compare both streams directly, making `e2e (AI)` the highest remaining reachable e2e method above `e2e (human)` and `unit (CI)` until a follow-up `e2e (CI)` test is added.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can explore a nested bundle's structure and adjust subdirectory scope and depth without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/toc.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
