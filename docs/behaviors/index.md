# Behaviors

* [validate](validate.md) - Expected behavior of okfq validate for checking OKF v0.3 bundle conformance and optional per-type JSON Schema frontmatter validation via bundle-root .schema/, reporting errors and warnings under the bundle root specified with --bundle or the current working directory when --bundle is omitted.
* [deadlinks](deadlinks.md) - Expected behavior of okfq deadlinks for checking in-bundle Markdown links and OKF path fields under the bundle root specified with --bundle or the current working directory when --bundle is omitted, and reporting broken targets.
* [format](format.md) - Expected behavior of okfq format for normalizing YAML 1.2 frontmatter and Markdown bodies with UAX #11-aligned GFM tables, or checking formatting read-only with --check, under the bundle root specified with --bundle or the current working directory when --bundle is omitted.
* [find](find.md) - Expected behavior of okfq find for listing concepts of an OKF v0.3 bundle as sorted bundle-relative file paths, filtered by tags, type, frontmatter fields, content text or regular expression, lifecycle status, trust tier, and staleness, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
* [links](links.md) - Expected behavior of okfq links for traversing concept-to-concept Markdown link and OKF path-field edges of an OKF v0.3 bundle graph from a starting concept and listing reached concepts as sorted bundle-relative file paths, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
* [toc](toc.md) - Expected behavior of okfq toc for displaying a nested Markdown table of contents of an OKF v0.3 bundle or subdirectory down to a chosen subdirectory expansion depth, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
* [help](help.md) - Expected behavior of okfq help, --help, and -h for displaying global CLI usage and subcommand-specific help for all supported okfq subcommands on standard output without accessing the filesystem, and reporting usage diagnostics on standard error for invalid invocations and bare okfq.
* [version](version.md) - Expected behavior of okfq version, --version, and -V for displaying the installed okfq semantic version on standard output without accessing the filesystem, showing version subcommand help on --help and -h, and reporting usage diagnostics on standard error for invalid invocations.
* [build-index](build-index.md) - Expected behavior of okfq index for building or updating a per-bundle Japanese and English BM25 full-text search index of OKF v0.3 concepts under the platform cache directory with optional --force rebuilds, and for listing (--list) or pruning (--prune) cached per-bundle indexes, without modifying any bundle root.
* [search](search.md) - Expected behavior of okfq search for running ranked Japanese and English BM25 full-text queries against a per-bundle index of OKF v0.3 concepts, building or refreshing the index automatically under the platform cache directory by default (--no-index to stay strictly read-only) without modifying the bundle root, marking matched terms in text snippets with [[ ]], reporting JSON match offsets, and explaining query tokenization and per-token hit counts with --explain.

## Shared System State

Every behavior under `docs/behaviors/` is an operation on the same five system state factors: `--bundle path`, `bundle content`, `exit status`, `standard output`, and `standard error`. Per-command flags and operands (`--check`, `--format`, `--quiet`, `--strict`, `--tag`, `<concept>`, `<subdir>`, `<query>`, `--depth`, `--limit`, `--force`, and so on) are argument factors defined in each behavior document, not state factors.

The tables below are the single source of truth for the shared state factors and their shared base levels. Individual behavior documents name these five state factors and define only their own level narrowings and argument factors.

### State factor: `--bundle path`

| Level                                              | Meaning                                                                                                                                               |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `existing directory`                               | `--bundle <path>` resolves to an existing directory used as the bundle root.                                                                          |
| `omitted`                                          | `--bundle` is omitted and the current working directory (`.`) resolves to an existing directory used as the bundle root (equivalent to `--bundle .`). |
| `omitted (unresolvable current working directory)` | `--bundle` is omitted and the current working directory cannot be resolved (for example, a removed or inaccessible current working directory).        |
| `missing path`                                     | `--bundle <path>` (or positional `<bundle>` where supported) does not exist.                                                                          |
| `non-directory path`                               | `--bundle <path>` (or positional `<bundle>` where supported) exists and is not a directory (such as a regular file).                                  |

- `deadlinks`, `validate`, `format`, `find`, `build-index`, and `search` narrow `--bundle path` with `positional existing directory` (optional positional `<bundle>` equivalent to `--bundle <path>`) and `conflicting --bundle and positional <bundle>` (passing both forms); `links` and `toc` accept `--bundle <path>` only because their positional slots are `<concept>` and `<subdir>`.
- `build-index` with `--list` or `--prune` operates on `<cache_dir>/index/` rather than a single bundle root, so `--bundle` and positional `<bundle>` must be omitted and the current working directory is not resolved.

### State factor: `bundle content`

| Level            | Meaning                                                                                                                                                                                                             |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `not applicable` | No bundle content is inspected because `--bundle path` is not `existing directory`, `positional existing directory` (where supported), or `omitted`, or because CLI arguments fail validation before bundle access. |

- The full level set of `bundle content` is the union of `not applicable` and the in-bundle content situations narrowed in each behavior document, covering OKF v0.3 bundle files, frontmatter, schemas, links, graph edges, directory hierarchy, and any associated per-bundle search index stored under the platform cache directory.
- Filesystem-independent behaviors (`help` and `version`) accept any level of `--bundle path` and `bundle content` without reading or modifying the filesystem.

### State factor: `exit status`

| Level     | Meaning                                                                                                                                                                                                              |
| --------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `not run` | Initial state before command invocation.                                                                                                                                                                             |
| `0`       | Completed without blocking findings (including `validate` warnings only when `--strict` is absent, zero-match `find`, `links`, `toc`, or `search` queries, `build-index`, `help`, and `version`).                    |
| `1`       | Completed with blocking findings (`validate` conformance or schema errors, or warnings with `--strict`, `deadlinks` broken targets, `format` formatting errors, or `format` in `check` mode with unformatted files). |
| `2`       | Operational error, invalid CLI invocation or argument, unreadable or unwritable file, or missing or stale (`--no-index`), corrupt, or inaccessible search index.                                                     |

### State factor: `standard output`

| Level     | Meaning                                  |
| --------- | ---------------------------------------- |
| `not run` | Initial state before command invocation. |
| `empty`   | Zero bytes written to standard output.   |

- Each behavior document narrows `standard output` with the non-empty output levels emitted by that operation (including `JSON report` on the eight domain commands when `--format` is `json`).

### State factor: `standard error`

| Level     | Meaning                                  |
| --------- | ---------------------------------------- |
| `not run` | Initial state before command invocation. |
| `empty`   | Zero bytes written to standard error.    |

- Each behavior document narrows `standard error` with the non-empty summary, notice, note, or diagnostic levels emitted by that operation (including `JSON error object` on the eight domain commands when exit status is `2` and `--format` is `json`).
