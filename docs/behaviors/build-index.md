---
type: Behavior
title: index
description: Expected behavior of okfq index for building or updating a per-bundle Japanese and English BM25 full-text search index of OKF v0.3 concepts under the platform cache directory with optional --force rebuilds, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, without modifying the bundle root.
tags:
  - okfq
  - behavior
  - index
  - search
  - bm25
---

# index

`okfq index [--bundle <path>] [--force]` scans an OKF v0.3 bundle under the bundle root and builds or updates a per-bundle Japanese and English BM25 full-text search index of its concepts under the platform cache directory without modifying any file under the bundle root. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`). Without `--force`, `okfq index` skips rebuilding when an up-to-date index already exists for the current bundle content; with `--force`, `okfq index` always rebuilds and rewrites the index from scratch regardless of freshness.

## Factors and Levels

| Factor            | Level                                              | Guard                                                                                                |
| ----------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `--bundle path`   | `existing directory`                               | Always valid                                                                                         |
| `--bundle path`   | `omitted`                                          | Always valid                                                                                         |
| `--bundle path`   | `omitted (unresolvable current working directory)` | Always valid                                                                                         |
| `--bundle path`   | `missing path`                                     | Always valid                                                                                         |
| `--bundle path`   | `non-directory path`                               | Always valid                                                                                         |
| `Index options`   | `not applicable`                                   | `--bundle path` is neither `existing directory` nor `omitted`                                        |
| `Index options`   | `default`                                          | `--bundle path` is `existing directory` or `omitted`                                                 |
| `Index options`   | `--force`                                          | `--bundle path` is `existing directory` or `omitted`                                                 |
| `Index options`   | `invalid usage`                                    | `--bundle path` is `existing directory` or `omitted`                                                 |
| `Bundle content`  | `not applicable`                                   | `--bundle path` is neither `existing directory` nor `omitted`, or `Index options` is `invalid usage` |
| `Bundle content`  | `empty bundle`                                     | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `Japanese concepts`                                | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `English concepts`                                 | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `mixed-language concepts`                          | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `concepts with excluded files`                     | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `concepts with dot-path and .schema/`              | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `concepts with external-target symbolic link`      | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `concepts with malformed YAML frontmatter`         | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Bundle content`  | `unreadable bundle or file`                        | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Index state`     | `not applicable`                                   | `--bundle path` is neither `existing directory` nor `omitted`, or `Index options` is `invalid usage` |
| `Index state`     | `absent`                                           | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Index state`     | `up to date`                                       | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Index state`     | `stale`                                            | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Index state`     | `inaccessible`                                     | `--bundle path` is `existing directory` or `omitted`, and `Index options` is `default` or `--force`  |
| `Exit status`     | `not run`                                          | Initial state before invocation                                                                      |
| `Exit status`     | `0`                                                | Output state after invocation                                                                        |
| `Exit status`     | `2`                                                | Output state after invocation                                                                        |
| `Standard output` | `not run`                                          | Initial state before invocation                                                                      |
| `Standard output` | `index built summary`                              | Output state after invocation                                                                        |
| `Standard output` | `already up to date summary`                       | Output state after invocation                                                                        |
| `Standard output` | `empty`                                            | Output state after invocation                                                                        |
| `Standard error`  | `not run`                                          | Initial state before invocation                                                                      |
| `Standard error`  | `empty`                                            | Output state after invocation                                                                        |
| `Standard error`  | `operational error diagnostic`                     | Output state after invocation                                                                        |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- `Index options`:
  - `default` omits `--force`; builds or rebuilds the index only when no up-to-date index exists for the current bundle content.
  - `--force` passes `--force`; always rebuilds and rewrites the index from scratch regardless of freshness.
  - `invalid usage` passes an unsupported flag (such as `--check` or an unknown flag), an unexpected positional argument, a missing value for `--bundle`, a repeated single-occurrence flag (`--bundle` or `--force`), or a non-UTF-8 argument (handled without panicking).
