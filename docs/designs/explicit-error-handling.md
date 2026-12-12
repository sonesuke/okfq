---
type: Design Rule
title: Explicit Error Handling
description: Source-level rule requiring okfq Rust code to propagate typed errors and findings explicitly without panicking on untrusted bundle inputs or CLI arguments.
tags:
  - okfq
  - design-rule
  - rust
  - error-handling
  - safety
---

# Explicit Error Handling

## Design Rule

Non-test Rust code in `okfq` handles all untrusted bundle inputs, filesystem results, and CLI arguments through explicit typed `Result` and `Option` control flow without panicking:

- **No panic calls on runtime inputs:** Non-test Rust code MUST NOT call `.unwrap()`, `.expect(...)`, `panic!(...)`, `todo!(...)`, `unimplemented!(...)`, or `unreachable!(...)` on any path reachable from CLI arguments, filesystem metadata, file contents, UTF-8 decoding, YAML frontmatter parsing, timestamp parsing, Markdown parsing, or URI reference decoding.
- **Checked indexing and string slicing:** Non-test Rust code MUST NOT use unchecked slice indexing (`slice[i]`) or unchecked byte-offset string slicing (`&str[start..end]`) on untrusted bundle text or parsed sequences; it MUST use checked accessors (`.get(...)`, `.strip_prefix(...)`, `.split_once(...)`, `.lines()`, and pattern matching) to prevent out-of-bounds or UTF-8 character-boundary panics.
- **Typed separation of operational errors and bundle findings:** Non-test Rust code MUST model operational errors (such as missing, non-directory, or unreadable paths) and bundle findings (conformance errors, warnings, and dead-link findings) as distinct typed enums or structs rather than collapsing them into opaque strings or a single error variant.
- **Preserved diagnostic context:** Operational error values MUST retain the failing path and underlying cause for standard error diagnostics; bundle finding values MUST retain the bundle-relative file path, severity or reference kind, and specific rule or unresolved target.
- **No silent error suppression:** Non-test Rust code MUST NOT silently discard fallible `Result` values (such as `let _ = ...;` or `.ok()` on I/O or parsing operations) unless the source explicitly handles a specification-tolerated condition by classifying and recording the corresponding bundle finding.

## Basis

- [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md): defines malformed frontmatter, duplicate key, timestamp, field-shape, and consumer tolerance obligations handled without panicking.
- [`Rust Toolset`](../constraints/local/rust-toolset.md): fixes Rust (`rustc` and `cargo`) for `okfq`, grounding explicit `Result` and `Option` propagation in place of panics.
- [`Validate an OKF Bundle`](../use-cases/validate-bundle.md): `REQ-VAL-01` (Bundle root selection via `--bundle`), `REQ-VAL-02` (OKF v0.3 bundle conformance check), `REQ-VAL-03` (Separation of warnings from conformance errors), and `REQ-VAL-04` (Actionable diagnostic reporting).
- [`Check an OKF Bundle for Broken Links`](../use-cases/check-deadlinks.md): `REQ-DL-01` (Bundle root selection via `--bundle`), `REQ-DL-02` (In-bundle link and path-field verification), and `REQ-DL-05` (Actionable dead-link reporting).
