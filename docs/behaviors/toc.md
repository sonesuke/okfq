---
type: Behavior
title: toc
description: Expected behavior of okfq toc for displaying a nested Markdown table of contents of an OKF v0.3 bundle or subdirectory down to a chosen subdirectory expansion depth, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
tags: [okfq, behavior, toc]
---

# toc

`okfq toc [--bundle <path>] [<subdir>] [--depth <n>]` displays a deterministic nested Markdown bullet list table of contents of an OKF v0.3 bundle or subdirectory down to a chosen subdirectory expansion depth on standard output, without modifying files. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`). When `<subdir>` is omitted, the table of contents starts at the bundle root; when `--depth` is omitted, all nested subdirectories are expanded.

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `omitted` | Always valid |
| `--bundle path` | `omitted (unresolvable current working directory)` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `TOC options` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted` |
| `TOC options` | `default` | `--bundle path` is `existing directory` or `omitted` |
| `TOC options` | `--depth 0` | `--bundle path` is `existing directory` or `omitted` |
| `TOC options` | `--depth 1` | `--bundle path` is `existing directory` or `omitted` |
| `TOC options` | `--depth 2` | `--bundle path` is `existing directory` or `omitted` |
| `TOC options` | `invalid --depth` | `--bundle path` is `existing directory` or `omitted` |
| `TOC options` | `invalid usage` | `--bundle path` is `existing directory` or `omitted` |
| `Target subdirectory` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `TOC options` is an invalid level |
| `Target subdirectory` | `omitted` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target subdirectory` | `existing subdirectory` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target subdirectory` | `missing subdirectory` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target subdirectory` | `file path` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target subdirectory` | `dot-path` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target subdirectory` | `path outside bundle root` | `--bundle path` is `existing directory` or `omitted`, and `TOC options` is a valid level |
| `Target directory` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `TOC options` is an invalid level, or `Target subdirectory` is neither `omitted` nor `existing subdirectory` |
| `Target directory` | `no concepts` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `concept-free subdirectories only` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `excluded entries only` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `direct concepts only` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `nested hierarchy` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `concepts without title or description` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `nested hierarchy with concept-free subdirectories and excluded entries` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Target directory` | `unreadable file` | `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory` |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Output` | `not run` | Initial state before invocation |
| `Output` | `nested table of contents` | Output state after invocation |
| `Output` | `empty table of contents` | Output state after invocation |
| `Output` | `operational error` | Output state after invocation |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- `TOC options` valid levels:
  - `default` omits `--depth` and expands all concept-bearing nested subdirectories to unlimited depth.
  - `--depth <n>`: non-negative base-10 integer (`>= 0`) controlling how many levels of child directories beneath the target directory are expanded:
    - `--depth 0`: displays direct concepts and concept-bearing child directory names under the target directory without expanding child directories.
    - `--depth 1`: expands concept-bearing child directories by 1 level, displaying their direct concepts and concept-bearing grandchild directory names without expanding grandchildren.
    - `--depth 2`: represents arbitrary `--depth k` (`k >= 2`), expanding up to `k` levels of concept-bearing child directories beneath the target directory (displaying direct concepts and unexpanded directory names at level `k` without expanding level `k` directories).
- `TOC options` invalid levels: `invalid --depth` passes `--depth <n>` where `<n>` is negative, empty, or not a valid non-negative base-10 integer; `invalid usage` passes more than one positional `<subdir>` argument, passes an unknown flag, passes a flag with a missing value, or repeats any single-occurrence flag (`--bundle` or `--depth`) more than once.
- `Target subdirectory` resolution (`<subdir>`, OKF v0.3 §3, §3.2):
  - `omitted` passes no `<subdir>` positional argument and sets the target directory to the bundle root.
  - When `<subdir>` is provided, an empty string (`""`) is `missing subdirectory`. Otherwise, resolution strips an optional leading `/` or `./` and an optional trailing `/`, normalizes `.` and `..` segments lexically against the bundle root (with `/` as the separator) without reading outside the bundle root, and matches each normalized path segment case-sensitively against actual entries under the bundle root:
    - If normalization escapes above the bundle root (such as `../outside` or `/../outside`) or resolves through a symbolic link pointing outside the bundle root, it is `path outside bundle root`.
    - If any normalized segment is a dot-path (starts with `.`), it is `dot-path`.
    - If the normalized path is empty (from `/`, `.`, or `./`), it names the bundle root directory itself and is `existing subdirectory`.
    - If the normalized path matches an existing in-bundle directory case-sensitively (without traversing an external-target symbolic link), it is `existing subdirectory`.
    - If the normalized path matches an existing in-bundle non-directory file (concept `.md`, reserved `index.md` or `log.md`, non-concept `.md`, or non-`.md` asset), it is `file path`.
    - Otherwise (including case-mismatched paths such as `Constraints` when only `constraints` exists, or paths through a missing intermediate directory), it is `missing subdirectory`.
- Scope, included entries, and traversal boundary (OKF v0.3 §3.1, §3.2, §4, §4.1, §8, §11.1, §11.2):
  - **Included concepts:** in-bundle concepts under the target directory. A concept is an in-bundle `.md` file whose filename is not a reserved filename (`index.md` or `log.md`), which is not a dot-path (a file or directory whose name starts with `.`), which is not a symbolic link pointing outside the bundle root (such links are not followed and not read), and whose frontmatter starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys and a non-empty `type` string.
  - **Included subdirectories:** in-bundle subdirectories under the target directory (excluding dot-paths and external-target symbolic links) that contain at least one concept directly or in any descendant subdirectory (`concept-bearing subdirectories`).
  - **Excluded entries:** reserved files (`index.md` and `log.md`), non-concept `.md` files (no frontmatter, or frontmatter with absent, null, or empty `type`, such as `README.md`), non-`.md` assets, dot-paths, external-target symbolic links, `.md` files with malformed frontmatter (unclosed `---` delimiters, invalid YAML 1.2 syntax, a non-mapping frontmatter root, or duplicate frontmatter keys; skipped cleanly without panicking), and subdirectories that contain no concepts directly or in any descendant subdirectory (`concept-free subdirectories`).
  - **I/O errors:** an in-bundle `.md` file under the target directory (excluding dot-paths and external-target symbolic links) that cannot be read due to an I/O error (such as unreadable permissions) is `unreadable file`, regardless of `--depth` because descendant subdirectories are inspected to determine whether a child subdirectory is concept-bearing.
- `Target directory` levels (levels other than `not applicable` apply when `--bundle path` is `existing directory` or `omitted`, `TOC options` is a valid level, and `Target subdirectory` is `omitted` or `existing subdirectory`):
  - `no concepts`: the target directory is an empty directory containing zero entries.
  - `concept-free subdirectories only`: the target directory contains subdirectories (single-level or nested) that contain zero concepts (empty directories or directories holding only excluded entries), and zero direct concepts.
  - `excluded entries only`: the target directory contains only excluded entries (reserved files `index.md` and `log.md`, non-concept `.md` files such as `README.md`, non-`.md` assets, dot-paths, external-target symbolic links, and `.md` files with malformed frontmatter) and zero concepts.
  - `direct concepts only`: the target directory contains at least one direct concept and zero concept-bearing subdirectories.
  - `nested hierarchy`: the target directory contains direct concepts and nested concept-bearing subdirectories spanning at least three directory levels (child, grandchild, and great-grandchild), including a concept-bearing child subdirectory whose concepts live only in a descendant subdirectory (verifying that `--depth 0` still lists that child directory name).
  - `concepts without title or description`: the target directory contains concepts covering every metadata omission case: non-empty `title` and non-empty `description`; absent, null, or empty `title` with non-empty `description`; non-empty `title` with absent, null, or empty `description`; and both `title` and `description` absent, null, or empty.
  - `nested hierarchy with concept-free subdirectories and excluded entries`: `nested hierarchy` plus concept-free subdirectories (single-level and nested empty or asset-only directories), reserved files (`index.md` and `log.md`), non-concept `.md` files (such as `README.md`), non-`.md` assets, dot-paths, external-target symbolic links, and in-bundle non-reserved `.md` files with malformed frontmatter.
  - `unreadable file`: at least one in-bundle `.md` file under the target directory (excluding dot-paths and external-target symbolic links) cannot be read due to an I/O error.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Output` is `not run` (when invoked after an earlier command, `toc` overwrites `Exit status` and `Output` solely from `--bundle path`, `TOC options`, `Target subdirectory`, and `Target directory`).
