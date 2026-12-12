---
type: Use Case
title: Format an OKF Bundle
description: Developer formats an OKF bundle in place or checks bundle formatting read-only by running format with --bundle or against the current working directory when --bundle is omitted.
tags: [okfq, use-case, format, markdown, yaml]
---

# Format an OKF Bundle

## Use Case

A [`Developer`](../actors/developer.md) formats an OKF bundle on the local filesystem or checks its formatting read-only by running [`format`](../behaviors/format.md) with `--bundle <path>` or against the current working directory (`.`) when `--bundle` is omitted, in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

- **Actor:** [`Developer`](../actors/developer.md) (for example, `alice`), invoking `okfq format [--bundle <path>] [--check]` from a command-line shell.
- **Goal:** Format every in-bundle `.md` file (YAML 1.2 frontmatter and Markdown bodies including East-Asian-width-aligned GFM tables) under the selected bundle root (`<path>` when `--bundle <path>` is provided, or the current working directory (`.`) when `--bundle` is omitted) in `write` mode, or verify without modifying files that every in-bundle `.md` file is already formatted in `check` mode (`--check`), and read the reported `Exit status` and `Findings`.

## Factors and Levels

State factors and levels are defined in [`format`](../behaviors/format.md); level definitions, guards, preconditions, and expected values live there and are not repeated here.

| Factor | Levels |
| --- | --- |
| `--bundle path` | `existing directory`, `omitted`, `omitted (unresolvable current working directory)`, `missing path`, `non-directory path` |
| `Mode` | `write`, `check` |
| `Bundle files` | `not applicable`, `already formatted`, `needs frontmatter formatting`, `needs Markdown body formatting`, `needs GFM table alignment`, `needs frontmatter and GFM table formatting`, `already formatted with non-Markdown asset`, `already formatted with dot-path`, `already formatted with external-target symbolic link`, `invalid YAML frontmatter`, `duplicate frontmatter keys`, `illegal reserved-file frontmatter`, `needs formatting and invalid YAML frontmatter`, `unreadable file`, `unwritable file needing formatting` |
| `Exit status` | `not run`, `0`, `1`, `2` |
| `Findings` | `not run`, `no findings`, `unformatted files`, `formatting errors`, `unformatted files and formatting errors`, `operational error` |

- [`Developer`](../actors/developer.md) (`alice`) is the flow subject and not a state factor of [`format`](../behaviors/format.md), because `okfq` does not vary behavior by developer identity.

## Flow

| Subject | Starting state (`--bundle path`; `Mode`; `Bundle files`; `Exit status`; `Findings`) | Behavior sequence | Expected ending state (`--bundle path`; `Mode`; `Bundle files`; `Exit status`; `Findings`) |
| --- | --- | --- | --- |
| `alice` | `existing directory` (`./docs`); `write`; `already formatted`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `needs frontmatter and GFM table formatting`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `needs Markdown body formatting`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `already formatted with non-Markdown asset`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted with non-Markdown asset`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `already formatted with dot-path`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted with dot-path`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `already formatted with external-target symbolic link`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted with external-target symbolic link`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `write`; `invalid YAML frontmatter`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `invalid YAML frontmatter`; `1`; `formatting errors` |
| `alice` | `existing directory` (`./docs`); `write`; `duplicate frontmatter keys`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `duplicate frontmatter keys`; `1`; `formatting errors` |
| `alice` | `existing directory` (`./docs`); `write`; `illegal reserved-file frontmatter`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `illegal reserved-file frontmatter`; `1`; `formatting errors` |
| `alice` | `omitted` (current working directory `./docs`); `write`; `needs frontmatter and GFM table formatting`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `write`; `already formatted`; `0`; `no findings` |
| `alice` | `omitted` (current working directory `./docs`); `write`; `invalid YAML frontmatter`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `write`; `invalid YAML frontmatter`; `1`; `formatting errors` |
| `alice` | `existing directory` (`./docs`); `write`; `needs frontmatter and GFM table formatting`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs`) -> [`format`](../behaviors/format.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `write`; `already formatted`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `check`; `already formatted`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs --check`) | `existing directory` (`./docs`); `check`; `already formatted`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `check`; `needs GFM table alignment`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs --check`) | `existing directory` (`./docs`); `check`; `needs GFM table alignment`; `1`; `unformatted files` |
| `alice` | `existing directory` (`./docs`); `check`; `needs formatting and invalid YAML frontmatter`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs --check`) | `existing directory` (`./docs`); `check`; `needs formatting and invalid YAML frontmatter`; `1`; `unformatted files and formatting errors` |
| `alice` | `omitted` (current working directory `./docs`); `check`; `needs GFM table alignment`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle` omitted, `--check`) | `omitted` (current working directory `./docs`); `check`; `needs GFM table alignment`; `1`; `unformatted files` |
| `alice` | `existing directory` (`./docs`); `check`; `needs GFM table alignment`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./docs --check`) -> [`format`](../behaviors/format.md) (`--bundle ./docs --check`) | `existing directory` (`./docs`); `check`; `needs GFM table alignment`; `1`; `unformatted files` |
| `alice` | `missing path` (`./no-such-bundle`); `write`; `not applicable`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./no-such-bundle`) | `missing path` (`./no-such-bundle`); `write`; `not applicable`; `2`; `operational error` |
| `alice` | `non-directory path` (`./README.md`); `write`; `not applicable`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./README.md`) | `non-directory path` (`./README.md`); `write`; `not applicable`; `2`; `operational error` |
| `alice` | `omitted (unresolvable current working directory)`; `write`; `not applicable`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle` omitted) | `omitted (unresolvable current working directory)`; `write`; `not applicable`; `2`; `operational error` |
| `alice` | `missing path` (`./no-such-bundle`); `check`; `not applicable`; `not run`; `not run` | [`format`](../behaviors/format.md) (`--bundle ./no-such-bundle --check`) | `missing path` (`./no-such-bundle`); `check`; `not applicable`; `2`; `operational error` |

