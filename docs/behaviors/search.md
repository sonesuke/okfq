---
type: Behavior
title: search
description: Expected behavior of okfq search for running ranked Japanese and English BM25 full-text queries against a per-bundle index of OKF v0.3 concepts and displaying matching bundle-relative paths with snippets up to --limit, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
tags: [okfq, behavior, search, bm25]
---

# search

`okfq search [--bundle <path>] <query> [--limit <n>]` runs a ranked Japanese and English BM25 full-text query against the per-bundle search index of an OKF v0.3 bundle under the platform cache directory and writes matching concepts as `<bundle-relative-path>: <snippet>` lines to standard output without modifying any file or rebuilding the index. When `--bundle <path>` is provided, `<path>` is used as the bundle root; when `--bundle` is omitted, the current working directory (`.`) is used as the bundle root (equivalent to `--bundle .`). When `--limit <n>` is omitted, at most `20` results are emitted.

## Factors and Levels

| Factor | Level | Guard |
| --- | --- | --- |
| `--bundle path` | `existing directory` | Always valid |
| `--bundle path` | `omitted` | Always valid |
| `--bundle path` | `omitted (unresolvable current working directory)` | Always valid |
| `--bundle path` | `missing path` | Always valid |
| `--bundle path` | `non-directory path` | Always valid |
| `Search options` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted` |
| `Search options` | `default` | `--bundle path` is `existing directory` or `omitted` |
| `Search options` | `--limit <n>` | `--bundle path` is `existing directory` or `omitted` |
| `Search options` | `invalid --limit` | `--bundle path` is `existing directory` or `omitted` |
| `Search options` | `invalid usage` | `--bundle path` is `existing directory` or `omitted` |
| `Query` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Search options` is `invalid --limit` or `invalid usage` |
| `Query` | `Japanese query` | `--bundle path` is `existing directory` or `omitted`, and `Search options` is `default` or `--limit <n>` |
| `Query` | `English query` | `--bundle path` is `existing directory` or `omitted`, and `Search options` is `default` or `--limit <n>` |
| `Query` | `mixed-language query` | `--bundle path` is `existing directory` or `omitted`, and `Search options` is `default` or `--limit <n>` |
| `Query` | `missing query` | `--bundle path` is `existing directory` or `omitted`, and `Search options` is `default` or `--limit <n>` |
| `Query` | `whitespace-only query` | `--bundle path` is `existing directory` or `omitted`, and `Search options` is `default` or `--limit <n>` |
| `Bundle and index state` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Search options` is `invalid --limit` or `invalid usage`, or `Query` is `missing query` or `whitespace-only query` |
| `Bundle and index state` | `up to date` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query` |
| `Bundle and index state` | `stale` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query` |
| `Bundle and index state` | `absent` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query` |
| `Bundle and index state` | `unreadable or corrupt` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query` |
| `Bundle and index state` | `unreadable bundle or file` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query` |
| `Indexed matches` | `not applicable` | `--bundle path` is neither `existing directory` nor `omitted`, or `Search options` is `invalid --limit` or `invalid usage`, or `Query` is `missing query` or `whitespace-only query`, or `Bundle and index state` is neither `up to date` nor `stale` |
| `Indexed matches` | `no matching concepts` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, `Query` is `Japanese query`, `English query`, or `mixed-language query`, and `Bundle and index state` is `up to date` or `stale` |
| `Indexed matches` | `matching body or heading passage` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, `Query` is `Japanese query`, `English query`, or `mixed-language query`, and `Bundle and index state` is `up to date` or `stale` |
| `Indexed matches` | `ranked across title, heading, and body` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, `Query` is `Japanese query`, `English query`, or `mixed-language query`, and `Bundle and index state` is `up to date` or `stale` |
| `Indexed matches` | `title-only match` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, `Query` is `Japanese query`, `English query`, or `mixed-language query`, and `Bundle and index state` is `up to date` or `stale` |
| `Indexed matches` | `matches exceeding limit` | `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, `Query` is `Japanese query`, `English query`, or `mixed-language query`, and `Bundle and index state` is `up to date` or `stale` |
| `Exit status` | `not run` | Initial state before invocation |
| `Exit status` | `0` | Output state after invocation |
| `Exit status` | `2` | Output state after invocation |
| `Standard output` | `not run` | Initial state before invocation |
| `Standard output` | `ranked results` | Output state after invocation |
| `Standard output` | `empty` | Output state after invocation |
| `Standard error` | `not run` | Initial state before invocation |
| `Standard error` | `empty` | Output state after invocation |
| `Standard error` | `stale index notice` | Output state after invocation |
| `Standard error` | `operational error diagnostic` | Output state after invocation |

- `--bundle path`: `existing directory` specifies `--bundle <path>` where `<path>` resolves to a directory used as the bundle root; `omitted` omits `--bundle` and resolves the current working directory (`.`) to an existing directory used as the bundle root (equivalent to `--bundle .`); `omitted (unresolvable current working directory)` omits `--bundle` when the current working directory cannot be resolved (for example, a removed or inaccessible current working directory); `missing path` specifies `--bundle <path>` where `<path>` does not exist; `non-directory path` specifies `--bundle <path>` where `<path>` exists and is not a directory (such as a regular file).
- `Search options`:
  - `default` omits `--limit` and emits at most `20` results (passing `--limit 20` explicitly behaves identically).
  - `--limit <n>` passes `--limit <n>` where `<n>` is a positive base-10 integer (`>= 1`) and emits at most `<n>` results; `--bundle <path>` and `--limit <n>` may appear before or after `<query>` arguments, and `--` terminates option parsing so any subsequent arguments are treated as `<query>` arguments.
  - `invalid --limit` passes `--limit <n>` where `<n>` is `0`, negative, empty, not a valid positive base-10 integer, or overflows the supported integer range.
  - `invalid usage` passes an unsupported flag (such as `--force`, `--json`, or `--regex`), a missing value for `--bundle` or `--limit`, a repeated single-occurrence flag (`--bundle` or `--limit`), or a non-UTF-8 argument (handled without panicking).
- `Query`:
  - All remaining non-flag positional arguments (after parsing flags, plus any arguments after `--`) are joined with a single ASCII space (` `) to form a single plain-text `<query>` string. `<query>` has no regular-expression or field-scoped syntax; punctuation and special characters are passed safely to the tokenizers without failing or panicking.
  - `Japanese query`: a non-whitespace `<query>` string containing Japanese search terms (passed as one argument or multiple non-flag arguments joined with spaces).
  - `English query`: a non-whitespace `<query>` string containing English search terms (passed as one argument or multiple non-flag arguments joined with spaces).
  - `mixed-language query`: a non-whitespace `<query>` string combining Japanese and English search terms (for example, `okfq search --bundle ./docs 検索 engine` joined to `"検索 engine"`).
  - `missing query`: zero non-flag positional arguments remain after parsing flags.
  - `whitespace-only query`: one or more non-flag positional arguments whose space-joined string is empty or contains only Unicode whitespace characters (such as `""` or `"   "`).
- Index location, tokenization, and BM25 scoring:
  - `okfq search` reads the per-bundle search index built by `okfq index` from the same deterministic per-bundle index directory under the platform cache directory resolved via the `directories` crate's `ProjectDirs` (`cache_dir()`): `$XDG_CACHE_HOME/okfq/index/<bundle-key>/` on Linux (defaulting to `~/.cache/okfq/index/<bundle-key>/`) and `~/Library/Caches/sonesuke.okfq/Index/<bundle-key>/` on macOS.
  - `<bundle-key>` is derived deterministically from the canonical bundle root path (for example, the first 16 hex characters of the SHA-256 of the canonical absolute path) so the same canonical bundle always resolves to the same per-bundle index directory and distinct bundles do not collide.
  - `<query>` is tokenized for both Japanese (`vaporetto` tokenizer) and English (`en_stem` tokenizer) fields and issued against the three indexed concept fields with the BM25 field weights defined by `okfq index`:

    | Indexed field | Score weight |
    | --- | --- |
    | Markdown body | `1.0` |
    | Markdown headings (ATX `#`–`######`) | `2.0` |
    | Frontmatter `title` | `3.0` |

  - Per-concept relevance scores are computed with BM25 weighted by field (`3.0` for frontmatter `title`, `2.0` for ATX headings `#`–`######`, `1.0` for Markdown body) and summed across all matching fields and languages (Japanese `vaporetto` and English `en_stem`), so that `title` matches outrank heading matches, which outrank body matches.
  - If a non-whitespace `<query>` produces zero indexable tokens after tokenization (for example, punctuation only or stop words only), it evaluates as a valid query matching zero concepts (`no matching concepts`) rather than an error.