- Scope and indexed targets (OKF v0.3 §2, §3.1, §3.2, §4, §4.1, §11.1, §11.2):
  - `okfq index` indexes concepts only. A concept is an in-bundle `.md` file whose filename is not a reserved filename (`index.md` or `log.md`), which is not a dot-path (a file or directory whose name starts with `.`, including `.schema/`), which is not a symbolic link pointing outside the bundle root (such links are not followed and not read), and whose frontmatter starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys and a non-empty `type` string.
  - Reserved files (`index.md` and `log.md` at every directory level), non-concept `.md` files (no frontmatter, or frontmatter with absent, null, or empty `type`, such as `README.md`), non-`.md` assets (including Rust, Python, and other source files, JSON/YAML files, and PDF files), dot-paths (including bundle-root `.schema/`), and external-target symbolic links are excluded from the index.
  - An in-bundle non-reserved `.md` file with malformed YAML frontmatter (unclosed `---` delimiters, invalid YAML 1.2 syntax, a non-mapping frontmatter root, or duplicate frontmatter keys) is skipped cleanly without panicking and is excluded from the index.
  - Indexed targets and BM25 score weights:

    | Target                               | Indexed | Score weight |
    | ------------------------------------ | ------- | ------------ |
    | Markdown body                        | yes     | `1.0`        |
    | Markdown headings (ATX `#`–`######`) | yes     | `2.0`        |
    | Frontmatter `title`                  | yes     | `3.0`        |
    | Frontmatter `tags`                   | no      | —            |
    | Other frontmatter                    | no      | —            |
    | Rust/Python and other source files   | no      | —            |
    | JSON/YAML files                      | no      | —            |
    | PDF                                  | no      | —            |

  - Frontmatter `title` is indexed when `title` is a present, non-empty string; when `title` is absent, null, empty, an empty list, or non-string (OKF v0.3 §4.1, §11.2), the concept is still indexed with an empty `title` field. Markdown headings extract ATX headings (`#`–`######`) from the concept's Markdown body outside fenced and indented code blocks. Markdown body indexes the concept's Markdown body excluding YAML frontmatter. Each indexed document records the concept's bundle-relative file path (with `.md` suffix, `/` separator, no leading `./` or `/`) and concept ID (path without `.md`, OKF v0.3 §2).
- Tokenization and BM25 scoring:
  - Each indexed field (`title`, Markdown headings, and Markdown body) is stored in both Japanese (`vaporetto` tokenizer) and English (`en_stem` tokenizer) fields indexed with BM25 scoring.
  - Field weights (`3.0` for frontmatter `title`, `2.0` for ATX headings `#`–`######`, `1.0` for Markdown body) multiply the field-level BM25 contribution so that `title` matches outrank heading matches, which outrank body matches.
- Index storage (XDG Base Directory):
  - The index is written under the platform cache directory resolved via the `etcetera` crate's native app strategy (`choose_native_strategy` with `AppStrategyArgs { top_level_domain: "org", author: "sonesuke", app_name: "okfq" }` `cache_dir()`): `$XDG_CACHE_HOME/okfq/index/<bundle-key>/` on Linux (defaulting to `~/.cache/okfq/index/<bundle-key>/`) and `~/Library/Caches/org.sonesuke.okfq/index/<bundle-key>/` on macOS.
  - `<bundle-key>` is derived deterministically from the canonical bundle root path (for example, the first 16 hex characters of the SHA-256 of the canonical absolute path) so the same canonical bundle always maps to the same index directory and different bundles never collide.
- Build and freshness behavior:
  - `okfq index` scans the bundle and (re)builds the index from scratch, replacing any existing index for `<bundle-key>`.
  - Freshness is determined from the bundle's concept file paths and modification times (or content hashes) recorded in the index metadata.
  - Without `--force` (`default`), when an `up to date` index already exists for the current bundle content, `okfq index` reports that the index is already up to date and performs no rewrite of the index directory.
  - With `--force`, `okfq index` always rebuilds and rewrites the index from scratch regardless of freshness.
