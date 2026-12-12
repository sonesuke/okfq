---
type: Design Rule
title: Pure Core and I/O Separation
description: Source-level rule separating pure OKF parsing, checking, and formatting modules from CLI and filesystem I/O adapter modules in okfq.
tags: [okfq, design-rule, rust, architecture, separation]
---

# Pure Core and I/O Separation

## Design Rule

Rust source code in `okfq` separates pure OKF parsing, checking, and formatting modules from CLI and filesystem I/O adapter modules:

- **Pure core modules:** Frontmatter delimiter extraction, YAML 1.2 parsing, validation, and canonical YAML 1.2 formatting, reserved-file validation (`index.md` and `log.md`), timestamp and field-shape checks, Markdown link and OKF path-field extraction, logical URI reference resolution, Markdown body normalization and Unicode UAX #11 GFM table alignment, and finding construction live in pure core modules.
- **No I/O or ambient state in pure core modules:** Pure core modules MUST NOT import or invoke `std::fs`, `std::env`, `std::process`, `std::io::stdin`, `std::io::stdout`, `std::io::stderr`, `std::time::SystemTime::now`, global mutable state, or CLI and filesystem-walking crates. Pure core functions accept explicit in-memory inputs and return deterministic typed outputs.
- **Thin CLI and filesystem I/O adapter modules:** CLI and filesystem I/O adapter modules handle command-line argument parsing, directory traversal and file reading, scoped bundle-file writing solely for `format` in `write` mode (`--check` absent), diagnostic formatting to standard output and standard error, and exit-status mapping. CLI and filesystem I/O adapter modules MUST NOT duplicate OKF parsing, frontmatter validation, YAML 1.2 formatting, Markdown body or GFM table formatting, or URI reference resolution logic.
- **Read-only default and scoped write adapter:** Non-test Rust code for `validate`, `deadlinks`, and `format --check` (`check` mode) MUST use strictly read-only filesystem access and MUST NOT call filesystem-mutating APIs (`std::fs::write`, `std::fs::File::create`, `std::fs::File::create_new`, `std::fs::create_dir*`, `std::fs::remove_*`, `std::fs::rename`, `std::fs::copy`, `std::fs::hard_link`, `std::fs::set_permissions`, or `std::fs::OpenOptions` with write, create, append, or truncate modes). Filesystem writes are permitted exclusively in a dedicated bundle-confined I/O adapter invoked only by `format` in `write` mode (`--check` absent), solely to overwrite an existing validated in-bundle `.md` file when pure core formatting succeeds for that file and the formatted bytes differ from the original bytes; non-test Rust code MUST NOT create new files or directories, delete files or directories, create hard links, or modify permissions (`std::fs::File::create_new`, `std::fs::create_dir*`, `std::fs::remove_*`, `std::fs::hard_link`, `std::fs::set_permissions`).
- **Direct unit testability:** Every pure core checking and formatting function is callable from Rust unit tests (`cargo test`) using in-memory inputs without reading or writing the local filesystem or spawning the `okfq` binary.

## Basis

- [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md): defines the OKF v0.3 parsing, conformance, frontmatter, Markdown body, and URI reference resolution obligations realized by the pure core modules.
- [`Rust Toolset`](../constraints/local/rust-toolset.md): fixes Rust (`rustc` and `cargo`) for `okfq` implementation and `cargo test` unit test execution.
- [`Validate an OKF Bundle`](../use-cases/validate-bundle.md): `REQ-VAL-02` (OKF v0.3 bundle conformance check), `REQ-VAL-03` (Separation of warnings from conformance errors), and `REQ-VAL-06` (Read-only and repeatable execution).
- [`Check an OKF Bundle for Broken Links`](../use-cases/check-deadlinks.md): `REQ-DL-02` (In-bundle link and path-field verification), `REQ-DL-03` (In-bundle target resolution and case sensitivity), and `REQ-DL-07` (Read-only and repeatable execution).
- [`Format an OKF Bundle`](../use-cases/format-bundle.md): `REQ-FMT-02` (Canonical YAML 1.2 frontmatter formatting and error rejection), `REQ-FMT-03` (Safe Markdown body normalization and UAX #11 GFM table alignment), `REQ-FMT-04` (Strict idempotency and minimal writes in `write` mode), and `REQ-FMT-05` (Strictly read-only `check` mode).
