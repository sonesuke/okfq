---
type: Behavior
title: find
description: Expected behavior of okfq find for listing concepts of an OKF v0.3 bundle as sorted bundle-relative file paths, filtered by tags, type, frontmatter fields, content text or regular expression, lifecycle status, trust tier, and staleness, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
tags: [okfq, behavior, find, query]
---

# find

`okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]` lists the concepts of an OKF v0.3 bundle that satisfy every given filter, one bundle-relative file path per line on standard output, without modifying files. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`).

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `omitted` | Always valid |
| `--bundle path` | `omitted (unresolvable current working directory)` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `Filter arguments` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted` |
| `Filter arguments` | `none` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--tag` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--type` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--where` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--match` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--match --regex` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--status` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--trust unverified` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--trust machine-confirmed` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--trust human-reviewed` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--stale` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `combined filters` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `invalid --where` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `--regex without --match` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `invalid regex` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `invalid --trust` | `--bundle path` is `existing directory` or `omitted` |
| `Filter arguments` | `invalid usage` | `--bundle path` is `existing directory` or `omitted` |
| `Bundle concepts` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Filter arguments` is an invalid level |
| `Bundle concepts` | `no concepts` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `matching concepts` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `no matching concepts` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level other than `none` |
| `Bundle concepts` | `stale verification only` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is `--trust unverified`, `--trust machine-confirmed`, or `--trust human-reviewed` |
| `Bundle concepts` | `malformed stale_after only` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is `--stale` |
| `Bundle concepts` | `matching concepts with excluded files` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `matching concepts with dot-path` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `matching concepts with external-target symbolic link` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `matching concepts with malformed frontmatter` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Bundle concepts` | `no matching concepts with malformed frontmatter` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level other than `none` |
| `Bundle concepts` | `unreadable file` | `--bundle path` is `existing directory` or `omitted`, and `Filter arguments` is a valid level |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Output` | `not run` | Initial state before invocation |
| `Output` | `sorted concept paths` | Output state after invocation |
| `Output` | `no concept paths` | Output state after invocation |
| `Output` | `operational error` | Output state after invocation |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- Scope and traversal boundary (OKF v0.3 §3.1, §3.2, §4, §11.1, §11.2): `find` evaluates concepts only.
  - A concept is an in-bundle `.md` file whose filename is not a reserved filename (`index.md` or `log.md`), which is not a dot-path (a file or directory whose name starts with `.`), which is not a symbolic link pointing outside the bundle root (such links are not followed and not read), and whose frontmatter starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys and a non-empty `type` string.
  - Reserved files (`index.md` and `log.md`), non-concept `.md` files (no frontmatter, or frontmatter with absent, null, or empty `type`, such as `README.md`), non-`.md` assets, dot-paths, and external-target symbolic links are never listed and never matched by any filter.
  - An in-bundle non-reserved `.md` file with malformed frontmatter (unclosed `---` delimiters, invalid YAML 1.2 syntax, a non-mapping frontmatter root, or duplicate frontmatter keys) is skipped without panicking, is never listed, and does not change `Exit status` or `Output`.
  - An in-bundle `.md` file that cannot be read due to an I/O error (such as unreadable permissions) is `unreadable file`.
- `Filter arguments` valid levels: `none` passes no filter flag; every other valid level passes the named flag(s) with valid arguments, and `combined filters` passes two or more different filter flags together (such as `--tag`, `--type`, `--where`, `--match`, `--status`, `--trust`, and `--stale`). Different flags are combined with AND: a concept must satisfy every given filter.
  - `--tag <tag>`: repeatable (AND across repeated `--tag`); a concept matches when every given `<tag>` is an exact, case-sensitive member of its `tags` list. Per OKF v0.3 §11.2, a single scalar `tags` value is a one-item list and is never split at commas, and a null, empty string, or empty list `tags` is absent (so the concept never matches).
  - `--type <type>`: repeatable (OR across repeated `--type`); a concept matches when its `type` equals at least one given `<type>` exactly. Unknown `type` values are accepted and matched as written (OKF v0.3 §4.1, §11.2).
  - `--where <field=value>`: repeatable (AND across repeated `--where`); a concept matches when every given `<field=value>` is satisfied. The argument is split on the first `=` into `<field>` and `<value>` (so `<value>` may contain `=`); `<field>` is a non-empty top-level frontmatter key or a dot-separated path of non-empty nested mapping keys (such as `generated.by` or `x-owner`), including extension keys (`x-*`). A concept satisfies `<field=value>` when the path resolves to a non-empty scalar value (string, boolean, number, or timestamp/date) whose canonical YAML 1.2 string representation equals `<value>` exactly (for a string, its string value; for a boolean, `true` or `false`; for a number, its decimal representation; for a timestamp or date, its RFC 3339 text), or to a non-empty list containing at least one such matching scalar element. A path traversing a non-mapping, a path resolving to a mapping, and an absent, null, empty string, or empty list value (OKF v0.3 §11.2) never satisfy the predicate. `--where` inspects raw parsed frontmatter values and does not apply the `--status` absent-defaults-to-`stable` rule. An argument without `=`, with an empty `<field>`, or with an empty dot-separated path segment is `invalid --where`.
  - `--match <pattern>`: searches a concept's `title`, `description`, and Markdown body independently (the body excludes frontmatter; other frontmatter keys are not searched). Without `--regex`, a concept matches when `<pattern>` occurs as a case-insensitive substring of its `title`, `description`, or Markdown body. `--match` may be given at most once.
  - `--match <pattern> --regex`: a concept matches when `<pattern>` matches anywhere (unless anchored) as a regular expression in its `title`, `description`, or Markdown body; matching is case-sensitive unless the pattern contains an inline flag (such as `(?i)`). `--regex` may be given at most once and only together with `--match`.
  - `--status <status>`: per OKF v0.3 §5.4 and §11.2, a concept's effective status is its `status` value, or `stable` when `status` is absent, null, or empty; a `status` value outside the `draft`, `stable`, `deprecated` vocabulary is not `stable` and retains its raw value. A concept matches when its effective status equals `<status>` exactly. `--status` may be given at most once. When `--status` is omitted, concepts of every status (`draft`, `stable`, `deprecated`, and unknown) are included.
  - `--trust unverified`, `--trust machine-confirmed`, and `--trust human-reviewed`: match the concept's computed trust tier exactly against `unverified`, `machine-confirmed`, or `human-reviewed`. Per OKF v0.3 §5, §5.2, §5.3, §7, and §11.2, the trust tier is computed solely from current verification events in `verified`: a bare `{ by, at }` mapping is a one-item list; a null, empty string, or empty list `verified` is absent; an event missing a non-empty `by` or a valid RFC 3339 `at` timestamp (`date-time` with timezone offset or `full-date` `YYYY-MM-DD` interpreted as UTC `00:00:00Z`, quoted string or YAML-native timestamp/date) is ignored. When `generated` is absent or `generated.at` is absent, null, or empty, all valid verification events are current; when `generated.at` is a valid RFC 3339 timestamp, a valid event is current when `verified[].at >= generated.at` (comparing UTC instants); when `generated.at` is present and unparseable as RFC 3339, no verification event is treated as current. With no current event the trust tier is `unverified`; with current events from non-`human:` actors only (`<producer>/<version>`, `team:<id>`, `process:<id>`, and unknown `<scheme>:<id>` schemes) it is `machine-confirmed`; with at least one current event from a `human:<id>` actor (non-empty `<id>`) it is `human-reviewed`. `--trust` may be given at most once; any other `<tier>` value is `invalid --trust`.
  - `--stale`: per OKF v0.3 §5, §5.5, and §11.2, a concept is stale when `stale_after` is present (not absent, null, empty string, or empty list) and either parses as a valid RFC 3339 timestamp (`date-time` with timezone offset or `full-date` `YYYY-MM-DD` interpreted as UTC `00:00:00Z`, quoted string or YAML-native timestamp/date) satisfying `now >= stale_after` (comparing UTC instants) or is unparseable/malformed (never treated as fresh). An absent, null, empty string, or empty list `stale_after` is not stale. A concept matches when it is stale. `--stale` may be given at most once. `find` exposes no `--now` flag: the thin CLI adapter reads the current UTC time once per invocation and passes explicit `now` into pure core evaluation so every concept in one invocation is compared against the same `now`.
- `Filter arguments` invalid levels: `invalid --where` passes a `--where` argument without `=`, with an empty `<field>`, or with an empty dot-separated path segment; `--regex without --match` passes `--regex` without `--match`; `invalid regex` passes `--match <pattern> --regex` where `<pattern>` is not a valid regular expression; `invalid --trust` passes `--trust <tier>` where `<tier>` is not `unverified`, `machine-confirmed`, or `human-reviewed`; `invalid usage` passes an unknown flag (such as `--now`), a flag with a missing value, an unexpected positional argument, or a single-occurrence flag (`--bundle`, `--match`, `--regex`, `--status`, `--trust`, or `--stale`) repeated more than once.
- `Bundle concepts` levels (the set of concepts under the bundle root is evaluated against the given `Filter arguments`; levels other than `not applicable` are used only with valid `Filter arguments`):
  - `no concepts`: an empty directory, or a bundle whose in-bundle files are all non-concepts (reserved files, non-concept `.md` files, non-`.md` assets, dot-paths, external-target symbolic links, and `.md` files with malformed frontmatter).
  - `matching concepts`: at least one concept satisfies every given filter. For `none`, every concept matches. For each single-flag level, the bundle holds at least one concept that satisfies the flag and at least one that does not (for `--status` with `stable`, including a concept with absent `status` defaulting to `stable` and excluding concepts with `draft`, `deprecated`, or unknown `status`; for `--stale`, at least one concept with valid `stale_after` satisfying `now >= stale_after` and at least one concept with future or absent `stale_after`). For `combined filters`, the bundle holds at least one concept satisfying every given flag, at least one satisfying only some of them, and at least one satisfying none.
  - `no matching concepts`: at least one concept exists and none satisfies every given filter.
  - `stale verification only`: at least one concept exists, and every concept has only verification events strictly earlier than `generated.at` (`verified[].at < generated.at`, including at least one `human:<id>` event) so its computed trust tier is `unverified`.
  - `malformed stale_after only`: at least one concept has a present and unparseable/malformed `stale_after`, and every other concept has a future or absent `stale_after`, so only concepts with malformed `stale_after` match `--stale`.
  - `matching concepts with excluded files`: `matching concepts` plus a non-concept `.md` file (such as `README.md`), a reserved file (`index.md` or `log.md`), and a non-`.md` asset whose names or content would satisfy the given filter if they were concepts.
  - `matching concepts with dot-path`: `matching concepts` plus a dot-path file or directory (such as `.hidden/notes.md`) containing content that would satisfy the given filter.
  - `matching concepts with external-target symbolic link`: `matching concepts` plus a symbolic link under the bundle root pointing outside the bundle root to content that would satisfy the given filter.
  - `matching concepts with malformed frontmatter`: `matching concepts` plus an in-bundle non-reserved `.md` file with malformed frontmatter whose raw content would satisfy the given filter.
  - `no matching concepts with malformed frontmatter`: `no matching concepts` plus an in-bundle non-reserved `.md` file with malformed frontmatter whose raw content would satisfy the given filter.
  - `unreadable file`: at least one in-bundle `.md` file cannot be read due to an I/O error.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Output` is `not run` (when invoked after an earlier command, `find` overwrites `Exit status` and `Output` solely from `--bundle path`, `Filter arguments`, `Bundle concepts`, and `now`).
