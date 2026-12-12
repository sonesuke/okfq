---
type: Behavior
title: help
description: Expected behavior of okfq help, --help, and -h for displaying global CLI usage and subcommand-specific help for all supported okfq subcommands on standard output without accessing the filesystem, and reporting usage diagnostics on standard error for invalid invocations and bare okfq.
tags:
  - okfq
  - behavior
  - help
  - cli
---

# help

`okfq help [<subcommand>]`, `okfq --help`, `okfq -h`, `okfq <subcommand> --help`, and `okfq <subcommand> -h` display deterministic global CLI usage or subcommand-specific help on standard output without reading or modifying any file or resolving the current working directory. Invalid help invocations (`okfq help <unknown>`, `okfq <unknown> --help`, `okfq <unknown> -h`, or extra unexpected arguments or flags) and bare `okfq` with no arguments write a diagnostic to standard error, write nothing to standard output, and exit with status `2`.

## Factors and Levels

| Factor              | Level                                    | Guard                                                                                                |
| ------------------- | ---------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `Invocation form`   | `okfq help`                              | Always valid                                                                                         |
| `Invocation form`   | `okfq --help`                            | Always valid                                                                                         |
| `Invocation form`   | `okfq -h`                                | Always valid                                                                                         |
| `Invocation form`   | `okfq help <subcommand>`                 | Always valid                                                                                         |
| `Invocation form`   | `okfq <subcommand> --help`               | Always valid                                                                                         |
| `Invocation form`   | `okfq <subcommand> -h`                   | Always valid                                                                                         |
| `Invocation form`   | `bare okfq`                              | Always valid                                                                                         |
| `Invocation form`   | `invalid arguments`                      | Always valid                                                                                         |
| `Topic`             | `not applicable`                         | `Invocation form` is `okfq help`, `okfq --help`, `okfq -h`, `bare okfq`, or `invalid arguments`      |
| `Topic`             | `deadlinks`                              | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `validate`                               | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `format`                                 | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `find`                                   | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `links`                                  | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `toc`                                    | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `help`                                   | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `version`                                | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Topic`             | `unknown topic`                          | `Invocation form` is `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` |
| `Working directory` | `existing directory`                     | Always valid                                                                                         |
| `Working directory` | `unresolvable current working directory` | Always valid                                                                                         |
| `Exit status`       | `not run`                                | Initial state before invocation                                                                      |
| `Exit status`       | `0`                                      | Output state after invocation                                                                        |
| `Exit status`       | `2`                                      | Output state after invocation                                                                        |
| `Standard output`   | `not run`                                | Initial state before invocation                                                                      |
| `Standard output`   | `global help`                            | Output state after invocation                                                                        |
| `Standard output`   | `subcommand help`                        | Output state after invocation                                                                        |
| `Standard output`   | `empty`                                  | Output state after invocation                                                                        |
| `Standard error`    | `not run`                                | Initial state before invocation                                                                      |
| `Standard error`    | `empty`                                  | Output state after invocation                                                                        |
| `Standard error`    | `invalid invocation diagnostic`          | Output state after invocation                                                                        |
| `Standard error`    | `bare usage diagnostic`                  | Output state after invocation                                                                        |

- `Invocation form` levels:
  - `okfq help`, `okfq --help`, and `okfq -h` request global CLI help with no additional arguments or flags.
  - `okfq help <subcommand>`, `okfq <subcommand> --help`, and `okfq <subcommand> -h` request subcommand-specific help for `<subcommand>` with no additional arguments or flags; when `Topic` is `help`, `okfq help --help` and `okfq help -h` are the `okfq <subcommand> --help` and `okfq <subcommand> -h` forms for `help` and match `okfq help help`.
  - `bare okfq` passes zero arguments after the executable name.
  - `invalid arguments` passes extra unexpected arguments or flags on any help invocation, including extra positional arguments after `help <subcommand>` (such as `okfq help deadlinks extra` or `okfq help help extra`), unexpected flags after `help` (such as `okfq help --bundle ./docs`, `okfq help --unknown`, or `okfq help deadlinks --help`), extra arguments or flags after top-level `--help` or `-h` (such as `okfq --help extra` or `okfq -h extra`), or extra arguments or flags alongside `<subcommand> --help` or `<subcommand> -h` (such as `okfq deadlinks --help extra`, `okfq deadlinks -h --bundle ./docs`, or `okfq help --help extra`).
- `Topic` levels:
  - Supported subcommands are matched case-sensitively against the exact lowercase ASCII names `deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `help`, and `version`.
  - `unknown topic` supplies any other non-flag token to `okfq help <subcommand>` (including an empty string, a case-mismatched subcommand name such as `DEADLINKS`, or a non-UTF-8 argument) or any unrecognized subcommand name before `--help` or `-h` (such as `okfq unknown --help` or `okfq unknown -h`), handled without panicking.
