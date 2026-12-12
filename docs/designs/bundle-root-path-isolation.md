---
type: Design Rule
title: Bundle-Root Path Isolation
description: Source-level rule confining okfq filesystem reads, writes, and path resolution to a canonical bundle root while excluding dot-paths, external-target symbolic links, and non-Markdown writes.
tags: [okfq, design-rule, rust, paths, security, isolation]
---

# Bundle-Root Path Isolation

## Design Rule

Non-test Rust code in `okfq` confines all bundle filesystem access (reads and scoped `format` writes) and in-bundle path resolution to a validated canonical bundle root:

- **Validated bundle-root type:** Non-test Rust code MUST represent the bundle root with a dedicated validated type (`BundleRoot`) constructed only after verifying that the selected bundle root path (provided via `--bundle <path>`, or resolved from the current working directory in the thin CLI adapter when `--bundle` is omitted, without calling `std::env::current_dir` from pure core modules) exists, is a directory, and resolves to a canonical bundle root via `std::fs::canonicalize`. Bundle traversal, reading, and writing functions MUST accept `&BundleRoot` rather than raw `&Path` or `String` values.
- **No direct host filesystem lookups on untrusted target strings:** Non-test Rust code MUST NOT pass raw Markdown link targets or OKF path-field values directly to `Path::join`, `Path::exists`, `std::fs::metadata`, `std::fs::canonicalize`, or `std::fs::read*`. URI references MUST be resolved lexically (stripping `#fragment`, excluding URI schemes, normalizing relative `.` and `..` dot-segments, and percent-decoding path segments per RFC 3986) into a logical bundle-relative path; any reference resolving above the bundle root via `..` MUST be classified as external without issuing any host filesystem call.
- **Symbolic link containment during traversal:** Directory traversal MUST inspect directory entries using `std::fs::symlink_metadata` rather than implicitly following symbolic links. Before reading or descending into any symbolic link entry under the bundle root, traversal MUST verify via `std::fs::canonicalize` that the resolved target satisfies `starts_with` against the canonical bundle root and track visited canonical directories to prevent symbolic link cycles; any symbolic link whose resolved target lies outside the canonical bundle root or fails canonicalization MUST NOT be read or descended into.
- **Dot-path exclusion:** Directory traversal MUST skip any file or directory entry whose filename starts with `.` without reading it or descending into it, bundle-file writes MUST reject any path containing a dot-path segment, and logical in-bundle path resolution MUST treat any normalized in-bundle path containing a dot-path segment (a segment starting with `.` other than `.` or `..`) as having no in-bundle target.
- **Case-sensitive in-bundle target matching:** In-bundle target existence checks MUST match every normalized path segment case-sensitively against the exact entry names enumerated under the validated bundle root rather than querying host `Path::exists` or `std::fs::metadata`, so case-mismatched targets fail consistently on both case-sensitive and case-insensitive filesystems.
- **Bundle-confined `.md` writes:** Every bundle-file write function (invoked solely by `format` in `write` mode) MUST accept `&BundleRoot` and a validated bundle-relative `.md` path (no root or prefix components, no `.` or `..` traversal components, no dot-path segments, and an exact `.md` filename suffix). Before writing, the write adapter MUST inspect the target with `std::fs::symlink_metadata` and verify via `std::fs::canonicalize` that the existing target is a regular file whose canonical path lies inside the canonical bundle root (`starts_with` against the canonical bundle root), has no dot-path segment relative to the canonical bundle root, and ends with `.md`, rejecting any missing path, non-file entry, dot-path, non-`.md` asset, or symbolic link whose target resolves outside the canonical bundle root or fails canonicalization. Write functions MUST never create, modify, or delete any file outside the canonical bundle root or any non-`.md` asset.

## Basis

- [`OKF v0.3 Conformance`](../constraints/specifications/okf-v0-3-conformance.md): defines the bundle-root filesystem boundary, dot-path exclusion, symbolic link restriction, external path classification, non-Markdown asset distinction, and case-sensitive bundle path obligations.
- [`Rust Toolset`](../constraints/local/rust-toolset.md): fixes Rust (`rustc` and `cargo`) for `okfq`, grounding the validated `BundleRoot` type and `std::fs` isolation rules.
- [`Validate an OKF Bundle`](../use-cases/validate-bundle.md): `REQ-VAL-01` (Bundle root selection via `--bundle`) and `REQ-VAL-05` (Bundle-root read boundary).
- [`Check an OKF Bundle for Broken Links`](../use-cases/check-deadlinks.md): `REQ-DL-01` (Bundle root selection via `--bundle`), `REQ-DL-03` (In-bundle target resolution and case sensitivity), `REQ-DL-04` (Exclusion of external and non-path references), and `REQ-DL-06` (Bundle-root read boundary).
- [`Format an OKF Bundle`](../use-cases/format-bundle.md): `REQ-FMT-01` (Bundle root selection and mode selection via `--bundle` and `--check`), `REQ-FMT-04` (Strict idempotency and minimal writes in `write` mode), and `REQ-FMT-07` (Bundle-root read and write boundary).
