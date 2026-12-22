---
type: Quality Assurance
title: Format an OKF Bundle
description: Quality assurance for use-cases/format-bundle.md, pairing ranked specification checks with a recorded persona trial for Format an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - format
---

# Format an OKF Bundle

## Target

[use-cases/format-bundle.md](../use-cases/format-bundle.md): the `Format an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and ending `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                                   | Method     | Status    | Check                                                                                                                                                                                                                                                                               |
| ---------------------------------------------------------------------------------------------------------- | ---------- | --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Format an unformatted bundle in `write` mode                                                               | `e2e (CI)` | automated | `needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency` (`tests/format_cli.rs`)                                                                                                                                                       |
| Format a bundle needing Markdown body formatting in `write` mode                                           | `e2e (CI)` | automated | `needs_markdown_body_formatting_preserves_syntax_and_never_invents_frontmatter` (`tests/format_cli.rs`)                                                                                                                                                                             |
| Reject invalid YAML frontmatter in `write` mode                                                            | `e2e (CI)` | automated | `invalid_yaml_frontmatter_exits_1_without_modifying_files_in_both_modes` (`tests/format_cli.rs`)                                                                                                                                                                                    |
| Leave all files unmodified when invalid YAML frontmatter is present in `write` mode                        | `e2e (CI)` | automated | `needs_formatting_alongside_formatting_errors_separates_check_and_writes_zero_files_in_write_mode` (`tests/format_cli.rs`)                                                                                                                                                          |
| Leave all files unmodified and emit a JSON report when invalid YAML frontmatter is present in `write` mode | `e2e (AI)` | planned   | Planned independent AI execution of `okfq format --bundle <bundle> --format json` on a `needs formatting and invalid YAML frontmatter` fixture, checking `exit status` `1`, `JSON report`, `summary line`, and zero file modifications.                                             |
| Check an already formatted bundle in `check` mode                                                          | `e2e (CI)` | automated | `already_formatted_empty_and_clean_bundles_exit_0_without_writing_in_both_modes` (`tests/format_cli.rs`)                                                                                                                                                                            |
| Check a bundle needing GFM table alignment in `check` mode                                                 | `e2e (CI)` | automated | `needs_gfm_table_alignment_handles_east_asian_width_markers_escapes_code_links_footnotes_and_short_rows` (`tests/format_cli.rs`)                                                                                                                                                    |
| Check a bundle needing frontmatter formatting in `check` mode                                              | `e2e (CI)` | automated | `needs_frontmatter_formatting_preserves_key_order_quotes_and_extension_keys` (`tests/format_cli.rs`)                                                                                                                                                                                |
| Check a bundle with duplicate frontmatter keys in `check` mode                                             | `e2e (CI)` | automated | `duplicate_frontmatter_keys_exits_1_without_modifying_files_in_both_modes` (`tests/format_cli.rs`)                                                                                                                                                                                  |
| Check a bundle with both unformatted files and invalid YAML frontmatter in `check` mode                    | `e2e (CI)` | automated | `needs_formatting_alongside_formatting_errors_separates_check_and_writes_zero_files_in_write_mode` (`tests/format_cli.rs`)                                                                                                                                                          |
| Check an already formatted bundle using a positional `<bundle>`                                            | `e2e (CI)` | automated | `positional_bundle_works_in_write_and_check_modes_and_rejects_conflict` (`tests/format_cli.rs`)                                                                                                                                                                                     |
| Check an unformatted bundle quietly with `--check --quiet`                                                 | `e2e (AI)` | planned   | Planned independent AI execution of `okfq format --bundle <bundle> --check --quiet` on a `needs GFM table alignment` fixture, checking `exit status` `1`, `unformatted files` on `standard output`, `empty` `standard error`, and unchanged bundle.                                 |
| Check a bundle and emit a JSON report with `--format json`                                                 | `e2e (AI)` | planned   | Planned independent AI execution of `okfq format --bundle <bundle> --check --format json` on a `needs formatting and invalid YAML frontmatter` fixture, checking `exit status` `1`, `JSON report`, `summary line`, and unchanged bundle.                                            |
| Format the current working directory when `--bundle` is omitted                                            | `e2e (CI)` | automated | `needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency` (`tests/format_cli.rs`)                                                                                                                                                       |
| Format a bundle and confirm idempotency across subsequent `write` and `check` runs                         | `e2e (CI)` | automated | `needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency` (`tests/format_cli.rs`)                                                                                                                                                       |
| Repeat read-only `check` mode against an unformatted bundle                                                | `e2e (CI)` | automated | `needs_gfm_table_alignment_handles_east_asian_width_markers_escapes_code_links_footnotes_and_short_rows` (`tests/format_cli.rs`)                                                                                                                                                    |
| Fail with an operational error when `--bundle path` is missing                                             | `e2e (CI)` | automated | `missing_path_exits_2_in_write_and_check_modes_naming_bundle_path_on_stderr` (`tests/format_cli.rs`)                                                                                                                                                                                |
| Fail with an operational error on an unwritable file needing formatting in `write` mode                    | `e2e (CI)` | automated | `unwritable_file_needing_formatting_exits_2_in_write_mode_and_1_in_check_mode` (`tests/format_cli.rs`)                                                                                                                                                                              |
| Fail with an operational error naming already-written files when a write fails after the first file        | `e2e (AI)` | planned   | Planned independent AI execution of `okfq format --bundle <bundle>` (without `--quiet`) on a `write failure after first file` fixture under enforced file permissions, checking `exit status` `2`, `empty` `standard output`, `operational error diagnostic`, and partial write.    |
| Fail with a JSON error object naming already-written files when a write fails after the first file         | `e2e (AI)` | planned   | Planned independent AI execution of `okfq format --bundle <bundle> --format json` (without `--quiet`) on a `write failure after first file` fixture under enforced file permissions, checking `exit status` `2`, `empty` `standard output`, `JSON error object`, and partial write. |

