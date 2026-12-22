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

| Scenario                                                                         | Method     | Status    | Check                                                                                                                                                                                                                                                                                |
| -------------------------------------------------------------------------------- | ---------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| List all concepts in a bundle with no filter flags                               | `e2e (CI)` | automated | `unfiltered_lists_sorted_concepts_excluding_reserved_non_concepts_dot_paths_symlinks_and_malformed` (`tests/find_cli.rs`)                                                                                                                                                            |
| List concepts in a bundle with no concepts                                       | `e2e (CI)` | automated | `no_concepts_empty_and_non_concept_only_bundles_exit_0_with_empty_stdout` (`tests/find_cli.rs`)                                                                                                                                                                                      |
| Filter concepts by `--tag` with matching results                                 | `e2e (CI)` | automated | `tag_filter_applies_and_case_sensitivity_and_no_comma_splitting` (`tests/find_cli.rs`)                                                                                                                                                                                               |
| Filter concepts by `--tag` with zero matches                                     | `e2e (CI)` | automated | `tag_filter_applies_and_case_sensitivity_and_no_comma_splitting` (`tests/find_cli.rs`)                                                                                                                                                                                               |
| Filter concepts by `--match --regex`                                             | `e2e (CI)` | automated | `match_and_regex_filters_search_title_description_and_body_independently` (`tests/find_cli.rs`)                                                                                                                                                                                      |
| Find unverified concepts when verification events are stale                      | `e2e (CI)` | automated | `trust_filter_covers_all_three_tiers_and_stale_verification_only` (`tests/find_cli.rs`)                                                                                                                                                                                              |
| Exclude stale-verification concepts from `--trust human-reviewed`                | `e2e (CI)` | automated | `trust_filter_covers_all_three_tiers_and_stale_verification_only` (`tests/find_cli.rs`)                                                                                                                                                                                              |
| Find stale concepts with malformed `stale_after`                                 | `e2e (CI)` | automated | `stale_filter_covers_matching_fresh_only_and_malformed_stale_after_only` (`tests/find_cli.rs`)                                                                                                                                                                                       |
| Filter concepts with combined filters                                            | `e2e (CI)` | automated | `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged` (`tests/find_cli.rs`)                                                                                                                                                                                  |
| Filter concepts using a positional `<bundle>`                                    | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find <bundle> --tag <tag>` on a `matching concepts` fixture, checking `exit status` `0`, `sorted concept paths`, `summary line`, and unchanged bundle.                                                                                     |
| List distinct concept types and counts in a bundle                               | `e2e (CI)` | automated | `list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets` (`tests/find_cli.rs`)                                                                                                                                                                                    |
| List distinct concept types and counts among filtered concepts                   | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --list-types --tag <tag>` on a `matching concepts` fixture, checking `exit status` `0`, `sorted type counts`, `summary line`, and unchanged bundle.                                                                 |
| Report a stderr note when a `--type` value occurs on no concept                  | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --type <absent>` on a `no matching concepts` fixture, checking `exit status` `0`, `empty` `standard output`, `absent filter value note and summary line`, and unchanged bundle.                                     |
| Report a stderr note when a `--status` value occurs on no concept                | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --status <absent>` on a `no matching concepts` fixture, checking `exit status` `0`, `empty` `standard output`, `absent filter value note and summary line`, and unchanged bundle.                                   |
| Match present types while noting an absent `--type` in a repeated `--type` query | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --type <present> --type <absent>` on a `matching concepts with absent filter value` fixture, checking `exit status` `0`, `sorted concept paths`, `absent filter value note and summary line`, and unchanged bundle. |
| Suppress the stderr summary and absent-value notes with `--quiet`                | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --quiet --type <present> --type <absent>` on a `matching concepts with absent filter value` fixture, checking `exit status` `0`, `sorted concept paths`, `empty` `standard error`, and unchanged bundle.            |
| List matching concepts as a JSON report with `--format json`                     | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --format json` with `filter arguments` `none` on a `matching concepts` fixture, checking `exit status` `0`, `JSON report`, `summary line`, and unchanged bundle.                                                    |
| Emit no stderr note when a present filter value is excluded by another filter    | `e2e (AI)` | planned   | Planned independent AI execution of `okfq find --bundle <bundle> --type <present> --tag <excluding>` on a `no matching concepts` fixture, checking `exit status` `0`, `empty` `standard output`, `summary line` alone on `standard error`, and unchanged `bundle content`.           |
| Find concepts in the current working directory when `--bundle` is omitted        | `e2e (CI)` | automated | `repository_docs_bundle_succeeds_for_unfiltered_and_filtered_explicit_and_omitted_invocations` (`tests/find_cli.rs`)                                                                                                                                                                 |
| Fail with an operational error on an invalid `--trust` tier                      | `e2e (CI)` | automated | `invalid_filter_arguments_exit_2_from_cli_alone_for_explicit_and_omitted_bundle` (`tests/find_cli.rs`)                                                                                                                                                                               |
| Fail with an operational error when `--bundle path` is missing                   | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/find_cli.rs`)                                                                                                                                                                                                            |
| Fail with an operational error on an unreadable file                             | `e2e (CI)` | automated | `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2` (`tests/find_cli.rs`)                                                                                                                                                                                                      |
| Repeat a filtered `find` query against an unchanged bundle                       | `e2e (AI)` | planned   | Planned independent AI execution of two successive `okfq find --bundle <bundle> --tag <tag>` runs (`alice` then `bob`) on a `matching concepts` fixture, comparing `exit status` `0`, `sorted concept paths`, `summary line`, and unchanged bundle.                                  |

For every planned `e2e (AI)` check, an executor independent of the implementer runs `okfq find` from the scenario's exact starting state with the scenario's exact arguments and records the executed command, observed `exit status`, `standard output`, `standard error`, and bundle fingerprint, the matched scenario, and the verdict.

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

Fourteen of the twenty-three scenarios are checked by `e2e (CI)` integration tests in `tests/find_cli.rs` that execute the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle state together. These tests distinguish `sorted concept paths`, `sorted type counts`, and `empty` `standard output` from `operational error diagnostic` (`exit status` `2`), and verify `absent filter value note and summary line` on stale-verification `--trust human-reviewed`. On Unix where permission bits are enforced (including the Linux CI target), `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2` denies read access to an in-bundle `.md` file; environments without enforced permission bits skip that check.

Nine scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/find_cli.rs` test currently executes their exact input combinations: `positional_bundle_works_before_between_and_after_find_flags` combines `--type` and `--tag` instead of `--tag` alone; `list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets`, `absent_filter_value_notes_for_type_status_trust_repeated_type_and_absence_when_present`, and `quiet_suppresses_summary_and_absent_filter_notes_while_preserving_results_and_errors` pass a positional `<bundle>` (`docs`) instead of `--bundle <path>` (`existing directory`) for the filtered `--list-types`, absent-value note, excluded-present-value, and `--quiet` scenarios; `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors` passes positional `<bundle>` with `--type Behavior` instead of `--bundle <path>` with `filter arguments` `none`; and `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged` repeats combined filters instead of `--tag` alone. None of those existing tests are double-counted on the nine descended rows. Because `okfq find` is a non-interactive CLI command, an independent AI executor can observe all streams, exit status, and bundle fingerprints directly, making `e2e (AI)` the highest remaining reachable e2e method above `e2e (human)` and `unit (CI)` until follow-up `e2e (CI)` tests are added.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can independently discover available types, choose appropriate filters, and recover from absent filter values without being given the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/find.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
