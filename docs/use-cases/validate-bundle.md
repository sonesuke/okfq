---
type: Use Case
title: Validate an OKF Bundle
description: Developer validates an OKF bundle by running validate with --bundle or against the current working directory when --bundle is omitted.
tags: [okfq, use-case, validate, conformance]
---

# Validate an OKF Bundle

## Use Case

A [`Developer`](../actors/developer.md) validates an OKF bundle on the local filesystem by running [`validate`](../behaviors/validate.md) with `--bundle <path>` or against the current working directory (`.`) when `--bundle` is omitted, in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

- **Actor:** [`Developer`](../actors/developer.md) (for example, `alice`), invoking `okfq validate [--bundle <path>]` from a command-line shell.
- **Goal:** Determine whether the OKF bundle under the selected bundle root (`<path>` when `--bundle <path>` is provided, or the current working directory (`.`) when `--bundle` is omitted) conforms to [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and read the reported `Exit status` and `Findings` without modifying files in the bundle.

## Factors and Levels

State factors and levels are defined in [`validate`](../behaviors/validate.md); level definitions, guards, preconditions, and expected values live there and are not repeated here.

| Factor | Levels |
| --- | --- |
| `--bundle path` | `existing directory`, `omitted`, `omitted (unresolvable current working directory)`, `missing path`, `non-directory path` |
| `Bundle content` | `not applicable`, `conformant`, `conformant with unknown type`, `conformant with extension keys`, `conformant with broken links`, `conformant with dot-path`, `conformant with external-target symbolic link`, `non-concept .md file`, `missing required entry key`, `malformed timestamp or field shape`, `unknown vocabulary value`, `invalid YAML frontmatter`, `duplicate frontmatter keys`, `invalid subdirectory index.md`, `invalid log.md`, `conformance error and warning` |
| `Exit status` | `not run`, `0`, `1`, `2` |
| `Findings` | `not run`, `no findings`, `warnings only`, `conformance errors`, `conformance errors and warnings`, `operational error` |

- [`Developer`](../actors/developer.md) (`alice`) is the flow subject and not a state factor of [`validate`](../behaviors/validate.md), because `okfq` does not vary behavior by developer identity.

## Flow

| Subject | Starting state (`--bundle path`; `Bundle content`; `Exit status`; `Findings`) | Behavior sequence | Expected ending state (`--bundle path`; `Bundle content`; `Exit status`; `Findings`) |
| --- | --- | --- | --- |
| `alice` | `existing directory` (`./docs`); `conformant`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `conformant`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `conformant with broken links`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `conformant with broken links`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `conformant with dot-path`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `conformant with dot-path`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `non-concept .md file`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `non-concept .md file`; `0`; `warnings only` |
| `alice` | `existing directory` (`./docs`); `malformed timestamp or field shape`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `malformed timestamp or field shape`; `0`; `warnings only` |
| `alice` | `existing directory` (`./docs`); `invalid YAML frontmatter`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `invalid YAML frontmatter`; `1`; `conformance errors` |
| `alice` | `existing directory` (`./docs`); `duplicate frontmatter keys`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `duplicate frontmatter keys`; `1`; `conformance errors` |
| `alice` | `existing directory` (`./docs`); `conformance error and warning`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `conformance error and warning`; `1`; `conformance errors and warnings` |
| `alice` | `missing path` (`./no-such-bundle`); `not applicable`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./no-such-bundle`) | `missing path` (`./no-such-bundle`); `not applicable`; `2`; `operational error` |
| `alice` | `non-directory path` (`./README.md`); `not applicable`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./README.md`) | `non-directory path` (`./README.md`); `not applicable`; `2`; `operational error` |
| `alice` | `omitted` (current working directory `./docs`); `conformant`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `conformant`; `0`; `no findings` |
| `alice` | `omitted` (current working directory `./docs`); `non-concept .md file`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `non-concept .md file`; `0`; `warnings only` |
| `alice` | `omitted` (current working directory `./docs`); `invalid YAML frontmatter`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `invalid YAML frontmatter`; `1`; `conformance errors` |
| `alice` | `omitted (unresolvable current working directory)`; `not applicable`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle` omitted) | `omitted (unresolvable current working directory)`; `not applicable`; `2`; `operational error` |
| `alice` | `existing directory` (`./docs`); `conformant`; `not run`; `not run` | [`validate`](../behaviors/validate.md) (`--bundle ./docs`) -> [`validate`](../behaviors/validate.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `conformant`; `0`; `no findings` |

- Each flow starts with `Exit status` = `not run` and `Findings` = `not run`, satisfies the guards and preconditions of [`validate`](../behaviors/validate.md) at every step, and leaves `--bundle path` and `Bundle content` unchanged.
- In the repeated invocation flow, the second step invokes [`validate`](../behaviors/validate.md) after the first step completes and overwrites `Exit status` and `Findings` solely from the unchanged `--bundle path` and `Bundle content`.

## Requirements

- **`REQ-VAL-01` (Bundle root selection via `--bundle`):** A [`Developer`](../actors/developer.md) can run `okfq validate [--bundle <path>]` from a command-line shell, passing optional `--bundle <path>` against any path `<path>` on the local filesystem as the bundle root or omitting `--bundle` to default to the current working directory (`.`) as the bundle root (equivalent to `--bundle .`); when `--bundle path` is `missing path`, `non-directory path`, or `omitted (unresolvable current working directory)`, `okfq` exits with `Exit status` `2` and reports an `operational error`.
- **`REQ-VAL-02` (OKF v0.3 bundle conformance check):** When `--bundle path` is `existing directory` or `omitted`, `okfq` checks `Bundle content` according to [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and [`validate`](../behaviors/validate.md), exiting with `Exit status` `0` for every conformant `Bundle content` level and exiting with `Exit status` `1` whenever any conformance error is present.
- **`REQ-VAL-03` (Separation of warnings from conformance errors):** When `Bundle content` is conformant under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and triggers warnings, `okfq` reports `warnings only` with `Exit status` `0`; when conformance errors and warnings occur together, `okfq` reports `conformance errors and warnings` with `Exit status` `1`.
- **`REQ-VAL-04` (Actionable diagnostic reporting):** Each conformance error or warning finding reported by [`validate`](../behaviors/validate.md) identifies the bundle-relative file path, severity, and rule involved, and each `operational error` identifies `--bundle path` (or the unresolvable current working directory when `--bundle` is omitted) on standard error so a [`Developer`](../actors/developer.md) can locate the cause directly from command output.
- **`REQ-VAL-05` (Bundle-root read boundary):** `okfq` reads only in-bundle files under the selected bundle root (`--bundle path`) and excludes dot-paths and symbolic links pointing outside the bundle root in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).
- **`REQ-VAL-06` (Read-only and repeatable execution):** Running `okfq validate [--bundle <path>]` does not create, modify, or delete any file under the selected bundle root (`--bundle path`), and repeated invocations against unchanged `--bundle path` and `Bundle content` produce identical `Exit status` and `Findings`.
