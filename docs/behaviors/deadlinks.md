---
type: Behavior
title: deadlinks
description: Expected behavior of okfq deadlinks for checking in-bundle Markdown links and OKF path fields under the bundle root specified with --bundle and reporting broken targets.
tags: [okfq, behavior, deadlinks, links]
---

# deadlinks

`okfq deadlinks --bundle <path>` checks in-bundle Markdown links and OKF path fields under the bundle root specified with `--bundle` without modifying files.

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `Bundle references` | `not applicable` | `--bundle path` is not `existing directory` |
| `Bundle references` | `no references` | `--bundle path` is `existing directory` |
| `Bundle references` | `valid root-relative targets` | `--bundle path` is `existing directory` |
| `Bundle references` | `valid file-relative targets` | `--bundle path` is `existing directory` |
| `Bundle references` | `valid percent-encoded targets` | `--bundle path` is `existing directory` |
| `Bundle references` | `external URLs` | `--bundle path` is `existing directory` |
| `Bundle references` | `scope descriptors` | `--bundle path` is `existing directory` |
| `Bundle references` | `paths resolving outside bundle root` | `--bundle path` is `existing directory` |
| `Bundle references` | `excluded dot-path with broken reference` | `--bundle path` is `existing directory` |
| `Bundle references` | `excluded external-target symbolic link with broken reference` | `--bundle path` is `existing directory` |
| `Bundle references` | `broken Markdown link target` | `--bundle path` is `existing directory` |
| `Bundle references` | `broken OKF path field target` | `--bundle path` is `existing directory` |
| `Bundle references` | `case-mismatched target` | `--bundle path` is `existing directory` |
| `Bundle references` | `percent-decoded missing target` | `--bundle path` is `existing directory` |
| `Bundle references` | `target inside dot-path` | `--bundle path` is `existing directory` |
| `Bundle references` | `mixed valid, external, and broken targets` | `--bundle path` is `existing directory` |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `1` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Findings` | `not run` | Initial state before invocation |
| `Findings` | `no findings` | Output state after invocation |
| `Findings` | `dead-link findings` | Output state after invocation |
| `Findings` | `operational error` | Output state after invocation |

- `--bundle path`: `existing directory` resolves to a directory used as the bundle root; `missing path` does not exist; `non-directory path` exists and is not a directory (such as a regular file).
- Traversal boundary: dot-paths (files or directories whose names start with `.`, OKF v0.3 §3.2) are excluded from the bundle and not scanned; symbolic links pointing outside the bundle root (OKF v0.3 §3.2) are not followed and not scanned.
- Checked reference sources:
  - Markdown links: CommonMark inline links (`[text](target)`) and reference-style links across every in-bundle `.md` file (concepts, reserved files `index.md` and `log.md`, and non-concept `.md` files); non-OKF syntaxes such as `[[wikilinks]]` and code spans are not Markdown links (OKF v0.3 §6.1).
  - OKF path fields: `resource`, `sources[].resource` (including single-item bare-mapping `sources` per OKF v0.3 §11.2), `computation`, `executor.resource`, `attester.resource`, and `superseded_by` in concept frontmatter (OKF v0.3 §6.2).
- Resolution rules (OKF v0.3 §6, §6.1, §6.2):
  - Strip any `#fragment` suffix from a URI reference before resolving the path; a `#fragment`-only Markdown link resolves to the containing file.
  - A value with a URI scheme (such as `https:` or `mailto:`) is an external URL and is not read from the local filesystem.
  - A `sources[].resource` value that is a non-followable population or scope descriptor (a free-text description such as `all queries in BigQuery project X`, rather than a percent-encoded RFC 3986 URI reference, OKF v0.3 §5.1, §6) is not checked against the local filesystem.
  - A remaining URI reference starting with `/` resolves from the bundle root; any other URI reference resolves from the directory of the containing file.
  - Normalize RFC 3986 relative dot-segments (`.` and `..`) and percent-decode path segments per RFC 3986.
  - If the resolved path lies outside the bundle root (lexically via `..` or through a symbolic link pointing outside the bundle root), it is external, is not read from the local filesystem, and is not reported as a broken in-bundle target (OKF v0.3 §3.2, §6).
  - For paths staying inside the bundle root, match every path segment case-sensitively against actual directory entries under the bundle root; valid targets include concepts, non-concept `.md` files, assets, and directories (OKF v0.3 §3.2, §6, §6.1).
  - A normalized in-bundle path containing any dot-path segment (a segment starting with `.` other than `.` or `..`) has no in-bundle target because dot-paths are excluded from the bundle (OKF v0.3 §3.2).
