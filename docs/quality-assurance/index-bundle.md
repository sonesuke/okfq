---
type: Quality Assurance
title: Index an OKF Bundle
description: Quality assurance for use-cases/index-bundle.md, pairing ranked specification checks with a recorded persona trial for Index an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - index-bundle
---

# Index an OKF Bundle

## Target

[use-cases/index-bundle.md](../use-cases/index-bundle.md): the `Index an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, bundle state, and index cache state). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                              | Method     | Status    | Check                                                                                                                                                                                                                                                         |
| ------------------------------------------------------------------------------------- | ---------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Build an initial search index for a mixed-language bundle                             | `e2e (CI)` | automated | `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows` (`tests/index_cli.rs`)                                                                                                                                                         |
| Skip rewriting an already up-to-date index                                            | `e2e (CI)` | automated | `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows` (`tests/index_cli.rs`)                                                                                                                                                         |
| Build an index and confirm a subsequent run reports already up to date                | `e2e (CI)` | automated | `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows` (`tests/index_cli.rs`)                                                                                                                                                         |
| Rebuild a stale search index                                                          | `e2e (CI)` | automated | `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows` (`tests/index_cli.rs`)                                                                                                                                                         |
| Force-rebuild an up-to-date index with `--force`                                      | `e2e (CI)` | automated | `japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows` (`tests/index_cli.rs`)                                                                                                                                                         |
| Build an index quietly with `--quiet`                                                 | `e2e (AI)` | planned   | Planned independent AI execution of `okfq index --bundle <bundle> --quiet` on a `mixed-language concepts (index absent)` fixture with isolated cache, checking `exit status` `0`, `index built summary`, `empty` `standard error`, and up-to-date index.      |
| Build an index and emit a JSON report with `--format json`                            | `e2e (AI)` | planned   | Planned independent AI execution of `okfq index --bundle <bundle> --format json` on a `mixed-language concepts (index absent)` fixture with isolated cache, checking `exit status` `0`, `JSON report`, `summary line`, and up-to-date index.                  |
| Build an index for an empty bundle                                                    | `e2e (CI)` | automated | `empty_and_concept_free_bundles_build_0_concepts_skip_noop_and_force_rebuild` (`tests/index_cli.rs`)                                                                                                                                                          |
| Build an index while excluding dot-paths and `.schema/`                               | `e2e (CI)` | automated | `excluded_targets_dot_paths_schema_external_symlinks_and_malformed_frontmatter_are_skipped` (`tests/index_cli.rs`)                                                                                                                                            |
| Build an initial search index using a positional `<bundle>`                           | `e2e (CI)` | automated | `positional_bundle_builds_skips_and_force_rebuilds_and_rejects_conflict` (`tests/index_cli.rs`)                                                                                                                                                               |
| Build an index for the current working directory when `--bundle` is omitted           | `e2e (CI)` | automated | `omitted_bundle_matches_explicit_bundle_and_shares_exact_same_index_directory` (`tests/index_cli.rs`)                                                                                                                                                         |
| Fail with an operational error when the index directory is inaccessible               | `e2e (CI)` | automated | `inaccessible_cache_or_index_directory_exits_2_with_and_without_force` (`tests/index_cli.rs`)                                                                                                                                                                 |
| Preserve an existing index when an unreadable bundle file causes an operational error | `e2e (CI)` | automated | `unreadable_bundle_or_file_exits_2_and_preserves_absent_and_up_to_date_index_state` (`tests/index_cli.rs`)                                                                                                                                                    |
| Fail with an operational error on invalid usage                                       | `e2e (CI)` | automated | `invalid_usage_exits_2_for_explicit_and_omitted_bundle_without_panicking` (`tests/index_cli.rs`)                                                                                                                                                              |
| Fail with an operational error when `--bundle path` is missing                        | `e2e (CI)` | automated | `missing_and_non_directory_paths_exit_2_with_and_without_force` (`tests/index_cli.rs`)                                                                                                                                                                        |
| List cached per-bundle indexes when the cache is empty                                | `e2e (CI)` | automated | `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries` (`tests/index_cli.rs`)                                                                                                                                         |
| List cached per-bundle indexes sorted by canonical bundle path                        | `e2e (CI)` | automated | `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries` (`tests/index_cli.rs`)                                                                                                                                         |
| List cached per-bundle indexes in JSON including a corrupt or legacy index            | `e2e (AI)` | planned   | Planned independent AI execution of `okfq index --list --format json` against `cached indexes (with corrupt or legacy index)`, checking `exit status` `0`, `JSON index list`, and `summary line` on `standard error`.                                         |
| Prune cached indexes of missing bundles while keeping existing bundles untouched      | `e2e (CI)` | automated | `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks` (`tests/index_cli.rs`)                                                                                                                                 |
| Prune cached indexes quietly in JSON mode                                             | `e2e (AI)` | planned   | Planned independent AI execution of `okfq index --prune --quiet --format json` against `cached indexes (stale and present bundles)`, checking `exit status` `0`, `JSON prune report`, `empty` `standard error`, removed stale cache dir, and intact kept dir. |
| Reject `--list` combined with `--bundle` as invalid usage                             | `e2e (CI)` | automated | `index_list_and_prune_reject_invalid_flag_combinations_and_internal_symlinks` (`tests/index_cli.rs`)                                                                                                                                                          |
| Remove the cached index of a named bundle while leaving the bundle untouched          | `e2e (CI)` | automated | `index_remove_deletes_named_bundle_index_leaves_bundle_and_siblings_untouched_and_handles_absent_json_and_quiet` (`tests/index_cli.rs`)                                                                                                                       |
| Remove the cached index of a named bundle when no cached index exists                 | `e2e (CI)` | automated | `index_remove_deletes_named_bundle_index_leaves_bundle_and_siblings_untouched_and_handles_absent_json_and_quiet` (`tests/index_cli.rs`)                                                                                                                       |
| Remove the cached index of a named bundle quietly in JSON mode                        | `e2e (CI)` | automated | `index_remove_deletes_named_bundle_index_leaves_bundle_and_siblings_untouched_and_handles_absent_json_and_quiet` (`tests/index_cli.rs`)                                                                                                                       |
| Reject `--remove` combined with `--prune` as invalid usage                            | `e2e (CI)` | automated | `index_remove_rejects_invalid_paths_flag_combinations_and_inaccessible_cache` (`tests/index_cli.rs`)                                                                                                                                                          |

For every planned `e2e (AI)` check, an executor independent of the implementer runs `okfq index` with an isolated cache directory from the scenario's exact starting state and records the executed command, observed `exit status`, `standard output`, `standard error`, and cache/bundle state, the matched scenario, and the verdict.

### Persona trial

This trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                  | Status   | Success basis                                                                                                                                                                                                                                                             |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Build, refresh, inspect, and clean up cached per-bundle full-text search indexes for OKF bundles using `okfq` without modifying any bundle directory. | achieved | Given only a prepared OKF bundle, a second deleted bundle whose cached index remains stale in an isolated cache, and the goal (without command scripts or flag names), `alice` independently indexes, lists, and prunes the cache while keeping the active bundle intact. |

#### Trial record: v0.1.1, 2026-12-22

- **Executor:** an AI agent role-playing `alice` (`Developer`), independent of the implementer, given only the persona, the goal and the starting state, never the scenario steps, command scripts or flag names. It stands in for a human `Developer`, so its clock readings are not human costs and support no cost or reversal claim.
- **Implementation:** the `v0.1.1` `aarch64-darwin` release binary.
- **Starting state:** a formatted six-concept bundle `./handbook` with no index, and an isolated cache (`HOME` set to the trial directory) holding a stale index for `./old-handbook`, a bundle moved away after indexing.
- **Actions chosen, in order** (recorded by a logging wrapper around `okfq`; arguments in POSIX shell quoting, so each quoted string is one argument):
  1. `okfq --help` (exit `0`)
  2. `okfq help index` (exit `0`)
  3. `okfq index --list` (exit `0`)
  4. `okfq index handbook` (exit `0`)
  5. `okfq index --list` (exit `0`)
  6. `okfq index --prune` (exit `0`)
  7. `okfq index --list` (exit `0`)
  8. `okfq index handbook` (exit `0`)
  9. `okfq search --help` (exit `0`)
- **Gave up:** no.
- **Observed result:** `index --list` showed only the stale `old-handbook` index; `index handbook` built a new one; `index --prune` reported `1 pruned, 1 kept`; the final `index --list` showed only `handbook`. The cache contents confirmed the stale key removed and the new key present, and the bundle hashes were unchanged.
- **Verdict:** achieved, judged from the observed state against the success basis above.
- **Clock (seconds from the first `okfq` call):** learned 2.2, started 5.1, achieved 9.0 (action 7).
- **Friction observed:**
  - `--prune` removes only indexes whose bundle path no longer exists; there is no way to drop the index of a named, still-existing bundle.
  - The `index` help summary is one long paragraph and uses `bundle-key` without explaining it.

## Judgement

Twenty-one of the twenty-five scenarios are checked by `e2e (CI)` integration tests in `tests/index_cli.rs` that run the compiled `okfq` binary against an isolated cache and assert `exit status`, `standard output`, `standard error`, unchanged bundle fingerprints, and expected cache directory transitions. Two-process execution verifies `alice` building an index followed by `bob` observing `already up to date summary` without rewriting the cache. On Unix where permission bits are enforced (including the Linux CI target), `unreadable_bundle_or_file_exits_2_and_preserves_absent_and_up_to_date_index_state` also exercises Unix permission-denied files in addition to cross-platform non-UTF-8 unreadable `.md` files.

Four scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/index_cli.rs` test currently checks their exact inputs and ending-state assertions: `quiet_suppresses_stderr_summary_while_preserving_stdout_and_errors` passes a positional `<bundle>` instead of `--bundle <path>` (`existing directory`); `format_json_fixture_covers_build_noop_force_quiet_and_structured_errors` passes a positional `<bundle>` against English-only concepts instead of `--bundle <path>` against `mixed-language concepts (index absent)`; `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries` runs `okfq index --list --format json` on the mixed cache without asserting `summary line` on `standard error`; and `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks` runs `okfq index --prune --format json --quiet` without asserting that the pruned bundle's cache directory was removed from disk. None of those existing tests are double-counted on the four descended rows.

Because `--prune` deletes directories from the cache—an irreversible action if misdirected—both `--prune` scenarios stay at e2e (`e2e (CI)` and planned `e2e (AI)`) rather than descending to `unit (CI)`. An independent AI executor can run `okfq index` against an isolated cache and inspect both streams and cache directory contents directly, making `e2e (AI)` the highest remaining reachable e2e method until follow-up `e2e (CI)` assertions are added.

The recorded persona trial complements these specification checks by testing whether `alice` (`Developer`) can build, inspect, and clean up per-bundle indexes from the goal alone without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/build-index.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