- `Working directory` levels:
  - `existing directory` runs from a resolvable current working directory (whether or not it contains an OKF bundle, non-bundle files, or unreadable files).
  - `unresolvable current working directory` runs when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory).
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run`, `Standard output` is `not run`, and `Standard error` is `not run` (when invoked after an earlier command, `help` overwrites `Exit status`, `Standard output`, and `Standard error` solely from `Invocation form`, `Topic`, and `Working directory`).

## Expected Values

| Input: `Invocation form`   | Input: `Topic`   | Input: `Working directory`               | Expected: `Exit status` | Expected: `Standard output` | Expected: `Standard error`      |
| -------------------------- | ---------------- | ---------------------------------------- | ----------------------- | --------------------------- | ------------------------------- |
| `okfq help`                | `not applicable` | `existing directory`                     | `0`                     | `global help`               | `empty`                         |
| `okfq --help`              | `not applicable` | `existing directory`                     | `0`                     | `global help`               | `empty`                         |
| `okfq -h`                  | `not applicable` | `existing directory`                     | `0`                     | `global help`               | `empty`                         |
| `okfq help <subcommand>`   | `deadlinks`      | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `deadlinks`      | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `deadlinks`      | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `validate`       | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `validate`       | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `validate`       | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `format`         | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `format`         | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `format`         | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `find`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `find`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `find`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `links`          | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `links`          | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `links`          | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `toc`            | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `toc`            | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `toc`            | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `help`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `help`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `help`           | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `version`        | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `version`        | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `version`        | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `unknown topic`  | `existing directory`                     | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `okfq <subcommand> --help` | `unknown topic`  | `existing directory`                     | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `okfq <subcommand> -h`     | `unknown topic`  | `existing directory`                     | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `invalid arguments`        | `not applicable` | `existing directory`                     | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `bare okfq`                | `not applicable` | `existing directory`                     | `2`                     | `empty`                     | `bare usage diagnostic`         |
| `okfq help`                | `not applicable` | `unresolvable current working directory` | `0`                     | `global help`               | `empty`                         |
| `okfq --help`              | `not applicable` | `unresolvable current working directory` | `0`                     | `global help`               | `empty`                         |
| `okfq -h`                  | `not applicable` | `unresolvable current working directory` | `0`                     | `global help`               | `empty`                         |
| `okfq help <subcommand>`   | `deadlinks`      | `unresolvable current working directory` | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> --help` | `validate`       | `unresolvable current working directory` | `0`                     | `subcommand help`           | `empty`                         |
| `okfq <subcommand> -h`     | `find`           | `unresolvable current working directory` | `0`                     | `subcommand help`           | `empty`                         |
| `okfq help <subcommand>`   | `unknown topic`  | `unresolvable current working directory` | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `invalid arguments`        | `not applicable` | `unresolvable current working directory` | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `bare okfq`                | `not applicable` | `unresolvable current working directory` | `2`                     | `empty`                     | `bare usage diagnostic`         |

