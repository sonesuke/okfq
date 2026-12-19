---
type: Quality Assurance
title: Show a Table of Contents for an OKF Bundle
description: Quality assurance for use-cases/show-toc.md, mapping the scenarios of okfq toc to CLI integration tests and manual observation.
tags:
  - okfq
  - quality-assurance
  - toc
---

# Show a Table of Contents for an OKF Bundle

## Target

[use-cases/show-toc.md](../use-cases/show-toc.md) describes the use case Show a Table of Contents for an OKF Bundle.

## Test Cases

The Test Case for Show a Table of Contents for an OKF Bundle uses CLI integration tests in `tests/toc_cli.rs` and manual observation for `--quiet` at the bundle root. Each scenario names the check to revisit when its steps or expected ending state change.

- Display the full table of contents for a nested bundle — `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
- Display the table of contents for concepts without title or description — `handles_title_fallbacks_description_omissions_whitespace_collapsing_and_unicode_sorting`
- Display an empty table of contents for concept-free subdirectories only — `empty_and_concept_free_target_directories_exit_0_with_empty_stdout`
- Scope the table of contents to an existing subdirectory — `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
- Limit expansion to top-level entries with `--depth 0` — `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
- Expand one level beneath a target subdirectory with `--depth 1` — `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
- Scope the table of contents to a subdirectory given as a host path inside the bundle — `host_path_resolution_inside_and_outside_bundle_preserves_containment_and_case_sensitivity`
- Display the table of contents quietly with `--quiet` — manual observation. Run `okfq toc --bundle docs` and `okfq toc --bundle docs --quiet`. Check that both exit with `0`, that their `standard output` is identical, and that only the first prints a `summary line` on `standard error`. `quiet_suppresses_stderr_summary_and_counts_all_concepts_under_target_dir` checks a subdirectory.
- Display the table of contents as a nested JSON tree with `--format json` — `format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors`
- Display the table of contents for the current working directory when `--bundle` is omitted — `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
- Fail with an operational error when the target subdirectory is missing — `invalid_target_subdirectories_exit_2_naming_subdir_and_reason`
- Fail with an operational error on an invalid `--depth` argument — `invalid_depth_and_usage_exit_2_for_explicit_and_omitted_bundle`
- Fail with an operational error when `--bundle path` is missing — `missing_path_exits_2_naming_bundle_path_on_stderr`
- Fail with an operational error on an unreadable file — `unreadable_bundle_root_files_and_inaccessible_cwd_exit_2_while_dot_and_external_are_unread`
- Repeat a depth-bounded subdirectory table of contents against an unchanged bundle — `repeated_invocations_are_deterministic_and_leave_bundle_and_outside_unchanged`

## Judgement

CLI integration tests exercise the same command as the Developer and observe its `exit status`, `standard output`, and `standard error` together. The expected Markdown distinguishes the full hierarchy from a scoped or depth-limited one, checks title fallbacks and omitted descriptions, and leaves `standard output` empty for concept-free subdirectories. Comparing equivalent invocations checks host path resolution and the current working directory when `--bundle` is omitted. The `--format json` check parses the tree, checks a parent and child, and compares the recursive node count with the Markdown line count.

Manual observation with `--quiet` at the bundle root keeps `<subdir>` omitted. Comparing both streams with the default run shows whether only the summary disappears.

For each operational error, the CLI integration tests check `exit status` `2`, empty `standard output`, and a diagnostic identifying the failure. The unreadable file check runs on Unix when permission bits are enforced. It places the file below the expansion limit to check that `--depth 0` still exposes the read error.

For the repeated subdirectory invocation with `--depth 1`, the CLI integration test compares both runs' exit statuses and output streams and compares filesystem fingerprints before and after. These comparisons check repeatability and detect changes to the bundle.
