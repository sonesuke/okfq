---
type: Quality Assurance
title: Find Concepts in an OKF Bundle
description: Quality assurance for use-cases/find-concepts.md, pairing ranked specification checks with a recorded persona trial for Find Concepts in an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - find
---

# Find Concepts in an OKF Bundle

## Target

[use-cases/find-concepts.md](../use-cases/find-concepts.md): the `Find Concepts in an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and unchanged `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                | Method     | Status    | Check                                                                                                                                                                              |
| --------------------------------------------------------------------------------------- | ---------- | --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| List all concepts in a bundle with no filter flags                                      | `e2e (CI)` | automated | `unfiltered_lists_sorted_concepts_excluding_reserved_non_concepts_dot_paths_symlinks_and_malformed` (`tests/find_cli.rs`)                                                          |
| List concepts in a bundle with no concepts                                              | `e2e (CI)` | automated | `no_concepts_empty_and_non_concept_only_bundles_exit_0_with_empty_stdout` (`tests/find_cli.rs`)                                                                                    |
| Filter concepts by `--tag` with matching results                                        | `e2e (CI)` | automated | `tag_filter_applies_and_case_sensitivity_and_no_comma_splitting` (`tests/find_cli.rs`)                                                                                             |
| Filter concepts by `--tag` with zero matches                                            | `e2e (CI)` | automated | `tag_filter_applies_and_case_sensitivity_and_no_comma_splitting` (`tests/find_cli.rs`)                                                                                             |
| Filter concepts by `--match --regex`                                                    | `e2e (CI)` | automated | `match_and_regex_filters_search_title_description_and_body_independently` (`tests/find_cli.rs`)                                                                                    |
| Find unverified concepts when verification events are stale                             | `e2e (CI)` | automated | `trust_filter_covers_all_three_tiers_and_stale_verification_only` (`tests/find_cli.rs`)                                                                                            |
| Exclude stale-verification concepts from `--trust human-reviewed`                       | `e2e (CI)` | automated | `trust_filter_covers_all_three_tiers_and_stale_verification_only` (`tests/find_cli.rs`)                                                                                            |
| Find stale concepts with malformed `stale_after`                                        | `e2e (CI)` | automated | `stale_filter_covers_matching_fresh_only_and_malformed_stale_after_only` (`tests/find_cli.rs`)                                                                                     |
| Filter concepts with combined filters                                                   | `e2e (CI)` | automated | `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged` (`tests/find_cli.rs`)                                                                                |
| Filter concepts using a positional `<bundle>`                                           | `e2e (CI)` | automated | `absent_filter_values_and_combined_filters_at_existing_directory_bundle` (`tests/find_cli.rs`; also `positional_bundle_works_before_between_and_after_find_flags`)                 |
| List distinct concept types and counts in a bundle                                      | `e2e (CI)` | automated | `list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets` (`tests/find_cli.rs`)                                                                                  |
| List distinct concept types and counts among filtered concepts                          | `e2e (CI)` | automated | `list_types_with_filters_at_existing_directory_bundle` (`tests/find_cli.rs`)                                                                                                       |
| Report a stderr note when a `--type` value occurs on no concept                         | `e2e (CI)` | automated | `type_filter_applies_or_and_accepts_unknown_types` (`tests/find_cli.rs`)                                                                                                           |
| Report a stderr note when a `--status` value occurs on no concept                       | `e2e (CI)` | automated | `status_filter_defaults_absent_to_stable_and_retains_unknown_raw_values` (`tests/find_cli.rs`)                                                                                     |
| Match present types while noting an absent `--type` in a repeated `--type` query        | `e2e (CI)` | automated | `absent_filter_values_and_combined_filters_at_existing_directory_bundle` (`tests/find_cli.rs`)                                                                                     |
| Match statuses with OR semantics using repeated `--status`                              | `e2e (CI)` | automated | `status_filter_defaults_absent_to_stable_and_retains_unknown_raw_values` (`tests/find_cli.rs`)                                                                                     |
| Match present statuses while noting an absent `--status` in a repeated `--status` query | `e2e (CI)` | automated | `status_filter_defaults_absent_to_stable_and_retains_unknown_raw_values` (`tests/find_cli.rs`)                                                                                     |
| Suppress the stderr summary and absent-value notes with `--quiet`                       | `e2e (CI)` | automated | `quiet_at_existing_directory_without_filters_and_with_filters_keeps_results` (`tests/find_cli.rs`)                                                                                 |
| List matching concepts as a JSON report with `--format json`                            | `e2e (CI)` | automated | `json_report_at_existing_directory_for_unfiltered_empty_list_types_absent_and_quiet` (`tests/find_cli.rs`)                                                                         |
| Emit no stderr note when a present filter value is excluded by another filter           | `e2e (CI)` | automated | `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged` (`tests/find_cli.rs`; also `absent_filter_values_and_combined_filters_at_existing_directory_bundle`) |
| Find concepts in the current working directory when `--bundle` is omitted               | `e2e (CI)` | automated | `repository_docs_bundle_succeeds_for_unfiltered_and_filtered_explicit_and_omitted_invocations` (`tests/find_cli.rs`)                                                               |
| Fail with an operational error on an invalid `--trust` tier                             | `e2e (CI)` | automated | `invalid_filter_arguments_exit_2_from_cli_alone_for_explicit_and_omitted_bundle` (`tests/find_cli.rs`)                                                                             |
| Fail with an operational error when `--bundle path` is missing                          | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/find_cli.rs`)                                                                                                          |
| Fail with an operational error on an unreadable file                                    | `e2e (CI)` | automated | `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2` (`tests/find_cli.rs`)                                                                                                    |
| Repeat a filtered `find` query against an unchanged bundle                              | `e2e (CI)` | automated | `absent_filter_values_and_combined_filters_at_existing_directory_bundle` (`tests/find_cli.rs`)                                                                                     |

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                    | Status   | Success basis                                                                                                                                                                                                                                                        |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Discover what concept types exist in an OKF bundle and locate the matching concepts for a filtering question using `okfq` without modifying the bundle. | achieved | Given only a prepared OKF bundle with varied types, tags, statuses, and trust metadata and the goal (without command scripts or flag names), `alice` independently invokes `okfq`, identifies the concept types and matching paths, and leaves the bundle unchanged. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted, conformant six-concept bundle with types `Concept` (3), `Guide` (2) and `Reference` (1), tags, `stable`/`draft`/`deprecated` statuses and AI-generated and human-verified provenance.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help find` (exit `0`)
  3. `okfq find handbook --list-types` (exit `0`)
  4. `okfq find handbook` (exit `0`)
  5. `okfq find handbook --tag performance` (exit `0`)
  6. `okfq find handbook --tag performance --status deprecated` (exit `0`)
  7. `okfq find handbook --tag performance --status draft --status stable` (exit `2`)
  8. `okfq find handbook --tag performance --status draft` (exit `0`)
  9. `okfq find handbook --tag performance --status stable` (exit `0`)
  10. `okfq find handbook --type Guide --status draft` (exit `0`)
  11. `okfq find handbook --type guide --status draft` (exit `0`)
