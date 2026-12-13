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

`version` operates on the shared system state (`--bundle path`, `bundle content`, `exit status`, `standard output`, `standard error`) defined in [Shared System State](index.md), and takes one argument factor: `invocation form`. Shared definitions for `--bundle path`, `bundle content`, `exit status`, and the base levels `not run` and `empty` live in [Shared System State](index.md). Because `version` never reads or modifies the filesystem and never resolves the current working directory, it accepts any level of `--bundle path` and `bundle content` without narrowing and produces `exit status` `0` or `2`. The tables below define only the narrowed output/error levels and argument factor used by `version`.

### State factor: `standard output`

Includes `not run` and `empty` from [Shared System State](index.md) and the following levels:

| Level             | Meaning                                                                                                                                                              |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version line`    | Single LF-terminated UTF-8 line `okfq <version>` where `<version>` is the `okfq` crate's semantic version embedded from `Cargo.toml` package metadata at build time. |
| `subcommand help` | LF-terminated UTF-8 `version` subcommand help text matching `okfq help version`.                                                                                     |

### State factor: `standard error`

Includes `not run` and `empty` from [Shared System State](index.md) and the following level:

| Level                           | Meaning                                                                                                                |
| ------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `invalid invocation diagnostic` | LF-terminated UTF-8 diagnostic naming the offending unexpected argument or flag and guiding the caller to `okfq help`. |

### Argument factor: `invocation form`

| Level                 | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `okfq version`        | Requests the installed `okfq` semantic version with no additional arguments or flags (exact case-sensitive `version`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `okfq --version`      | Requests the installed `okfq` semantic version via `--version` with no additional arguments or flags (exact case-sensitive `--version`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `okfq -V`             | Requests the installed `okfq` semantic version via `-V` with no additional arguments or flags (exact case-sensitive uppercase `-V`; lowercase `-v`, `--VERSION`, and `VERSION` are not version invocations).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `okfq version --help` | Requests `version` subcommand help via `--help` with no additional arguments or flags.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `okfq version -h`     | Requests `version` subcommand help via `-h` with no additional arguments or flags.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `invalid arguments`   | Unexpected extra argument or flag on any version invocation, including extra positional arguments (`okfq version extra`, `okfq --version extra`, `okfq -V extra`, `okfq version --help extra`, `okfq version -h extra`), unexpected flags after `version` (`okfq version --bundle ./docs`, `okfq version --quiet`, `okfq version --format json`, `okfq version --unknown`, `okfq version --version`, `okfq version -V`, `okfq version --help --bundle ./docs`), unexpected flags after `--version` or `-V` (`okfq --version --help`, `okfq --version -h`, `okfq -V --help`, `okfq -V -h`, `okfq --version -V`, `okfq -V --version`, `okfq --version --bundle ./docs`, `okfq --version --quiet`, `okfq --version --format json`, `okfq -V --quiet`, `okfq -V --format json`), or non-UTF-8 extra arguments (handled without panicking). |

## Guard

| Operation | `--bundle path` | `bundle content` | `invocation form`                                                                                          | `exit status`            | `standard output`             | `standard error`             |
| --------- | --------------- | ---------------- | ---------------------------------------------------------------------------------------------------------- | ------------------------ | ----------------------------- | ---------------------------- |
| `version` | any             | any              | `okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`, `okfq version -h`, `invalid arguments` | `not run`, `0`, `1`, `2` | `not run` or any output level | `not run` or any error level |

- `version` may run from initial state (`exit status` = `not run`, `standard output` = `not run`, `standard error` = `not run`) or after an earlier operation; it overwrites `exit status`, `standard output`, and `standard error` solely from `invocation form`.

## Expected Values

### Operation: `version`

| Input: `--bundle path`                             | Input: `bundle content` | Input: `invocation form` | Expected: `exit status` | Expected: `standard output` | Expected: `standard error`      |
| -------------------------------------------------- | ----------------------- | ------------------------ | ----------------------- | --------------------------- | ------------------------------- |
| `omitted`                                          | any                     | `okfq version`           | `0`                     | `version line`              | `empty`                         |
| `omitted`                                          | any                     | `okfq --version`         | `0`                     | `version line`              | `empty`                         |
| `omitted`                                          | any                     | `okfq -V`                | `0`                     | `version line`              | `empty`                         |
| `omitted`                                          | any                     | `okfq version --help`    | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `okfq version -h`        | `0`                     | `subcommand help`           | `empty`                         |
| `omitted`                                          | any                     | `invalid arguments`      | `2`                     | `empty`                     | `invalid invocation diagnostic` |
| `omitted (unresolvable current working directory)` | any                     | `okfq version`           | `0`                     | `version line`              | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq --version`         | `0`                     | `version line`              | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq -V`                | `0`                     | `version line`              | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq version --help`    | `0`                     | `subcommand help`           | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `okfq version -h`        | `0`                     | `subcommand help`           | `empty`                         |
| `omitted (unresolvable current working directory)` | any                     | `invalid arguments`      | `2`                     | `empty`                     | `invalid invocation diagnostic` |