- Each flow starts with `Exit status` = `not run` and `Findings` = `not run`, satisfies the guards and preconditions of [`format`](../behaviors/format.md) at every step, and leaves `--bundle path` and `Mode` unchanged.
- In the repeated `write` mode flow, the first step transitions `Bundle files` from `needs frontmatter and GFM table formatting` to `already formatted` with `Exit status` `0` and `no findings`, and the second step runs [`format`](../behaviors/format.md) against the already formatted bundle, writing zero files and yielding `already formatted`, `0`, and `no findings`.
- In every `check` mode flow (including the repeated `check` mode flow), `Bundle files` remains unchanged because `check` mode is strictly read-only.

## Requirements

- **`REQ-FMT-01` (Bundle root selection and mode selection via `--bundle` and `--check`):** A [`Developer`](../actors/developer.md) can run `okfq format [--bundle <path>] [--check]` from a command-line shell, passing optional `--bundle <path>` against any path `<path>` on the local filesystem as the bundle root or omitting `--bundle` to default to the current working directory (`.`) as the bundle root (equivalent to `--bundle .`), selecting `write` mode when `--check` is absent and `check` mode when `--check` is present; when `--bundle path` is `missing path`, `non-directory path`, or `omitted (unresolvable current working directory)`, or when a bundle I/O error occurs (`unreadable file` or `unwritable file needing formatting` in `write` mode), `okfq` exits with `Exit status` `2` and reports an `operational error`.
- **`REQ-FMT-02` (Canonical YAML 1.2 frontmatter formatting and error rejection):** For every in-bundle `.md` file with frontmatter under the selected bundle root, `okfq` parses valid YAML 1.2 core-schema mappings and emits normalized YAML 1.2 in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and [`format`](../behaviors/format.md), preserving mapping key order, string quoting for number-, boolean-, and timestamp-like values, and all unknown and extension (`x-*`) keys; files without frontmatter have only their Markdown body formatted without creating frontmatter; files with `invalid YAML frontmatter`, `duplicate frontmatter keys`, or `illegal reserved-file frontmatter` are rejected as `formatting errors` with `Exit status` `1` without modifying those files.
- **`REQ-FMT-03` (Safe Markdown body normalization and UAX #11 GFM table alignment):** For every in-bundle `.md` file under the selected bundle root, `okfq` applies safe minimal Markdown body normalization and aligns GFM table columns by Unicode UAX #11 East Asian Width in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and [`format`](../behaviors/format.md), preserving original unordered and ordered list markers, fenced and indented code blocks verbatim, link URLs, alignment markers, escaped pipes, inline code spans, and footnote definitions and references.
- **`REQ-FMT-04` (Strict idempotency and minimal writes in `write` mode):** Formatting any valid in-bundle `.md` file with [`format`](../behaviors/format.md) is strictly idempotent (`format(format(doc)) == format(doc)`), and `write` mode overwrites an in-bundle `.md` file only when formatting succeeds for that file and the formatted bytes differ from the existing bytes, so repeated `write` mode invocations against an already formatted bundle write zero files and exit with `Exit status` `0` and `no findings`.
- **`REQ-FMT-05` (Strictly read-only `check` mode):** Running `okfq format [--bundle <path>] --check` never creates, modifies, or deletes any file under the selected bundle root, exits with `Exit status` `0` and `no findings` when every in-bundle `.md` file is already formatted, and exits with `Exit status` `1` reporting `unformatted files`, `formatting errors`, or `unformatted files and formatting errors` otherwise, per [`format`](../behaviors/format.md).
- **`REQ-FMT-06` (Actionable formatting and operational diagnostics):** Each finding in `unformatted files` reported by [`format`](../behaviors/format.md) identifies the bundle-relative file path, each finding in `formatting errors` identifies the bundle-relative file path and cause, and each `operational error` identifies `--bundle path` (and the failing bundle-relative file path for an I/O error, or the unresolvable current working directory when `--bundle` is omitted) on standard error so a [`Developer`](../actors/developer.md) can locate the cause directly from command output.
- **`REQ-FMT-07` (Bundle-root read and write boundary):** `okfq` reads and, in `write` mode, writes only in-bundle `.md` files under the selected bundle root (`--bundle path`), excludes dot-paths, symbolic links pointing outside the bundle root, and non-`.md` assets in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md), and never creates, modifies, or deletes any file outside the bundle root or any non-`.md` asset.
