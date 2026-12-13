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

`help` operates on the shared system state (`--bundle path`, `bundle content`, `exit status`, `standard output`, `standard error`) defined in [Shared System State](index.md), and takes two argument factors: `invocation form` and `topic`. Shared definitions for `--bundle path`, `bundle content`, `exit status`, and the base levels `not run` and `empty` live in [Shared System State](index.md). Because `help` never reads or modifies the filesystem and never resolves the current working directory, it accepts any level of `--bundle path` and `bundle content` without narrowing and produces `exit status` `0` or `2`. The tables below define only the narrowed output/error levels and argument factors used by `help`.

### State factor: `standard output`

Includes `not run` and `empty` from [Shared System State](index.md) and the following levels:

| Level             | Meaning                                                                                                                                                                                                                                        |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `global help`     | LF-terminated UTF-8 global CLI usage text containing top-level synopsis, global flags (`--help`, `-h`, `--version`, `-V`), descriptions of all ten supported subcommands, and subcommand help guidance.                                        |
| `subcommand help` | LF-terminated UTF-8 help text for the selected supported `topic` containing its usage synopsis, concise summary, every supported option and positional argument with its default value (plus `--help` and `-h`), and documented exit statuses. |

### State factor: `standard error`

Includes `not run` and `empty` from [Shared System State](index.md) and the following levels:

| Level                           | Meaning                                                                                                                                                   |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `invalid invocation diagnostic` | LF-terminated UTF-8 diagnostic naming the unrecognized subcommand `topic` or offending unexpected argument or flag and guiding the caller to `okfq help`. |
| `bare usage diagnostic`         | LF-terminated UTF-8 diagnostic reporting the missing subcommand, showing top-level usage, and guiding the caller to `okfq help`.                          |

### Argument factor: `invocation form`

| Level                      | Meaning                                                                                                                                                                                                                                                                                                                                            |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `okfq help`                | Requests global CLI help with no additional arguments or flags.                                                                                                                                                                                                                                                                                    |
| `okfq --help`              | Requests global CLI help via `--help` with no additional arguments or flags.                                                                                                                                                                                                                                                                       |
| `okfq -h`                  | Requests global CLI help via `-h` with no additional arguments or flags.                                                                                                                                                                                                                                                                           |
| `okfq help <subcommand>`   | Requests subcommand-specific help for `<subcommand>` with no additional arguments or flags.                                                                                                                                                                                                                                                        |
| `okfq <subcommand> --help` | Requests subcommand-specific help for `<subcommand>` via `--help` with no additional arguments or flags (`okfq help --help` corresponds to `topic` `help`).                                                                                                                                                                                        |
| `okfq <subcommand> -h`     | Requests subcommand-specific help for `<subcommand>` via `-h` with no additional arguments or flags (`okfq help -h` corresponds to `topic` `help`).                                                                                                                                                                                                |
| `bare okfq`                | Zero arguments after the executable name.                                                                                                                                                                                                                                                                                                          |
| `invalid arguments`        | Extra unexpected arguments or flags on any help invocation (such as `okfq help deadlinks extra`, `okfq help help extra`, `okfq help --bundle ./docs`, `okfq help --unknown`, `okfq help deadlinks --help`, `okfq --help extra`, `okfq -h extra`, `okfq deadlinks --help extra`, `okfq deadlinks -h --bundle ./docs`, or `okfq help --help extra`). |

### Argument factor: `topic`

