---
type: Behavior
title: links
description: Expected behavior of okfq links for traversing concept-to-concept Markdown link and OKF path-field edges of an OKF v0.3 bundle graph from a starting concept and listing reached concepts as sorted bundle-relative file paths, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
tags: [okfq, behavior, links, graph]
---

# links

`okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]` traverses the concept-to-concept graph of an OKF v0.3 bundle starting from `<concept>` using cycle-safe breadth-first traversal up to `<n>` hops, and lists the reached adjacent concepts (excluding `<concept>` itself), one bundle-relative file path per line on standard output, without modifying files. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`).

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `omitted` | Always valid |
| `--bundle path` | `omitted (unresolvable current working directory)` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `Traversal options` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted` |
| `Traversal options` | `default` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--direction out` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--direction in` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--depth 2` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--edge link` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--edge path-field` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--depth 2 --direction out --edge link` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `--depth 2 --direction in --edge path-field` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `invalid --depth` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `invalid --direction` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `invalid --edge` | `--bundle path` is `existing directory` or `omitted` |
| `Traversal options` | `invalid usage` | `--bundle path` is `existing directory` or `omitted` |
| `Starting concept` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Traversal options` is an invalid level |
| `Starting concept` | `concept file path` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `concept ID` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `missing concept` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `reserved file` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `non-concept .md file` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `non-Markdown asset` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `directory` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `dot-path` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `malformed frontmatter .md file` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Starting concept` | `path outside bundle root` | `--bundle path` is `existing directory` or `omitted`, and `Traversal options` is a valid level |
| `Bundle graph` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Traversal options` is an invalid level, or `Starting concept` is neither `concept file path` nor `concept ID` |
| `Bundle graph` | `isolated concept` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `adjacent concepts` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `outgoing edges only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `incoming edges only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `link edges only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `path-field edges only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `multi-hop chain` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `cyclic graph` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `self-link only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `ignored non-concept and broken references only` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `adjacent concepts with ignored references and excluded files` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Bundle graph` | `unreadable file` | `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID` |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Output` | `not run` | Initial state before invocation |
| `Output` | `sorted concept paths` | Output state after invocation |
| `Output` | `no concept paths` | Output state after invocation |
| `Output` | `operational error` | Output state after invocation |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- Bundle graph definition and traversal boundary (OKF v0.3 §3.1, §3.2, §4, §4.1, §5.1, §6, §6.1, §6.2, §6.4, §11.1, §11.2):
  - **Nodes:** in-bundle concepts only. A concept is an in-bundle `.md` file whose filename is not a reserved filename (`index.md` or `log.md`), which is not a dot-path (a file or directory whose name starts with `.`), which is not a symbolic link pointing outside the bundle root (such links are not followed and not read), and whose frontmatter starts and ends with exact `---` lines and parses as a YAML 1.2 core-schema mapping with no duplicate keys and a non-empty `type` string. Reserved files (`index.md` and `log.md`), non-concept `.md` files (no frontmatter, or frontmatter with absent, null, or empty `type`, such as `README.md`), non-`.md` assets, dot-paths, external-target symbolic links, and `.md` files with malformed frontmatter (unclosed `---` delimiters, invalid YAML 1.2 syntax, a non-mapping frontmatter root, or duplicate frontmatter keys) are excluded from the graph nodes and are never listed; `.md` files with malformed frontmatter are skipped cleanly without panicking (unless selected as `<concept>`, which is `malformed frontmatter .md file`). An in-bundle `.md` file that cannot be read due to an I/O error (such as unreadable permissions) is `unreadable file`.
  - **Directed edges:** concept-to-concept edges (`u -> v`) only, where both source `u` and target `v` are in-bundle concepts (references originating in reserved files `index.md` or `log.md`, non-concept `.md` files, dot-paths, external-target symbolic links, or malformed-frontmatter `.md` files are not graph edges):
    - `link`: CommonMark inline links (`[text](target)`) and reference-style links in `u`'s Markdown body (excluding frontmatter, code spans, fenced and indented code blocks, and non-OKF syntaxes such as `[[wikilinks]]`, OKF v0.3 §6.1) whose target (after stripping any `#fragment` suffix; a `#fragment`-only link resolves to `u` itself) resolves to an in-bundle concept `v`.
    - `path-field`: OKF path fields in `u`'s frontmatter (`resource`, `sources[].resource` including single-item bare-mapping `sources` per OKF v0.3 §11.2, `computation`, `executor.resource`, `attester.resource`, and `superseded_by`, OKF v0.3 §6.2) whose non-empty value (after stripping any `#fragment` suffix) resolves to an in-bundle concept `v`.
  - **Target resolution and ignored references:** A value with a URI scheme (such as `https:` or `mailto:`) is an external URL; a `sources[].resource` value that is an unfollowable population or scope descriptor (such as `all queries in BigQuery project X`, OKF v0.3 §5.1, §6.2) is a scope descriptor; a null, empty string, or empty list value is absent (OKF v0.3 §11.2). A remaining RFC 3986 URI reference starting with `/` resolves from the bundle root; any other URI reference resolves from the directory of `u`. Relative dot-segments (`.` and `..`) are normalized lexically and path segments are percent-decoded per RFC 3986, then matched case-sensitively against actual in-bundle concept nodes. Broken links or path fields, external URLs, scope descriptors, links or paths to non-`.md` assets, directories, reserved files (`index.md` or `log.md`), non-concept `.md` files, or malformed-frontmatter `.md` files, normalized paths containing any dot-path segment, and paths resolving outside the bundle root (lexically via `..` or through an external-target symbolic link, never read from the local filesystem) are ignored: they are neither graph edges nor errors.