- Freshness checking and staleness behavior (OKF v0.3 §3.1, §3.2, §4, §11.1):
  - `okfq search` compares the index metadata recorded by `okfq index` (concept file paths and modification times or content hashes) against the current in-bundle concepts under the bundle root (excluding reserved files `index.md` and `log.md`, non-concept `.md` files, non-`.md` assets, dot-paths including `.schema/`, and external-target symbolic links, which are never followed or read; in-bundle non-reserved `.md` files with malformed YAML frontmatter are skipped cleanly without panicking).
  - `okfq search` never rebuilds the index and never writes to the filesystem. When the index is older than or differs from the current bundle content (`stale`), `okfq search` executes the query against the existing index, returns results reflecting the existing index on `Standard output`, writes a one-line `stale index notice` recommending `okfq index` to `Standard error`, and leaves `Exit status` unchanged (`0`).
- `Bundle and index state` levels (levels other than `not applicable` apply when `--bundle path` is `existing directory` or `omitted`, `Search options` is `default` or `--limit <n>`, and `Query` is `Japanese query`, `English query`, or `mixed-language query`):
  - `up to date`: the bundle is readable and a valid, readable per-bundle index exists for `<bundle-key>` whose metadata matches the current bundle content.
  - `stale`: the bundle is readable and a valid, readable per-bundle index exists for `<bundle-key>`, but the index is older than or differs from the current bundle content (for example, after a concept is added, modified, or removed since `okfq index` last ran).
  - `absent`: the bundle is readable, and no per-bundle index exists for `<bundle-key>` under the platform cache directory.
  - `unreadable or corrupt`: the bundle is readable, and the platform cache directory cannot be resolved, the per-bundle index directory cannot be read due to an I/O error, or the index files or metadata are corrupt or incompatible.
  - `unreadable bundle or file`: the bundle root directory, an in-bundle subdirectory, or an in-bundle `.md` file (excluding dot-paths and external-target symbolic links) cannot be read due to an I/O error during bundle resolution or freshness inspection.
