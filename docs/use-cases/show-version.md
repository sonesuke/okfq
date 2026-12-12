---
type: Use Case
title: Show Installed Version of okfq
description: Developer displays the installed okfq semantic version on standard output without accessing the filesystem by running version, --version, or -V.
tags: [okfq, use-case, version, cli]
---

# Show Installed Version of okfq

## Use Case

A [`Developer`](../actors/developer.md) inspects the installed `okfq` semantic version from a command-line shell without inspecting `Cargo.toml` or accessing the filesystem, by running [`version`](../behaviors/version.md) via `okfq version`, `okfq --version`, or `okfq -V` (and views `version` subcommand help via `okfq version --help` or `okfq version -h`).

- **Actor:** [`Developer`](../actors/developer.md) (for example, `alice`), invoking `okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`, or `okfq version -h` from a command-line shell.
- **Goal:** Obtain the deterministic single-line semantic version `okfq <version>` (or `version` subcommand help on `--help` or `-h`) on standard output with empty standard error and `Exit status` `0` without reading or modifying files or requiring a resolvable current working directory, and receive an actionable diagnostic on standard error with empty standard output and `Exit status` `2` on invalid invocations.

## Factors and Levels

State factors and levels are defined in [`version`](../behaviors/version.md); level definitions, guards, preconditions, and expected values live there and are not repeated here.

| Factor | Levels |
| --- | --- |
| `Invocation form` | `okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`, `okfq version -h`, `invalid arguments` |
| `Working directory` | `existing directory`, `unresolvable current working directory` |
| `Exit status` | `not run`, `0`, `2` |
| `Standard output` | `not run`, `version line`, `subcommand help`, `empty` |
| `Standard error` | `not run`, `empty`, `invalid invocation diagnostic` |

- [`Developer`](../actors/developer.md) (`alice`) is the flow subject and not a state factor of [`version`](../behaviors/version.md), because `okfq` does not vary behavior by developer identity.

## Flow

