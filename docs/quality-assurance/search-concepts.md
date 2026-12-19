---
type: Quality Assurance
title: Search Concepts in an OKF Bundle
description: Quality assurance for use-cases/search-concepts.md, covering index changes, ranked results, query explanations, JSON reports, and operational errors.
tags:
  - okfq
  - quality-assurance
  - search
---

# Search Concepts in an OKF Bundle

## Target

[use-cases/search-concepts.md](../use-cases/search-concepts.md) covers how a Developer searches concepts in an OKF bundle.

## Test Cases

The single Test Case targets **Search Concepts in an OKF Bundle** as a whole. It combines CLI integration tests in `tests/search_cli.rs` with manual observation of the starting states, steps, and expected ending states in the paired Use Case.

### CLI integration tests

- **Index build and reuse.** `first_search_builds_index_automatically_while_no_index_rejects_missing_index` checks the first search, compares index contents and modification times after a repeat search, and checks `--no-index` with an absent or up-to-date index.
- **Stale index.** `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites` checks that `--no-index` rejects a stale index without writing. It changes the bundle and checks updated results, a silent rebuild with `--quiet`, and zero results after removing the matching concept.
- **Query and bundle selection.** `japanese_english_stemming_mixed_language_option_ordering_and_double_dash_queries` checks Japanese and English queries, zero matching concepts, and agreement between explicit, positional, and omitted bundle paths for a mixed-language query.
- **Ranked results.** `bm25_field_weight_ranking_title_above_headings_above_body_and_path_tie_breaking` checks title, heading, and body order. `snippets_enforce_120_uax11_columns_elisions_and_title_only_description_title_fallbacks` checks title-only matches. `default_limit_20_and_explicit_limit_truncation_with_deterministic_tie_breaking` checks which results survive `--limit <n>`.
- **Text and JSON reports.** `text_markers_bracket_escaping_zero_width_120_col_truncation_and_json_matches_offsets` checks snippet markers and JSON match offsets. `format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors` checks the index state in the JSON report on first and repeat searches.
- **Query tokenization.** `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere` checks tokens and per-token hit counts, including zero hits. It compares standard output with and without `--explain`, checks that the explanation precedes the summary on standard error, and checks suppression with `--quiet` and rejection of invalid `--explain` usage.
- **Operational errors.** `unreadable_unwritable_and_corrupt_index_behavior_in_default_and_no_index_modes` exercises an inaccessible index. `invalid_limit_invalid_usage_missing_and_whitespace_queries_exit_2_without_panicking` checks a missing query and invalid `--limit`. `missing_and_non_directory_paths_exit_2_naming_bundle_path` checks a missing bundle path.

### Manual observation

For each scenario, prepare the stated bundle content in a temporary directory with an isolated index cache. Leave the cache empty for an absent index, build the index for an up-to-date index, or edit a matching concept after indexing for a stale index. For an inaccessible index, deny the invoking user access to the index directory.

Run the steps with the stated query language, bundle path, and options. Compare the exit status, standard output, and standard error separately with the expected ending state. Compare index files and modification times before and after steps that require reuse or read-only access. After a build or rebuild, repeat the query with `--no-index` to confirm that the index is up to date.

Keep the exact combinations even where a CLI integration test varies one input. For example, use an English query for the first search with `--explain`, a Japanese query for the JSON reports, and an explicit bundle path for the rebuild with zero matching concepts.

## Judgement

For **Search Concepts in an OKF Bundle**, the CLI integration tests observe the Developer's interface and the files that persist between invocations. Comparing files and modification times distinguishes reuse from a rewrite that returns identical ranked results. Checking both output streams separately detects explanations that would corrupt a JSON report or survive `--quiet`. Manual observation completes the Test Case by checking each exact combination against its expected ending state, including combinations for which the automated checks use another query language or bundle path.
