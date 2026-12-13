---
type: Use Case
title: Format an OKF Bundle
description: Scenarios in which Developer formats an OKF bundle in place or checks bundle formatting read-only by running format.
tags:
  - okfq
  - use-case
  - format
  - markdown
  - yaml
---

# Format an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`format`](../behaviors/format.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Format an unformatted bundle in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs frontmatter and GFM table formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `formatted files`
  - `standard error` = `summary line`

### Format a bundle needing Markdown body formatting in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs Markdown body formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `formatted files`
  - `standard error` = `summary line`

### Reject invalid YAML frontmatter in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `formatting errors`
  - `standard error` = `summary line`

### Leave all files unmodified when invalid YAML frontmatter is present in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `formatting errors`
  - `standard error` = `summary line`

### Leave all files unmodified and emit a JSON report when invalid YAML frontmatter is present in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Check an already formatted bundle in `check` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle needing GFM table alignment in `check` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `1`
  - `standard output` = `unformatted files`
  - `standard error` = `summary line`

### Check a bundle needing frontmatter formatting in `check` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs frontmatter formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs frontmatter formatting`
  - `exit status` = `1`
  - `standard output` = `unformatted files`
  - `standard error` = `summary line`

### Check a bundle with duplicate frontmatter keys in `check` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate frontmatter keys`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate frontmatter keys`
  - `exit status` = `1`
  - `standard output` = `formatting errors`
  - `standard error` = `summary line`

### Check a bundle with both unformatted files and invalid YAML frontmatter in `check` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `unformatted files and formatting errors`
  - `standard error` = `summary line`

### Check an already formatted bundle using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check an unformatted bundle quietly with `--check --quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check --quiet`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `1`
  - `standard output` = `unformatted files`
  - `standard error` = `empty`

### Check a bundle and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs formatting and invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Format the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `needs frontmatter and GFM table formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `formatted files`
  - `standard error` = `summary line`

### Format a bundle and confirm idempotency across subsequent `write` and `check` runs

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs frontmatter and GFM table formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
  2. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
  3. `bob` ([`Developer`](../actors/developer.md)) runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `already formatted`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Repeat read-only `check` mode against an unformatted bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`format`](../behaviors/format.md) with `mode` = `check`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `needs GFM table alignment`
  - `exit status` = `1`
  - `standard output` = `unformatted files`
  - `standard error` = `summary line`

### Fail with an operational error when `--bundle path` is missing

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on an unwritable file needing formatting in `write` mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unwritable file needing formatting`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unwritable file needing formatting`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error naming already-written files when a write fails after the first file

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `write failure after first file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `partially written after write failure`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with a JSON error object naming already-written files when a write fails after the first file

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `write failure after first file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`format`](../behaviors/format.md) with `mode` = `write`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `partially written after write failure`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `JSON error object`
