---
type: Rule
title: Bundle-Root Path Isolation
description: Design rule confining okfq bundle reads, scoped validate .schema/ reads, scoped format writes, and path resolution to a canonical bundle root while isolating okfq index writes strictly to the per-bundle platform cache directory and excluding dot-paths, external-target symbolic links, and non-Markdown bundle writes.
tags:
  - okfq
  - design-rule
  - rust
  - paths
  - security
  - isolation
---

# Bundle-Root Path Isolation

## Rule

This is a design rule. Non-test Rust code in `okfq` confines all bundle filesystem access (in-bundle reads, scoped bundle-root `.schema/*.json` reads for `validate`, and scoped `format` writes) and in-bundle path resolution to a validated canonical bundle root (the direct `index.md` of an ancestor directory being the sole scoped read outside it, for the bundle-root ancestor note), and confines `okfq index` writes solely to a deterministic per-bundle index directory under the platform cache directory:

- **Validated bundle-root type:** Non-test Rust code MUST represent the bundle root with a dedicated validated type (`BundleRoot`) constructed only after verifying that the selected bundle root path (provided via `--bundle <path>`, or resolved from the current working directory in the thin CLI adapter when `--bundle` is omitted, without calling `std::env::current_dir` from pure core modules) exists, is a directory, and resolves to a canonical bundle root via `std::fs::canonicalize`. Bundle traversal, reading (including `validate` schema loading and `index` concept scanning), `format` writing, and per-bundle index-directory derivation functions MUST accept `&BundleRoot` rather than raw `&Path` or `String` values.
- **No direct host filesystem lookups on untrusted target strings:** Non-test Rust code MUST NOT pass raw Markdown link targets, OKF path-field values, or JSON Schema `$ref` values directly to `Path::join`, `Path::exists`, `std::fs::metadata`, `std::fs::canonicalize`, `std::fs::read*`, or any network client. URI references MUST be resolved lexically (stripping `#fragment`, excluding URI schemes, normalizing relative `.` and `..` dot-segments, and percent-decoding path segments per RFC 3986) into a logical bundle-relative path; any reference resolving above the bundle root via `..` MUST be classified as external without issuing any host filesystem call.
- **Symbolic link containment during traversal:** Directory traversal MUST inspect directory entries using `std::fs::symlink_metadata` rather than implicitly following symbolic links. Before reading or descending into any symbolic link entry under the bundle root, traversal MUST verify via `std::fs::canonicalize` that the resolved target satisfies `starts_with` against the canonical bundle root and track visited canonical directories to prevent symbolic link cycles; any symbolic link whose resolved target lies outside the canonical bundle root or fails canonicalization MUST NOT be read or descended into.
- **Dot-path exclusion:** General bundle directory traversal MUST skip any file or directory entry whose filename starts with `.` without reading it or descending into it (so `.schema/` and all other dot-paths remain excluded from traversal for concepts, assets, reserved files, links, path fields, `deadlinks`, `format`, `find`, `links`, `toc`, and `index`), bundle-file writes MUST reject any path containing a dot-path segment (including `.schema/`), and logical in-bundle path resolution MUST treat any normalized in-bundle path containing a dot-path segment (a segment starting with `.` other than `.` or `..`) as having no in-bundle target.
- **Scoped bundle-root `.schema/` reads for `validate`:** As the sole exception to dot-path exclusion, non-test Rust code MAY read `.json` regular files (or symbolic links resolving to regular files inside the canonical bundle root) directly under the bundle-root `.schema/` directory solely for `validate` schema loading. The schema loader MUST accept `&BundleRoot`, MUST ignore `.schema/` directories in subdirectories, nested directories inside `.schema/`, and non-`.json` files, and MUST inspect `<bundle-root>/.schema` and each direct `.json` entry with `std::fs::symlink_metadata` and verify via `std::fs::canonicalize` that `<bundle-root>/.schema` is a directory and that no symbolic link escapes the canonical bundle root (`starts_with` against the canonical bundle root) or fails canonicalization before reading. Any `$ref` in a loaded schema targeting an external URL or resolving outside the canonical bundle root MUST be rejected without network access or host filesystem reads outside the canonical bundle root. Entries under `.schema/` MUST never be treated as concepts, assets, reserved files, or link/path-field targets and MUST never be written.
- **Scoped ancestor `index.md` reads for the bundle-root ancestor note:** As the sole read outside the canonical bundle root, non-test Rust code invoked by the bundle-reading subcommands (`deadlinks`, `validate`, `format`, `find`, `links`, `toc`, the build mode of `index`, and `search`) MAY, only when the selected bundle root has no `index.md`, walk the canonical ancestors of `&BundleRoot` from the nearest upwards and read only the direct `index.md` of each ancestor (via `std::fs::metadata` requiring a regular file and `std::fs::read_to_string`, inspecting no other entry and never traversing an ancestor) until one whose frontmatter is a valid YAML 1.2 mapping declaring `okf_version` is found; that ancestor's canonical path MUST be used solely to format the one-line `note:` hint on `standard error` (`--quiet` suppresses it) and MUST NOT influence the `BundleSnapshot`, path resolution, `exit status`, or `standard output`. Unreadable, non-regular, or malformed ancestor `index.md` files MUST be skipped silently, and the filesystem root MUST NOT be inspected.
- **Case-sensitive in-bundle target matching:** In-bundle target existence checks MUST match every normalized path segment case-sensitively against the exact entry names enumerated under the validated bundle root rather than querying host `Path::exists` or `std::fs::metadata`, so case-mismatched targets fail consistently on both case-sensitive and case-insensitive filesystems.
- **Bundle-confined `.md` writes:** Every bundle-file write function (invoked solely by `format` in `write` mode) MUST accept `&BundleRoot` and a validated bundle-relative `.md` path (no root or prefix components, no `.` or `..` traversal components, no dot-path segments, and an exact `.md` filename suffix). Before writing, the write adapter MUST inspect the target with `std::fs::symlink_metadata` and verify via `std::fs::canonicalize` that the existing target is a regular file whose canonical path lies inside the canonical bundle root (`starts_with` against the canonical bundle root), has no dot-path segment relative to the canonical bundle root, and ends with `.md`, rejecting any missing path, non-file entry, dot-path, non-`.md` asset, or symbolic link whose target resolves outside the canonical bundle root or fails canonicalization. Write functions MUST never create, modify, or delete any file outside the canonical bundle root or any non-`.md` asset.
- **Scoped per-bundle index-directory writes for `index`:** As the sole permitted write location outside the bundle root (in addition to bundle-confined `.md` writes for `format` in `write` mode), non-test Rust code invoked solely by `okfq index` MAY create, write, replace, and remove Tantivy index and freshness metadata files exclusively inside the deterministic per-bundle index directory under the platform cache directory resolved via `etcetera` (native app strategy `cache_dir()`: `$XDG_CACHE_HOME/okfq/index/<bundle-key>/` on Linux, defaulting to `~/.cache/okfq/index/<bundle-key>/`, and `~/Library/Caches/org.sonesuke.okfq/index/<bundle-key>/` on macOS). The index I/O adapter MUST derive `<bundle-key>` deterministically from the canonical path of `&BundleRoot` (for example, the first 16 hex characters of the SHA-256 of the canonical absolute path, forming a single safe lowercase hexadecimal path segment with no path separators or traversal components), MUST inspect the cache index parent and per-bundle index directory with `std::fs::symlink_metadata` and verify canonical containment so that neither the per-bundle index directory nor any written entry escapes the resolved cache index root or overlaps `&BundleRoot`, and MUST NEVER create, modify, or delete any file or directory under `&BundleRoot` or outside that per-bundle index directory. All other commands (`deadlinks`, `validate`, `format --check`, `find`, `links`, `toc`, `help`, `version`, and `search`) remain strictly read-only with respect to the filesystem.

