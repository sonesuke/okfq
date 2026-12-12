---
type: Constraint
title: Rust Toolset
description: Fixed repository-local technology constraint requiring okfq to be implemented using the Rust toolset.
tags:
  - constraint
  - local
  - rust
  - toolset
---

# Rust Toolset

## Constraint

`okfq` is implemented in Rust using the Rust toolset:

- **Implementation language:** `okfq` source code and automated test suites are written in Rust and compiled with `rustc`.
- **Build and package management:** Package configuration, dependency resolution, builds, and test execution use `cargo`.
- **Non-negotiable scope:** The Rust toolset (`rustc` and `cargo`) applies across the entire `okfq` implementation; alternative implementation languages or non-Rust build systems cannot be selected for `okfq`.