| Level            | Meaning                                                                                                                                                                                                                               |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `not applicable` | No subcommand topic is evaluated because `invocation form` is `okfq help`, `okfq --help`, `okfq -h`, `bare okfq`, or `invalid arguments`.                                                                                             |
| `deadlinks`      | Exact lowercase ASCII subcommand name `deadlinks`.                                                                                                                                                                                    |
| `validate`       | Exact lowercase ASCII subcommand name `validate`.                                                                                                                                                                                     |
| `format`         | Exact lowercase ASCII subcommand name `format`.                                                                                                                                                                                       |
| `find`           | Exact lowercase ASCII subcommand name `find`.                                                                                                                                                                                         |
| `links`          | Exact lowercase ASCII subcommand name `links`.                                                                                                                                                                                        |
| `toc`            | Exact lowercase ASCII subcommand name `toc`.                                                                                                                                                                                          |
| `index`          | Exact lowercase ASCII subcommand name `index`.                                                                                                                                                                                        |
| `search`         | Exact lowercase ASCII subcommand name `search`.                                                                                                                                                                                       |
| `help`           | Exact lowercase ASCII subcommand name `help`.                                                                                                                                                                                         |
| `version`        | Exact lowercase ASCII subcommand name `version`.                                                                                                                                                                                      |
| `unknown topic`  | Any other non-flag token passed to `okfq help <subcommand>` (including empty string, case-mismatched name such as `DEADLINKS`, or non-UTF-8 token) or any unrecognized subcommand before `--help` or `-h`, handled without panicking. |

## Guard

| Operation | `--bundle path` | `bundle content` | `invocation form`                                                            | `topic`                                                                                                          | `exit status`            | `standard output`             | `standard error`             |
| --------- | --------------- | ---------------- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------ | ----------------------------- | ---------------------------- |
| `help`    | any             | any              | `okfq help`, `okfq --help`, `okfq -h`, `bare okfq`, `invalid arguments`      | `not applicable`                                                                                                 | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |
| `help`    | any             | any              | `okfq help <subcommand>`, `okfq <subcommand> --help`, `okfq <subcommand> -h` | `deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `index`, `search`, `help`, `version`, `unknown topic` | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |

- Combinations outside this table do not satisfy the guard and have no expected value.
- `help` may run from initial state (`exit status` = `not run`, `standard output` = `not run`, `standard error` = `not run`) or after an earlier operation; it overwrites `exit status`, `standard output`, and `standard error` solely from `invocation form` and `topic`.

## Expected Values

### Operation: `help`

| Input: `--bundle path`                             | Input: `bundle content` | Input: `invocation form`   | Input: `topic`   | Expected: `exit status` | Expected: `standard output` | Expected: `standard error`      |
| -------------------------------------------------- | ----------------------- | -------------------------- | ---------------- | ----------------------- | --------------------------- | ------------------------------- |
| `omitted`                                          | any                     | `okfq help`                | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted`                                          | any                     | `okfq --help`              | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted`                                          | any                     | `okfq -h`                  | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `deadlinks`      | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `deadlinks`      | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `deadlinks`      | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `validate`       | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `validate`       | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `validate`       | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `format`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `format`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `format`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `find`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `find`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `find`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `links`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `links`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `links`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `toc`            | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `toc`            | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `toc`            | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `index`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `index`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `index`          | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `search`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `search`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `search`         | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `help`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `help`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `help`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `version`        | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `version`        | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `version`        | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq help <subcommand>`   | `unknown topic`  | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted`                                          | any                     | `okfq <subcommand> --help` | `unknown topic`  | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted`                                          | any                     | `okfq <subcommand> -h`     | `unknown topic`  | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted`                                          | any                     | `invalid arguments`        | `not applicable` | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted`                                          | any                     | `bare okfq`                | `not applicable` | `2`                     | `empty`                     | `bare usage diagnostic`         |
| `omitted (unresolvable current working directory)` | any                     | `okfq help`                | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq --help`              | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq -h`                  | `not applicable` | `0`                     | `global help`               | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq help <subcommand>`   | `deadlinks`      | `0`                     | `subcommand help`           | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq <subcommand> --help` | `validate`       | `0`                     | `subcommand help`           | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq <subcommand> -h`     | `find`           | `0`                     | `subcommand help`           | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq help <subcommand>`   | `unknown topic`  | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted (unresolvable current working directory)` | any                     | `invalid arguments`        | `not applicable` | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted (unresolvable current working directory)` | any                     | `bare okfq`                | `not applicable` | `2`                     | `empty`                     | `bare usage diagnostic`         |