- `Traversal options` valid levels:
  - `--depth <n>`: positive base-10 integer `>= 1` (default `1` when omitted). Performs cycle-safe breadth-first traversal up to `<n>` hops from `<concept>`, excludes `<concept>` itself from results (even when cycles or self-links return to it), and deduplicates reached concepts so each distinct reached concept appears at most once even if reachable via multiple paths, multiple edges, both `link` and `path-field`, or multiple hop counts `<= <n>`. Passing `--depth 1` explicitly behaves identically to omitting `--depth`; `--depth 2` represents multi-hop traversal (and any integer `>= 2` follows the same breadth-first rule up to `<n>` hops).
  - `--direction <dir>`: `out` follows outgoing edges (`u -> v`) at each hop; `in` follows incoming backlink edges (`v -> u`) at each hop; `both` (default when omitted) follows both outgoing and incoming edges at each hop (including mixed-direction multi-hop paths such as `start -> B <- C` at `--depth 2`). Passing `--direction both` explicitly behaves identically to omitting `--direction`.
  - `--edge <kind>`: `all` (default when omitted) traverses both `link` and `path-field` edges; `link` traverses Markdown `link` edges only; `path-field` traverses OKF `path-field` edges only. Passing `--edge all` explicitly behaves identically to omitting `--edge`.
  - `default` omits `--depth`, `--direction`, and `--edge` (equivalent to `--depth 1 --direction both --edge all`). `--direction out`, `--direction in`, `--depth 2`, `--edge link`, and `--edge path-field` pass the named flag with the remaining options at their defaults. `--depth 2 --direction out --edge link` and `--depth 2 --direction in --edge path-field` combine all three traversal flags simultaneously.