## Basis

Requirements from [OKF v0.3 Conformance](../constraints/specifications/okf-v0-3-conformance.md):

- `REQ-OKF-01` (Bundle-root read boundary and external-path exclusion)
- `REQ-OKF-02` (Dot-path exclusion)
- `REQ-OKF-03` (Symbolic link containment)
- `REQ-OKF-04` (Case-sensitive resolution of both in-bundle forms)

Requirements from [validate](../behaviors/validate.md):

- `REQ-VAL-15` (Bundle-root ancestor note)
- `REQ-VAL-01` (Bundle root selection via `--bundle`)
- `REQ-VAL-05` (Bundle-root read boundary)
- `REQ-VAL-07` (Bundle-root `.schema/` discovery and no-`.schema/` baseline)
- `REQ-VAL-09` (Schema definition error reporting without network access)

Requirements from [deadlinks](../behaviors/deadlinks.md):

- `REQ-DL-12` (Bundle-root ancestor note)
- `REQ-DL-01` (Bundle root selection via `--bundle`)
- `REQ-DL-03` (In-bundle target resolution and case sensitivity)
- `REQ-DL-04` (Exclusion of external and non-path references)
- `REQ-DL-06` (Bundle-root read boundary)

Requirements from [format](../behaviors/format.md):

- `REQ-FMT-12` (Bundle-root ancestor note)
- `REQ-FMT-01` (Bundle root selection and mode selection via `--bundle` and `--check`)
- `REQ-FMT-04` (Strict idempotency and minimal writes in `write` mode)
- `REQ-FMT-07` (Bundle-root read and write boundary)

