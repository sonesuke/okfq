---
type: Quality Assurance
title: Check an OKF Bundle for Broken Links
description: Quality assurance for use-cases/check-deadlinks.md, pairing ranked specification checks with a recorded persona trial for Check an OKF Bundle for Broken Links.
tags:
  - okfq
  - quality-assurance
  - deadlinks
---

# Check an OKF Bundle for Broken Links

## Target

[use-cases/check-deadlinks.md](../use-cases/check-deadlinks.md): the `Check an OKF Bundle for Broken Links` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and unchanged `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                               | Method     | Status    | Check                                                                                                                                                                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------ | ---------- | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Check a bundle with valid file-relative targets                                                        | `e2e (CI)` | automated | `valid_file_relative_targets_exit_0_both_explicit_and_omitted` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                           |
| Check a bundle with valid root-relative targets                                                        | `e2e (CI)` | automated | `valid_root_relative_targets_exit_0_both_explicit_and_omitted` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                           |
| Check a bundle with external URLs                                                                      | `e2e (CI)` | automated | `external_urls_and_scope_descriptors_exit_0` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                                             |
| Check a bundle with an excluded dot-path containing a broken reference                                 | `e2e (CI)` | automated | `excluded_dot_path_and_excluded_external_symlink_with_broken_references_exit_0` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                          |
| Check a bundle with a broken Markdown link target                                                      | `e2e (CI)` | automated | `broken_markdown_link_target_exits_1_both_explicit_and_omitted` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                          |
| Check a bundle with a broken OKF path field target                                                     | `e2e (CI)` | automated | `broken_okf_path_field_targets_report_each_field_kind` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                                   |
| Check a bundle with a case-mismatched target                                                           | `e2e (CI)` | automated | `case_mismatched_target_exits_1_case_sensitively`, `case_mismatch_hint_names_existing_entry_in_text_and_json_without_changing_exit_status` (`tests/deadlinks_cli.rs`; each finding names the existing entry in its `(case mismatch: <entry>)` hint while the verdict and the summary are unchanged) |
| Check a bundle with mixed valid, external, and broken targets                                          | `e2e (CI)` | automated | `mixed_valid_external_and_broken_targets_reports_only_broken_targets` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                    |
| Check a bundle using a positional `<bundle>`                                                           | `e2e (CI)` | automated | `positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                |
| Check a bundle quietly with `--quiet`                                                                  | `e2e (AI)` | planned   | Planned independent AI execution of `okfq deadlinks --bundle <bundle> --quiet` on a `broken Markdown link target` fixture, checking `exit status` `1`, `dead-link findings` on `standard output`, `empty` `standard error`, and unchanged bundle.                                                   |
| Check a bundle and emit a JSON report with `--format json`                                             | `e2e (AI)` | planned   | Planned independent AI execution of `okfq deadlinks --bundle <bundle> --format json` on a `broken Markdown link target` fixture, checking `exit status` `1`, `JSON report` on `standard output`, `summary line` on `standard error`, and unchanged `bundle content`.                                |
| Check the current working directory when `--bundle` is omitted                                         | `e2e (CI)` | automated | `valid_file_relative_targets_exit_0_both_explicit_and_omitted` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                           |
| Fail with an operational error when `--bundle path` is missing                                         | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                                      |
| Fail with an operational error when `--bundle` is omitted in an unresolvable current working directory | `e2e (CI)` | automated | `omitted_bundle_with_removed_current_working_directory_exits_2` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                          |
| Repeat dead-link checking against an unchanged bundle                                                  | `e2e (CI)` | automated | `read_only_and_repeatable_execution_leaves_bundle_unchanged` (`tests/deadlinks_cli.rs`)                                                                                                                                                                                                             |

For both planned `e2e (AI)` checks, prepare a temporary bundle containing a concept file with a broken Markdown link (for example, `a.md` linking to `missing.md`), record the exact command run, the observed `exit status`, `standard output`, `standard error`, and bundle state, the matched scenario, and the verdict from an executor independent of the implementer.

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                                   | Status   | Success basis                                                                                                                                                                                                                                          |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `alice` (`Developer`) | Check an OKF bundle for broken in-bundle Markdown links and OKF path fields using `okfq` and identify which in-bundle targets are broken without modifying the bundle. | achieved | Given only a prepared OKF bundle containing valid, external, and broken references and the goal (without command scripts or flag names), `alice` independently invokes `okfq`, identifies every broken in-bundle target, and leaves the bundle intact. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted, conformant copy of a six-concept bundle with three planted broken references: a body link to the missing `../concepts/troubleshooting.md` in `guides/setup.md`, a case-mismatched body link `Cache.md` in `concepts/search-index.md`, and a `sources[].resource` path field `/concepts/rollback.md` in `guides/deploy.md`, plus one external `https://` link and valid root-relative and directory links.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help deadlinks` (exit `0`)
  3. `okfq deadlinks handbook` (exit `1`)
  4. `okfq deadlinks handbook --format json --quiet` (exit `1`)
- **Gave up:** no.
- **Observed result:** `okfq deadlinks handbook` exited `1` and listed exactly the three planted references with file, line, kind and target; the external link was excluded. The executor's report named all three, and the bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 3.4, started 6.6, achieved 6.7 (action 3).
- **Friction observed:**
  - The summary `6 concepts` silently excludes the five reserved `index.md` files; the executor briefly suspected skipped files.
  - The `Cache.md` finding gives no hint that the cause is a case mismatch, although the file opens on the case-insensitive macOS filesystem.

## Judgement

Thirteen of the fifteen scenarios are checked by `e2e (CI)` integration tests in `tests/deadlinks_cli.rs` that invoke the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle state together. Clean runs assert `exit status` `0`, `empty` `standard output`, and the exact `summary line` on `standard error`; broken-target runs assert `exit status` `1`, exact `dead-link findings` lines on `standard output` (a case-mismatched target with its `(case mismatch: <entry>)` hint), and the `summary line`; operational-error runs assert `exit status` `2`, `empty` `standard output`, and an `operational error diagnostic` naming the failing path or working directory. On Unix (including the Linux CI target), `omitted_bundle_with_removed_current_working_directory_exits_2` removes the working directory before executing `okfq deadlinks`; non-Unix hosts do not execute that `#[cfg(unix)]` test. For the two-step repeatability scenario, `read_only_and_repeatable_execution_leaves_bundle_unchanged` runs two separate processes (`alice` then `bob`), compares exit statuses and both streams byte for byte, and compares directory fingerprints before and after.

Two scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/deadlinks_cli.rs` test currently executes those exact input combinations: `quiet_suppresses_stderr_summary_preserves_findings_and_errors_and_rejects_invalid_flags` passes a positional `<bundle>` instead of `--bundle <path>` (`existing directory`), and `format_json_fixture_round_trips_counts_and_emits_structured_errors` passes a positional `<bundle>` against a fixture mixing a broken Markdown link with a broken OKF `resource` field instead of `--bundle <path>` with `broken Markdown link target`. Neither existing test is double-counted on those rows. Because `okfq deadlinks` is a non-interactive CLI command whose outputs and filesystem state are directly observable by an independent AI executor, `e2e (AI)` is the highest remaining reachable e2e method and avoids descending to `e2e (human)` or `unit (CI)` while remaining planned until executed or replaced by `e2e (CI)` tests.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can discover how to run `okfq` and interpret broken-link output without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/deadlinks.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
