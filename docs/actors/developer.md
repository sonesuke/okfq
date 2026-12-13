---
type: Actor
title: Developer
description: Actor kind for a human developer who uses okfq from a command-line shell against an OKF bundle.
tags:
  - actor
  - developer
  - okfq
---

# Developer

## Actor

`Developer` is an actor kind representing a human developer outside `okfq` who invokes `okfq` from a command-line shell against an OKF bundle on a local filesystem.

- **Kind:** `Developer`.
- **Values:** individual human developers — for example, `alice` and `bob` — are values of kind `Developer`, used as subjects and step operators in scenarios.
- **Capabilities:** a `Developer` value writes, edits, or reviews files in an OKF bundle, has filesystem access to that OKF bundle, invokes `okfq` from a command-line shell, and reads the exit status and output that `okfq` reports.
- **Identity independence:** `okfq` does not distinguish between distinct `Developer` values; `alice` and `bob` observe identical behavior for identical inputs and state.