- **Gave up:** no.
- **Observed result:** The executor reported the types with counts `Concept 3`, `Guide 2`, `Reference 1`, `concepts/cache.md` for "tagged performance and not deprecated", and `guides/deploy.md` for "draft Guides", matching the expected answers; the bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 2.9, started 7.0, achieved 12.1 (action 10).
- **Friction observed:**
  - "Not deprecated" has no direct filter: `--status` is not repeatable and there is no negation, so `find handbook --tag performance --status draft --status stable` failed with `error: duplicate --status option` (exit `2`) and the executor ran one query per status.
  - With `--list-types`, the summary `okfq find: 3 results` counts type rows, which the executor first read as three concepts.

## Judgement

All twenty-five scenarios are checked by `e2e (CI)` integration tests in `tests/find_cli.rs` that execute the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle state together. These tests distinguish `sorted concept paths`, `sorted type counts`, and `empty` `standard output` from `operational error diagnostic` (`exit status` `2`), and verify `absent filter value note and summary line` on stale-verification `--trust human-reviewed`. On Unix where permission bits are enforced (including the Linux CI target), `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2` denies read access to an in-bundle `.md` file; environments without enforced permission bits skip that check.

The nine scenarios that previously descended to planned `e2e (AI)` rows are now run at the scenario's exact arguments by `e2e (CI)` tests, none of which is double-counted on another scenario: `absent_filter_values_and_combined_filters_at_existing_directory_bundle` runs `okfq find <bundle> --tag <tag>`, `okfq find --bundle <bundle> --type <present> --type <absent>`, `okfq find --bundle <bundle> --type <present> --tag <excluding>` and two successive `okfq find --bundle <bundle> --tag <tag>` runs (`alpha` then `beta`) on one `matching concepts` fixture whose fingerprint is taken before and after; `list_types_with_filters_at_existing_directory_bundle` runs `okfq find --bundle <bundle> --list-types --tag <tag>`; `quiet_at_existing_directory_without_filters_and_with_filters_keeps_results` runs `okfq find --bundle <bundle> --quiet --type <present> --type <absent>`; `json_report_at_existing_directory_for_unfiltered_empty_list_types_absent_and_quiet` runs `okfq find --bundle <bundle> --format json` with `filter arguments` `none`; and the absent `--type` and `--status` notes are run by `type_filter_applies_or_and_accepts_unknown_types` and `status_filter_defaults_absent_to_stable_and_retains_unknown_raw_values`. No scenario remains planned.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can independently discover available types, choose appropriate filters, and recover from absent filter values without being given the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/find.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
