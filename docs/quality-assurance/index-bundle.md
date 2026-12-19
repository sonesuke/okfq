---
type: Quality Assurance
title: index-bundle
description: Quality assurance for use-cases/index-bundle.md, mapping each scenario for building, listing and pruning indexes to CLI integration tests and manual observations.
tags:
  - okfq
  - quality-assurance
  - index-bundle
---

# index-bundle

## Target

Every scenario in [use-cases/index-bundle.md](../use-cases/index-bundle.md).

## Test Cases

Each CLI integration test in `tests/index_cli.rs` runs `okfq index` with an isolated cache. For manual observation, start from the scenario’s starting state, run its steps and compare the exit status, both output streams and the cache with the expected ending state. The Judgement identifies the specific checks to make.

| Scenario                                                                              | Method                                                                                                                                             |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Build an initial search index for a mixed-language bundle                             | CLI integration test `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows`                                                |
| Skip rewriting an already up-to-date index                                            | CLI integration test `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows`                                                |
| Build an index and confirm a subsequent run reports already up to date                | CLI integration test `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows`                                                |
| Rebuild a stale search index                                                          | CLI integration test `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows`                                                |
| Force-rebuild an up-to-date index with `--force`                                      | CLI integration test `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows`                                                |
| Build an index quietly with `--quiet`                                                 | CLI integration test `quiet_suppresses_stderr_summary_while_preserving_stdout_and_errors` and manual observation                                   |
| Build an index and emit a JSON report with `--format json`                            | CLI integration test `format_json_fixture_covers_build_noop_force_quiet_and_structured_errors` and manual observation                              |
| Build an index for an empty bundle                                                    | CLI integration test `empty_and_concept_free_bundles_build_0_concepts_skip_noop_and_force_rebuild`                                                 |
| Build an index while excluding dot-paths and `.schema/`                               | CLI integration test `excluded_targets_dot_paths_schema_external_symlinks_and_malformed_frontmatter_are_skipped`                                   |
| Build an initial search index using a positional `<bundle>`                           | CLI integration test `positional_bundle_builds_skips_and_force_rebuilds_and_rejects_conflict`                                                      |
| Build an index for the current working directory when `--bundle` is omitted           | CLI integration test `omitted_bundle_matches_explicit_bundle_and_shares_exact_same_index_directory`                                                |
| Fail with an operational error when the index directory is inaccessible               | CLI integration test `inaccessible_cache_or_index_directory_exits_2_with_and_without_force`                                                        |
| Preserve an existing index when an unreadable bundle file causes an operational error | CLI integration test `unreadable_bundle_or_file_exits_2_and_preserves_absent_and_up_to_date_index_state`                                           |
| Fail with an operational error on invalid usage                                       | CLI integration test `invalid_usage_exits_2_for_explicit_and_omitted_bundle_without_panicking`                                                     |
| Fail with an operational error when `--bundle path` is missing                        | CLI integration test `missing_and_non_directory_paths_exit_2_with_and_without_force`                                                               |
| List cached per-bundle indexes when the cache is empty                                | CLI integration test `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries`                                |
| List cached per-bundle indexes sorted by canonical bundle path                        | CLI integration test `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries`                                |
| List cached per-bundle indexes in JSON including a corrupt or legacy index            | CLI integration test `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries` and manual observation         |
| Prune cached indexes of missing bundles while keeping existing bundles untouched      | CLI integration test `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks`                        |
| Prune cached indexes quietly in JSON mode                                             | CLI integration test `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks` and manual observation |
| Reject `--list` combined with `--bundle` as invalid usage                             | CLI integration test `index_list_and_prune_reject_invalid_flag_combinations_and_internal_symlinks`                                                 |

## Judgement

Successful runs must exit with `0`. Operational errors must exit with `2`, leave standard output empty and write a diagnostic to standard error.

| Scenario                                                                              | Judgement                                                                                                                                                                                             |
| ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Build an initial search index for a mixed-language bundle                             | The first run on three mixed-language concepts checks the count, the index directory and the built summary. The next run finds that index up to date.                                                 |
| Skip rewriting an already up-to-date index                                            | The up-to-date summary and identical index fingerprints before and after the run show that the command skipped rewriting the index.                                                                   |
| Build an index and confirm a subsequent run reports already up to date                | Two separate processes share a bundle and cache. The first reports a build and the second reports already up to date, reproducing the steps of `alice` and `bob`.                                     |
| Rebuild a stale search index                                                          | Editing a concept triggers a rebuild without `--force`. The next run reports already up to date, confirming that the rebuild incorporated the edit.                                                   |
| Force-rebuild an up-to-date index with `--force`                                      | The same unchanged bundle produces the rebuilt summary with `--force` after the default run reported already up to date.                                                                              |
| Build an index quietly with `--quiet`                                                 | The positional invocation checks the three-concept summary and empty standard error. Repeat with `--bundle` to check the same output for the explicit path.                                           |
| Build an index and emit a JSON report with `--format json`                            | The test parses the report for two English concepts and checks the built summary. Repeat with `--bundle` on mixed-language concepts to verify the reported count and index directory for that bundle. |
| Build an index for an empty bundle                                                    | The build reports zero concepts and a second run finds the index up to date, distinguishing an empty index from an absent one.                                                                        |
| Build an index while excluding dot-paths and `.schema/`                               | The indexed count and searches for tokens unique to excluded files show that dot-paths and `.schema/` contribute no hits.                                                                             |
| Build an initial search index using a positional `<bundle>`                           | The positional argument selects the expected index directory on the first build. A second run finds the same index up to date.                                                                        |
| Build an index for the current working directory when `--bundle` is omitted           | Running from the bundle directory builds the expected index. An explicit `--bundle` run then reuses it without changing its fingerprint.                                                              |
| Fail with an operational error when the index directory is inaccessible               | A regular file blocks the index directory. The diagnostic names the blocked path and reports that it is not a directory.                                                                              |
| Preserve an existing index when an unreadable bundle file causes an operational error | On a system that enforces file permissions, the test denies read access after a successful build and compares index fingerprints across the error.                                                    |
| Fail with an operational error on invalid usage                                       | Invalid arguments with an explicit bundle exercise argument rejection and the diagnostic for the offending option.                                                                                    |
| Fail with an operational error when `--bundle path` is missing                        | The missing path appears in the diagnostic, distinguishing a failed bundle lookup from invalid usage.                                                                                                 |
| List cached per-bundle indexes when the cache is empty                                | The command returns empty standard output and a zero-index summary without creating a cache directory.                                                                                                |
| List cached per-bundle indexes sorted by canonical bundle path                        | The test compares the two entries with the canonical paths in sorted order and checks the two-index summary.                                                                                          |
| List cached per-bundle indexes in JSON including a corrupt or legacy index            | The parsed list retains the corrupt and legacy keys with null values for unknown fields. Check the same JSON invocation for a four-index summary on standard error.                                   |
| Prune cached indexes of missing bundles while keeping existing bundles untouched      | The text report and directory checks identify the removed index. Fingerprints show that the retained bundle and its index are unchanged.                                                              |
| Prune cached indexes quietly in JSON mode                                             | The test checks empty standard error and the pruned and kept arrays. Verify that the removed bundle’s index directory is gone after the JSON run.                                                     |
| Reject `--list` combined with `--bundle` as invalid usage                             | The diagnostic names both conflicting options, identifying the exact combination that caused rejection.                                                                                               |