- Invalid `Filter arguments` levels are operational errors detected from the command line alone: they yield `2` regardless of `Bundle concepts`, and no concept is listed.

## Expected Values

| Input: `--bundle path` | Input: `Filter arguments` | Input: `Bundle concepts` | Expected: `Exit status` | Expected: `Output` |
| --- | --- | --- | --- | --- |
| `missing path` | `not applicable` | `not applicable` | `2` | `operational error` |
| `non-directory path` | `not applicable` | `not applicable` | `2` | `operational error` |
| `omitted (unresolvable current working directory)` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --where` | `not applicable` | `2` | `operational error` |
| `existing directory` | `--regex without --match` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid regex` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --trust` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid usage` | `not applicable` | `2` | `operational error` |
| `existing directory` | `none` | `no concepts` | `0` | `no concept paths` |
| `existing directory` | `none` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `none` | `matching concepts with excluded files` | `0` | `sorted concept paths` |
| `existing directory` | `none` | `matching concepts with dot-path` | `0` | `sorted concept paths` |
| `existing directory` | `none` | `matching concepts with external-target symbolic link` | `0` | `sorted concept paths` |
| `existing directory` | `none` | `matching concepts with malformed frontmatter` | `0` | `sorted concept paths` |
| `existing directory` | `none` | `unreadable file` | `2` | `operational error` |
| `existing directory` | `--tag` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--tag` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--type` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--type` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--where` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--where` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--match` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--match` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--match --regex` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--match --regex` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--status` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--status` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--trust unverified` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--trust unverified` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--trust unverified` | `stale verification only` | `0` | `sorted concept paths` |
| `existing directory` | `--trust machine-confirmed` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--trust machine-confirmed` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--trust machine-confirmed` | `stale verification only` | `0` | `no concept paths` |
| `existing directory` | `--trust human-reviewed` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--trust human-reviewed` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--trust human-reviewed` | `stale verification only` | `0` | `no concept paths` |
| `existing directory` | `--stale` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--stale` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--stale` | `malformed stale_after only` | `0` | `sorted concept paths` |
| `existing directory` | `combined filters` | `matching concepts` | `0` | `sorted concept paths` |
| `existing directory` | `combined filters` | `no matching concepts` | `0` | `no concept paths` |
| `existing directory` | `--tag` | `matching concepts with malformed frontmatter` | `0` | `sorted concept paths` |
| `existing directory` | `--tag` | `no matching concepts with malformed frontmatter` | `0` | `no concept paths` |
| `omitted` | `none` | `no concepts` | `0` | `no concept paths` |
| `omitted` | `none` | `matching concepts` | `0` | `sorted concept paths` |
| `omitted` | `none` | `matching concepts with excluded files` | `0` | `sorted concept paths` |
| `omitted` | `--tag` | `matching concepts` | `0` | `sorted concept paths` |
| `omitted` | `--tag` | `no matching concepts` | `0` | `no concept paths` |
| `omitted` | `--trust human-reviewed` | `matching concepts` | `0` | `sorted concept paths` |
| `omitted` | `--stale` | `malformed stale_after only` | `0` | `sorted concept paths` |
| `omitted` | `combined filters` | `no matching concepts` | `0` | `no concept paths` |
| `omitted` | `invalid --trust` | `not applicable` | `2` | `operational error` |
| `omitted` | `invalid usage` | `not applicable` | `2` | `operational error` |
| `omitted` | `none` | `unreadable file` | `2` | `operational error` |