- In every row, `--bundle path`, `bundle content`, `invocation form`, and `topic` remain unchanged.
- For every `invocation form`, `topic`, `bundle content`, and `--bundle path` level (`existing directory`, `omitted`, `omitted (unresolvable current working directory)`, `missing path`, or `non-directory path` — not only the representative rows shown above), `help` yields the exact same `exit status`, `standard output`, and `standard error`, because `help` never resolves the current working directory or accesses the filesystem.
- `global help` emits UTF-8 text terminated by LF on `standard output` containing the top-level usage synopsis, global flags (`--help`, `-h`, `--version`, `-V`), concise descriptions for all ten supported subcommands (`deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `index`, `search`, `help`, and `version`), and guidance for viewing subcommand help (`okfq help <subcommand>` or `okfq <subcommand> --help`). `okfq help`, `okfq --help`, and `okfq -h` produce byte-for-byte identical `standard output`.
- `subcommand help` emits UTF-8 text terminated by LF on `standard output` for the selected supported `topic`, containing that subcommand's usage synopsis, concise summary, every supported option and positional argument with its default value (plus `--help` and `-h`), and every documented exit status (`0`, `1` where applicable, and `2`) with its meaning:
  - `deadlinks`: synopsis `okfq deadlinks [--bundle <path>]`, `--bundle <path>` defaulting to `.`, read-only in-bundle link and OKF path-field verification summary, and exit statuses `0`, `1`, and `2`.
  - `validate`: synopsis `okfq validate [--bundle <path>]`, `--bundle <path>` defaulting to `.`, read-only OKF v0.3 bundle conformance summary, and exit statuses `0`, `1`, and `2`.
  - `format`: synopsis `okfq format [--bundle <path>] [--check]`, `--bundle <path>` defaulting to `.` and `--check` switching from in-place formatting (`write` mode) to read-only verification (`check` mode), YAML 1.2 frontmatter and UAX #11-aligned Markdown formatting summary, and exit statuses `0`, `1`, and `2`.
  - `find`: synopsis `okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]`, `--bundle <path>` defaulting to `.` and all filter options with defaults, read-only sorted concept listing summary, and exit statuses `0` and `2`.
  - `links`: synopsis `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`, `--bundle <path>` defaulting to `.`, required `<concept>`, `--depth <n>` defaulting to `1`, `--direction <dir>` defaulting to `both`, and `--edge <kind>` defaulting to `all`, read-only concept-to-concept graph traversal summary, and exit statuses `0` and `2`.
  - `toc`: synopsis `okfq toc [--bundle <path>] [<subdir>] [--depth <n>]`, `--bundle <path>` defaulting to `.`, optional `<subdir>` defaulting to the bundle root, and optional `--depth <n>` defaulting to unlimited expansion, read-only nested Markdown table-of-contents summary, and exit statuses `0` and `2`.
  - `index`: synopsis `okfq index [--bundle <path>] [--force]`, `--bundle <path>` defaulting to `.` and optional `--force` defaulting to disabled, per-bundle Japanese and English BM25 search index build summary, and exit statuses `0` and `2`.
  - `search`: synopsis `okfq search [--bundle <path>] <query> [--limit <n>]`, `--bundle <path>` defaulting to `.`, required `<query>`, and `--limit <n>` defaulting to `20`, read-only weighted Japanese and English BM25 search summary, and exit statuses `0` and `2`.
  - `help`: synopses `okfq help [<subcommand>]`, `okfq --help`, `okfq -h`, `okfq <subcommand> --help`, and `okfq <subcommand> -h`, optional `<subcommand>` defaulting to global help, filesystem-independent CLI help summary, and exit statuses `0` and `2`.
  - `version`: synopses `okfq version`, `okfq --version`, and `okfq -V`, no options or positional arguments beyond `--help` and `-h`, filesystem-independent semantic version display summary, and exit statuses `0` and `2`.
  - For each supported `topic`, `okfq help <subcommand>`, `okfq <subcommand> --help`, and `okfq <subcommand> -h` produce byte-for-byte identical `standard output`.
- `invalid invocation diagnostic` writes UTF-8 text terminated by LF to `standard error` (with `standard output` `empty` and `exit status` `2`): for `unknown topic`, the diagnostic names the unrecognized subcommand topic and guides the caller to `okfq help`; for `invalid arguments`, the diagnostic names the offending unexpected argument or flag and guides the caller to `okfq help`.
- `bare usage diagnostic` writes UTF-8 text terminated by LF to `standard error` (with `standard output` `empty` and `exit status` `2`), reporting the missing subcommand, showing top-level usage, and guiding the caller to `okfq help`.
- Filesystem independence and repeatability: every invocation never reads, creates, modifies, or deletes any file or directory, never requires `--bundle`, and never resolves the current working directory; repeated invocations with the same `invocation form` and `topic` produce byte-for-byte identical `standard output`, `standard error`, and `exit status`.

## Requirements

- **`REQ-HLP-01` (Global help invocation and content):** Invoking `okfq help`, `okfq --help`, or `okfq -h` produces byte-for-byte identical `global help` (top-level usage synopsis, global flags `--help`, `-h`, `--version`, and `-V`, concise descriptions for all ten supported subcommands `deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `index`, `search`, `help`, and `version`, and guidance for viewing subcommand help) on `standard output` with `standard error` `empty` and `exit status` `0`.
- **`REQ-HLP-02` (Subcommand help invocation and content):** Invoking `okfq help <subcommand>`, `okfq <subcommand> --help`, or `okfq <subcommand> -h` for any supported `topic` (`deadlinks`, `validate`, `format`, `find`, `links`, `toc`, `index`, `search`, `help`, or `version`, including `okfq help --help` and `okfq help -h` for `help`) produces byte-for-byte identical `subcommand help` (usage synopsis, concise summary, every supported option and positional argument with its default value, and every documented exit status with its meaning) on `standard output` with `standard error` `empty` and `exit status` `0`.
- **`REQ-HLP-03` (Rejection of unknown help topics and unexpected arguments):** Invoking `help` with `topic` `unknown topic` (`okfq help <unknown>`, `okfq <unknown> --help`, or `okfq <unknown> -h`, matched case-sensitively) or with `invocation form` `invalid arguments` produces `exit status` `2`, `standard output` `empty`, and `standard error` `invalid invocation diagnostic` naming the unrecognized subcommand topic or offending unexpected argument or flag and guiding the caller to `okfq help`, without panicking.
- **`REQ-HLP-04` (Bare `okfq` usage diagnostic):** Invoking `help` with `invocation form` `bare okfq` produces `exit status` `2`, `standard output` `empty`, and `standard error` `bare usage diagnostic` reporting the missing subcommand, showing top-level usage, and guiding the caller to `okfq help`.
- **`REQ-HLP-05` (Strict standard output and standard error routing):** Every valid `help` invocation writes exclusively to `standard output` with `standard error` `empty` (`exit status` `0`), and every invalid invocation or `bare okfq` writes exclusively to `standard error` with `standard output` `empty` (`exit status` `2`).
- **`REQ-HLP-06` (Filesystem and working-directory independence):** `help` never reads, creates, modifies, or deletes any file or directory, never requires `--bundle`, and produces the same `exit status`, `standard output`, and `standard error` across every `--bundle path` and `bundle content` level, including `omitted (unresolvable current working directory)`.
- **`REQ-HLP-07` (Deterministic and repeatable execution):** Repeated invocations of `help` with the same `invocation form` and `topic` produce byte-for-byte identical LF-terminated `standard output`, `standard error`, and `exit status` regardless of `--bundle path` and `bundle content`.
