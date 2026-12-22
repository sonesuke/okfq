---
type: Quality Assurance
title: Search Concepts in an OKF Bundle
description: Quality assurance for use-cases/search-concepts.md, pairing ranked specification checks with a recorded persona trial for Search Concepts in an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - search
---

# Search Concepts in an OKF Bundle

## Target

[use-cases/search-concepts.md](../use-cases/search-concepts.md): the `Search Concepts in an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, bundle state, and index cache state). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                                     | Method     | Status    | Check                                                                                                                                                                                                               |
| -------------------------------------------------------------------------------------------- | ---------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Build the search index automatically on first search when no index exists                    | `e2e (CI)` | automated | `first_search_builds_index_automatically_while_no_index_rejects_missing_index` (`tests/search_cli.rs`)                                                                                                              |
| Build the search index automatically while explaining query tokenization with `--explain`    | `e2e (CI)` | automated | `index_absent_rows_at_explicit_bundle_for_explain_json_quiet_and_no_index` (`tests/search_cli.rs`)                                                                                                                  |
| Build the search index automatically and confirm a repeat search reuses it without rewriting | `e2e (CI)` | automated | `first_search_builds_index_automatically_while_no_index_rejects_missing_index` (`tests/search_cli.rs`)                                                                                                              |
| Rebuild a stale index automatically and return updated results                               | `e2e (CI)` | automated | `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites` (`tests/search_cli.rs`)                                                                                          |
| Rebuild a stale index automatically with zero matching concepts                              | `e2e (CI)` | automated | `stale_index_rows_at_explicit_and_omitted_bundle` (`tests/search_cli.rs`)                                                                                                                                           |
| Rebuild a stale index quietly with `--quiet`                                                 | `e2e (CI)` | automated | `stale_index_rows_at_explicit_and_omitted_bundle` (`tests/search_cli.rs`)                                                                                                                                           |
| Search an up-to-date index with a Japanese query                                             | `e2e (CI)` | automated | `japanese_english_stemming_mixed_language_option_ordering_and_double_dash_queries` (`tests/search_cli.rs`)                                                                                                          |
| Explain Japanese query tokenization and per-token hit counts with `--explain`                | `e2e (CI)` | automated | `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere`, `japanese_compound_query_matches_all_tokens_highlights_full_term_and_rebuilds_legacy_signature` (`tests/search_cli.rs`) |
| Explain English query tokenization with zero matching concepts                               | `e2e (CI)` | automated | `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere` (`tests/search_cli.rs`)                                                                                                  |
| Suppress `--explain` output and summary with `--quiet`                                       | `e2e (CI)` | automated | `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels` (`tests/search_cli.rs`)                                                                                                                          |
| Search an up-to-date index with an English query ranked across title, heading, and body      | `e2e (CI)` | automated | `bm25_field_weight_ranking_title_above_headings_above_body_and_path_tie_breaking` (`tests/search_cli.rs`)                                                                                                           |
| Search an up-to-date index with a title-only match                                           | `e2e (CI)` | automated | `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels` (`tests/search_cli.rs`)                                                                                                                          |
| Limit search results with `--limit <n>`                                                      | `e2e (CI)` | automated | `default_limit_20_and_explicit_limit_truncation_with_deterministic_tie_breaking` (`tests/search_cli.rs`)                                                                                                            |
| Search an up-to-date index with zero matching concepts                                       | `e2e (CI)` | automated | `japanese_english_stemming_mixed_language_option_ordering_and_double_dash_queries` (`tests/search_cli.rs`)                                                                                                          |
| Build the index automatically and emit a JSON report with `--format json`                    | `e2e (CI)` | automated | `index_absent_rows_at_explicit_bundle_for_explain_json_quiet_and_no_index` (`tests/search_cli.rs`)                                                                                                                  |
| Search an up-to-date index and emit a JSON report with `--format json`                       | `e2e (CI)` | automated | `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels` (`tests/search_cli.rs`)                                                                                                                          |
| Explain query tokenization while emitting a JSON report with `--format json`                 | `e2e (CI)` | automated | `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels` (`tests/search_cli.rs`)                                                                                                                          |
| Search an up-to-date index using a positional `<bundle>`                                     | `e2e (CI)` | automated | `format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors` (`tests/search_cli.rs`)                                                                                                       |
| Search the current working directory with a mixed-language query when `--bundle` is omitted  | `e2e (CI)` | automated | `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels` (`tests/search_cli.rs`)                                                                                                                          |
| Search an up-to-date index strictly read-only with `--no-index`                              | `e2e (CI)` | automated | `first_search_builds_index_automatically_while_no_index_rejects_missing_index` (`tests/search_cli.rs`)                                                                                                              |
| Fail with an operational error when `--no-index` is passed with an absent index              | `e2e (CI)` | automated | `first_search_builds_index_automatically_while_no_index_rejects_missing_index` (`tests/search_cli.rs`)                                                                                                              |
| Fail with an operational error when `--no-index` is passed with a stale index                | `e2e (CI)` | automated | `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites` (`tests/search_cli.rs`)                                                                                          |
| Fail with an operational error when the index directory is inaccessible                      | `e2e (CI)` | automated | `unreadable_unwritable_and_corrupt_index_behavior_in_default_and_no_index_modes` (`tests/search_cli.rs`)                                                                                                            |
| Fail with an operational error on an invalid `--explain` argument                            | `e2e (CI)` | automated | `argument_and_query_errors_with_explicit_bundle_in_text_and_json` (`tests/search_cli.rs`)                                                                                                                           |
| Fail with an operational error when the query is missing                                     | `e2e (CI)` | automated | `invalid_limit_invalid_usage_missing_and_whitespace_queries_exit_2_without_panicking` (`tests/search_cli.rs`)                                                                                                       |
| Fail with an operational error on an invalid `--limit` argument                              | `e2e (CI)` | automated | `invalid_limit_invalid_usage_missing_and_whitespace_queries_exit_2_without_panicking` (`tests/search_cli.rs`)                                                                                                       |
| Fail with an operational error when `--bundle path` is missing                               | `e2e (CI)` | automated | `missing_and_non_directory_paths_exit_2_naming_bundle_path` (`tests/search_cli.rs`)                                                                                                                                 |

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                                           | Status   | Success basis                                                                                                                                                                                                                                                |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `alice` (`Developer`) | Search an OKF bundle in Japanese and English with `okfq`, read ranked results and snippets, and inspect why a query matched or returned zero hits without altering the bundle. | achieved | Given only a prepared bilingual OKF bundle, an isolated cache, and the goal (without command scripts or flag names), `alice` independently searches the bundle, identifies top-ranked concepts, diagnoses a zero-hit query, and leaves the bundle unchanged. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted bilingual six-concept bundle (one concept written in Japanese) with an isolated, empty cache.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help search` (exit `0`)
  3. `okfq search handbook 全文検索` (exit `0`)
  4. `okfq search handbook 'compiled artifacts'` (exit `0`)
  5. `okfq search --explain handbook kubernetes` (exit `0`)
  6. `okfq search --explain handbook 全文検索` (exit `0`)
  7. `okfq search --explain handbook 'compiled artifacts'` (exit `0`)