| Subject | Starting state (`Invocation form`; `Working directory`; `Exit status`; `Standard output`; `Standard error`) | Behavior sequence | Expected ending state (`Invocation form`; `Working directory`; `Exit status`; `Standard output`; `Standard error`) |
| --- | --- | --- | --- |
| `alice` | `okfq version`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version`) | `okfq version`; `existing directory`; `0`; `version line`; `empty` |
| `alice` | `okfq --version`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq --version`) | `okfq --version`; `existing directory`; `0`; `version line`; `empty` |
| `alice` | `okfq -V`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq -V`) | `okfq -V`; `existing directory`; `0`; `version line`; `empty` |
| `alice` | `okfq version --help`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version --help`) | `okfq version --help`; `existing directory`; `0`; `subcommand help`; `empty` |
| `alice` | `okfq version -h`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version -h`) | `okfq version -h`; `existing directory`; `0`; `subcommand help`; `empty` |
| `alice` | `okfq version`; `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version`) | `okfq version`; `unresolvable current working directory`; `0`; `version line`; `empty` |
| `alice` | `okfq --version`; `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq --version`) | `okfq --version`; `unresolvable current working directory`; `0`; `version line`; `empty` |
| `alice` | `okfq -V`; `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq -V`) | `okfq -V`; `unresolvable current working directory`; `0`; `version line`; `empty` |
| `alice` | `okfq version --help`; `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version --help`) | `okfq version --help`; `unresolvable current working directory`; `0`; `subcommand help`; `empty` |
| `alice` | `okfq version -h`; `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version -h`) | `okfq version -h`; `unresolvable current working directory`; `0`; `subcommand help`; `empty` |
| `alice` | `invalid arguments` (`okfq version extra`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version extra`) | `invalid arguments` (`okfq version extra`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq --version extra`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq --version extra`) | `invalid arguments` (`okfq --version extra`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq -V extra`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq -V extra`) | `invalid arguments` (`okfq -V extra`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq version --bundle ./docs`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version --bundle ./docs`) | `invalid arguments` (`okfq version --bundle ./docs`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq --version --help`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq --version --help`) | `invalid arguments` (`okfq --version --help`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq version --help extra`); `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version --help extra`) | `invalid arguments` (`okfq version --help extra`); `existing directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `invalid arguments` (`okfq version extra`); `unresolvable current working directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version extra`) | `invalid arguments` (`okfq version extra`); `unresolvable current working directory`; `2`; `empty`; `invalid invocation diagnostic` |
| `alice` | `okfq version`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq version`) -> [`version`](../behaviors/version.md) (`okfq version`) | `okfq version`; `existing directory`; `0`; `version line`; `empty` |
| `alice` | `okfq --version`; `existing directory`; `not run`; `not run`; `not run` | [`version`](../behaviors/version.md) (`okfq --version`) -> [`version`](../behaviors/version.md) (`okfq --version`) | `okfq --version`; `existing directory`; `0`; `version line`; `empty` |

- Each flow starts with `Exit status` = `not run`, `Standard output` = `not run`, and `Standard error` = `not run`, satisfies the guards and preconditions of [`version`](../behaviors/version.md) at every step, and leaves `Invocation form` and `Working directory` unchanged.
- The version display flows cover `okfq version`, `okfq --version`, and `okfq -V` under both `existing directory` and `unresolvable current working directory`, verifying byte-for-byte identical `version line` (`okfq <version>`) on standard output with empty standard error and `Exit status` `0`.
- The subcommand help flag flows cover `okfq version --help` and `okfq version -h` under both `existing directory` and `unresolvable current working directory`, verifying `version` `subcommand help` on standard output with empty standard error and `Exit status` `0`.
- The invalid invocation flows cover `invalid arguments` (extra positional arguments and unexpected flags on `okfq version`, `okfq --version`, `okfq -V`, and `okfq version --help`) under both `existing directory` and `unresolvable current working directory`, verifying `Exit status` `2` with `empty` standard output and `invalid invocation diagnostic` on standard error.
- In the repeated invocation flows, the second step invokes [`version`](../behaviors/version.md) after the first step completes with the same `Invocation form` and overwrites `Exit status`, `Standard output`, and `Standard error` solely from the inputs, producing byte-for-byte identical output.

## Requirements

- **`REQ-VER-01` (Version invocation forms and output format):** A [`Developer`](../actors/developer.md) can run `okfq version`, `okfq --version`, or `okfq -V` (matched case-sensitively) from a command-line shell to receive a byte-for-byte identical single LF-terminated `version line` in the form `okfq <version>` (where `<version>` is the crate's semantic version from `Cargo.toml` package metadata, with no Git commit SHA, build timestamp, or extra text) on `Standard output` with `empty` `Standard error` and `Exit status` `0`, per [`version`](../behaviors/version.md).
- **`REQ-VER-02` (Subcommand help flags on `version`):** A [`Developer`](../actors/developer.md) can run `okfq version --help` or `okfq version -h` from a command-line shell to receive byte-for-byte identical `version` `subcommand help` (matching `okfq help version`) on `Standard output` with `empty` `Standard error` and `Exit status` `0`, per [`version`](../behaviors/version.md) and [`help`](../behaviors/help.md).
- **`REQ-VER-03` (Rejection of unexpected arguments and flags):** When invoked with `invalid arguments` (extra unexpected arguments or flags on any version invocation, such as `okfq version extra`, `okfq --version extra`, `okfq -V extra`, `okfq version --bundle ./docs`, `okfq --version --help`, `okfq -V -h`, or `okfq version --help extra`, or non-UTF-8 extra arguments), `okfq` writes an `invalid invocation diagnostic` naming the offending unexpected argument or flag and guiding the developer to `okfq help` on `Standard error`, leaves `Standard output` `empty`, and exits with `Exit status` `2` without panicking, per [`version`](../behaviors/version.md).
- **`REQ-VER-04` (Strict standard output and standard error routing):** Every valid version invocation (`okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`, `okfq version -h`) writes exclusively to `Standard output` and leaves `Standard error` `empty` (`Exit status` `0`), and every invalid invocation writes exclusively to `Standard error` and leaves `Standard output` `empty` (`Exit status` `2`), per [`version`](../behaviors/version.md).
- **`REQ-VER-05` (Filesystem and working-directory independence):** Every version invocation never reads, creates, modifies, or deletes any file or directory (including `Cargo.toml` at runtime), never requires `--bundle`, and yields the same `Exit status`, `Standard output`, and `Standard error` whether `Working directory` is `existing directory` or `unresolvable current working directory`, per [`version`](../behaviors/version.md).
- **`REQ-VER-06` (Deterministic and repeatable execution):** Repeated invocations of [`version`](../behaviors/version.md) with the same `Invocation form` produce byte-for-byte identical LF-terminated `Standard output`, `Standard error`, and `Exit status` regardless of `Working directory`.
