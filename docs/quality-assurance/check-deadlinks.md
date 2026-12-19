---
type: Quality Assurance
title: check-deadlinks
description: Quality assurance for use-cases/check-deadlinks.md, mapping each scenario to the CLI integration tests and manual observations that check it.
tags:
  - okfq
  - quality-assurance
  - deadlinks
---

# check-deadlinks

## Target

Every scenario in [use-cases/check-deadlinks.md](../use-cases/check-deadlinks.md).

## Test Cases

The CLI integration tests in `tests/deadlinks_cli.rs` run `okfq deadlinks` and check `exit status`, `standard output`, and `standard error`.

| Scenario                                                                                               | CLI integration test and any manual observation                                                                                 |
| ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------- |
| Check a bundle with valid file-relative targets                                                        | `valid_file_relative_targets_exit_0_both_explicit_and_omitted`                                                                  |
| Check a bundle with valid root-relative targets                                                        | `valid_root_relative_targets_exit_0_both_explicit_and_omitted`                                                                  |
| Check a bundle with external URLs                                                                      | `external_urls_and_scope_descriptors_exit_0`                                                                                    |
| Check a bundle with an excluded dot-path containing a broken reference                                 | `excluded_dot_path_and_excluded_external_symlink_with_broken_references_exit_0`                                                 |
| Check a bundle with a broken Markdown link target                                                      | `broken_markdown_link_target_exits_1_both_explicit_and_omitted`                                                                 |
| Check a bundle with a broken OKF path field target                                                     | `broken_okf_path_field_targets_report_each_field_kind`                                                                          |
| Check a bundle with a case-mismatched target                                                           | `case_mismatched_target_exits_1_case_sensitively`                                                                               |
| Check a bundle with mixed valid, external, and broken targets                                          | `mixed_valid_external_and_broken_targets_reports_only_broken_targets`                                                           |
| Check a bundle using a positional `<bundle>`                                                           | `positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic`                                       |
| Check a bundle quietly with `--quiet`                                                                  | `quiet_suppresses_stderr_summary_preserves_findings_and_errors_and_rejects_invalid_flags` and manual observation with `--quiet` |
| Check a bundle and emit a JSON report with `--format json`                                             | `format_json_fixture_round_trips_counts_and_emits_structured_errors` and manual observation with `--format json`                |
| Check the current working directory when `--bundle` is omitted                                         | `valid_file_relative_targets_exit_0_both_explicit_and_omitted`                                                                  |
| Fail with an operational error when `--bundle path` is missing                                         | `missing_path_exits_2_naming_bundle_path_on_stderr`                                                                             |
| Fail with an operational error when `--bundle` is omitted in an unresolvable current working directory | `omitted_bundle_with_removed_current_working_directory_exits_2`                                                                 |
| Repeat dead-link checking against an unchanged bundle                                                  | `read_only_and_repeatable_execution_leaves_bundle_unchanged`                                                                    |

For both manual observations, create a bundle containing only `a.md` with the following contents.

```markdown
---
type: Concept
---

See [broken](missing.md).
```

- Run `okfq deadlinks --bundle <bundle> --quiet`. Expect exit status `1`, standard output `a.md:5: markdown link: missing.md` followed by a newline, and empty standard error.
- Run `okfq deadlinks --bundle <bundle> --format json`. Expect exit status `1`, a JSON report on standard output with one Markdown link finding for `missing.md` at `a.md` line 5, and the summary line on standard error.

## Judgement

A clean result means exit status `0`, empty standard output, and a summary line on standard error. For broken targets in default text mode, the tests check exit status `1`, dead-link findings on standard output, and a summary line on standard error. Both operational errors require exit status `2`, empty standard output, and an operational error diagnostic on standard error.

| Scenario                                                                                               | Why the method is sufficient                                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Check a bundle with valid file-relative targets                                                        | The explicit bundle contains Markdown links and OKF path fields that resolve from a nested file. Resolving them from the bundle root would produce findings.                               |
| Check a bundle with valid root-relative targets                                                        | A nested concept refers to files under the bundle root, including `/assets/diagram.png`. The clean result checks that leading slashes select the bundle root.                              |
| Check a bundle with external URLs                                                                      | External URLs have no corresponding files in the bundle. The clean result rules out reporting them as missing files.                                                                       |
| Check a bundle with an excluded dot-path containing a broken reference                                 | Only `.hidden/broken.md` contains broken references. The summary counts one visible concept and no dead links.                                                                             |
| Check a bundle with a broken Markdown link target                                                      | The expected finding identifies the missing Markdown target and its source line, so an unrelated finding cannot satisfy the check.                                                         |
| Check a bundle with a broken OKF path field target                                                     | The expected findings identify each broken OKF path field by kind and target, exposing any field the command skips.                                                                        |
| Check a bundle with a case-mismatched target                                                           | The fixture contains `Actors/Developer.md`. Findings for both a directory and a filename with different case show that each component matters.                                             |
| Check a bundle with mixed valid, external, and broken targets                                          | The exact findings list includes only the broken targets, checking both missed findings and false positives in one run.                                                                    |
| Check a bundle using a positional `<bundle>`                                                           | The test passes `docs` as the positional `<bundle>` and checks the clean result against the repository bundle’s concept count.                                                             |
| Check a bundle quietly with `--quiet`                                                                  | The test checks the exact finding and empty standard error with a positional path. The explicit run confirms that only the summary disappears with `--bundle` too.                         |
| Check a bundle and emit a JSON report with `--format json`                                             | The test parses the JSON report and checks the Markdown finding alongside a resource finding. The explicit run isolates the broken Markdown link and checks the summary for one dead link. |
| Check the current working directory when `--bundle` is omitted                                         | The test runs from the directory containing the valid file-relative targets without passing a path. The summary counts both concepts, ruling out an empty scan.                            |
| Fail with an operational error when `--bundle path` is missing                                         | The diagnostic names `--bundle path` and the missing path, identifying the failed lookup.                                                                                                  |
| Fail with an operational error when `--bundle` is omitted in an unresolvable current working directory | On Unix the test removes the working directory before execution. The diagnostic names the current working directory and `--bundle path`, identifying the failed default lookup.            |
| Repeat dead-link checking against an unchanged bundle                                                  | Both runs return the same clean result byte for byte. Matching tree fingerprints before and after the runs check that the bundle stays unchanged.                                          |