- **Gave up:** no.
- **Observed result:** `search handbook 全文検索` ranked `concepts/search-index.md` first, `search handbook "compiled artifacts"` ranked `concepts/cache.md` first, and `search --explain handbook kubernetes` showed the Japanese token `kubernetes` and English stem `kubernet` with zero hits each, which the executor used to conclude the term is absent. All matched the expected results; the bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 2.8, started 6.0, achieved 6.5 (action 5).
- **Friction observed:**
  - `--explain` showed the Japanese query 全文検索 tokenized as `全文|検|索`, so only `全文` matched and 検索, which the document contains, was not matched or highlighted. The top result was still correct, but a Japanese query can quietly reduce to one fragment.
  - The English analyzer emits the unsplit Japanese string as a token that never matches, which reads as noise in `--explain`.

## Judgement

All twenty-seven scenarios are checked by `e2e (CI)` integration tests in `tests/search_cli.rs` that execute the compiled `okfq` binary with an isolated cache and assert `exit status`, `standard output`, `standard error`, unchanged bundle state, and index file snapshots and modification times (distinguishing index reuse from a rewrite). The seventeen scenarios already automated by #251 (Align all 21 QA designs with ranked checks and unobservable requirements in my-semantics #437) keep their checks. The ten scenarios that #251 planned as `e2e (AI)` are closed by the tests #286 (Close the e2e (CI) coverage gaps of `search` (leaf 3/8 of #265)) adds: first-search `--explain` with an `English query` and first-search `--format json` with a `Japanese query` by `index_absent_rows_at_explicit_bundle_for_explain_json_quiet_and_no_index`; the zero-match stale rebuild and the `--quiet` stale rebuild by `stale_index_rows_at_explicit_and_omitted_bundle`; `--quiet --explain`, the `title-only match`, the up-to-date `--format json` runs with and without `--explain`, and the omitted-`--bundle` `mixed-language query` by `up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels`; and the invalid `--explain` argument with `--bundle <path>` by `argument_and_query_errors_with_explicit_bundle_in_text_and_json`. Each of these runs passes `--bundle <path>` (or omits `--bundle` from the bundle directory for the omitted scenario) and asserts the three values the scenario names, so no scenario descends to `e2e (AI)`, `e2e (human)` or `unit (CI)`. On Unix where permission bits are enforced (including the Linux CI target), `unreadable_unwritable_and_corrupt_index_behavior_in_default_and_no_index_modes` exercises permission-denied cache and index directories alongside cross-platform blocking-file checks.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can run bilingual full-text queries and diagnose tokenization and hit counts without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/search.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
