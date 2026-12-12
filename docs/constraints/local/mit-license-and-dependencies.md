---
type: Constraint
title: MIT License and Dependencies
description: Fixed repository-local licensing and dependency policy constraint requiring okfq to remain MIT-licensed and enforcing MIT-compatible Cargo dependency licenses, bans, and crates.io sources offline via cargo-deny.
tags:
  - constraint
  - local
  - license
  - mit
  - cargo-deny
  - dependencies
---

# MIT License and Dependencies

## Constraint

`okfq` is distributed under the MIT License and enforces MIT-compatible Cargo dependency licenses, crate bans, and `crates.io`-only dependency sources offline via `cargo-deny`:

- **Repository license:** `okfq` is licensed under the MIT License (`LICENSE` at the repository root and `license = "MIT"` in `Cargo.toml`); licensing `okfq` under a non-MIT license is prohibited.
- **MIT-compatible dependency licenses:** Cargo dependencies with MIT-incompatible (including copyleft or unlisted) or unknown licenses are prohibited. Only licenses explicitly allow-listed in `deny.toml` as MIT-compatible permissive SPDX licenses are permitted.
- **Dependency bans:** Wildcard (`*`) dependency version requirements and crates listed in `[bans].deny` in `deny.toml` are prohibited, and duplicate crate versions are surfaced for review.
- **crates.io-only dependency sources:** Non-`crates.io` Cargo dependency sources (unknown registries and unknown git repositories) are prohibited; all external Cargo dependencies resolve exclusively from `https://github.com/rust-lang/crates.io-index`.
- **Offline enforcement:** Compliance is enforced offline via `cargo deny check licenses bans sources` using `deny.toml` in the Nix `devShells.ci` environment and in CI (`Build & Verify`), without running `cargo deny check advisories`.
