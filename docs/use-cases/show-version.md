---
type: Use Case
title: Show Installed Version of okfq
description: Scenarios in which Developer displays the installed okfq semantic version or version subcommand help on standard output without accessing the filesystem by running version.
tags:
  - okfq
  - use-case
  - version
  - cli
---

# Show Installed Version of okfq

Scenarios in which a [`Developer`](../actors/developer.md) runs [`version`](../behaviors/version.md).

## Scenario

### Display the installed version with `okfq version`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq version`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `version line`
  - `standard error` = `empty`

### Display the installed version with `okfq --version`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq --version`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `version line`
  - `standard error` = `empty`

### Display the installed version with `okfq -V` from an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq -V`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `0`
  - `standard output` = `version line`
  - `standard error` = `empty`

### Display `version` subcommand help with `okfq version --help`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq version --help`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display `version` subcommand help with `okfq version -h` from an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq version -h`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Reject unexpected arguments on a version invocation

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `invalid arguments`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `invalid invocation diagnostic`

### Reject unexpected arguments from an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `invalid arguments`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `invalid invocation diagnostic`

### Repeat a `version` invocation

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`version`](../behaviors/version.md) with `invocation form` = `okfq version`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`version`](../behaviors/version.md) with `invocation form` = `okfq version`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `version line`
  - `standard error` = `empty`