- `Indexed matches` levels (levels other than `not applicable` apply when `Bundle and index state` is `up to date` or `stale`):
  - `no matching concepts`: zero indexed concepts match `<query>` (including an index built from an empty bundle, a query whose terms occur in no indexed concept, a non-whitespace query producing zero tokens, or a query whose terms appear only in non-indexed targets such as frontmatter `tags`, other frontmatter beyond `title`, reserved files, non-concept `.md` files, non-`.md` assets, dot-paths, or `.schema/`).
  - `matching body or heading passage`: one or more indexed concepts (at most the effective limit) match `<query>` in Markdown body or ATX heading text (including long or multi-line passages requiring single-line normalization and `...` elisions within 120 display columns).
  - `ranked across title, heading, and body`: multiple indexed concepts (at most the effective limit) match `<query>` across distinct weighted fields — at least one in frontmatter `title` (weight `3.0`), at least one in an ATX heading `#`–`######` (weight `2.0`), and at least one only in Markdown body (weight `1.0`) — plus concepts with tied BM25 scores broken deterministically by ascending bundle-relative file path.
  - `title-only match`: one or more indexed concepts (at most the effective limit) match `<query>` solely in frontmatter `title` with no matching body or ATX heading passage (covering both concepts with a non-empty frontmatter `description` used as `<snippet>` and concepts whose `description` is absent, null, empty, an empty list, or non-string).
  - `matches exceeding limit`: strictly more indexed concepts match `<query>` than the effective result limit (`> 20` when `Search options` is `default`, or `> <n>` when `Search options` is `--limit <n>`).
