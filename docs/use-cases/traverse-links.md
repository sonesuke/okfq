---
type: Use Case
title: Traverse Links in an OKF Bundle
description: Scenarios in which Developer traverses concept-to-concept Markdown link and OKF path-field edges of an OKF bundle graph from a starting concept by running links.
tags:
  - okfq
  - use-case
  - links
  - graph
---

# Traverse Links in an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`links`](../behaviors/links.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Traverse 1-hop links in both directions from a concept file path

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse 1-hop links from a starting concept given as a concept ID

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `concept ID`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse links from an isolated concept

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `isolated concept`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `isolated concept`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Traverse outgoing edges only when only incoming edges exist

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `incoming edges only`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--direction out`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `incoming edges only`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Traverse incoming backlinks to a concept

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--direction in`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse a multi-hop chain up to depth 2

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2`, `<concept>` = `concept ID`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse a cyclic graph up to depth 2

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `cyclic graph`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `cyclic graph`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse with combined depth, direction, and edge-kind filters

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2 --direction out --edge link`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse 1-hop links from a starting concept given as a host path inside the bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `host path inside bundle`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Traverse 1-hop links quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--quiet`, `<concept>` = `concept file path`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `empty`

### Traverse 1-hop links and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `concept file path`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Traverse a multi-hop chain up to depth 2 and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2`, `<concept>` = `concept file path`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Traverse links in the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `concept ID`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `adjacent concepts`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`

### Fail with an operational error when the starting concept is missing

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `default`, `<concept>` = `missing concept`, `--format` = `text`.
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
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `invalid --depth`, `<concept>` = `not applicable`, `--format` = `text`.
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
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `not applicable`, `<concept>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat a multi-hop link traversal against an unchanged bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2`, `<concept>` = `concept ID`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`links`](../behaviors/links.md) with `traversal options` = `--depth 2`, `<concept>` = `concept ID`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `multi-hop chain`
  - `exit status` = `0`
  - `standard output` = `sorted concept paths`
  - `standard error` = `summary line`
