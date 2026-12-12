---
type: Behavior
title: version
description: Expected behavior of okfq version, --version, and -V for displaying the installed okfq semantic version on standard output without accessing the filesystem, showing version subcommand help on --help and -h, and reporting usage diagnostics on standard error for invalid invocations.
tags:
  - okfq
  - behavior
  - version
  - cli
---

# version

`okfq version`, `okfq --version`, and `okfq -V` display the installed `okfq` semantic version (`okfq <version>`) on standard output without reading or modifying any file or resolving the current working directory. `okfq version --help` and `okfq version -h` display `version` subcommand help on standard output with empty standard error and exit status `0`. Passing unexpected extra arguments or flags writes a diagnostic to standard error, writes nothing to standard output, and exits with status `2`.

## Factors and Levels

| Factor              | Level                                    | Guard                           |
| ------------------- | ---------------------------------------- | ------------------------------- |
| `Invocation form`   | `okfq version`                           | Always valid                    |
| `Invocation form`   | `okfq --version`                         | Always valid                    |
| `Invocation form`   | `okfq -V`                                | Always valid                    |
| `Invocation form`   | `okfq version --help`                    | Always valid                    |
| `Invocation form`   | `okfq version -h`                        | Always valid                    |
| `Invocation form`   | `invalid arguments`                      | Always valid                    |
| `Working directory` | `existing directory`                     | Always valid                    |
| `Working directory` | `unresolvable current working directory` | Always valid                    |
| `Exit status`       | `not run`                                | Initial state before invocation |
| `Exit status`       | `0`                                      | Output state after invocation   |
| `Exit status`       | `2`                                      | Output state after invocation   |
| `Standard output`   | `not run`                                | Initial state before invocation |
| `Standard output`   | `version line`                           | Output state after invocation   |
| `Standard output`   | `subcommand help`                        | Output state after invocation   |
| `Standard output`   | `empty`                                  | Output state after invocation   |
| `Standard error`    | `not run`                                | Initial state before invocation |
| `Standard error`    | `empty`                                  | Output state after invocation   |
| `Standard error`    | `invalid invocation diagnostic`          | Output state after invocation   |

- `Invocation form` levels:
  - `okfq version`, `okfq --version`, and `okfq -V` request the installed `okfq` semantic version with no additional arguments or flags; subcommand and flag matching are case-sensitive (exact `version`, `--version`, and uppercase `-V` only; lowercase `-v`, `--VERSION`, and `VERSION` are not version invocations).
  - `okfq version --help` and `okfq version -h` request `version` subcommand help with no additional arguments or flags, matching `okfq help version`.
  - `invalid arguments` passes any unexpected extra argument or flag on a version invocation, including extra positional arguments (such as `okfq version extra`, `okfq --version extra`, `okfq -V extra`, `okfq version --help extra`, or `okfq version -h extra`), unexpected flags after `version` (such as `okfq version --bundle ./docs`, `okfq version --unknown`, `okfq version --version`, `okfq version -V`, or `okfq version --help --bundle ./docs`), unexpected flags after top-level `--version` or `-V` (such as `okfq --version --help`, `okfq --version -h`, `okfq -V --help`, `okfq -V -h`, `okfq --version -V`, `okfq -V --version`, or `okfq --version --bundle ./docs`), or non-UTF-8 extra arguments (handled without panicking).
- `Working directory` levels:
  - `existing directory` runs from a resolvable current working directory (whether or not it contains an OKF bundle, non-bundle files, or unreadable files).
  - `unresolvable current working directory` runs when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory).
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run`, `Standard output` is `not run`, and `Standard error` is `not run` (when invoked after an earlier command, `version` overwrites `Exit status`, `Standard output`, and `Standard error` solely from `Invocation form` and `Working directory`).

## Expected Values

| Input: `Invocation form` | Input: `Working directory`               | Expected: `Exit status` | Expected: `Standard output` | Expected: `Standard error`      |
| ------------------------ | ---------------------------------------- | ----------------------- | --------------------------- | ------------------------------- |
| `okfq version`           | `existing directory`                     | `0`                     | `version line`              | `empty`                         |
| `okfq --version`         | `existing directory`                     | `0`                     | `version line`              | `empty`                         |
| `okfq -V`                | `existing directory`                     | `0`                     | `version line`              | `empty`                         |
| `okfq version --help`    | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `okfq version -h`        | `existing directory`                     | `0`                     | `subcommand help`           | `empty`                         |
| `invalid arguments`      | `existing directory`                     | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `okfq version`           | `unresolvable current working directory` | `0`                     | `version line`              | `empty`                         |
| `okfq --version`         | `unresolvable current working directory` | `0`                     | `version line`              | `empty`                         |
| `okfq -V`                | `unresolvable current working directory` | `0`                     | `version line`              | `empty`                         |
| `okfq version --help`    | `unresolvable current working directory` | `0`                     | `subcommand help`           | `empty`                         |
| `okfq version -h`        | `unresolvable current working directory` | `0`                     | `subcommand help`           | `empty`                         |
| `invalid arguments`      | `unresolvable current working directory` | `2`                     | `empty`                     | `invalid invocation diagnostic` |

- Every row starts from `Exit status` = `not run`, `Standard output` = `not run`, and `Standard error` = `not run`; in the expected state, `Invocation form` and `Working directory` remain unchanged.
- `version line` writes a single UTF-8 line `okfq <version>` terminated by a single LF (`\n`) to standard output and nothing else, where `<version>` is the `okfq` crate's semantic version from `Cargo.toml` package metadata (embedded at build time without reading files at runtime, with no Git commit SHA, build timestamp, or extra text). `okfq version`, `okfq --version`, and `okfq -V` produce byte-for-byte identical standard output.
- `subcommand help` writes LF-terminated UTF-8 `version` subcommand help to standard output; `okfq version --help`, `okfq version -h`, and `okfq help version` produce byte-for-byte identical standard output.
- `empty` writes zero bytes to the stream.
- `invalid invocation diagnostic` writes UTF-8 text terminated by LF to standard error (with `empty` standard output and `Exit status` = `2`), naming the offending unexpected argument or flag and guiding the developer to `okfq help`.
- Filesystem independence and repeatability: every invocation never reads, creates, modifies, or deletes any file or directory (including `Cargo.toml` at runtime), never requires `--bundle`, and never resolves the current working directory; repeated invocations with the same `Invocation form` produce byte-for-byte identical `Standard output`, `Standard error`, and `Exit status` regardless of `Working directory`.