- Preconditions: only combinations satisfying the guards appear in `Expected Values`; before invocation, `Exit status` is `not run`, `Standard output` is `not run`, and `Standard error` is `not run` (when invoked after an earlier command, `search` overwrites `Exit status`, `Standard output`, and `Standard error` solely from `--bundle path`, `Search options`, `Query`, `Bundle and index state`, and `Indexed matches`).
- Invalid `--bundle path` levels fail with `Exit status` `2` and `operational error diagnostic` regardless of `Search options`, `Query`, `Bundle and index state`, and `Indexed matches`; `invalid --limit`, `invalid usage`, `missing query`, and `whitespace-only query` are detected from command-line parsing alone and yield `Exit status` `2` regardless of `Bundle and index state` and `Indexed matches`.

## Expected Values

| Input: `--bundle path` | Input: `Search options` | Input: `Query` | Input: `Bundle and index state` | Input: `Indexed matches` | Expected: `Exit status` | Expected: `Standard output` | Expected: `Standard error` |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `missing path` | `not applicable` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `non-directory path` | `not applicable` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `omitted (unresolvable current working directory)` | `not applicable` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `invalid --limit` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `invalid usage` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `omitted` | `invalid --limit` | `not applicable` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `missing query` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `whitespace-only query` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `omitted` | `default` | `missing query` | `not applicable` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `English query` | `absent` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `English query` | `unreadable or corrupt` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `English query` | `unreadable bundle or file` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `omitted` | `default` | `English query` | `absent` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `omitted` | `default` | `English query` | `unreadable bundle or file` | `not applicable` | `2` | `empty` | `operational error diagnostic` |
| `existing directory` | `default` | `Japanese query` | `up to date` | `matching body or heading passage` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `Japanese query` | `up to date` | `ranked across title, heading, and body` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `Japanese query` | `up to date` | `no matching concepts` | `0` | `empty` | `empty` |
| `existing directory` | `default` | `English query` | `up to date` | `matching body or heading passage` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `English query` | `up to date` | `ranked across title, heading, and body` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `English query` | `up to date` | `title-only match` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `English query` | `up to date` | `matches exceeding limit` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `English query` | `up to date` | `no matching concepts` | `0` | `empty` | `empty` |
| `existing directory` | `default` | `mixed-language query` | `up to date` | `matching body or heading passage` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `mixed-language query` | `up to date` | `ranked across title, heading, and body` | `0` | `ranked results` | `empty` |
| `existing directory` | `default` | `mixed-language query` | `up to date` | `no matching concepts` | `0` | `empty` | `empty` |
| `existing directory` | `--limit <n>` | `English query` | `up to date` | `matches exceeding limit` | `0` | `ranked results` | `empty` |
| `existing directory` | `--limit <n>` | `Japanese query` | `up to date` | `matching body or heading passage` | `0` | `ranked results` | `empty` |
| `existing directory` | `--limit <n>` | `English query` | `up to date` | `no matching concepts` | `0` | `empty` | `empty` |
| `existing directory` | `default` | `English query` | `stale` | `matching body or heading passage` | `0` | `ranked results` | `stale index notice` |
| `existing directory` | `default` | `English query` | `stale` | `no matching concepts` | `0` | `empty` | `stale index notice` |
| `existing directory` | `default` | `mixed-language query` | `stale` | `ranked across title, heading, and body` | `0` | `ranked results` | `stale index notice` |
| `existing directory` | `--limit <n>` | `English query` | `stale` | `matches exceeding limit` | `0` | `ranked results` | `stale index notice` |
| `omitted` | `default` | `mixed-language query` | `up to date` | `matching body or heading passage` | `0` | `ranked results` | `empty` |
| `omitted` | `default` | `English query` | `up to date` | `no matching concepts` | `0` | `empty` | `empty` |
| `omitted` | `--limit <n>` | `English query` | `up to date` | `matches exceeding limit` | `0` | `ranked results` | `empty` |
| `omitted` | `default` | `English query` | `stale` | `matching body or heading passage` | `0` | `ranked results` | `stale index notice` |

