---
type: Use Case
title: Check an OKF Bundle for Broken Links
description: Scenarios in which Developer checks an OKF bundle for broken in-bundle Markdown links and OKF path fields by running deadlinks.
tags:
  - okfq
  - use-case
  - deadlinks
  - links
---

# Check an OKF Bundle for Broken Links

Scenarios in which a [`Developer`](../actors/developer.md) runs [`deadlinks`](../behaviors/deadlinks.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Check a bundle with valid file-relative targets

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle with valid root-relative targets

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid root-relative targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid root-relative targets`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle with external URLs

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `external URLs`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `external URLs`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle with an excluded dot-path containing a broken reference

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `excluded dot-path with broken reference`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `excluded dot-path with broken reference`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle with a broken Markdown link target

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `1`
  - `standard output` = `dead-link findings`
  - `standard error` = `summary line`

### Check a bundle with a broken OKF path field target

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken OKF path field target`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken OKF path field target`
  - `exit status` = `1`
  - `standard output` = `dead-link findings`
  - `standard error` = `summary line`

### Check a bundle with a case-mismatched target

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `case-mismatched target`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `case-mismatched target`
  - `exit status` = `1`
  - `standard output` = `dead-link findings`
  - `standard error` = `summary line`

### Check a bundle with mixed valid, external, and broken targets

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed valid, external, and broken targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed valid, external, and broken targets`
  - `exit status` = `1`
  - `standard output` = `dead-link findings`
  - `standard error` = `summary line`

### Check a bundle using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Check a bundle quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `--quiet`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `1`
  - `standard output` = `dead-link findings`
  - `standard error` = `empty`

### Check a bundle and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `broken Markdown link target`
  - `exit status` = `1`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Check the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `0`
  - `standard output` = `empty`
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
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error when `--bundle` is omitted in an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat dead-link checking against an unchanged bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`deadlinks`](../behaviors/deadlinks.md) with `deadlinks options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `valid file-relative targets`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`
