---
type: Use Case
title: Find Concepts in an OKF Bundle
description: Scenarios in which Developer lists and filters concepts of an OKF bundle as sorted bundle-relative file paths by running find.
tags:
  - okfq
  - use-case
  - find
  - query
---

# Find Concepts in an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`find`](../behaviors/find.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### List all concepts in a bundle with no filter flags

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `none`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### List concepts in a bundle with no concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `none`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Filter concepts by `--tag` with matching results

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--tag`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Filter concepts by `--tag` with zero matches

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--tag`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Filter concepts by `--match --regex`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--match --regex`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Find unverified concepts when verification events are stale

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `stale verification only`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--trust unverified`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `stale verification only`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Exclude stale-verification concepts from `--trust human-reviewed`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `stale verification only`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--trust human-reviewed`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `stale verification only`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `absent filter value note and summary line`

### Find stale concepts with malformed `stale_after`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `malformed stale_after only`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--stale`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `malformed stale_after only`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Filter concepts with combined filters

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `combined filters`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Filter concepts using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--tag`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### List distinct concept types and counts in a bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--list-types`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted type counts`
  - `standard error` = `summary line`

### List distinct concept types and counts among filtered concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--list-types with filters`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted type counts`
  - `standard error` = `summary line`

### Report a stderr note when a `--type` value occurs on no concept

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--type`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `absent filter value note and summary line`

### Report a stderr note when a `--status` value occurs on no concept

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--status`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `absent filter value note and summary line`

### Match present types while noting an absent `--type` in a repeated `--type` query

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--type`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `absent filter value note and summary line`

### Match statuses with OR semantics using repeated `--status`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--status`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Match present statuses while noting an absent `--status` in a repeated `--status` query

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--status`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `absent filter value note and summary line`

### Suppress the stderr summary and absent-value notes with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--quiet with filters`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts with absent filter value`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `empty`

### List matching concepts as a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `none`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Emit no stderr note when a present filter value is excluded by another filter

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `combined filters`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Find concepts in the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `none`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Fail with an operational error on an invalid `--trust` tier

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `invalid --trust`, `--format` = `text`.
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
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `not applicable`, `--format` = `text`.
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
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `none`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unreadable file`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat a filtered `find` query against an unchanged bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`find`](../behaviors/find.md) with `filter arguments` = `--tag`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`find`](../behaviors/find.md) with `filter arguments` = `--tag`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `matching concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`