- In every row, `--bundle path`, `bundle content`, and `invocation form` remain unchanged.
- For every `invocation form`, `bundle content`, and `--bundle path` level (`existing directory`, `omitted`, `omitted (unresolvable current working directory)`, `missing path`, or `non-directory path` — not only the representative rows shown above), `version` yields the exact same `exit status`, `standard output`, and `standard error`, because `version` never resolves the current working directory or accesses the filesystem.
- `version line` writes a single UTF-8 line `okfq <version>` terminated by a single LF (`\n`) to `standard output` and nothing else, where `<version>` is the `okfq` crate's semantic version from `Cargo.toml` package metadata (embedded at build time without reading files at runtime, with no Git commit SHA, build timestamp, or extra text). `okfq version`, `okfq --version`, and `okfq -V` produce byte-for-byte identical `standard output`.
- `subcommand help` writes LF-terminated UTF-8 `version` subcommand help to `standard output`; `okfq version --help`, `okfq version -h`, and `okfq help version` produce byte-for-byte identical `standard output`.
- `invalid invocation diagnostic` writes UTF-8 text terminated by LF to `standard error` (with `standard output` `empty` and `exit status` `2`), naming the offending unexpected argument or flag and guiding the caller to `okfq help`.
- Filesystem independence and repeatability: every invocation never reads, creates, modifies, or deletes any file or directory (including `Cargo.toml` at runtime), never requires `--bundle`, and never resolves the current working directory; repeated invocations with the same `invocation form` produce byte-for-byte identical `standard output`, `standard error`, and `exit status` regardless of `--bundle path` and `bundle content`.

## Requirements

- **`REQ-VER-01` (Version invocation forms and output format):** Invoking `okfq version`, `okfq --version`, or `okfq -V` (matched case-sensitively) produces a byte-for-byte identical single LF-terminated `version line` in the form `okfq <version>` (the crate's semantic version from `Cargo.toml` package metadata, with no Git commit SHA, build timestamp, or extra text) on `standard output`, `standard error` `empty`, and `exit status` `0`.
- **`REQ-VER-02` (Subcommand help flags on `version`):** Invoking `okfq version --help` or `okfq version -h` produces byte-for-byte identical `subcommand help` (matching `okfq help version`) on `standard output`, `standard error` `empty`, and `exit status` `0`.
- **`REQ-VER-03` (Rejection of unexpected arguments and flags):** Invoking `version` with `invocation form` `invalid arguments` (including non-UTF-8 extra arguments) produces `exit status` `2`, `standard output` `empty`, and `standard error` `invalid invocation diagnostic` naming the offending unexpected argument or flag and guiding the caller to `okfq help`, without panicking.
- **`REQ-VER-04` (Strict standard output and standard error routing):** Every valid `version` invocation (`okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`, `okfq version -h`) writes exclusively to `standard output` with `standard error` `empty` (`exit status` `0`), and every `invalid arguments` invocation writes exclusively to `standard error` with `standard output` `empty` (`exit status` `2`).
- **`REQ-VER-05` (Filesystem and working-directory independence):** `version` never reads, creates, modifies, or deletes any file or directory (including `Cargo.toml` at runtime), never requires `--bundle`, and produces the same `exit status`, `standard output`, and `standard error` across every `--bundle path` and `bundle content` level, including `omitted (unresolvable current working directory)`.
- **`REQ-VER-06` (Deterministic and repeatable execution):** Repeated invocations of `version` with the same `invocation form` produce byte-for-byte identical LF-terminated `standard output`, `standard error`, and `exit status` regardless of `--bundle path` and `bundle content`.
