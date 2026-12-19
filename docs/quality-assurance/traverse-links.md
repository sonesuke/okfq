---
type: Quality Assurance
title: traverse-links
description: Quality assurance for use-cases/traverse-links.md, covering traversal results, operational errors, and repeated runs against an unchanged bundle.
tags:
  - okfq
  - quality-assurance
  - links
---

# traverse-links

## Target

[use-cases/traverse-links.md](../use-cases/traverse-links.md) covers how a Developer traverses links in an OKF bundle.

## Test Cases

The single Test Case covers **Traverse Links in an OKF Bundle** as a whole. Run the CLI integration tests in `tests/links_cli.rs` and complete the manual observation below.

- `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering` checks 1-hop links in both directions from a concept file path or concept ID, incoming backlinks, and the current working directory when `--bundle` is omitted. `host_path_resolution_inside_and_outside_bundle_and_concept_hint_text` checks a host path inside the bundle.
- `isolated_concept_exits_0_with_empty_stdout_for_file_path_and_id_forms` and `outgoing_edges_only_and_incoming_edges_only_respect_direction_filters` check empty standard output for an isolated concept and for `--direction out` when only incoming edges exist.
- `multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags` checks a multi-hop chain up to depth 2, combined `--depth 2 --direction out --edge link` filters, and repeated traversal against an unchanged bundle.
- `cyclic_graph_and_self_link_only_terminate_and_exclude_starting_concept`, `quiet_suppresses_stderr_summary_while_preserving_results_and_errors`, and `format_json_fixture_round_trips_counts_and_emits_structured_errors` check a cyclic graph up to depth 2, `--quiet`, and `--format json` with a concept ID.
- `invalid_and_non_concept_starting_concepts_exit_2_naming_concept_and_reason`, `invalid_traversal_options_and_usage_exit_2_for_explicit_and_omitted_bundle`, and `missing_path_exits_2_naming_bundle_path_on_stderr` check a missing concept, invalid `--depth`, and a missing bundle path, respectively.

For manual observation, use a bundle with three concepts linked in a cycle (`a.md` to `b.md` to `c.md` to `a.md`). Run `okfq links --bundle <bundle> a.md` separately with `--depth 2`, `--quiet`, and `--format json`. Check exit status `0` and sorted concept paths `b.md`, `c.md` in text or in the JSON report. Check for a summary line on standard error except with `--quiet`, when standard error must be empty.

## Uncovered

None. Every scenario of the paired use case is covered by the Test Case above.

## Judgement

The CLI integration tests observe exit status, standard output, and standard error together. Exact path lists distinguish the selected edges and depth from other reachable concepts. Exit status and standard error distinguish an empty traversal from an operational error with empty standard output. The repeated runs compare all three outputs and snapshots of the bundle, so a traversal that changes files cannot pass by returning the same paths twice. Manual observation checks the concept file path with the same options that the cyclic graph, `--quiet`, and `--format json` tests exercise with a concept ID.
