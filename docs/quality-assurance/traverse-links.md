---
type: Quality Assurance
title: Traverse Links in an OKF Bundle
description: Quality assurance for use-cases/traverse-links.md, pairing ranked specification checks with a planned persona trial for Traverse Links in an OKF Bundle.
tags:
  - okfq
  - quality-assurance
  - links
---

# Traverse Links in an OKF Bundle

## Target

[use-cases/traverse-links.md](../use-cases/traverse-links.md): the `Traverse Links in an OKF Bundle` use case and every scenario under `## Scenario`.

## Test Cases

### Specification checks

Each row covers one scenario as a whole against its starting state, steps, and expected ending state (`exit status`, `standard output`, `standard error`, and unchanged `bundle content`). Each scenario is counted once using the highest available ranked method (`e2e (CI)` > `e2e (AI)` > `e2e (human)` > `unit (CI)`).

| Scenario                                                                            | Method     | Status    | Check                                                                                                                                                                                                                          |
| ----------------------------------------------------------------------------------- | ---------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Traverse 1-hop links in both directions from a concept file path                    | `e2e (CI)` | automated | `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering` (`tests/links_cli.rs`)                                                                                                                                |
| Traverse 1-hop links from a starting concept given as a concept ID                  | `e2e (CI)` | automated | `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering` (`tests/links_cli.rs`)                                                                                                                                |
| Traverse links from an isolated concept                                             | `e2e (CI)` | automated | `isolated_concept_exits_0_with_empty_stdout_for_file_path_and_id_forms` (`tests/links_cli.rs`)                                                                                                                                 |
| Traverse outgoing edges only when only incoming edges exist                         | `e2e (CI)` | automated | `outgoing_edges_only_and_incoming_edges_only_respect_direction_filters` (`tests/links_cli.rs`)                                                                                                                                 |
| Traverse incoming backlinks to a concept                                            | `e2e (CI)` | automated | `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering` (`tests/links_cli.rs`)                                                                                                                                |
| Traverse a multi-hop chain up to depth 2                                            | `e2e (CI)` | automated | `multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags` (`tests/links_cli.rs`)                                                                                                                  |
| Traverse a cyclic graph up to depth 2                                               | `e2e (AI)` | planned   | Planned independent AI execution of `okfq links --bundle <bundle> <concept.md> --depth 2` on a `cyclic graph` fixture, checking `exit status` `0`, `sorted concept paths`, `summary line`, and unchanged bundle.               |
| Traverse with combined depth, direction, and edge-kind filters                      | `e2e (CI)` | automated | `multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags` (`tests/links_cli.rs`)                                                                                                                  |
| Traverse 1-hop links from a starting concept given as a host path inside the bundle | `e2e (CI)` | automated | `host_path_resolution_inside_and_outside_bundle_and_concept_hint_text` (`tests/links_cli.rs`)                                                                                                                                  |
| Traverse 1-hop links quietly with `--quiet`                                         | `e2e (AI)` | planned   | Planned independent AI execution of `okfq links --bundle <bundle> <concept.md> --quiet` on an `adjacent concepts` fixture, checking `exit status` `0`, `sorted concept paths`, `empty` `standard error`, and unchanged bundle. |
| Traverse 1-hop links and emit a JSON report with `--format json`                    | `e2e (AI)` | planned   | Planned independent AI execution of `okfq links --bundle <bundle> <concept.md> --format json` on an `adjacent concepts` fixture, checking `exit status` `0`, `JSON report`, `summary line`, and unchanged bundle.              |
| Traverse links in the current working directory when `--bundle` is omitted          | `e2e (CI)` | automated | `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering` (`tests/links_cli.rs`)                                                                                                                                |
| Fail with an operational error when the starting concept is missing                 | `e2e (CI)` | automated | `invalid_and_non_concept_starting_concepts_exit_2_naming_concept_and_reason` (`tests/links_cli.rs`)                                                                                                                            |
| Fail with an operational error on an invalid `--depth` argument                     | `e2e (CI)` | automated | `invalid_traversal_options_and_usage_exit_2_for_explicit_and_omitted_bundle` (`tests/links_cli.rs`)                                                                                                                            |
| Fail with an operational error when `--bundle path` is missing                      | `e2e (CI)` | automated | `missing_path_exits_2_naming_bundle_path_on_stderr` (`tests/links_cli.rs`)                                                                                                                                                     |
| Repeat a multi-hop link traversal against an unchanged bundle                       | `e2e (CI)` | automated | `multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags` (`tests/links_cli.rs`)                                                                                                                  |

For the three planned `e2e (AI)` checks, prepare a bundle with a three-concept cycle (for example, `a.md` -> `b.md` -> `c.md` -> `a.md`) and have an executor independent of the implementer run `okfq links --bundle <bundle> a.md` with `--depth 2`, `--quiet`, and `--format json` respectively, recording the executed command, observed `exit status`, `standard output`, `standard error`, and bundle state, the matched scenario, and the verdict.

### Persona trial

This planned trial evaluates whether the specified persona can reach the goal on their own. The persona chooses the steps without receiving the scenario's step sequence, and the trial is not counted as a ranked specification check.

| Persona               | Goal                                                                                                                                                          | Status  | Success basis                                                                                                                                                                                                                                                                       |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `alice` (`Developer`) | Discover concepts connected to a given starting concept in an OKF bundle across directions, depths, and edge kinds using `okfq` without modifying the bundle. | planned | Given only a prepared OKF bundle with multi-hop Markdown links and OKF path fields, a starting concept, and the goal (without command scripts or flag names), `alice` independently traverses the graph, identifies incoming and multi-hop neighbors, and leaves the bundle intact. |

## Judgement

Thirteen of the sixteen scenarios are checked by `e2e (CI)` integration tests in `tests/links_cli.rs` that invoke the compiled `okfq` binary and assert `exit status`, `standard output`, `standard error`, and unchanged bundle fingerprints together. Exact sorted path lists distinguish selected edge kinds, directions, and hop depths from other reachable concepts, while `exit status` and `standard error` separate empty traversals (`exit status` `0` with `summary line`) from operational errors (`exit status` `2` with `operational error diagnostic`). For the two-step repeatability scenario (`alice` then `bob`), `multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags` runs the same `--depth 2` traversal twice and compares outputs and directory fingerprints before and after.

Three scenarios descend from `e2e (CI)` to planned `e2e (AI)` because no existing `tests/links_cli.rs` test currently passes `<concept>` as a `concept file path` with those exact options: `cyclic_graph_and_self_link_only_terminate_and_exclude_starting_concept` runs `--depth 2` with a `concept ID` (and adds `--direction out` when passing a `concept file path`), while `quiet_suppresses_stderr_summary_while_preserving_results_and_errors` and `format_json_fixture_round_trips_counts_and_emits_structured_errors` pass a `concept ID` (`use-cases/validate-bundle`) rather than a `concept file path`. None of those existing tests are double-counted on the three descended rows. Because `okfq links` is a non-interactive CLI command, an independent AI executor can observe both streams, exit status, and bundle state directly, making `e2e (AI)` the highest remaining reachable e2e method above `e2e (human)` and `unit (CI)` until follow-up `e2e (CI)` tests are added.

The planned persona trial complements these specification checks by testing whether `alice` (`Developer`) can identify connected concepts by direction, depth, and edge kind without being handed the scenario's step sequence. Single-operation factor combinations and any unobservable requirements are addressed in `docs/quality-assurance/links.md` and `docs/quality-assurance/okf-v0-3-conformance.md`.
