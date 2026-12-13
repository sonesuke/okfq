---
type: Rule
title: Pure Core and I/O Separation
description: Design rule separating pure OKF parsing, checking, formatting, and index document extraction modules from CLI, filesystem, and index I/O adapter modules in okfq.
tags:
  - okfq
  - design-rule
  - rust
  - architecture
  - separation
---

# Pure Core and I/O Separation

## Rule

This is a design rule. Rust source code in `okfq` separates pure OKF parsing, checking, formatting, and index document extraction modules from CLI, filesystem, and index I/O adapter modules:

- **Pure core modules:** Frontmatter delimiter extraction, YAML 1.2 parsing, validation, and canonical YAML 1.2 formatting, reserved-file validation (`index.md` and `log.md`), timestamp and field-shape checks, Markdown link and OKF path-field extraction, logical URI reference resolution, Markdown body normalization and Unicode UAX #11 GFM table alignment, finding construction, and index document extraction (concept selection, Markdown body, ATX heading `#`–`######`, and frontmatter `title` field construction, Japanese `vaporetto` and English `en_stem` tokenizer and BM25 weight configuration, deterministic `<bundle-key>` derivation from a canonical bundle root path, and freshness comparison against explicit metadata inputs) live in pure core modules.
- **No I/O or ambient state in pure core modules:** Pure core modules MUST NOT import or invoke `std::fs`, `std::env`, `std::process`, `std::io::stdin`, `std::io::stdout`, `std::io::stderr`, `std::time::SystemTime::now`, global mutable state, or CLI, filesystem-walking, platform-cache-directory (`etcetera`), or Tantivy filesystem I/O crates/adapters. Pure core functions accept explicit in-memory inputs and return deterministic typed outputs.
- **Thin CLI, filesystem, and index I/O adapter modules:** CLI, filesystem, and index I/O adapter modules handle command-line argument parsing, directory traversal and file reading, scoped bundle-file writing solely for `format` in `write` mode (`--check` absent), dedicated Tantivy index writing/reading and platform cache-directory resolution via `etcetera` (native app strategy `cache_dir()`) for `index` (and read-only index reading for `search`), diagnostic formatting to standard output and standard error, and exit-status mapping. CLI, filesystem, and index I/O adapter modules MUST NOT duplicate OKF parsing, frontmatter validation, YAML 1.2 formatting, Markdown body or GFM table formatting, URI reference resolution, or index document extraction and tokenizer configuration logic.
- **Read-only default and scoped write adapters:** Non-test Rust code for `deadlinks`, `validate`, `format --check` (`check` mode), `find`, `links`, `toc`, `help`, `version`, and `search` MUST remain strictly read-only with respect to the filesystem (`help` and `version` perform no filesystem access at all) and MUST NOT call filesystem-mutating APIs (`std::fs::write`, `std::fs::File::create`, `std::fs::File::create_new`, `std::fs::create_dir*`, `std::fs::remove_*`, `std::fs::rename`, `std::fs::copy`, `std::fs::hard_link`, `std::fs::set_permissions`, or `std::fs::OpenOptions` with write, create, append, or truncate modes). Filesystem writes are permitted exclusively in two dedicated scoped write adapters: (1) a bundle-confined I/O adapter invoked only by `format` in `write` mode (`--check` absent), solely to overwrite an existing validated in-bundle `.md` file when pure core formatting succeeds for that file and the formatted bytes differ from the original bytes (never creating new files or directories, deleting files or directories, creating hard links, or modifying permissions under the bundle root); and (2) a dedicated index I/O adapter invoked only by `index`, solely to create, write, replace, and remove Tantivy index and freshness metadata files inside the deterministic per-bundle index directory under the platform cache directory resolved via `etcetera` (native app strategy `cache_dir()`), never under the bundle root and never creating hard links or modifying permissions (`std::fs::hard_link`, `std::fs::set_permissions`).
- **Direct unit testability:** Every pure core checking, formatting, and index document extraction function is callable from Rust unit tests (`cargo test`) using in-memory inputs without reading or writing the local filesystem, resolving platform cache directories, or spawning the `okfq` binary.

## Basis

Requirements from [OKF v0.3 Conformance](../constraints/specifications/okf-v0-3-conformance.md):

- `REQ-OKF-04` (Case-sensitive resolution of both in-bundle forms)
- `REQ-OKF-06` (Bundle graph edges)
- `REQ-OKF-07` (Reserved-file conformance)
- `REQ-OKF-08` (Frontmatter parsing and duplicate keys)

Requirements from [validate](../behaviors/validate.md):

- `REQ-VAL-02` (OKF v0.3 bundle conformance check)
- `REQ-VAL-03` (Separation of warnings from conformance errors)
- `REQ-VAL-06` (Read-only and repeatable execution)

Requirements from [deadlinks](../behaviors/deadlinks.md):

- `REQ-DL-02` (In-bundle link and path-field verification)
- `REQ-DL-03` (In-bundle target resolution and case sensitivity)
- `REQ-DL-07` (Read-only and repeatable execution)

Requirements from [format](../behaviors/format.md):

- `REQ-FMT-02` (Canonical YAML 1.2 frontmatter formatting and error rejection)
- `REQ-FMT-03` (Safe Markdown body normalization and UAX #11 GFM table alignment)
- `REQ-FMT-04` (Strict idempotency and minimal writes in `write` mode)
- `REQ-FMT-05` (Strictly read-only `check` mode)

Requirements from [build-index](../behaviors/build-index.md):

- `REQ-IDX-02` (Concept-only indexing scope and bundle-root read boundary)
- `REQ-IDX-03` (Weighted Japanese and English BM25 field indexing)
- `REQ-IDX-04` (Deterministic per-bundle XDG cache placement)
- `REQ-IDX-05` (Freshness detection, no-op up-to-date checks, and `--force` rebuilds)
- `REQ-IDX-06` (Strict bundle read-only guarantee)

## Judgment

The OKF v0.3 conformance, formatting, and indexing requirements are decidable from bytes alone: a parse, a check, or a formatted result depends only on the frontmatter and Markdown given to it, so the functions that realize them take in-memory inputs and return deterministic outputs. Keeping `std::fs`, `std::env`, the process environment, the clock, and the Tantivy and `etcetera` adapters out of those modules is what makes the read-only and repeatable requirements (`REQ-VAL-06`, `REQ-DL-07`, `REQ-FMT-05`, `REQ-IDX-06`) a property of the code rather than of each call site, because a pure module has no way to write. The same separation is what lets the write requirements (`REQ-FMT-04`, `REQ-IDX-04`) be confined to two adapters whose signatures take `&BundleRoot`, and it lets every rule be exercised by `cargo test` with in-memory inputs, which is how the unit tests in `src/core/` run today. Thin adapters keep argument parsing, traversal, diagnostics, and exit-status mapping in one place so that a behavior's output contract is changed in one module.