- Every row starts from `Exit status` = `not run`, `Standard output` = `not run`, and `Standard error` = `not run`; in the expected state, `Invocation form`, `Topic`, and `Working directory` remain unchanged.
- For every `Invocation form` and `Topic` level (not only the representative `unresolvable current working directory` rows shown above), `unresolvable current working directory` yields the exact same `Exit status`, `Standard output`, and `Standard error` as `existing directory`, because `help` never resolves the current working directory or accesses the filesystem.
- `global help` emits UTF-8 text terminated by LF on standard output containing the top-level usage synopsis, global flags (`--help`, `-h`, `--version`, `-V`), concise descriptions for all eight supported subcommands (`deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `help`, and `version`), and guidance for viewing subcommand help (`okfq help <subcommand>` or `okfq <subcommand> --help`). `okfq help`, `okfq --help`, and `okfq -h` produce byte-for-byte identical standard output.
- `subcommand help` emits UTF-8 text terminated by LF on standard output for the selected supported `Topic`, containing that subcommand's usage synopsis, concise summary, every supported option and positional argument with its default value (plus `--help` and `-h`), and every documented exit status (`0`, `1` where applicable, and `2`) with its meaning:
  - `deadlinks`: synopsis `okfq deadlinks [--bundle <path>]`, `--bundle <path>` defaulting to `.`, read-only in-bundle link and OKF path-field verification summary, and exit statuses `0`, `1`, and `2`.
  - `validate`: synopsis `okfq validate [--bundle <path>]`, `--bundle <path>` defaulting to `.`, read-only OKF v0.3 bundle conformance summary, and exit statuses `0`, `1`, and `2`.
  - `format`: synopsis `okfq format [--bundle <path>] [--check]`, `--bundle <path>` defaulting to `.` and `--check` switching from in-place formatting (`write` mode) to read-only verification (`check` mode), YAML 1.2 frontmatter and UAX #11-aligned Markdown formatting summary, and exit statuses `0`, `1`, and `2`.
  - `find`: synopsis `okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]`, `--bundle <path>` defaulting to `.` and all filter options with defaults, read-only sorted concept listing summary, and exit statuses `0` and `2`.
  - `links`: synopsis `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`, `--bundle <path>` defaulting to `.`, required `<concept>`, `--depth <n>` defaulting to `1`, `--direction <dir>` defaulting to `both`, and `--edge <kind>` defaulting to `all`, read-only concept-to-concept graph traversal summary, and exit statuses `0` and `2`.
  - `toc`: synopsis `okfq toc [--bundle <path>] [<subdir>] [--depth <n>]`, `--bundle <path>` defaulting to `.`, optional `<subdir>` defaulting to the bundle root, and optional `--depth <n>` defaulting to unlimited expansion, read-only nested Markdown table-of-contents summary, and exit statuses `0` and `2`.
  - `help`: synopses `okfq help [<subcommand>]`, `okfq --help`, `okfq -h`, `okfq <subcommand> --help`, and `okfq <subcommand> -h`, optional `<subcommand>` defaulting to global help, filesystem-independent CLI help summary, and exit statuses `0` and `2`.
  - `version`: synopses `okfq version`, `okfq --version`, and `okfq -V`, no options or positional arguments beyond `--help` and `-h`, filesystem-independent semantic version display summary, and exit statuses `0` and `2`.
  - For each supported `Topic`, `okfq help <subcommand>`, `okfq <subcommand> --help`, and `okfq <subcommand> -h` produce byte-for-byte identical standard output.
- `empty` writes zero bytes to the stream.
- `invalid invocation diagnostic` writes UTF-8 text terminated by LF to standard error (with `empty` standard output and `Exit status` = `2`): for `unknown topic`, the diagnostic names the unrecognized subcommand topic and guides the developer to `okfq help`; for `invalid arguments`, the diagnostic names the offending unexpected argument or flag and guides the developer to `okfq help`.
- `bare usage diagnostic` writes UTF-8 text terminated by LF to standard error (with `empty` standard output and `Exit status` = `2`), reporting the missing subcommand, showing top-level usage, and guiding the developer to `okfq help`.
- Filesystem independence and repeatability: every invocation never reads, creates, modifies, or deletes any file or directory, never requires `--bundle`, and never resolves the current working directory; repeated invocations with the same `Invocation form` and `Topic` produce byte-for-byte identical `Standard output`, `Standard error`, and `Exit status`.