- Invalid `TOC options` levels are operational errors detected from the command line alone: they yield `2` regardless of `Target subdirectory` and `Target directory`, and no entry is listed.

## Expected Values

| Input: `--bundle path` | Input: `TOC options` | Input: `Target subdirectory` | Input: `Target directory` | Expected: `Exit status` | Expected: `Output` |
| --- | --- | --- | --- | --- | --- |
| `missing path` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `non-directory path` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `omitted (unresolvable current working directory)` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --depth` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid usage` | `not applicable` | `not applicable` | `2` | `operational error` |
| `omitted` | `invalid --depth` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `missing subdirectory` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `file path` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `dot-path` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `path outside bundle root` | `not applicable` | `2` | `operational error` |
| `omitted` | `default` | `missing subdirectory` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `omitted` | `no concepts` | `0` | `empty table of contents` |
| `existing directory` | `default` | `omitted` | `concept-free subdirectories only` | `0` | `empty table of contents` |
| `existing directory` | `default` | `omitted` | `excluded entries only` | `0` | `empty table of contents` |
| `existing directory` | `default` | `omitted` | `direct concepts only` | `0` | `nested table of contents` |
| `existing directory` | `default` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `default` | `omitted` | `concepts without title or description` | `0` | `nested table of contents` |
| `existing directory` | `default` | `omitted` | `nested hierarchy with concept-free subdirectories and excluded entries` | `0` | `nested table of contents` |
| `existing directory` | `default` | `omitted` | `unreadable file` | `2` | `operational error` |
| `existing directory` | `default` | `existing subdirectory` | `no concepts` | `0` | `empty table of contents` |
| `existing directory` | `default` | `existing subdirectory` | `concept-free subdirectories only` | `0` | `empty table of contents` |
| `existing directory` | `default` | `existing subdirectory` | `direct concepts only` | `0` | `nested table of contents` |
| `existing directory` | `default` | `existing subdirectory` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `default` | `existing subdirectory` | `nested hierarchy with concept-free subdirectories and excluded entries` | `0` | `nested table of contents` |
| `existing directory` | `default` | `existing subdirectory` | `unreadable file` | `2` | `operational error` |
| `existing directory` | `--depth 0` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `--depth 0` | `omitted` | `nested hierarchy with concept-free subdirectories and excluded entries` | `0` | `nested table of contents` |
| `existing directory` | `--depth 0` | `omitted` | `concept-free subdirectories only` | `0` | `empty table of contents` |
| `existing directory` | `--depth 0` | `existing subdirectory` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `--depth 0` | `omitted` | `unreadable file` | `2` | `operational error` |
| `existing directory` | `--depth 1` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `--depth 1` | `omitted` | `nested hierarchy with concept-free subdirectories and excluded entries` | `0` | `nested table of contents` |
| `existing directory` | `--depth 1` | `existing subdirectory` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `--depth 2` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `existing directory` | `--depth 2` | `existing subdirectory` | `nested hierarchy` | `0` | `nested table of contents` |
| `omitted` | `default` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `omitted` | `default` | `omitted` | `no concepts` | `0` | `empty table of contents` |
| `omitted` | `--depth 0` | `existing subdirectory` | `nested hierarchy` | `0` | `nested table of contents` |
| `omitted` | `--depth 1` | `omitted` | `nested hierarchy` | `0` | `nested table of contents` |
| `omitted` | `default` | `omitted` | `unreadable file` | `2` | `operational error` |