- `Bundle references` levels:
  - `no references`: empty directory or in-bundle `.md` files containing no Markdown links and no OKF path fields.
  - `valid root-relative targets`: in-bundle `/...` Markdown links and OKF path fields (with or without `#fragment`) resolving to existing concepts, non-concept `.md` files, assets, or directories inside the bundle root.
  - `valid file-relative targets`: in-bundle relative Markdown links and OKF path fields (`other.md`, `./other.md`, `../tables/orders.md`, `subdir/`, or `#fragment`-only) resolving to existing concepts, non-concept `.md` files, assets, or directories inside the bundle root.
  - `valid percent-encoded targets`: in-bundle Markdown links or OKF path fields with RFC 3986 percent-encoding (such as `my%20concept.md`) whose percent-decoded path matches an existing entry case-sensitively.
  - `external URLs`: Markdown links or OKF path fields containing a URI scheme (such as `https://example.com/doc`).
  - `scope descriptors`: `sources[].resource` entries containing population or scope descriptors (such as `all queries in BigQuery project X`).
  - `paths resolving outside bundle root`: Markdown links or OKF path fields resolving outside the bundle root via `..` or via a symbolic link pointing outside the bundle root.
  - `excluded dot-path with broken reference`: a dot-path file or directory (such as `.hidden/broken.md`) containing a broken Markdown link or OKF path field, while all in-bundle references are valid.
  - `excluded external-target symbolic link with broken reference`: a symbolic link under the bundle root pointing outside the bundle root to content containing a broken Markdown link or OKF path field, while all in-bundle references are valid.
  - `broken Markdown link target`: an in-bundle root-relative or file-relative Markdown link whose resolved target does not exist inside the bundle root.
  - `broken OKF path field target`: an in-bundle root-relative or file-relative value in `resource`, `sources[].resource`, `computation`, `executor.resource`, `attester.resource`, or `superseded_by` whose resolved target does not exist inside the bundle root.
  - `case-mismatched target`: an in-bundle Markdown link or OKF path field whose percent-decoded path differs in letter case from an existing entry inside the bundle root.
  - `percent-decoded missing target`: an in-bundle percent-encoded Markdown link or OKF path field whose RFC 3986 percent-decoded path does not exist inside the bundle root.
  - `target inside dot-path`: an in-bundle Markdown link or OKF path field whose normalized path inside the bundle root contains a dot-path segment (such as `/.hidden/note.md`).
  - `mixed valid, external, and broken targets`: a bundle containing valid in-bundle targets, external references (external URLs, scope descriptors, or paths resolving outside the bundle root), and at least one broken in-bundle target.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Findings` is `not run` (when invoked after an earlier command, `deadlinks` overwrites `Exit status` and `Findings` solely from `--bundle path` and `Bundle references`).

## Expected Values

| Input: `--bundle path` | Input: `Bundle references` | Expected: `Exit status` | Expected: `Findings` |
| --- | --- | --- | --- |
| `missing path` | `not applicable` | `2` | `operational error` |
| `non-directory path` | `not applicable` | `2` | `operational error` |
| `existing directory` | `no references` | `0` | `no findings` |
| `existing directory` | `valid root-relative targets` | `0` | `no findings` |
| `existing directory` | `valid file-relative targets` | `0` | `no findings` |
| `existing directory` | `valid percent-encoded targets` | `0` | `no findings` |
| `existing directory` | `external URLs` | `0` | `no findings` |
| `existing directory` | `scope descriptors` | `0` | `no findings` |
| `existing directory` | `paths resolving outside bundle root` | `0` | `no findings` |
| `existing directory` | `excluded dot-path with broken reference` | `0` | `no findings` |
| `existing directory` | `excluded external-target symbolic link with broken reference` | `0` | `no findings` |
| `existing directory` | `broken Markdown link target` | `1` | `dead-link findings` |
| `existing directory` | `broken OKF path field target` | `1` | `dead-link findings` |
| `existing directory` | `case-mismatched target` | `1` | `dead-link findings` |
| `existing directory` | `percent-decoded missing target` | `1` | `dead-link findings` |
| `existing directory` | `target inside dot-path` | `1` | `dead-link findings` |
| `existing directory` | `mixed valid, external, and broken targets` | `1` | `dead-link findings` |

- Every row starts from `Exit status` = `not run` and `Findings` = `not run`; in the expected state, `--bundle path` and `Bundle references` remain unchanged.
- Each finding in `dead-link findings` reports the bundle-relative source file path, the reference kind (Markdown link or specific OKF path field name), and the unresolved target value.
- For `mixed valid, external, and broken targets`, `dead-link findings` reports only the broken in-bundle targets and omits valid in-bundle targets, external URLs, scope descriptors, and paths resolving outside the bundle root.
- For `operational error` (`Exit status` = `2`), `deadlinks` writes a diagnostic naming `--bundle path` to standard error and reports no bundle findings.