- Every row starts from `Exit status` = `not run` and `Output` = `not run`; in the expected state, `--bundle path`, `Filter arguments`, and `Bundle concepts` remain unchanged.
- For every valid `Filter arguments` level and every in-bundle level of `Bundle concepts` (not only the representative rows shown above), the expected `Exit status` and `Output` follow the single rule: `matching concepts`, `matching concepts with excluded files`, `matching concepts with dot-path`, `matching concepts with external-target symbolic link`, `matching concepts with malformed frontmatter`, `malformed stale_after only` (for `--stale`), and `stale verification only` (for `--trust unverified`) yield `0` with `sorted concept paths`; `no concepts`, `no matching concepts`, `no matching concepts with malformed frontmatter`, and `stale verification only` (for `--trust machine-confirmed` and `--trust human-reviewed`) yield `0` with `no concept paths`; `unreadable file` yields `2` with `operational error`.
- For every `Filter arguments` level and every in-bundle level of `Bundle concepts` (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status` and `Output` as `existing directory`.
- `sorted concept paths` lists exactly the matching concepts, one per line, each as its bundle-relative file path with `.md` suffix (such as `behaviors/deadlinks.md`), terminated by LF, with no other text on standard output; the lines are ordered lexicographically ascending by Unicode code point of the path text, with `/` as the only separator and no leading `./`.
- `no concept paths` writes nothing to standard output.
- For `operational error` (`Exit status` = `2`), `find` writes a diagnostic to standard error and nothing to standard output: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `invalid --where`, `--regex without --match`, `invalid regex`, `invalid --trust`, and `invalid usage`, the diagnostic names the offending flag and argument; for `unreadable file`, the diagnostic names `--bundle path` and the failing bundle-relative file path.
- `find` is strictly read-only: no file is created, modified, or deleted under or outside the bundle root in every row.
- Repeated invocations with the same `Filter arguments` against an unchanged bundle produce identical standard output and `Exit status`; only `--stale` depends on `now`, so its output changes between invocations only when `now` crosses a concept's `stale_after`.