Requirements from [build-index](../behaviors/build-index.md):

- `REQ-IDX-15` (Bundle-root ancestor note)
- `REQ-IDX-01` (Bundle root selection and `--force` option)
- `REQ-IDX-02` (Concept-only indexing scope and bundle-root read boundary)
- `REQ-IDX-04` (Deterministic per-bundle XDG cache placement)
- `REQ-IDX-06` (Strict bundle read-only guarantee)

Requirements from [find](../behaviors/find.md):

- `REQ-FIND-12` (Bundle-root ancestor note)

Requirements from [links](../behaviors/links.md):

- `REQ-LNK-11` (Bundle-root ancestor note)

Requirements from [toc](../behaviors/toc.md):

- `REQ-TOC-11` (Bundle-root ancestor note)

Requirements from [search](../behaviors/search.md):

- `REQ-SRCH-12` (Bundle-root ancestor note)

## Judgment

Every command that reads a bundle takes an arbitrary directory as its bundle root, and bundle contents (link targets, path fields, `$ref` values) are untrusted input. A single validated `BundleRoot` type makes the bundle-root boundary a type-level fact rather than a convention repeated in each module, so a function that could read outside the bundle root cannot be written without bypassing the type. Lexical reference resolution plus containment checks against the canonical bundle root gives identical results on case-sensitive and case-insensitive file systems and never touches the host file system for external references. Dot-path exclusion keeps `.schema/` and editor or tooling directories out of every bundle view; the two write locations (in-bundle `.md` files for `format` in `write` mode, and the per-bundle cache index directory for `index`) are the only places where `okfq` changes the file system, which keeps every other command safe to run repeatedly on a repository checkout.
The one read outside the canonical bundle root is the ancestor `index.md` probe behind the bundle-root ancestor note. OKF v0.3 makes the bundle-root `index.md` optional, so `okfq validate handbook/guides` is spec-conformant while silently dropping the root `.schema/` rules; because the positional `<bundle>` (or the current working directory for `toc`) is usually a subdirectory of the intended bundle, naming the nearest ancestor that declares `okf_version` is the only signal a newcomer gets. The probe is confined to the direct `index.md` of canonical ancestors, requires a regular file, skips anything malformed, and feeds only a `standard error` hint, so untrusted ancestor content can change neither the loaded bundle nor the `exit status`.
