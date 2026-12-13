---
type: Use Case
title: Search Concepts in an OKF Bundle
description: Scenarios in which Developer runs ranked Japanese and English BM25 full-text queries against a per-bundle search index of an OKF bundle by running search.
tags:
  - okfq
  - use-case
  - search
  - bm25
---

# Search Concepts in an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`search`](../behaviors/search.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Search an up-to-date index with a Japanese query

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `Japanese query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Search an up-to-date index with an English query ranked across title, heading, and body

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, ranked across title, heading, and body`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, ranked across title, heading, and body`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Search an up-to-date index with a title-only match

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, title-only match`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, title-only match`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Limit search results with `--limit <n>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matches exceeding limit`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--limit <n>`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matches exceeding limit`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Search an up-to-date index with zero matching concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Search a stale index with matching concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `stale index notice and summary line`

### Search a stale index with zero matching concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `stale index notice and summary line`

### Search a stale index quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--quiet`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `empty`

### Search an up-to-date index and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `Japanese query`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Search an up-to-date index using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Search the current working directory with a mixed-language query when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `mixed-language query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Fail with an operational error when the search index is absent

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error when the query is missing

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `missing query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on an invalid `--limit` argument

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `invalid --limit`, `<query>` = `not applicable`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `not applicable`, `<query>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Repeat a search against a stale index without rebuilding

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`search`](../behaviors/search.md) with `search options` = `default`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `stale index notice and summary line`