- `Traversal options` invalid levels: `invalid --depth` passes `--depth <n>` where `<n>` is `0`, negative, empty, or not a valid positive base-10 integer; `invalid --direction` passes `--direction <dir>` where `<dir>` is not `out`, `in`, or `both`; `invalid --edge` passes `--edge <kind>` where `<kind>` is not `all`, `link`, or `path-field`; `invalid usage` omits the required `<concept>` positional argument, passes more than one positional argument, passes an unknown flag, passes a flag with a missing value, or repeats any single-occurrence flag (`--bundle`, `--depth`, `--direction`, or `--edge`) more than once.
- `Starting concept` resolution (`<concept>`, OKF v0.3 §2, §3.1, §3.2):
  - `<concept>` accepts either a bundle-relative concept file path (ending in `.md`, such as `use-cases/check-deadlinks.md`) or a Concept ID (without `.md` suffix, such as `use-cases/check-deadlinks`), with optional leading `/` or `./`.
  - Resolution strips an optional leading `/` or `./`, normalizes `.` and `..` segments against the bundle root (with `/` as the separator) without reading outside the bundle root, and matches path segments case-sensitively against actual entries under the bundle root:
    - If normalization escapes above the bundle root (such as `../outside.md` or `/../outside`) or resolves through a symbolic link pointing outside the bundle root, it is `path outside bundle root`.
    - If any normalized segment is a dot-path (starts with `.`), it is `dot-path`.
    - If the normalized path is empty (such as `""`, `/`, or `.`) or ends with `/` and names an existing in-bundle directory, it is `directory`.
    - If the normalized path ends with `.md`, it matches that exact bundle-relative path case-sensitively: if it resolves to a valid in-bundle concept it is `concept file path`; otherwise it classifies as `reserved file`, `non-concept .md file`, `malformed frontmatter .md file`, `directory`, `path outside bundle root`, or `missing concept` (including case-mismatched paths).
    - If the normalized path does not end with `.md` and does not end with `/`, `<normalized>.md` is checked case-sensitively first so a Concept ID matches its `.md` file even when a sibling directory shares the same name: if `<normalized>.md` is a valid in-bundle concept it is `concept ID`; if `<normalized>.md` exists as a reserved file (`index.md` or `log.md`), non-concept `.md` file, malformed-frontmatter `.md` file, or external-target symbolic link, it classifies as `reserved file`, `non-concept .md file`, `malformed frontmatter .md file`, or `path outside bundle root`; otherwise, if `<normalized>` exists as a directory, non-Markdown asset, or external-target symbolic link, it classifies as `directory`, `non-Markdown asset`, or `path outside bundle root`, and otherwise as `missing concept` (including case-mismatched Concept IDs).