- Every row starts from `Exit status` = `not run` and `Output` = `not run`; in the expected state, `--bundle path`, `TOC options`, `Target subdirectory`, and `Target directory` remain unchanged.
- For every valid `TOC options` level (`default`, `--depth 0`, `--depth 1`, `--depth 2`, and any `--depth k` with `k >= 0`), valid `Target subdirectory` level (`omitted` or `existing subdirectory`), and valid `Target directory` level (not only the representative rows shown above), the expected `Exit status` and `Output` follow the single rule: `unreadable file` yields `2` with `operational error`; `no concepts`, `concept-free subdirectories only`, and `excluded entries only` yield `0` with `empty table of contents`; `direct concepts only`, `nested hierarchy`, `concepts without title or description`, and `nested hierarchy with concept-free subdirectories and excluded entries` yield `0` with `nested table of contents`.
- For every `TOC options`, `Target subdirectory`, and `Target directory` level (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status` and `Output` as `existing directory`.
- `nested table of contents` emits a deterministic nested Markdown bullet list on standard output, each line terminated by LF, with no outer wrapper line for the target directory itself and no other text on standard output:
  - Direct entries under the target directory are emitted at indentation level `0` (zero leading spaces); each expanded child directory indents its direct entries by `2` spaces per nesting level (`2 * level` leading spaces).
  - At every directory level, sibling entries (concept-bearing subdirectories and direct concepts) are sorted lexicographically ascending by Unicode code point of their entry name (`<dir-name>` for a subdirectory and filename `<file-name>` including `.md` for a concept).
  - Directory line: `<indent>- <dir-name>/`. When `--depth` is omitted, every listed subdirectory is expanded recursively; when `--depth k` is given, a subdirectory at nesting level `d < k` is expanded and a subdirectory at nesting level `d == k` is emitted without its children.
  - Concept line: `<indent>- [<title>](<bundle-relative-path>) - <description>` when frontmatter `description` is a present, non-empty string, or `<indent>- [<title>](<bundle-relative-path>)` when `description` is absent, null, empty, an empty list, or not a string (OKF v0.3 §11.2). `<title>` uses frontmatter `title` when `title` is a present, non-empty string, and falls back to the concept filename stem (filename without `.md`, such as `rust-toolset` for `rust-toolset.md`) when `title` is absent, null, empty, an empty list, or not a string (OKF v0.3 §4.1, §11.2). Leading and trailing whitespace on `title` or `description` is trimmed and internal line breaks are collapsed to single spaces so every concept renders as a single list line (a whitespace-only value is treated as empty). `<bundle-relative-path>` is the concept's bundle-relative file path with `.md` suffix (such as `constraints/local/rust-toolset.md`), using `/` as the only separator and no leading `./` or `/`, even when `<subdir>` scopes the listing.
- `empty table of contents` writes nothing to standard output.
- For `operational error` (`Exit status` = `2`), `toc` writes a diagnostic to standard error and nothing to standard output: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `invalid --depth` and `invalid usage`, the diagnostic names the offending flag and argument (or extra positional argument); for every invalid `Target subdirectory` (`missing subdirectory`, `file path`, `dot-path`, and `path outside bundle root`), the diagnostic names `<subdir>` and why it does not resolve to an existing in-bundle directory; for `unreadable file`, the diagnostic names `--bundle path` and the failing bundle-relative file path.
- `toc` is strictly read-only: no file is created, modified, or deleted under or outside the bundle root in every row.
- Repeated invocations with the same `--bundle path`, `TOC options`, and `Target subdirectory` against an unchanged `Target directory` produce identical standard output and `Exit status`.
