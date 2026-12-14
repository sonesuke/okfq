---
type: Use Case
title: Show a Table of Contents for an OKF Bundle
description: Scenarios in which Developer displays a nested Markdown table of contents of an OKF bundle or subdirectory down to a chosen expansion depth by running toc.
tags:
  - okfq
  - use-case
  - toc
---

# Show a Table of Contents for an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`toc`](../behaviors/toc.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Display the full table of contents for a nested bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Display the table of contents for concepts without title or description

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concepts without title or description`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concepts without title or description`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Display an empty table of contents for concept-free subdirectories only

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concept-free subdirectories only`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concept-free subdirectories only`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Scope the table of contents to an existing subdirectory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `existing subdirectory`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Limit expansion to top-level entries with `--depth 0`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 0`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Expand one level beneath a target subdirectory with `--depth 1`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 1`, `<subdir>` = `existing subdirectory`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Scope the table of contents to a subdirectory given as a host path inside the bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `host path inside bundle`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Display the table of contents quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--quiet`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `empty`

### Display the table of contents as a nested JSON tree with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `omitted`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Display the table of contents for the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 1`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`

### Fail with an operational error when the target subdirectory is missing

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `default`, `<subdir>` = `missing subdirectory`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on an invalid `--depth` argument

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `invalid --depth`, `<subdir>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error when `--bundle path` is missing

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `not applicable`, `<subdir>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on an unreadable file

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unreadable file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 0`, `<subdir>` = `omitted`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unreadable file`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat a depth-bounded subdirectory table of contents against an unchanged bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 1`, `<subdir>` = `existing subdirectory`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`toc`](../behaviors/toc.md) with `toc options` = `--depth 1`, `<subdir>` = `existing subdirectory`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `nested hierarchy`
  - `exit status` = `0`
  - `standard output` = `nested table of contents`
  - `standard error` = `summary line`
