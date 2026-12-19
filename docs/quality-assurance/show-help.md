---
type: Quality Assurance
title: show-help
description: Quality assurance for use-cases/show-help.md, covering global help, subcommand help, usage diagnostics, and repeated invocations with CLI integration tests.
tags:
  - okfq
  - quality-assurance
  - help
---

# show-help

## Target

[use-cases/show-help.md](../use-cases/show-help.md) — Show CLI Help for okfq.

## Test Cases

The single Test Case covers Show CLI Help for okfq as a whole. Its method is CLI integration testing in `tests/help_cli.rs`.

- `global_help_forms_emit_identical_stdout_exit_0_and_empty_stderr` checks global help for `okfq help`, `okfq --help`, and `okfq -h`.
- `subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands` checks subcommand help for `okfq help deadlinks`, `okfq index --help`, `okfq search -h`, `okfq help toc`, `okfq links --help`, `okfq find -h`, and `okfq help --help`.
- `unknown_help_topics_exit_2_with_diagnostic_and_empty_stdout` checks an unknown help topic. `invalid_help_arguments_exit_2_with_diagnostic_and_empty_stdout` checks unexpected arguments on a help invocation.
- `two_line_usage_diagnostics_and_search_limit_default_match_issue_143_contract` checks the two-line usage diagnostic on a subcommand usage error. `bare_okfq_exits_2_with_exact_two_line_usage_diagnostic` checks bare usage when `okfq` is invoked with no arguments.
- On Unix, `help_succeeds_and_matches_existing_directory_under_unresolvable_cwd` checks `okfq -h`, `okfq find -h`, and bare `okfq` from an unresolvable current working directory.
- `repeated_invocations_produce_byte_for_byte_identical_output` runs `okfq help` twice.

## Judgement

CLI integration testing is sufficient for Show CLI Help for okfq because the Developer observes the real process's `exit status`, `standard output`, and `standard error`. The tests distinguish global help and subcommand help (exit status `0`, empty standard error) from an invalid invocation diagnostic and a bare usage diagnostic (exit status `2`, empty standard output). With `--bundle` omitted, the Unix test compares all three results from an unresolvable current working directory with those from an existing directory. The repeat test compares all three results byte for byte across the two invocations.
