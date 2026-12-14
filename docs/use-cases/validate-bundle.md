---
type: Use Case
title: Validate an OKF Bundle
description: Scenarios in which Developer validates an OKF bundle for OKF v0.3 conformance and optional per-type JSON Schema frontmatter validation via bundle-root .schema/ by running validate.
tags:
  - okfq
  - use-case
  - validate
  - conformance
  - json-schema
---

# Validate an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`validate`](../behaviors/validate.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Validate a conformant bundle with `--bundle`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Validate a conformant bundle with matching `.schema/` schemas

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant with matching schema`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant with matching schema`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Validate a conformant bundle with an unmatched type under `.schema/`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant with unmatched type under .schema/`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant with unmatched type under .schema/`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Validate a bundle with warnings only

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `0`
  - `standard output` = `warnings only`
  - `standard error` = `summary line`

### Fail on warnings with `--strict`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `--strict`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `1`
  - `standard output` = `warnings only`
  - `standard error` = `summary line`

### Pass a clean conformant bundle with `--strict`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `--strict`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Suppress the stderr summary with `--strict --quiet` while still failing on warnings

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `--strict --quiet`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `non-concept .md file`
  - `exit status` = `1`
  - `standard output` = `warnings only`
  - `standard error` = `empty`

### Validate a bundle and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformance error and warning`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformance error and warning`
  - `exit status` = `1`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Validate a bundle with invalid YAML frontmatter

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `invalid YAML frontmatter`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `invalid YAML frontmatter`
  - `exit status` = `1`
  - `standard output` = `conformance errors`
  - `standard error` = `summary line`

### Validate a bundle with duplicate frontmatter keys

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate frontmatter keys`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate frontmatter keys`
  - `exit status` = `1`
  - `standard output` = `conformance errors`
  - `standard error` = `summary line`

### Validate a bundle with a frontmatter schema violation

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `frontmatter schema violation`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `frontmatter schema violation`
  - `exit status` = `1`
  - `standard output` = `conformance errors`
  - `standard error` = `summary line`

### Validate a bundle with a schema definition error

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate schema x-okf-type`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `duplicate schema x-okf-type`
  - `exit status` = `1`
  - `standard output` = `conformance errors`
  - `standard error` = `summary line`

### Validate a bundle with both conformance errors and warnings

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformance error and warning`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformance error and warning`
  - `exit status` = `1`
  - `standard output` = `conformance errors and warnings`
  - `standard error` = `summary line`

### Validate a conformant bundle using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Validate the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `conformant with matching schema`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `conformant with matching schema`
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
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `not applicable`, `--format` = `text`.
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
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat validation against an unchanged conformant bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`validate`](../behaviors/validate.md) with `validate options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `conformant`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`
