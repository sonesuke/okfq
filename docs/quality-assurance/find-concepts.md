---
type: Quality Assurance
title: Find Concepts in an OKF Bundle
description: Quality assurance for use-cases/find-concepts.md covering how a Developer lists and filters concepts, reads results and diagnostics, and repeats a query.
tags:
  - okfq
  - quality-assurance
  - find
---

# Find Concepts in an OKF Bundle

## Target

[use-cases/find-concepts.md](../use-cases/find-concepts.md) defines the use case Find Concepts in an OKF Bundle.

## Test Cases

**Find Concepts in an OKF Bundle** is one Test Case. Use CLI integration tests in `tests/find_cli.rs` and manual observation to check the whole use case. For each scenario, compare `exit status`, `standard output`, and `standard error` with the expected ending state and check that the bundle remains unchanged.

The following scenarios identify where to check each step. For manual observation, run `okfq find` from the stated starting state with the scenario's exact arguments. Capture the two streams separately.

- **List all concepts in a bundle with no filter flags** — CLI integration test `unfiltered_lists_sorted_concepts_excluding_reserved_non_concepts_dot_paths_symlinks_and_malformed`.
- **List concepts in a bundle with no concepts** — CLI integration test `no_concepts_empty_and_non_concept_only_bundles_exit_0_with_empty_stdout`.
- **Filter concepts by `--tag` with matching results** — CLI integration test `tag_filter_applies_and_case_sensitivity_and_no_comma_splitting`.
- **Filter concepts by `--tag` with zero matches** — CLI integration test `unfiltered_lists_sorted_concepts_excluding_reserved_non_concepts_dot_paths_symlinks_and_malformed`.
- **Filter concepts by `--match --regex`** — CLI integration test `match_and_regex_filters_search_title_description_and_body_independently`.
- **Find unverified concepts when verification events are stale** — CLI integration test `trust_filter_covers_all_three_tiers_and_stale_verification_only`.
- **Exclude stale-verification concepts from `--trust human-reviewed`** — CLI integration test `trust_filter_covers_all_three_tiers_and_stale_verification_only`.
- **Find stale concepts with malformed `stale_after`** — CLI integration test `stale_filter_covers_matching_fresh_only_and_malformed_stale_after_only`.
- **Filter concepts with combined filters** — CLI integration test `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged`.
- **Filter concepts using a positional `<bundle>`** — Manual observation. Pass the bundle positionally with only `--tag` and compare the sorted concept paths with the explicit `--bundle` query.
- **List distinct concept types and counts in a bundle** — CLI integration test `list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets`.
- **List distinct concept types and counts among filtered concepts** — Manual observation. Use explicit `--bundle` with `--list-types` and a tag that excludes some concepts. Count the matching concepts of each type independently and compare the sorted type counts.
- **Report a stderr note when a `--type` value occurs on no concept** — Manual observation. Use explicit `--bundle` with an absent type. Check that the note names the absent type before the summary line.
- **Report a stderr note when a `--status` value occurs on no concept** — Manual observation. Use explicit `--bundle` with an absent status. Check that the note names the absent status before the summary line.
- **Match present types while noting an absent `--type` in a repeated `--type` query** — Manual observation. Use explicit `--bundle` with one present and one absent type. Check that only the present type contributes paths and only the absent type produces a note.
- **Suppress the stderr summary and absent-value notes with `--quiet`** — Manual observation. Repeat the explicit mixed-type query with `--quiet`. Check for identical paths and empty standard error.
- **List matching concepts as a JSON report with `--format json`** — Manual observation. Run an unfiltered query with `--format json` and explicit `--bundle`. Parse the JSON report and compare its paths and summary line with the unfiltered text query.
- **Emit no stderr note when a present filter value is excluded by another filter** — Manual observation. Use explicit `--bundle` with a present type and a tag that excludes every concept of that type. Check for a summary line alone on standard error.
- **Find concepts in the current working directory when `--bundle` is omitted** — CLI integration test `repository_docs_bundle_succeeds_for_unfiltered_and_filtered_explicit_and_omitted_invocations`.
- **Fail with an operational error on an invalid `--trust` tier** — CLI integration test `invalid_filter_arguments_exit_2_from_cli_alone_for_explicit_and_omitted_bundle`.
- **Fail with an operational error when `--bundle path` is missing** — CLI integration test `missing_path_exits_2_naming_bundle_path_on_stderr`.
- **Fail with an operational error on an unreadable file** — CLI integration test `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2`.
- **Repeat a filtered `find` query against an unchanged bundle** — Manual observation. Have `alice` and `bob` run the same `--tag` query against the unchanged bundle. Compare both streams byte for byte and check both exit statuses.

## Judgement

**Find Concepts in an OKF Bundle** can be checked at the CLI because the Developer observes the result through the exit status and the two streams. The CLI integration tests run the binary against known bundles, so they can distinguish sorted concept paths from empty results, a successful query with no matches from an operational error, and a summary line from an absent filter value note and summary line.

Manual observation preserves the exact argument combinations where related CLI integration tests use different inputs. In particular, `positional_bundle_works_before_between_and_after_find_flags` combines `--type` and `--tag`, and `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors` filters the paths by type. Comparing the same query across bundle forms, formats, or Developers isolates the change under observation. Checking the bundle before and after each run also detects changes that would leave the output unchanged.