- `Bundle graph` levels (levels other than `not applicable` apply when `--bundle path` is `existing directory` or `omitted`, `Traversal options` is a valid level, and `Starting concept` is `concept file path` or `concept ID`):
  - `isolated concept`: the starting concept exists and has zero outgoing or incoming concept-to-concept edges.
  - `adjacent concepts`: the starting concept has at least one 1-hop outgoing `link` neighbor, one 1-hop outgoing `path-field` neighbor, one 1-hop incoming `link` neighbor, and one 1-hop incoming `path-field` neighbor, and no 2-hop-only neighbors.
  - `outgoing edges only`: the starting concept has at least one 1-hop and one 2-hop outgoing `link` neighbor and outgoing `path-field` neighbor, and zero incoming concept-to-concept edges into the starting concept.
  - `incoming edges only`: the starting concept has at least one 1-hop and one 2-hop incoming `link` neighbor and incoming `path-field` neighbor, and zero outgoing concept-to-concept edges from the starting concept.
  - `link edges only`: the starting concept has at least one 1-hop and one 2-hop outgoing and incoming `link` neighbor, and zero `path-field` edges in the bundle.
  - `path-field edges only`: the starting concept has at least one 1-hop and one 2-hop outgoing and incoming `path-field` neighbor (covering `resource`, `sources[].resource` including single-item bare-mapping `sources`, `computation`, `executor.resource`, `attester.resource`, and `superseded_by`), and zero `link` edges in the bundle.
  - `multi-hop chain`: the starting concept reaches distinct 1-hop and 2-hop-only neighbors along outgoing `link`, outgoing `path-field`, incoming `link`, incoming `path-field`, and mixed-direction 2-hop paths (such as `start -> B <- C` reached only when `--direction both` follows both directions at each hop), with at least one 2-hop concept reachable via two distinct paths or edge kinds (verifying deduplication), plus a 3-hop-only concept excluded at `--depth 2`.
  - `cyclic graph`: the starting concept participates in directed cycles (such as `A -> B -> C -> A` and bidirectional `A <-> B` across both `link` and `path-field` edges) plus a self-link on the starting concept, so traversal revisits visited concepts and encounters paths returning to the starting concept.
  - `self-link only`: the starting concept has only self-links (a `#fragment`-only Markdown link, a Markdown link to its own file, or an OKF path field pointing to itself) and no concept-to-concept edges to or from any other concept.
  - `ignored non-concept and broken references only`: the starting concept and other in-bundle files contain only broken links or path fields, external URLs, `sources[].resource` scope descriptors, links or paths to non-`.md` assets, directories, reserved files (`index.md` or `log.md`), non-concept `.md` files, malformed-frontmatter `.md` files, dot-path targets, paths resolving outside the bundle root, code spans, and `[[wikilinks]]`, plus links from reserved files (`index.md` or `log.md`) and non-concept `.md` files to the starting concept, with zero valid concept-to-concept edges touching the starting concept.
  - `adjacent concepts with ignored references and excluded files`: `adjacent concepts` plus broken links or path fields, external URLs, scope descriptors, links or paths to non-`.md` assets, directories, reserved files (`index.md` or `log.md`), non-concept `.md` files (including reserved and non-concept `.md` files linking to the starting concept), dot-paths, external-target symbolic links, and in-bundle non-reserved `.md` files with malformed frontmatter.
  - `unreadable file`: at least one in-bundle `.md` file cannot be read due to an I/O error.
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run` and `Output` is `not run` (when invoked after an earlier command, `links` overwrites `Exit status` and `Output` solely from `--bundle path`, `Traversal options`, `Starting concept`, and `Bundle graph`).
- Invalid `Traversal options` levels are operational errors detected from the command line alone: they yield `2` regardless of `Starting concept` and `Bundle graph`, and no concept is listed.

## Expected Values

| Input: `--bundle path` | Input: `Traversal options` | Input: `Starting concept` | Input: `Bundle graph` | Expected: `Exit status` | Expected: `Output` |
| --- | --- | --- | --- | --- | --- |
| `missing path` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `non-directory path` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `omitted (unresolvable current working directory)` | `not applicable` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --depth` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --direction` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid --edge` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `invalid usage` | `not applicable` | `not applicable` | `2` | `operational error` |
| `omitted` | `invalid --depth` | `not applicable` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `missing concept` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `reserved file` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `non-concept .md file` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `non-Markdown asset` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `directory` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `dot-path` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `malformed frontmatter .md file` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `path outside bundle root` | `not applicable` | `2` | `operational error` |
| `omitted` | `default` | `missing concept` | `not applicable` | `2` | `operational error` |
| `existing directory` | `default` | `concept file path` | `isolated concept` | `0` | `no concept paths` |
| `existing directory` | `default` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept ID` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept ID` | `isolated concept` | `0` | `no concept paths` |
| `existing directory` | `default` | `concept file path` | `outgoing edges only` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `incoming edges only` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `link edges only` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `path-field edges only` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `multi-hop chain` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `cyclic graph` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `self-link only` | `0` | `no concept paths` |
| `existing directory` | `default` | `concept file path` | `ignored non-concept and broken references only` | `0` | `no concept paths` |
| `existing directory` | `default` | `concept file path` | `adjacent concepts with ignored references and excluded files` | `0` | `sorted concept paths` |
| `existing directory` | `default` | `concept file path` | `unreadable file` | `2` | `operational error` |
| `existing directory` | `--direction out` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--direction out` | `concept file path` | `incoming edges only` | `0` | `no concept paths` |
| `existing directory` | `--direction in` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--direction in` | `concept file path` | `outgoing edges only` | `0` | `no concept paths` |
| `existing directory` | `--depth 2` | `concept file path` | `multi-hop chain` | `0` | `sorted concept paths` |
| `existing directory` | `--depth 2` | `concept ID` | `multi-hop chain` | `0` | `sorted concept paths` |
| `existing directory` | `--depth 2` | `concept file path` | `cyclic graph` | `0` | `sorted concept paths` |
| `existing directory` | `--depth 2` | `concept file path` | `self-link only` | `0` | `no concept paths` |
| `existing directory` | `--edge link` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--edge link` | `concept file path` | `path-field edges only` | `0` | `no concept paths` |
| `existing directory` | `--edge path-field` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `existing directory` | `--edge path-field` | `concept file path` | `link edges only` | `0` | `no concept paths` |
| `existing directory` | `--depth 2 --direction out --edge link` | `concept file path` | `multi-hop chain` | `0` | `sorted concept paths` |
| `existing directory` | `--depth 2 --direction out --edge link` | `concept file path` | `path-field edges only` | `0` | `no concept paths` |
| `existing directory` | `--depth 2 --direction in --edge path-field` | `concept ID` | `multi-hop chain` | `0` | `sorted concept paths` |
| `existing directory` | `--depth 2 --direction in --edge path-field` | `concept file path` | `outgoing edges only` | `0` | `no concept paths` |
| `omitted` | `default` | `concept file path` | `adjacent concepts` | `0` | `sorted concept paths` |
| `omitted` | `default` | `concept ID` | `adjacent concepts` | `0` | `sorted concept paths` |
| `omitted` | `default` | `concept file path` | `isolated concept` | `0` | `no concept paths` |
| `omitted` | `--depth 2` | `concept ID` | `cyclic graph` | `0` | `sorted concept paths` |
| `omitted` | `default` | `concept file path` | `unreadable file` | `2` | `operational error` |

- Every row starts from `Exit status` = `not run` and `Output` = `not run`; in the expected state, `--bundle path`, `Traversal options`, `Starting concept`, and `Bundle graph` remain unchanged.
- For every valid `Traversal options` level, valid `Starting concept` (`concept file path` or `concept ID`), and valid `Bundle graph` level (not only the representative rows shown above), the expected `Exit status` and `Output` follow the single rule: `unreadable file` yields `2` with `operational error`; `isolated concept`, `self-link only`, and `ignored non-concept and broken references only` yield `0` with `no concept paths`; `outgoing edges only` yields `0` with `no concept paths` when direction is `in` (`--direction in` or `--depth 2 --direction in --edge path-field`) and `0` with `sorted concept paths` otherwise; `incoming edges only` yields `0` with `no concept paths` when direction is `out` (`--direction out` or `--depth 2 --direction out --edge link`) and `0` with `sorted concept paths` otherwise; `link edges only` yields `0` with `no concept paths` when edge kind is `path-field` (`--edge path-field` or `--depth 2 --direction in --edge path-field`) and `0` with `sorted concept paths` otherwise; `path-field edges only` yields `0` with `no concept paths` when edge kind is `link` (`--edge link` or `--depth 2 --direction out --edge link`) and `0` with `sorted concept paths` otherwise; `adjacent concepts`, `multi-hop chain`, `cyclic graph`, and `adjacent concepts with ignored references and excluded files` yield `0` with `sorted concept paths`.
- For every `Traversal options`, `Starting concept`, and `Bundle graph` level (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status` and `Output` as `existing directory`.
- For every valid `Traversal options` level and every valid `Bundle graph` level (not only the representative `concept ID` rows shown above), passing a valid starting concept as `concept ID` or `concept file path` (with optional leading `/` or `./`) resolves to the same concept node and yields the same `Exit status` and `Output`.
- `sorted concept paths` lists exactly the distinct concepts reached by cycle-safe breadth-first traversal up to `<n>` hops from `<concept>` along the selected direction (`out`, `in`, or `both` at each hop) and edge kind (`all`, `link`, or `path-field`), excluding `<concept>` itself (even on cycles or self-links), one per line, each as its bundle-relative file path with `.md` suffix (such as `use-cases/check-deadlinks.md`), terminated by LF, with no other text on standard output; the lines are ordered lexicographically ascending by Unicode code point of the path text, with `/` as the only separator and no leading `./`.
- `no concept paths` writes nothing to standard output.
- For `operational error` (`Exit status` = `2`), `links` writes a diagnostic to standard error and nothing to standard output: for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `invalid --depth`, `invalid --direction`, `invalid --edge`, and `invalid usage`, the diagnostic names the offending flag and argument (or missing or extra positional argument); for every invalid or non-concept `Starting concept` (`missing concept`, `reserved file`, `non-concept .md file`, `non-Markdown asset`, `directory`, `dot-path`, `malformed frontmatter .md file`, and `path outside bundle root`), the diagnostic names `<concept>` and why it does not resolve to an existing in-bundle concept; for `unreadable file`, the diagnostic names `--bundle path` and the failing bundle-relative file path.
- `links` is strictly read-only: no file is created, modified, or deleted under or outside the bundle root in every row.
- Repeated invocations with the same `--bundle path`, `Traversal options`, and `Starting concept` against an unchanged `Bundle graph` produce identical standard output and `Exit status`.
