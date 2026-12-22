---
type: Quality Assurance
title: Show CLI Help for okfq
description: Quality assurance for use-cases/show-help.md, pairing ranked specification checks with a recorded persona trial for Show CLI Help for okfq.
tags:
  - okfq
  - quality-assurance
  - help
---

# Show CLI Help for okfq

## Target

[use-cases/show-help.md](../use-cases/show-help.md): the `Show CLI Help for okfq` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, and `standard error`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                    | Method     | Status    | Check                                                                                                |
| ------------------------------------------------------------------------------------------- | ---------- | --------- | ---------------------------------------------------------------------------------------------------- |
| Display global CLI help with `okfq help`                                                    | `e2e (CI)` | automated | `global_help_forms_emit_identical_stdout_exit_0_and_empty_stderr` (`tests/help_cli.rs`)              |
| Display global CLI help with `okfq --help`                                                  | `e2e (CI)` | automated | `global_help_forms_emit_identical_stdout_exit_0_and_empty_stderr` (`tests/help_cli.rs`)              |
| Display global CLI help with `okfq -h` from an unresolvable current working directory       | `e2e (CI)` | automated | `help_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/help_cli.rs`)          |
| Display subcommand help with `okfq help <subcommand>`                                       | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Display subcommand help for `index` with `--help`                                           | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Display subcommand help for `search` with `-h`                                              | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Display subcommand help for `toc` with `okfq help <subcommand>`                             | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Display subcommand help for `links` with `--help`                                           | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Display subcommand help for `find` with `-h` from an unresolvable current working directory | `e2e (CI)` | automated | `help_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/help_cli.rs`)          |
| Display help for the `help` subcommand                                                      | `e2e (CI)` | automated | `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` (`tests/help_cli.rs`)          |
| Reject an unknown help topic                                                                | `e2e (CI)` | automated | `unknown_help_topics_exit_2_with_diagnostic_and_empty_stdout` (`tests/help_cli.rs`)                  |
| Reject unexpected arguments on a help invocation                                            | `e2e (CI)` | automated | `invalid_help_arguments_exit_2_with_diagnostic_and_empty_stdout` (`tests/help_cli.rs`)               |
| Report a two-line usage diagnostic on a subcommand usage error                              | `e2e (CI)` | automated | `two_line_usage_diagnostics_and_search_limit_default_match_issue_143_contract` (`tests/help_cli.rs`) |
| Report bare usage when `okfq` is invoked with no arguments                                  | `e2e (CI)` | automated | `help_succeeds_and_matches_existing_directory_under_unresolvable_cwd` (`tests/help_cli.rs`)          |
| Repeat a global help invocation                                                             | `e2e (CI)` | automated | `repeated_invocations_produce_byte_for_byte_identical_output` (`tests/help_cli.rs`)                  |

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                | Status   | Success basis                                                                                                                                                                                                                                     |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Discover available `okfq` subcommands, options, defaults, exit statuses, and usage examples directly from the CLI without accessing the filesystem. | achieved | Given only an installed `okfq` binary in a shell and the goal (without command scripts or flag names), `alice` independently discovers the subcommand list and a subcommand's options, defaults, and exit statuses solely from `okfq` CLI output. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** the installed `okfq` binary in a shell, with no bundle and no file access allowed.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq deadlinks --help` (exit `0`)
  3. `okfq help deadlinks` (exit `0`)
- **Gave up:** no.
- **Observed result:** From `okfq --help` and `okfq deadlinks --help` the executor reported all ten subcommands, every `deadlinks` option with its default, and exit statuses `0`, `1` and `2` with their meanings, matching the binary's help; no file was read.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 0.0, started 0.0, achieved 3.5 (action 2).
- **Friction observed:**
  - The executor briefly considered `links` as the broken-link checker before the one-line descriptions settled it on `deadlinks`.

## Judgement

All fifteen scenarios are checked at the top ranked method, `e2e (CI)`, by integration tests in `tests/help_cli.rs` with zero descents and zero overlaps. Running the compiled `okfq` binary observes `exit status`, `standard output`, and `standard error` together and distinguishes `global help` and `subcommand help` (`exit status` `0`, `empty` `standard error`) from `invalid invocation diagnostic` and `bare usage diagnostic` (`exit status` `2`, `empty` `standard output`).

On Unix (including the Linux CI target), `help_succeeds_and_matches_existing_directory_under_unresolvable_cwd` checks `okfq -h`, `okfq find -h`, and bare `okfq` in removed and inaccessible working directories against an existing-directory baseline whose exact `exit status` and streams are established by `global_help_forms_emit_identical_stdout_exit_0_and_empty_stderr`, `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands`, and `bare_okfq_exits_2_with_exact_two_line_usage_diagnostic`; non-Unix hosts do not execute that `#[cfg(unix)]` test. For the two-step repeatability scenario (`alice` then `bob`), `repeated_invocations_produce_byte_for_byte_identical_output` invokes `okfq help` twice and compares all three outputs byte for byte.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can actually find subcommand usage, defaults, and exit statuses from the CLI output without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/help.md`.
