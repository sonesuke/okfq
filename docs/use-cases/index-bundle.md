---
type: Use Case
title: Index an OKF Bundle
description: Scenarios in which Developer builds, updates, lists, removes, or prunes per-bundle Japanese and English BM25 full-text search indexes for OKF bundles under the platform cache directory by running build-index.
tags:
  - okfq
  - use-case
  - index
  - search
  - bm25
---

# Index an OKF Bundle

Scenarios in which a [`Developer`](../actors/developer.md) runs [`build-index`](../behaviors/build-index.md) against an OKF bundle under [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md).

## Scenario

### Build an initial search index for a mixed-language bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Skip rewriting an already up-to-date index

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `already up to date summary`
  - `standard error` = `summary line`

### Build an index and confirm a subsequent run reports already up to date

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
  2. `bob` ([`Developer`](../actors/developer.md)) runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `already up to date summary`
  - `standard error` = `summary line`

### Rebuild a stale search index

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index stale)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Force-rebuild an up-to-date index with `--force`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--force`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Build an index quietly with `--quiet`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--quiet`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `empty`

### Build an index and emit a JSON report with `--format json`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `JSON report`
  - `standard error` = `summary line`

### Build an index for an empty bundle

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `empty bundle (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `empty bundle (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Build an index while excluding dot-paths and `.schema/`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concepts with dot-path and .schema/ (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `concepts with dot-path and .schema/ (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Build an initial search index using a positional `<bundle>`

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `positional existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Build an index for the current working directory when `--bundle` is omitted

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `0`
  - `standard output` = `index built summary`
  - `standard error` = `summary line`

### Fail with an operational error when the index directory is inaccessible

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index inaccessible)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index inaccessible)`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Preserve an existing index when an unreadable bundle file causes an operational error

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unreadable bundle or file (index up to date)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `default`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `unreadable bundle or file (index up to date)`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Fail with an operational error on invalid usage

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `invalid usage`, `--format` = `text`.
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
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `not applicable`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `missing path`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### List cached per-bundle indexes when the cache is empty

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `empty cache`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--list`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `empty cache`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### List cached per-bundle indexes sorted by canonical bundle path

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (all bundles present)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--list`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (all bundles present)`
  - `exit status` = `0`
  - `standard output` = `index list`
  - `standard error` = `summary line`

### List cached per-bundle indexes in JSON including a corrupt or legacy index

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (with corrupt or legacy index)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--list`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (with corrupt or legacy index)`
  - `exit status` = `0`
  - `standard output` = `JSON index list`
  - `standard error` = `summary line`

### Prune cached indexes of missing bundles while keeping existing bundles untouched

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (stale and present bundles)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--prune`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (all bundles present)`
  - `exit status` = `0`
  - `standard output` = `prune report`
  - `standard error` = `summary line`

### Prune cached indexes quietly in JSON mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (stale and present bundles)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--prune --quiet`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `omitted`
  - `bundle content` = `cached indexes (all bundles present)`
  - `exit status` = `0`
  - `standard output` = `JSON prune report`
  - `standard error` = `empty`

### Reject `--list` combined with `--bundle` as invalid usage

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `invalid usage`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `operational error diagnostic`

### Remove the cached index of a named bundle while leaving the bundle untouched

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--remove`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `0`
  - `standard output` = `remove report`
  - `standard error` = `summary line`

### Remove the cached index of a named bundle when no cached index exists

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--remove`, `--format` = `text`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `0`
  - `standard output` = `empty`
  - `standard error` = `summary line`

### Remove the cached index of a named bundle quietly in JSON mode

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index up to date)`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `--remove --quiet`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `mixed-language concepts (index absent)`
  - `exit status` = `0`
  - `standard output` = `JSON remove report`
  - `standard error` = `empty`

### Reject `--remove` combined with `--prune` as invalid usage

- **Subject:** `alice` ([`Developer`](../actors/developer.md))
- **Starting state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `not run`
  - `standard output` = `not run`
  - `standard error` = `not run`
- **Steps:**
  1. `alice` runs [`build-index`](../behaviors/build-index.md) with `index options` = `invalid usage`, `--format` = `json`.
- **Expected ending state:**
  - `--bundle path` = `existing directory`
  - `bundle content` = `not applicable`
  - `exit status` = `2`
  - `standard output` = `empty`
  - `standard error` = `JSON error object`
