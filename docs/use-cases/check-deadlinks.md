---
type: Use Case
title: Check an OKF Bundle for Broken Links
description: Developer checks an OKF bundle for broken links by running deadlinks with --bundle or against the current working directory when --bundle is omitted.
tags: [okfq, use-case, deadlinks, links]
---

# Check an OKF Bundle for Broken Links

## Use Case

A [`Developer`](../actors/developer.md) checks an OKF bundle on the local filesystem for broken links by running [`deadlinks`](../behaviors/deadlinks.md) with `--bundle <path>` or against the current working directory (`.`) when `--bundle` is omitted, in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

- **Actor:** [`Developer`](../actors/developer.md) (for example, `alice`), invoking `okfq deadlinks [--bundle <path>]` from a command-line shell.
- **Goal:** Identify every broken in-bundle Markdown link and OKF path field under the selected bundle root (`<path>` when `--bundle <path>` is provided, or the current working directory (`.`) when `--bundle` is omitted), while ignoring external references and leaving all files in the bundle unchanged.

## Factors and Levels

State factors and levels are defined in [`deadlinks`](../behaviors/deadlinks.md); level definitions, guards, preconditions, and expected values live there and are not repeated here.

| Factor | Levels |
| --- | --- |
| `--bundle path` | `existing directory`, `omitted`, `omitted (unresolvable current working directory)`, `missing path`, `non-directory path` |
| `Bundle references` | `not applicable`, `no references`, `valid root-relative targets`, `valid file-relative targets`, `valid percent-encoded targets`, `external URLs`, `scope descriptors`, `paths resolving outside bundle root`, `excluded dot-path with broken reference`, `excluded external-target symbolic link with broken reference`, `broken Markdown link target`, `broken OKF path field target`, `case-mismatched target`, `percent-decoded missing target`, `target inside dot-path`, `mixed valid, external, and broken targets` |
| `Exit status` | `not run`, `0`, `1`, `2` |
| `Findings` | `not run`, `no findings`, `dead-link findings`, `operational error` |

- [`Developer`](../actors/developer.md) (`alice`) is the flow subject and not a state factor of [`deadlinks`](../behaviors/deadlinks.md), because `okfq` does not vary behavior by developer identity.

## Flow

