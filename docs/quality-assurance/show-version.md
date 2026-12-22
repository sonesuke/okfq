---
type: Quality Assurance
title: Show Installed Version of okfq
description: Quality assurance for use-cases/show-version.md, pairing ranked specification checks with a recorded persona trial for Show Installed Version of okfq.
tags:
  - okfq
  - quality-assurance
  - version
---

# Show Installed Version of okfq

## Target

[use-cases/show-version.md](../use-cases/show-version.md): the `Show Installed Version of okfq` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, and `standard error`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                                | Method     | Status    | Check                                                                                                           |
| ------------------------------------------------------------------------------------------------------- | ---------- | --------- | --------------------------------------------------------------------------------------------------------------- |
| Display the installed version with `okfq version`                                                       | `e2e (CI)` | automated | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr` (`tests/version_cli.rs`) |
| Display the installed version with `okfq --version`                                                     | `e2e (CI)` | automated | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr` (`tests/version_cli.rs`) |
| Display the installed version with `okfq -V` from an unresolvable current working directory             | `e2e (CI)` | automated | `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/version_cli.rs`)               |
| Display `version` subcommand help with `okfq version --help`                                            | `e2e (CI)` | automated | `version_help_flags_match_okfq_help_version_byte_for_byte` (`tests/version_cli.rs`)                             |
| Display `version` subcommand help with `okfq version -h` from an unresolvable current working directory | `e2e (CI)` | automated | `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/version_cli.rs`)               |
| Reject unexpected arguments on a version invocation                                                     | `e2e (CI)` | automated | `invalid_version_arguments_and_flags_exit_2_with_diagnostic_and_empty_stdout` (`tests/version_cli.rs`)          |
| Reject unexpected arguments from an unresolvable current working directory                              | `e2e (CI)` | automated | `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/version_cli.rs`)               |
| Repeat a `version` invocation                                                                           | `e2e (CI)` | automated | `repeated_invocations_produce_byte_for_byte_identical_output` (`tests/version_cli.rs`)                          |

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                        | Status   | Success basis                                                                                                                                                                                                        |
| --------------------- | ----------------------------------------------------------------------------------------------------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Determine the installed `okfq` semantic version from a command-line shell without accessing the filesystem. | achieved | Given only an installed `okfq` binary in a shell outside any repository checkout and the goal (without command scripts or flag names), `alice` independently invokes `okfq` and reports the exact installed version. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** the installed `okfq` binary in a shell outside any repository checkout, with no file access allowed.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --version` (exit `0`)
- **Gave up:** no.
- **Observed result:** `okfq --version` printed `okfq 0.1.1` and exited `0`; the executor reported `0.1.1`.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 0.0, started 0.0, achieved 0.1.

## Judgement

All eight scenarios are checked at the top ranked method, `e2e (CI)`, by integration tests in `tests/version_cli.rs` with zero descents and zero overlaps. Running the compiled `okfq` binary observes `exit status`, `standard output`, and `standard error` together, confirming the exact `version line` matching `Cargo.toml` (`exit status` `0`, `empty` `standard error`), `subcommand help` matching `okfq help version` byte for byte, and `invalid invocation diagnostic` (`exit status` `2`, `empty` `standard output`).

On Unix (including the Linux CI target), `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd` checks `-V`, `version -h`, and unexpected arguments in removed and inaccessible working directories against an existing-directory baseline whose exact `exit status` and streams are established by `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr`, `version_help_flags_match_okfq_help_version_byte_for_byte`, and `invalid_version_arguments_and_flags_exit_2_with_diagnostic_and_empty_stdout`; non-Unix hosts do not execute that `#[cfg(unix)]` test. For the two-step repeatability scenario (`alice` then `bob`), `repeated_invocations_produce_byte_for_byte_identical_output` runs `okfq version` twice and compares all three outputs byte for byte.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can independently determine the installed semantic version from the CLI without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/version.md`.
