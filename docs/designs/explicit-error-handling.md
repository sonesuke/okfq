---
type: Rule
title: Explicit Error Handling
description: Design rule requiring okfq Rust code to propagate typed errors and findings explicitly without panicking on untrusted bundle inputs or CLI arguments.
tags:
  - okfq
  - design-rule
  - rust
  - error-handling
  - safety
---

# Explicit Error Handling

## Rule

This is a design rule. Non-test Rust code in `okfq` handles all untrusted bundle inputs, filesystem results, and CLI arguments through explicit typed `Result` and `Option` control flow without panicking:

- **No panic calls on runtime inputs:** Non-test Rust code MUST NOT call `.unwrap()`, `.expect(...)`, `panic!(...)`, `todo!(...)`, `unimplemented!(...)`, or `unreachable!(...)` on any path reachable from CLI arguments, filesystem metadata, file contents, UTF-8 decoding, YAML frontmatter parsing, timestamp parsing, Markdown parsing, or URI reference decoding.
- **Checked indexing and string slicing:** Non-test Rust code MUST NOT use unchecked slice indexing (`slice[i]`) or unchecked byte-offset string slicing (`&str[start..end]`) on untrusted bundle text or parsed sequences; it MUST use checked accessors (`.get(...)`, `.strip_prefix(...)`, `.split_once(...)`, `.lines()`, and pattern matching) to prevent out-of-bounds or UTF-8 character-boundary panics.
- **Typed separation of operational errors and bundle findings:** Non-test Rust code MUST model operational errors (such as missing, non-directory, or unreadable paths) and bundle findings (conformance errors, warnings, and dead-link findings) as distinct typed enums or structs rather than collapsing them into opaque strings or a single error variant.
- **Preserved diagnostic context:** Operational error values MUST retain the failing path and underlying cause for standard error diagnostics; bundle finding values MUST retain the bundle-relative file path, severity or reference kind, and specific rule or unresolved target.
- **No silent error suppression:** Non-test Rust code MUST NOT silently discard fallible `Result` values (such as `let _ = ...;` or `.ok()` on I/O or parsing operations) unless the source explicitly handles a specification-tolerated condition by classifying and recording the corresponding bundle finding.

## Basis

Requirements from [OKF v0.3 Conformance](../constraints/specifications/okf-v0-3-conformance.md):

- `REQ-OKF-08` (Frontmatter parsing and duplicate keys)
- `REQ-OKF-09` (Timestamp parsing)
- `REQ-OKF-10` (Value normalization and tolerance)

Requirements from [validate](../behaviors/validate.md):

- `REQ-VAL-01` (Bundle root selection via `--bundle`)
- `REQ-VAL-02` (OKF v0.3 bundle conformance check)
- `REQ-VAL-03` (Separation of warnings from conformance errors)
- `REQ-VAL-04` (Actionable diagnostic reporting)

Requirements from [deadlinks](../behaviors/deadlinks.md):

- `REQ-DL-01` (Bundle root selection via `--bundle`)
- `REQ-DL-02` (In-bundle link and path-field verification)
- `REQ-DL-05` (Actionable dead-link reporting)

## Judgment

`okfq` reads bundles it does not control: frontmatter, timestamps, link targets, and CLI arguments arrive in arbitrary shapes, and the OKF v0.3 requirements oblige `okfq` to classify malformed or unexpected values as findings or warnings rather than to fail. A panic on such input would abort the whole run with a Rust backtrace instead of a diagnostic that names the file, so the panic-free path is what makes the `REQ-OKF-*` tolerance requirements and the actionable-diagnostic requirements hold at the same time. Rust's `Result` and `Option` types make every fallible step visible in the type, which keeps a forgotten error case a compile-time or review finding rather than a runtime one. Separating operational errors from bundle findings lets the CLI map the former to standard error and a non-zero exit status and the latter to standard output, as each behavior requires.