- `Bundle content` levels (levels other than `not applicable` apply when `--bundle path` is `existing directory` or `omitted` and `Index options` is `default` or `--force`):
  - `empty bundle`: an empty directory, or a bundle containing zero concepts (such as only reserved files, non-concept `.md` files, or non-`.md` assets).
  - `Japanese concepts`: one or more in-bundle concepts with Japanese text in Markdown bodies, ATX headings `#`–`######`, and frontmatter `title` values.
  - `English concepts`: one or more in-bundle concepts with English text in Markdown bodies, ATX headings `#`–`######`, and frontmatter `title` values.
  - `mixed-language concepts`: in-bundle concepts combining Japanese and English text across Markdown bodies, ATX headings `#`–`######`, and frontmatter `title` values (including concepts without frontmatter `title`).
  - `concepts with excluded files`: in-bundle concepts carrying `tags` and other frontmatter keys (such as `description`, `status`, `sources`, and `x-*` extension keys) alongside reserved files (`index.md` and `log.md`), non-concept `.md` files (such as `README.md`), Rust/Python and other source files, JSON/YAML files, and PDF or other non-`.md` assets.
  - `concepts with dot-path and .schema/`: in-bundle concepts alongside dot-path files and directories (such as `.hidden/notes.md` and bundle-root `.schema/concept.json`).
  - `concepts with external-target symbolic link`: in-bundle concepts alongside a symbolic link under the bundle root pointing outside the bundle root.
  - `concepts with malformed YAML frontmatter`: in-bundle concepts alongside a non-reserved in-bundle `.md` file with unclosed `---` delimiters, invalid YAML 1.2 syntax, a non-mapping frontmatter root, or duplicate frontmatter keys.
  - `unreadable bundle or file`: the bundle root directory, an in-bundle subdirectory, or an in-bundle `.md` file (excluding dot-paths and external-target symbolic links) cannot be read due to an I/O error.
