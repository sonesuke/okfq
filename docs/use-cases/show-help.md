---
type: Use Case
title: Show CLI Help for okfq
description: Scenarios in which Developer displays global CLI usage or subcommand-specific help for okfq on standard output without accessing the filesystem by running help.
tags:
  - okfq
  - use-case
  - help
  - cli
---

# Show CLI Help for okfq

Scenarios in which a [`Developer`](../actors/developer.md) runs [`help`](../behaviors/help.md).

## Scenario

### Display global CLI help with `okfq help`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `global help`
  - `standard error` = `empty`

### Display global CLI help with `okfq --help`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq --help`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `global help`
  - `standard error` = `empty`

### Display global CLI help with `okfq -h` from an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq -h`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `0`
  - `standard output` = `global help`
  - `standard error` = `empty`

### Display subcommand help with `okfq help <subcommand>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help <subcommand>`, `topic` = `deadlinks`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display subcommand help for `index` with `--help`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq <subcommand> --help`, `topic` = `index`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display subcommand help for `search` with `-h`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq <subcommand> -h`, `topic` = `search`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display subcommand help for `toc` with `okfq help <subcommand>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help <subcommand>`, `topic` = `toc`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display subcommand help for `links` with `--help`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq <subcommand> --help`, `topic` = `links`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display subcommand help for `find` with `-h` from an unresolvable current working directory

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq <subcommand> -h`, `topic` = `find`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Display help for the `help` subcommand

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq <subcommand> --help`, `topic` = `help`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `subcommand help`
  - `standard error` = `empty`

### Reject an unknown help topic

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help <subcommand>`, `topic` = `unknown topic`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `invalid invocation diagnostic`

### Reject unexpected arguments on a help invocation

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `invalid arguments`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `invalid invocation diagnostic`

### Report a two-line usage diagnostic on a subcommand usage error

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `subcommand usage error`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `invalid invocation diagnostic`

### Report bare usage when `okfq` is invoked with no arguments

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `bare okfq`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted (unresolvable current working directory)`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `bare usage diagnostic`

### Repeat a global help invocation

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help`, `topic` = `not applicable`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`help`](../behaviors/help.md) with `invocation form` = `okfq help`, `topic` = `not applicable`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `exit status` = `0`
  - `standard output` = `global help`
  - `standard error` = `empty`
