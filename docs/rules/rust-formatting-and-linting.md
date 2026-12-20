---
type: Rule
title: Rust Formatting and Linting
description: Design rule requiring okfq Rust source files to pass rustfmt and clippy conformance checks without warnings.
tags:
  - okfq
  - design-rule
  - rust
  - formatting
  - linting
---

# Rust Formatting and Linting

## Rule

This is a design rule. Every Rust source file (`.rs`) in `okfq` conforms to standard `rustfmt` formatting and warning-free `clippy` checks:

- **Formatting (`rustfmt`):** Running `cargo fmt --all -- --check` against the repository MUST exit with status `0` and emit no formatting diff for any `.rs` file.
- **Linting (`clippy`):** Running `cargo clippy --all-targets -- -D warnings` MUST exit with status `0` with zero `rustc` or `clippy` warnings across library, binary, unit test, and integration test targets.
- **Scoped lint suppressions:** Crate-wide `#![allow(warnings)]` and `#![allow(clippy::all)]` suppressions are prohibited. Any item-level or statement-level `#[allow(...)]` or `#[expect(...)]` attribute MUST name the specific lint and include a `reason = "..."` argument stating why the suppression is required.

## Judgment

This rule stands on judgment alone: no requirement in the behavior documents or the OKF v0.3 conformance constraint fixes how the Rust source itself is formatted or linted.

`cargo fmt --check` and `cargo clippy -D warnings` are mechanical, zero-cost checks that run in CI and in the Nix `devShells.ci` environment, so a formatting or lint regression is caught before review instead of consuming review attention. A single `rustfmt` layout removes style discussion from Pull Requests, and clippy's warnings catch a large class of correctness and idiom problems (needless clones, suspicious comparisons, error-handling slips) that the compiler does not report. Naming the specific lint and the reason in every suppression keeps a suppression a visible, reviewable decision; crate-wide `allow(warnings)` would silence the signal the rule exists for. The rule is enforced in the `Build & Verify` CI workflow and in the developer shell, so the same checks run locally and on GitHub.