For every planned `e2e (AI)` check, an executor independent of the implementer runs `okfq format` from the scenario's exact starting state with the scenario's exact arguments (as a user subject to file permissions for partial-write scenarios) and records the executed command, observed `exit status`, `standard output`, `standard error`, and before/after bundle state, the matched scenario, and the verdict.

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                              | Status   | Success basis                                                                                                                                                                                                                                              |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Check whether an OKF bundle needs formatting without changing files, then format a valid unformatted OKF bundle in place and confirm it stays clean using `okfq`. | achieved | Given only a prepared OKF bundle with unformatted frontmatter and tables and the goal (without command scripts or flag names), `alice` independently inspects formatting read-only, formats the bundle in place, and confirms no files remain unformatted. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** an unformatted copy of the six-concept bundle (flow-style `tags` sequences in six concepts and an unaligned GFM table in `reference/cli/flags.md`).
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq format --help` (exit `0`)
  3. `okfq format --check handbook` (exit `1`)
  4. `okfq format --check --format json handbook` (exit `1`)
  5. `okfq format handbook` (exit `0`)
  6. `okfq format --check handbook` (exit `0`)
- **Gave up:** no.
- **Observed result:** `format --check` exited `1` listing the six files without changing them; `format` rewrote exactly those six files (the table aligned, content otherwise identical to the reference formatting) and the final `format --check` exited `0` with `0 need formatting`. `validate` and `deadlinks` stayed clean afterwards.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 4.4, started 7.9, achieved 16.5 (action 6).
- **Friction observed:**
  - In `--check` mode the summary `5 formatted, 6 need formatting` uses "formatted" for "already formatted", which the executor first read as files having been changed.
  - The reason `frontmatter normalization` does not say what changes; the executor needed `--format json` and the file to see it meant flow-to-block sequences.
  - Deviation: the executor briefly wrote and removed a checksum file just outside the workspace; it did not touch the bundle.

## Judgement

Fifteen of the twenty scenarios are checked by `e2e (CI)` integration tests in `tests/format_cli.rs` that invoke the compiled `okfq` binary and verify `exit status`, `standard output`, `standard error`, and exact file bytes and tree fingerprints before and after each run. This includes the multi-step idempotency sequence (`write` -> `write` -> `check` across `alice` and `bob`) and repeated read-only `check` mode. On Unix where permission bits are enforced (including the Linux CI target), `unwritable_file_needing_formatting_exits_2_in_write_mode_and_1_in_check_mode` verifies the read-only file failure in `write` mode; environments without enforced permission bits skip that `#[cfg(unix)]` test.

Five scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/format_cli.rs` test currently executes their exact input combinations: `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors` passes a positional `<bundle>` instead of `--bundle <path>` (`existing directory`) for both JSON `write` and JSON `check` scenarios; `quiet_suppresses_stderr_summary_in_write_and_check_modes_while_preserving_findings_and_errors` passes a positional `<bundle>` against a dirty heading and invalid YAML instead of `--bundle <path>` with `needs GFM table alignment`; and `write_failure_after_first_file_exits_2_naming_already_written_files_in_text_and_json_modes` passes `--quiet` alongside `--bundle <path>` instead of `mode` `write` without `--quiet` for both partial-write failure scenarios. None of those existing tests are double-counted on the five descended rows.

Because `write` mode modifies bundle files in place—making all-or-nothing rejection of invalid YAML and partial-write reporting irreversible once released—every mutating scenario remains at e2e (`e2e (CI)` or planned `e2e (AI)`) rather than descending to `unit (CI)`. An independent AI executor can run the real `okfq format` binary and compare file contents before and after, making `e2e (AI)` the highest remaining reachable e2e method until follow-up `e2e (CI)` tests are added.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can safely check formatting read-only and apply in-place formatting without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/format.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
