---
type: Use Case
title: Search Concepts in an OKF Bundle
description: Scenarios in which Developer runs ranked Japanese and English BM25 full-text queries against an OKF bundle by running search, with automatic per-bundle index build/refresh by default, --no-index to opt out, plain-text [[ ]] snippet match markers, JSON match offsets, and --explain query tokenization output.
tags:
  - okfq
  - use-case
  - search
  - bm25
---

# Search Concepts in an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`search`](../behaviors/search.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Build the search index automatically on first search when no index exists

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `index built summary line`

### Build the search index automatically while explaining query tokenization with `--explain`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `--explain`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `explanation and index built summary`

### Build the search index automatically and confirm a repeat search reuses it without rewriting

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Rebuild a stale index automatically and return updated results

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `index rebuilt summary line`

### Rebuild a stale index automatically with zero matching concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `index rebuilt summary line`

### Rebuild a stale index quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--quiet`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `empty`

### Search an up-to-date index with a Japanese query

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `Japanese query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Explain Japanese query tokenization and per-token hit counts with `--explain`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `--explain`, `<query>` = `Japanese query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `explanation and summary`

### Explain English query tokenization with zero matching concepts

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `--explain`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `explanation and summary`

### Suppress `--explain` output and summary with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--quiet`, `--explain` = `--explain`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `empty`

### Search an up-to-date index with an English query ranked across title, heading, and body

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, ranked across title, heading, and body`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--limit <n>`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, no matching concepts`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Build the index automatically and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `Japanese query`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `index built summary line`

### Search an up-to-date index and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `Japanese query`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Explain query tokenization while emitting a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `--explain`, `<query>` = `Japanese query`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `explanation and summary`

### Search an up-to-date index using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `mixed-language query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Search an up-to-date index strictly read-only with `--no-index`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--no-index`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index up to date, matching body or heading passage`
  - `exit status` = `0`
  - `standard output` = `ranked results`
  - `standard error` = `summary line`

### Fail with an operational error when `--no-index` is passed with an absent index

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--no-index`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index absent, matching body or heading passage`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error when `--no-index` is passed with a stale index

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `--no-index`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index stale, matching body or heading passage`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error when the index directory is inaccessible

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index inaccessible`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `English query`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `index inaccessible`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on an invalid `--explain` argument

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `invalid --explain`, `<query>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `default`, `--explain` = `omitted`, `<query>` = `missing query`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `invalid --limit`, `--explain` = `not applicable`, `<query>` = `not applicable`, `--format` = `text`.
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
  1. `alice` runs [`search`](../behaviors/search.md) with `search options` = `not applicable`, `--explain` = `not applicable`, `<query>` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`