| Subject | Starting state (`--bundle path`; `Bundle references`; `Exit status`; `Findings`) | Behavior sequence | Expected ending state (`--bundle path`; `Bundle references`; `Exit status`; `Findings`) |
| --- | --- | --- | --- |
| `alice` | `existing directory` (`./docs`); `valid file-relative targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `valid file-relative targets`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `valid root-relative targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `valid root-relative targets`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `external URLs`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `external URLs`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `paths resolving outside bundle root`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `paths resolving outside bundle root`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `excluded dot-path with broken reference`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `excluded dot-path with broken reference`; `0`; `no findings` |
| `alice` | `existing directory` (`./docs`); `broken Markdown link target`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `broken Markdown link target`; `1`; `dead-link findings` |
| `alice` | `existing directory` (`./docs`); `broken OKF path field target`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `broken OKF path field target`; `1`; `dead-link findings` |
| `alice` | `existing directory` (`./docs`); `case-mismatched target`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `case-mismatched target`; `1`; `dead-link findings` |
| `alice` | `existing directory` (`./docs`); `mixed valid, external, and broken targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `mixed valid, external, and broken targets`; `1`; `dead-link findings` |
| `alice` | `missing path` (`./no-such-bundle`); `not applicable`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./no-such-bundle`) | `missing path` (`./no-such-bundle`); `not applicable`; `2`; `operational error` |
| `alice` | `non-directory path` (`./README.md`); `not applicable`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./README.md`) | `non-directory path` (`./README.md`); `not applicable`; `2`; `operational error` |
| `alice` | `omitted` (current working directory `./docs`); `valid file-relative targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `valid file-relative targets`; `0`; `no findings` |
| `alice` | `omitted` (current working directory `./docs`); `valid root-relative targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `valid root-relative targets`; `0`; `no findings` |
| `alice` | `omitted` (current working directory `./docs`); `broken Markdown link target`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle` omitted) | `omitted` (current working directory `./docs`); `broken Markdown link target`; `1`; `dead-link findings` |
| `alice` | `omitted (unresolvable current working directory)`; `not applicable`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle` omitted) | `omitted (unresolvable current working directory)`; `not applicable`; `2`; `operational error` |
| `alice` | `existing directory` (`./docs`); `valid file-relative targets`; `not run`; `not run` | [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) -> [`deadlinks`](../behaviors/deadlinks.md) (`--bundle ./docs`) | `existing directory` (`./docs`); `valid file-relative targets`; `0`; `no findings` |

- Each flow starts with `Exit status` = `not run` and `Findings` = `not run`, satisfies the guards and preconditions of [`deadlinks`](../behaviors/deadlinks.md) at every step, and leaves `--bundle path` and `Bundle references` unchanged.
- In the repeated invocation flow, the second step invokes [`deadlinks`](../behaviors/deadlinks.md) after the first step completes and overwrites `Exit status` and `Findings` solely from the unchanged `--bundle path` and `Bundle references`.

## Requirements

- **`REQ-DL-01` (Bundle root selection via `--bundle`):** A [`Developer`](../actors/developer.md) can run `okfq deadlinks [--bundle <path>]` from a command-line shell, passing optional `--bundle <path>` against any path `<path>` on the local filesystem as the bundle root or omitting `--bundle` to default to the current working directory (`.`) as the bundle root (equivalent to `--bundle .`); when `--bundle path` is `missing path`, `non-directory path`, or `omitted (unresolvable current working directory)`, `okfq` exits with `Exit status` `2` and reports an `operational error`.
- **`REQ-DL-02` (In-bundle link and path-field verification):** When `--bundle path` is `existing directory` or `omitted`, `okfq` checks all in-bundle Markdown links and OKF path fields in `Bundle references` according to [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and [`deadlinks`](../behaviors/deadlinks.md), exiting with `Exit status` `0` and `no findings` when no in-bundle target is broken and exiting with `Exit status` `1` and `dead-link findings` when any in-bundle target is broken.
- **`REQ-DL-03` (In-bundle target resolution and case sensitivity):** `okfq` resolves in-bundle references per [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md) and [`deadlinks`](../behaviors/deadlinks.md), reporting `broken Markdown link target`, `broken OKF path field target`, `case-mismatched target`, `percent-decoded missing target`, and `target inside dot-path` cases in `dead-link findings`.
- **`REQ-DL-04` (Exclusion of external and non-path references):** `okfq` never reads paths outside the bundle root from the local filesystem and omits `external URLs`, `scope descriptors`, and `paths resolving outside bundle root` from `dead-link findings` per [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).
- **`REQ-DL-05` (Actionable dead-link reporting):** Each finding in `dead-link findings` reported by [`deadlinks`](../behaviors/deadlinks.md) identifies the bundle-relative source file path, reference kind, and unresolved target value, and each `operational error` identifies `--bundle path` (or the unresolvable current working directory when `--bundle` is omitted) on standard error so a [`Developer`](../actors/developer.md) can locate the cause directly from command output.
- **`REQ-DL-06` (Bundle-root read boundary):** `okfq` scans only in-bundle files under the selected bundle root (`--bundle path`) and excludes dot-paths and symbolic links pointing outside the bundle root in accordance with [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).
- **`REQ-DL-07` (Read-only and repeatable execution):** Running `okfq deadlinks [--bundle <path>]` does not create, modify, or delete any file under the selected bundle root (`--bundle path`), and repeated invocations against unchanged `--bundle path` and `Bundle references` produce identical `Exit status` and `Findings`.
