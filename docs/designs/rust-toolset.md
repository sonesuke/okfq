---
type: Rule
title: Rust Toolset
description: Design rule requiring okfq source code and automated test suites to be written in Rust and built, resolved, and tested with cargo.
tags:
  - okfq
  - design-rule
  - rust
  - toolset
---

# Rust Toolset

## Rule

This is a design rule. `okfq` is implemented in Rust using the Rust toolset:

- **Implementation language:** `okfq` source code and automated test suites are written in Rust and compiled with `rustc`.
- **Build and package management:** Package configuration, dependency resolution, builds, and test execution use `cargo`.
- **Non-negotiable scope:** The Rust toolset (`rustc` and `cargo`) applies across the entire `okfq` implementation; alternative implementation languages or non-Rust build systems cannot be selected for `okfq`.

## Judgment

This rule stands on judgment alone: no requirement in the behavior documents or the OKF v0.3 conformance constraint fixes the implementation language.

Rust is the language the whole implementation, its test suites, its `cargo deny` dependency checks, and its Nix package (`flake.nix` builds the `cargo` crate and publishes a signed binary cache) are written in. Rust gives memory and thread safety without a runtime, which suits a CLI that parses untrusted bundle text, and its toolchain (`rustc`, `cargo`, `rustfmt`, `clippy`, `cargo deny`) supplies the formatting, linting, and dependency-policy enforcement the other rules rely on. The crate ecosystem provides the components `okfq` needs as off-the-shelf libraries (`serde_json`, `saphyr`, `pulldown-cmark`, `tantivy`, `vaporetto`, `etcetera`). Selecting another language or build system would discard the implemented `okfq` and its tests, so the toolset is fixed for the entire implementation.
