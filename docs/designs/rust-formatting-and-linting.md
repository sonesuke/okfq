---
type: Design Rule
title: Rust Formatting and Linting
description: Source-level rule requiring okfq Rust source files to pass rustfmt and clippy conformance checks without warnings.
tags:
  - okfq
  - design-rule
  - rust
  - formatting
  - linting
---

# Rust Formatting and Linting

## Design Rule

Every Rust source file (`.rs`) in `okfq` conforms to standard `rustfmt` formatting and warning-free `clippy` checks:

- **Formatting (`rustfmt`):** Running `cargo fmt --all -- --check` against the repository MUST exit with status `0` and emit no formatting diff for any `.rs` file.
- **Linting (`clippy`):** Running `cargo clippy --all-targets -- -D warnings` MUST exit with status `0` with zero `rustc` or `clippy` warnings across library, binary, unit test, and integration test targets.
- **Scoped lint suppressions:** Crate-wide `#![allow(warnings)]` and `#![allow(clippy::all)]` suppressions are prohibited. Any item-level or statement-level `#[allow(...)]` or `#[expect(...)]` attribute MUST name the specific lint and include a `reason = "..."` argument stating why the suppression is required.

## Basis

- [`Rust Toolset`](../constraints/local/rust-toolset.md): fixes Rust (`rustc` and `cargo`) for `okfq`, under which `rustfmt` (`cargo fmt`) and `clippy` (`cargo clippy`) check Rust source conformance.