- Every row starts from `Exit status` = `not run`, `Standard output` = `not run`, and `Standard error` = `not run`; in the expected state, `--bundle path`, `Search options`, `Query`, `Bundle and index state`, and `Indexed matches` remain unchanged.
- For every valid `Search options` level (`default` or `--limit <n>`), valid `Query` level (`Japanese query`, `English query`, or `mixed-language query`), `Bundle and index state` level, and `Indexed matches` level (not only the representative rows shown above), the expected outputs follow the single rule:
  - `absent`, `unreadable or corrupt`, and `unreadable bundle or file` yield `Exit status` `2`, `Standard output` `empty`, and `Standard error` `operational error diagnostic`.
  - `up to date` yields `Exit status` `0` and `Standard error` `empty`, with `Standard output` `empty` for `no matching concepts` and `ranked results` for every matching `Indexed matches` level (`matching body or heading passage`, `ranked across title, heading, and body`, `title-only match`, and `matches exceeding limit`).
  - `stale` yields `Exit status` `0` and `Standard error` `stale index notice`, with `Standard output` `empty` for `no matching concepts` and `ranked results` (reflecting the existing index) for every matching `Indexed matches` level.
- For every `Search options`, `Query`, `Bundle and index state`, and `Indexed matches` level (not only the representative `omitted` rows shown above), `omitted` uses the current working directory (`.`) as the bundle root (equivalent to `--bundle .`) and yields the same `Exit status`, `Standard output`, and `Standard error` as `existing directory`.
- `ranked results` writes plain-text UTF-8 lines to standard output, one matching concept per line, each terminated by LF (`\n`), with no ANSI/HTML highlighting or other wrapper text:
  - Line format: `<bundle-relative-path>: <snippet>`, where `<bundle-relative-path>` is the concept's bundle-relative file path with `.md` suffix (using `/` as the only separator and no leading `./` or `/`, such as `behaviors/search.md`).
  - Ordering and truncation: results are ordered by descending summed BM25 score with ties broken deterministically by ascending lexicographical order (Unicode code point order) of `<bundle-relative-path>`, truncated to at most `20` lines for `default` or at most `<n>` lines for `--limit <n>`.
  - `<snippet>` selection and formatting: the best-matching passage from the concept's Markdown body or ATX heading text, collapsed onto a single line (internal line breaks and whitespace runs normalized to single ASCII spaces, leading and trailing whitespace trimmed), bounded to at most 120 display columns (Unicode UAX #11 East Asian Width where `Wide (W)` and `Fullwidth (F)` characters count as `2` display columns and ASCII, half-width, and `Ambiguous (A)` characters count as `1` display column, never splitting a UTF-8 character), with `...` elisions where leading or trailing text is omitted (the total display width including any `...` elisions is at most 120 display columns). When no Markdown body or ATX heading passage matched (`title-only match`), `<snippet>` falls back to the concept's frontmatter `description` (normalized onto a single line and truncated to at most 120 display columns with trailing `...` if needed); when frontmatter `description` is absent, null, empty, whitespace-only, an empty list, or not a string (OKF v0.3 §11.2), `<snippet>` falls back to frontmatter `title` (normalized and bounded to at most 120 display columns with trailing `...` if needed).
- `empty` writes zero bytes to the stream.
- `stale index notice` writes a single LF-terminated UTF-8 line to standard error stating that the per-bundle search index is stale relative to the current bundle content and recommending that the developer run `okfq index`, while leaving `Exit status` unchanged (`0`).
- `operational error diagnostic` writes LF-terminated UTF-8 text to standard error (with `empty` standard output and `Exit status` = `2`): for `missing path` and `non-directory path`, the diagnostic names `--bundle path`; for `omitted (unresolvable current working directory)`, the diagnostic identifies the unresolvable current working directory; for `invalid --limit` and `invalid usage`, the diagnostic names the offending flag or argument and guides the developer to `okfq help`; for `missing query` and `whitespace-only query`, the diagnostic reports the missing or empty query and guides the developer to `okfq help`; for `absent`, the diagnostic reports that no search index exists for the bundle and guides the developer to run `okfq index`; for `unreadable or corrupt`, the diagnostic names the cache or per-bundle index directory and error; for `unreadable bundle or file`, the diagnostic names `--bundle path` and the failing bundle-relative path.
- Strictly read-only and repeatable execution: in every row, `okfq search` never creates, modifies, or deletes any file or directory under the bundle root, under the platform cache directory, or anywhere else on the filesystem; repeated invocations with the same `--bundle path`, `Search options`, and `Query` against an unchanged `Bundle and index state` and `Indexed matches` produce byte-for-byte identical `Standard output`, `Standard error`, and `Exit status`.