- `Index state` levels (levels other than `not applicable` apply when `--bundle path` is `existing directory` or `omitted` and `Index options` is `default` or `--force`):
  - `absent`: no index exists for `<bundle-key>` under the platform cache directory.
  - `up to date`: an existing index for `<bundle-key>` has valid metadata matching the current bundle's concept file paths and modification times (or content hashes).
  - `stale`: an existing readable and writable index for `<bundle-key>` does not match the current bundle's concept set (for example, after a concept is added, modified, or removed) or has missing or incompatible freshness metadata, requiring a rebuild from scratch.
  - `inaccessible`: the platform cache directory cannot be resolved, or the per-bundle index directory cannot be created, read, or written due to a filesystem or permission I/O error (such as an unwritable cache directory or a non-directory file at the index directory path).
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run`, `Standard output` is `not run`, and `Standard error` is `not run` (when invoked after an earlier command, `index` overwrites `Exit status`, `Standard output`, and `Standard error` solely from `--bundle path`, `Index options`, `Bundle content`, and `Index state`).
- Invalid `--bundle path` levels fail with `Exit status` `2` and `operational error diagnostic` whether `--force` is absent or present; `invalid usage` is detected from command-line parsing alone and yields `Exit status` `2` regardless of `--bundle path`, `Bundle content`, and `Index state`.

## Expected Values

| Input: `--bundle path`                             | Input: `Index options` | Input: `Bundle content`                       | Input: `Index state` | Expected: `Index state` | Expected: `Exit status` | Expected: `Standard output`  | Expected: `Standard error`     |
| -------------------------------------------------- | ---------------------- | --------------------------------------------- | -------------------- | ----------------------- | ----------------------- | ---------------------------- | ------------------------------ |
| `missing path`                                     | `not applicable`       | `not applicable`                              | `not applicable`     | `not applicable`        | `2`                     | `empty`                      | `operational error diagnostic` |
| `non-directory path`                               | `not applicable`       | `not applicable`                              | `not applicable`     | `not applicable`        | `2`                     | `empty`                      | `operational error diagnostic` |
| `omitted (unresolvable current working directory)` | `not applicable`       | `not applicable`                              | `not applicable`     | `not applicable`        | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `invalid usage`        | `not applicable`                              | `not applicable`     | `not applicable`        | `2`                     | `empty`                      | `operational error diagnostic` |
| `omitted`                                          | `invalid usage`        | `not applicable`                              | `not applicable`     | `not applicable`        | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `default`              | `empty bundle`                                | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `empty bundle`                                | `up to date`         | `up to date`            | `0`                     | `already up to date summary` | `empty`                        |
| `existing directory`                               | `default`              | `Japanese concepts`                           | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `Japanese concepts`                           | `up to date`         | `up to date`            | `0`                     | `already up to date summary` | `empty`                        |
| `existing directory`                               | `default`              | `English concepts`                            | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `English concepts`                            | `up to date`         | `up to date`            | `0`                     | `already up to date summary` | `empty`                        |
| `existing directory`                               | `default`              | `mixed-language concepts`                     | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `mixed-language concepts`                     | `up to date`         | `up to date`            | `0`                     | `already up to date summary` | `empty`                        |
| `existing directory`                               | `default`              | `mixed-language concepts`                     | `stale`              | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `mixed-language concepts`                     | `inaccessible`       | `inaccessible`          | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `default`              | `concepts with excluded files`                | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `concepts with dot-path and .schema/`         | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `concepts with external-target symbolic link` | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `concepts with malformed YAML frontmatter`    | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `default`              | `unreadable bundle or file`                   | `absent`             | `absent`                | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `default`              | `unreadable bundle or file`                   | `up to date`         | `up to date`            | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `--force`              | `empty bundle`                                | `up to date`         | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `--force`              | `mixed-language concepts`                     | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `--force`              | `mixed-language concepts`                     | `up to date`         | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `--force`              | `mixed-language concepts`                     | `stale`              | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `existing directory`                               | `--force`              | `mixed-language concepts`                     | `inaccessible`       | `inaccessible`          | `2`                     | `empty`                      | `operational error diagnostic` |
| `existing directory`                               | `--force`              | `unreadable bundle or file`                   | `up to date`         | `up to date`            | `2`                     | `empty`                      | `operational error diagnostic` |
| `omitted`                                          | `default`              | `mixed-language concepts`                     | `absent`             | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `omitted`                                          | `default`              | `mixed-language concepts`                     | `up to date`         | `up to date`            | `0`                     | `already up to date summary` | `empty`                        |
| `omitted`                                          | `default`              | `mixed-language concepts`                     | `stale`              | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `omitted`                                          | `--force`              | `mixed-language concepts`                     | `up to date`         | `up to date`            | `0`                     | `index built summary`        | `empty`                        |
| `omitted`                                          | `default`              | `mixed-language concepts`                     | `inaccessible`       | `inaccessible`          | `2`                     | `empty`                      | `operational error diagnostic` |
| `omitted`                                          | `default`              | `unreadable bundle or file`                   | `absent`             | `absent`                | `2`                     | `empty`                      | `operational error diagnostic` |

- Every row starts from `Exit status` = `not run`, `Standard output` = `not run`, and `Standard error` = `not run`; in the expected state, `--bundle path`, `Index options`, and `Bundle content` remain unchanged.
- For every valid indexable level of `Bundle content` (`empty bundle`, `Japanese concepts`, `English concepts`, `mixed-language concepts`, `concepts with excluded files`, `concepts with dot-path and .schema/`, `concepts with external-target symbolic link`, and `concepts with malformed YAML frontmatter`) and every `Index state` level (not only the representative rows shown above), `default` transitions `absent` and `stale` to `up to date` with `0`, `index built summary`, and `empty` standard error (building or rebuilding from scratch and replacing any existing index), keeps `up to date` unchanged with `0`, `already up to date summary`, and `empty` standard error (performing no rewrite), and keeps `inaccessible` unchanged with `2`, `empty` standard output, and `operational error diagnostic`; `--force` transitions `absent`, `up to date`, and `stale` to `up to date` with `0`, `index built summary`, and `empty` standard error (always rebuilding and rewriting from scratch), and keeps `inaccessible` unchanged with `2`, `empty` standard output, and `operational error diagnostic`. For `unreadable bundle or file` with any `Index state` and either `default` or `--force`, `Index state` remains unchanged (no partial index is written and any existing index is preserved) with `2`, `empty` standard output, and `operational error diagnostic`.
- For every `Index options`, `Bundle content`, and `Index state` level (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Index state`, `Exit status`, `Standard output`, and `Standard error` as `existing directory`.
- `index built summary` writes a short LF-terminated UTF-8 summary to standard output reporting the indexed concept count (including `0` for `empty bundle`) and the per-bundle index directory path, with `empty` standard error.
- `already up to date summary` writes a short LF-terminated UTF-8 summary to standard output reporting that the index is already up to date together with the indexed concept count and the per-bundle index directory path, with `empty` standard error and zero writes to the index directory.
- `empty` writes zero bytes to the stream.
- `operational error diagnostic` writes LF-terminated UTF-8 text to standard error (with `empty` standard output and `Exit status` = `2`): for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `invalid usage`, the diagnostic names the offending argument or flag and guides the developer to `okfq help`; for `unreadable bundle or file`, the diagnostic names `--bundle path` and the failing bundle-relative path; for `inaccessible`, the diagnostic names the cache or per-bundle index directory and the I/O error.
- Strict bundle read-only guarantee: in every row, `okfq index` never creates, modifies, or deletes any file or directory under the bundle root; filesystem writes occur exclusively inside the per-bundle index directory under the platform cache directory.
