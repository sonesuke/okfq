---
type: Design Rule
title: Pure Core and I/O Separation
description: Source-level rule separating pure OKF parsing and checking modules from CLI and filesystem I/O adapter modules in okfq.
tags: [okfq, design-rule, rust, architecture, separation]
---

# Pure Core and I/O Separation

## Design Rule

Rust source code in `okfq` separates pure OKF parsing and checking modules from CLI and filesystem I/O adapter modules:

- **Pure core modules:** Frontmatter delimiter extraction, YAML 1.2 parsing and validation, reserved-file validation (`index.md` and `log.md`), timestamp and field-shape checks, Markdown link and OKF path-field extraction, logical URI reference resolution, and finding construction live in pure core modules.
- **No I/O or ambient state in pure core modules:** Pure core modules MUST NOT import or invoke `std::fs`, `std::env`, `std::process`, `std::io::stdin`, `std::io::stdout`, `std::io::stderr`, `std::time::SystemTime::now`, global mutable state, or CLI and filesystem-walking crates. Pure core functions accept explicit in-memory inputs and return deterministic typed outputs.
- **Thin CLI and filesystem I/O adapter modules:** CLI and filesystem I/O adapter modules handle command-line argument parsing, read-only directory traversal and file reading, diagnostic formatting to standard output and standard error, and exit-status mapping. CLI and filesystem I/O adapter modules MUST NOT duplicate OKF parsing, frontmatter validation, or URI reference resolution logic.
- **Read-only filesystem access:** Non-test Rust code MUST NOT call filesystem-mutating APIs (`std::fs::write`, `std::fs::File::create`, `std::fs::File::create_new`, `std::fs::create_dir*`, `std::fs::remove_*`, `std::fs::rename`, `std::fs::copy`, `std::fs::hard_link`, `std::fs::set_permissions`, or `std::fs::OpenOptions` with write, create, append, or truncate modes).
- **Direct unit testability:** Every pure core checking function is callable from Rust unit tests (`cargo test`) using in-memory inputs without reading the local filesystem or spawning the `okfq` binary.

## Basis

- [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md): defines the OKF v0.3 parsing, conformance, and URI reference resolution obligations realized by the pure core modules.
- [`Rust Toolset`](../constraints/local/rust-toolset.md): fixes Rust (`rustc` and `cargo`) for `okfq` implementation and `cargo test` unit test execution.
- [`Validate an OKF Bundle`](../use-cases/validate-bundle.md): `REQ-VAL-02` (OKF v0.3 bundle conformance check), `REQ-VAL-03` (Separation of warnings from conformance errors), and `REQ-VAL-06` (Read-only and repeatable execution).
- [`Check an OKF Bundle for Broken Links`](../use-cases/check-deadlinks.md): `REQ-DL-02` (In-bundle link and path-field verification), `REQ-DL-03` (In-bundle target resolution and case sensitivity), and `REQ-DL-07` (Read-only and repeatable execution).
