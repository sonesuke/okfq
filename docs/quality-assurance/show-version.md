---
type: Quality Assurance
title: show-version
description: CLI integration tests for every scenario in use-cases/show-version.md.
tags:
  - okfq
  - quality-assurance
  - version
---

# show-version

## Target

[use-cases/show-version.md](../use-cases/show-version.md) covers eight scenarios in which a Developer runs `version`.

## Test Cases

Each CLI integration test in `tests/version_cli.rs` runs the real `okfq` binary without a bundle for the invocation shown. For an unresolvable current working directory, the second test compares the result with the first test's invocation in an existing directory on Unix.

| Scenario                                                                                                | CLI integration tests                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Display the installed version with `okfq version`                                                       | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr`                                                                              |
| Display the installed version with `okfq --version`                                                     | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr`                                                                              |
| Display the installed version with `okfq -V` from an unresolvable current working directory             | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr` and `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd` |
| Display `version` subcommand help with `okfq version --help`                                            | `version_help_flags_match_okfq_help_version_byte_for_byte`                                                                                                          |
| Display `version` subcommand help with `okfq version -h` from an unresolvable current working directory | `version_help_flags_match_okfq_help_version_byte_for_byte` and `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd`                             |
| Reject unexpected arguments on a version invocation                                                     | `invalid_version_arguments_and_flags_exit_2_with_diagnostic_and_empty_stdout`                                                                                       |
| Reject unexpected arguments from an unresolvable current working directory                              | `invalid_version_arguments_and_flags_exit_2_with_diagnostic_and_empty_stdout` and `version_succeeds_and_matches_existing_directory_under_unresolvable_cwd`          |
| Repeat a `version` invocation                                                                           | `version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr` and `repeated_invocations_produce_byte_for_byte_identical_output`            |

## Judgement

| Scenario                                                                                                | Why the method is sufficient                                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Display the installed version with `okfq version`                                                       | The test checks exit status `0`, the exact `version line` from `Cargo.toml`, and empty standard error.                                                                                                       |
| Display the installed version with `okfq --version`                                                     | The test checks the same exit status `0`, `version line`, and empty standard error for the long flag as for `okfq version`.                                                                                  |
| Display the installed version with `okfq -V` from an unresolvable current working directory             | The tests check exit status `0`, the `version line`, and empty standard error for `-V` and compare all three after removal of the current working directory.                                                 |
| Display `version` subcommand help with `okfq version --help`                                            | The test checks exit status `0`, empty standard error, and `subcommand help` identical to `okfq help version` byte for byte.                                                                                 |
| Display `version` subcommand help with `okfq version -h` from an unresolvable current working directory | The tests check exit status `0`, `subcommand help`, and empty standard error for `version -h` and compare all three after removal of the current working directory.                                          |
| Reject unexpected arguments on a version invocation                                                     | The test passes `extra` to each version form and checks exit status `2`, empty standard output, and the `invalid invocation diagnostic` on standard error.                                                   |
| Reject unexpected arguments from an unresolvable current working directory                              | The tests verify that passing `extra` to each version form still yields exit status `2`, empty standard output, and the same `invalid invocation diagnostic` after removal of the current working directory. |
| Repeat a `version` invocation                                                                           | The first test establishes exit status `0`, the `version line`, and empty standard error. The second compares the exit status and both streams across two successive runs of `okfq version`.                 |
