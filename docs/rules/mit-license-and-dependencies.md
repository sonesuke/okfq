---
type: Rule
title: MIT License and Dependencies
description: Operations rule requiring okfq to remain MIT-licensed and enforcing MIT-compatible Cargo dependency licenses, bans, and crates.io sources offline via cargo-deny.
tags:
  - okfq
  - operations-rule
  - license
  - mit
  - cargo-deny
  - dependencies
---

# MIT License and Dependencies

## Rule

This is an operations rule. `okfq` is distributed under the MIT License and enforces MIT-compatible Cargo dependency licenses, crate bans, and `crates.io`-only dependency sources offline via `cargo-deny`:

- **Repository license:** `okfq` is licensed under the MIT License (`LICENSE` at the repository root and `license = "MIT"` in `Cargo.toml`); licensing `okfq` under a non-MIT license is prohibited.
- **MIT-compatible dependency licenses:** Cargo dependencies with MIT-incompatible (including copyleft or unlisted) or unknown licenses are prohibited. Only licenses explicitly allow-listed in `deny.toml` as MIT-compatible permissive SPDX licenses are permitted.
- **Dependency bans:** Wildcard (`*`) dependency version requirements and crates listed in `[bans].deny` in `deny.toml` are prohibited, and duplicate crate versions are surfaced for review.
- **crates.io-only dependency sources:** Non-`crates.io` Cargo dependency sources (unknown registries and unknown git repositories) are prohibited; all external Cargo dependencies resolve exclusively from `https://github.com/rust-lang/crates.io-index`.
- **Offline enforcement:** Compliance is enforced offline via `cargo deny check licenses bans sources` using `deny.toml` in the Nix `devShells.ci` environment and in CI (`Build & Verify`), without running `cargo deny check advisories`.

## Judgment

This rule stands on judgment alone: no requirement in the behavior documents or the OKF v0.3 conformance constraint fixes the license or the dependency policy.

MIT is a permissive license that lets anyone use, modify, and redistribute `okfq` while keeping only the notice, which suits a public CLI tool whose Nix package distributes prebuilt release binaries through the `nixpkgs` branch. Every dependency is shipped inside that package, so each one must carry a license that permits the same distribution; an allow-list in `deny.toml` rather than a deny-list means an unknown or copyleft license is rejected by default instead of slipping through. Banning wildcard versions and listed crates keeps the dependency graph reproducible and reviewable, and restricting sources to `crates.io` excludes unreviewed git and registry dependencies. `cargo deny check licenses bans sources` runs offline in the `devShells.ci` shell and in the `Build & Verify` workflow so that the policy is enforced on every Pull Request without network access; advisories are left to Dependabot security updates, which are enabled on the repository.
