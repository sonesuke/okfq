//! Static global and subcommand help rendering for `okfq`.
//!
//! All help pages are compile-time static UTF-8 strings terminated by LF. Rendering performs zero
//! filesystem operations, never resolves the current working directory, never reads the system
//! clock, and produces deterministic byte-for-byte identical output across repeated invocations.

use std::ffi::OsStr;

/// Supported `okfq` subcommands with dedicated subcommand help pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    /// `okfq deadlinks`
    Deadlinks,
    /// `okfq validate`
    Validate,
    /// `okfq format`
    Format,
    /// `okfq find`
    Find,
    /// `okfq links`
    Links,
    /// `okfq toc`
    Toc,
    /// `okfq index`
    Index,
    /// `okfq search`
    Search,
    /// `okfq help`
    Help,
    /// `okfq version`
    Version,
}

impl HelpTopic {
    /// Parses a case-sensitive lowercase ASCII subcommand name into a [`HelpTopic`].
    #[must_use]
    pub fn from_os_str(arg: &OsStr) -> Option<Self> {
        match arg.to_str()? {
            "deadlinks" => Some(Self::Deadlinks),
            "validate" => Some(Self::Validate),
            "format" => Some(Self::Format),
            "find" => Some(Self::Find),
            "links" => Some(Self::Links),
            "toc" => Some(Self::Toc),
            "index" => Some(Self::Index),
            "search" => Some(Self::Search),
            "help" => Some(Self::Help),
            "version" => Some(Self::Version),
            _ => None,
        }
    }
}

const GLOBAL_HELP: &str = "\
okfq - CLI toolkit for Open Knowledge Format (OKF v0.3) bundles

Usage:
  okfq <subcommand> [options] [args]
  okfq [--help | -h | --version | -V]

Subcommands:
  deadlinks  Check in-bundle Markdown links and OKF path fields (read-only)
  validate   Check OKF v0.3 bundle conformance and report errors and warnings (read-only)
  format     Format YAML 1.2 frontmatter and Markdown bodies with UAX #11 GFM tables
  find       List concepts matching tag, type, field, text/regex, status, trust, or stale filters (read-only)
  links      Traverse concept-to-concept Markdown link and OKF path-field edges (read-only)
  toc        Display a nested Markdown table of contents for a bundle or subdirectory (read-only)
  index      Build, update, list, remove, or prune per-bundle BM25 search indexes in the cache directory
  search     Run ranked Japanese/English BM25 full-text queries (auto-builds cache index; --no-index to opt out)
  help       Display global CLI usage or subcommand-specific help
  version    Display the installed okfq semantic version

Options:
  -h, --help     Display this global help message and exit
  -V, --version  Display the installed okfq semantic version and exit

Run 'okfq help <subcommand>' or 'okfq <subcommand> --help' for subcommand details.
";

const DEADLINKS_HELP: &str = "\
okfq deadlinks - Check in-bundle Markdown links and OKF path fields

Usage:
  okfq deadlinks [--bundle <path> | <bundle>] [--quiet] [--format <fmt>]
  okfq deadlinks <--help|-h>

Summary:
  Read-only verification of in-bundle CommonMark links and OKF path fields
  (resource, sources[].resource, computation, executor.resource,
  attester.resource, and superseded_by) under the bundle root. External URLs,
  scope descriptors, paths resolving outside the bundle root, dot-paths, and
  external-target symbolic links are excluded. Broken targets are printed to
  stdout as <path>:<line>: <kind>: <target> (or a single compact JSON object
  with --format json). Writes a one-line summary (okfq deadlinks: <N>
  concepts, <D> dead links) to stderr unless --quiet is set.

Arguments:
  <bundle>  Optional bundle root directory, equivalent to --bundle <path> (default: .)

Options:
  --bundle <path>  Bundle root directory, cannot combine with <bundle> (default: .)
  --quiet          Suppress the stderr summary line (default: disabled)
  --format <fmt>   Output format: text or json (default: text)
  -h, --help       Display help for deadlinks and exit

Exit Status:
  0  No broken in-bundle links or OKF path fields found (stderr summary unless --quiet)
  1  One or more broken in-bundle links or OKF path fields reported on stdout (stderr summary unless --quiet)
  2  Operational or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Check in-bundle links in the current working directory (default bundle root)
  okfq deadlinks

  # Check in-bundle links in the docs/ bundle using a positional bundle root
  okfq deadlinks docs
";

const VALIDATE_HELP: &str = "\
okfq validate - Check OKF v0.3 bundle conformance

Usage:
  okfq validate [--bundle <path> | <bundle>] [--strict] [--quiet] [--format <fmt>]
  okfq validate <--help|-h>

Summary:
  Read-only OKF v0.3 bundle conformance check reporting conformance errors and
  non-blocking warnings (frontmatter syntax, duplicate keys, reserved index.md
  and log.md rules, non-concept .md files, required entry keys, timestamps,
  field shapes, and vocabulary values) under the bundle root.
  Automatically applies each JSON Schema in .schema/*.json at the bundle root
  to concepts whose type equals the schema's x-okf-type.
  Schema violations are reported as errors.
  Findings are printed to stdout as <path>:<line>: <severity>: <rule>: <target>: <message>
  (or a single compact JSON object with --format json). Writes a one-line
  summary (okfq validate: <N> concepts, <E> errors, <W> warnings, plus
  (--strict: warnings fail) when --strict is set) to stderr unless --quiet is
  set.

Arguments:
  <bundle>  Optional bundle root directory, equivalent to --bundle <path> (default: .)

Options:
  --bundle <path>  Bundle root directory, cannot combine with <bundle> (default: .)
  --strict         Exit with status 1 when any warning is reported (default: disabled)
  --quiet          Suppress the stderr summary line (default: disabled)
  --format <fmt>   Output format: text or json (default: text)
  -h, --help       Display help for validate and exit

Exit Status:
  0  Bundle is conformant (no conformance errors; warnings allowed unless --strict is set)
  1  One or more conformance errors (or warnings with --strict) reported on stdout
  2  Operational or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Validate the OKF bundle in the current working directory (default bundle root)
  okfq validate

  # Validate the docs/ bundle using a positional bundle root
  okfq validate docs

  # Fail on warnings as well as conformance errors (CI strict mode)
  okfq validate --strict docs
";

const FORMAT_HELP: &str = "\
okfq format - Format YAML 1.2 frontmatter and Markdown bodies in an OKF bundle

Usage:
  okfq format [--bundle <path> | <bundle>] [--check] [--quiet] [--format <fmt>]
  okfq format <--help|-h>

Summary:
  Formats in-bundle .md files under the bundle root with canonical YAML 1.2
  frontmatter and safe Markdown body normalization including Unicode UAX #11
  East Asian Width aligned GFM tables. By default (write mode), formatting is
  all-or-nothing: every in-bundle .md file is formatted in memory first, and if
  any file is invalid, no file is modified and each invalid file is reported on
  stdout as invalid: <path>:<line>: <cause> (exit 1); when every file is valid,
  only files whose formatted bytes differ are overwritten as a final phase and
  listed on stdout as formatted: <path> (exit 0). With --check (check mode),
  verifies formatting strictly read-only without modifying files and reports
  <path>:<line>: <reason> for unformatted files and
  invalid: <path>:<line>: <cause> for invalid files on stdout (or a single
  compact JSON object with --format json). Writes a one-line summary to stderr
  (okfq format: <N> formatted, <M> unchanged, <K> invalid in write mode;
  <N> already formatted, <M> need formatting, <K> invalid in check mode) unless
  --quiet is set.

Arguments:
  <bundle>  Optional bundle root directory, equivalent to --bundle <path> (default: .)

Options:
  --bundle <path>  Bundle root directory, cannot combine with <bundle> (default: .)
  --check          Check formatting read-only without modifying files (default: write mode)
  --quiet          Suppress the stderr summary line (default: disabled)
  --format <fmt>   Output format: text or json (default: text)
  -h, --help       Display help for format and exit

Exit Status:
  0  All in-bundle .md files formatted cleanly (write mode) or already formatted (check mode)
  1  Unformatted files (--check) or formatting errors reported on stdout
  2  Operational or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Verify formatting read-only without modifying files
  okfq format --check docs

  # Format all in-bundle .md files in the current working directory in place
  okfq format
";

const FIND_HELP: &str = "\
okfq find - List concepts in an OKF v0.3 bundle matching filter predicates

Usage:
  okfq find [--bundle <path> | <bundle>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>]... [--trust <tier>] [--stale] [--list-types] [--quiet] [--format <fmt>]
  okfq find <--help|-h>

Summary:
  Read-only concept search listing bundle-relative paths of concepts matching
  every given filter, sorted ascending by Unicode code point, one path per line
  on stdout (or a single compact JSON object with --format json). Different
  filter flags combine with AND. With --list-types, prints distinct concept
  type values and counts (<type>\\t<count>) among matched concepts instead of
  paths. When a --type, --status, or --trust filter value occurs on no concept
  in the bundle, writes a one-line note to stderr (for example,
  \"note: no concept has type '<value>'; see 'okfq find --list-types'.\") while
  keeping exit status 0. Writes a one-line summary (okfq find: <R> results, or
  okfq find: <T> types (<C> concepts) with --list-types) to stderr unless
  --quiet is set (which suppresses both the summary and note: hints).

Arguments:
  <bundle>  Optional bundle root directory, equivalent to --bundle <path> (default: .)

Options:
  --bundle <path>        Bundle root directory, cannot combine with <bundle> (default: .)
  --tag <tag>            Require exact tag in tags; repeatable, AND (default: none)
  --type <type>          Match exact case-sensitive concept type; repeatable, OR; writes a stderr note if absent from bundle (default: none)
  --where <field=value>  Require frontmatter key or dotted path equality; repeatable, AND (default: none)
  --match <pattern>      Match title, description, or body text; at most once (default: none)
  --regex                Treat --match <pattern> as a regular expression; requires --match (default: case-insensitive substring)
  --status <status>      Match effective status (known: draft, stable, deprecated; absent defaults to stable); repeatable, OR; writes a stderr note if absent from bundle (default: all statuses)
  --trust <tier>         Match trust tier: unverified, machine-confirmed, or human-reviewed; writes a stderr note if absent from bundle (default: all tiers)
  --stale                Match concepts with past or malformed stale_after (default: disabled)
  --list-types           List distinct concept types and counts (<type>\\t<count>) among matched concepts instead of paths (default: disabled)
  --quiet                Suppress the stderr summary line and note: hints (default: disabled)
  --format <fmt>         Output format: text or json (default: text)
  -h, --help             Display help for find and exit

Exit Status:
  0  Query succeeded (matching concept paths, type counts, or JSON report on stdout; stderr summary and optional note: hints unless --quiet)
  2  Operational, filter query, or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # List distinct concept types and counts in the docs/ bundle
  okfq find docs --list-types

  # Filter concepts by nested frontmatter field
  okfq find --where generated.by=human:alice --bundle docs

  # Search titles, descriptions, and bodies with a regular expression
  okfq find --match deadlinks --regex --bundle docs

  # List Behavior concepts tagged with okfq using a positional bundle root
  okfq find docs --type Behavior --tag okfq
";

const LINKS_HELP: &str = "\
okfq links - Traverse concept-to-concept links in an OKF v0.3 bundle

Usage:
  okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>] [--quiet] [--format <fmt>]
  okfq links <--help|-h>

Summary:
  Read-only cycle-safe breadth-first traversal of the concept-to-concept graph
  starting from <concept>, listing distinct reached concepts (excluding
  <concept> itself) sorted ascending by Unicode code point, one path per line
  on stdout (or a single compact JSON object with --format json). Pass the
  bundle root with --bundle only because the positional slot is reserved for
  <concept>. Writes a one-line summary (okfq links: <R> results) to stderr
  unless --quiet is set.

Arguments:
  <concept>  Starting concept file path (with .md), Concept ID (without .md), or host path inside the bundle root (required)

Options:
  --bundle <path>    Bundle root directory (default: .)
  --depth <n>        Maximum hop count >= 1 (default: 1)
  --direction <dir>  Traversal direction: out, in, or both (default: both)
  --edge <kind>      Edge kind: all, link, or path-field (default: all)
  --quiet            Suppress the stderr summary line (default: disabled)
  --format <fmt>     Output format: text or json (default: text)
  -h, --help         Display help for links and exit

Exit Status:
  0  Traversal succeeded (reached concept paths or JSON report on stdout; stderr summary unless --quiet)
  2  Operational, query/concept resolution, or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # List incoming OKF path-field references to a concept
  okfq links --edge path-field --direction in actors/developer --bundle docs

  # Traverse two hops in both directions from a concept
  okfq links use-cases/validate-bundle --depth 2 --bundle docs

  # Traverse links using a host-relative path inside the bundle root
  okfq links --bundle docs docs/use-cases/validate-bundle.md
";

const TOC_HELP: &str = "\
okfq toc - Display a nested Markdown table of contents for an OKF v0.3 bundle

Usage:
  okfq toc [--bundle <path>] [<subdir>] [--depth <n>] [--quiet] [--format <fmt>]
  okfq toc <--help|-h>

Summary:
  Read-only nested Markdown bullet list table of contents (or nested JSON tree
  with --format json) of concepts and concept-bearing subdirectories under the
  bundle root or <subdir>, ordered lexicographically by Unicode code point,
  written to stdout. With --depth 0, toc lists direct concepts and unexpanded
  concept-bearing child directory names without expanding child directories.
  Pass the bundle root with --bundle only because the positional slot is
  reserved for <subdir>. Writes a one-line summary (okfq toc: <N> concepts, or
  okfq toc: <S> concepts shown, <H> hidden by --depth when --depth leaves
  concepts unexpanded) to stderr unless --quiet is set.

Arguments:
  <subdir>  Optional in-bundle subdirectory (bundle-relative or host path inside the bundle root) to scope the listing (default: bundle root)

Options:
  --bundle <path>  Bundle root directory (default: .)
  --depth <n>      Child-directory expansion depth >= 0, 0 = names only (default: unlimited)
  --quiet          Suppress the stderr summary line (default: disabled)
  --format <fmt>   Output format: text or json (default: text)
  -h, --help       Display help for toc and exit

Exit Status:
  0  Table of contents or JSON tree rendered on stdout (stderr summary unless --quiet)
  2  Operational, query/subdirectory resolution, or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Display the constraints subdirectory expanded one level deep
  okfq toc constraints --depth 1 --bundle docs

  # Display direct concepts and unexpanded child directory names only
  okfq toc --depth 0 --bundle docs

  # Scope the listing using a host-relative path inside the bundle root
  okfq toc --bundle docs docs/constraints
";

const INDEX_HELP: &str = "\
okfq index - Build, update, list, remove, or prune per-bundle BM25 search indexes

Usage:
  okfq index [--bundle <path> | <bundle>] [--force] [--quiet] [--format <fmt>]
  okfq index --list [--quiet] [--format <fmt>]
  okfq index --remove <bundle> [--quiet] [--format <fmt>]
  okfq index --prune [--quiet] [--format <fmt>]
  okfq index <--help|-h>

Summary:
  Scans in-bundle concepts under the bundle root and builds or updates a
  per-bundle Japanese (CJK bigram) and English (en_stem) BM25 full-text search
  index (title weight 3.0, ATX headings weight 2.0, Markdown body weight 1.0)
  under the platform cache directory (<cache_dir>/index/<bundle-key>/) without
  modifying any file under the bundle root. <bundle-key> is the first 16
  lowercase hex characters of the SHA-256 hash of the canonical bundle root
  path, naming the bundle's cache subdirectory. Skips rebuilding when an
  up-to-date index already exists unless --force is passed.

  Cache management modes never modify any bundle directory:
  - --list: lists cached per-bundle index directories under <cache_dir>/index/
    strictly read-only sorted by canonical bundle path
    (<bundle>\\t<bundle-key>\\t<built_at>\\t<N> concepts).
  - --remove <bundle>: deletes the cached index directory for one named bundle
    (leaving the bundle directory untouched), printing
    removed: <bundle path> (<bundle-key>) when a cached index was removed.
  - --prune: deletes cached index directories whose recorded canonical bundle
    path no longer exists on disk or whose metadata cannot be read, printing
    pruned: <bundle path> (<bundle-key>) per removed index.

  Emits text output (or a single compact JSON object with --format json) on
  stdout and writes a one-line summary (okfq index:
  <N> concepts (built|rebuilt|up to date), okfq index: <K> indexes,
  okfq index: <R> removed, or okfq index: <P> pruned, <K> kept) to stderr
  unless --quiet is set.

Arguments:
  <bundle>  Optional bundle root directory, equivalent to --bundle <path>; disallowed with --list/--remove/--prune (default: .)

Options:
  --bundle <path>    Bundle root directory, cannot combine with <bundle>, --list, --remove, or --prune (default: .)
  --force            Rebuild and rewrite the index from scratch regardless of freshness; disallowed with --list/--remove/--prune (default: disabled)
  --list             List cached per-bundle search indexes under the cache directory read-only (default: disabled)
  --remove <bundle>  Remove the cached search index for one named bundle without modifying the bundle directory (default: disabled)
  --prune            Remove cached search indexes whose bundle path is missing or metadata is unreadable (default: disabled)
  --quiet            Suppress the stderr summary line (default: disabled)
  --format <fmt>     Output format: text or json (default: text)
  -h, --help         Display help for index and exit

Exit Status:
  0  Index built/updated/up to date, listed (--list), removed (--remove), or pruned (--prune) (stderr summary unless --quiet)
  2  Operational or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Build or update the search index for the docs/ bundle
  okfq index docs

  # Force a full rebuild of the search index for the current directory
  okfq index --force

  # List all cached per-bundle search indexes
  okfq index --list

  # Remove the cached search index for the docs/ bundle without touching docs/
  okfq index --remove docs

  # Remove cached search indexes whose bundle paths no longer exist
  okfq index --prune
";

const SEARCH_HELP: &str = "\
okfq search - Run ranked Japanese/English BM25 full-text queries against an OKF v0.3 bundle

Usage:
  okfq search [--bundle <path> | <bundle>] <query> [--limit <n>] [--no-index] [--explain] [--quiet] [--format <fmt>]
  okfq search <--help|-h>

Summary:
  Runs a weighted Japanese (CJK bigram) and English (en_stem) BM25 full-text
  search against the per-bundle search index under the platform cache
  directory without modifying any file under the bundle root. By default,
  automatically builds or rebuilds the per-bundle index when it is missing or
  stale (matching okfq index freshness rules) before running the query; with
  --no-index, stays strictly read-only and exits 2 when the index is missing
  or stale. Prints up to --limit (default: 20) matching concepts as
  <bundle-relative-path>: <snippet> lines ordered by descending score then
  ascending path on stdout. In text mode (identical on a TTY and in a pipe,
  no ANSI colors), every matched query term in <snippet> is wrapped in [[ ]]
  markers (counted as zero width during 120-column truncation), literal [ and
  ] in source text are escaped as [\\[ and [\\]], and : is escaped as \\:. With
  --format json, emits a single compact JSON object with unmarked, unescaped
  snippets, per-result matches byte offsets across title, headings, and body,
  and index state. Writes a one-line summary (okfq search: <R> results
  (index: built|rebuilt|up to date)) to stderr unless --quiet is set; with
  --explain, prints tokens(ja), tokens(en), hits(ja), and hits(en) lines to
  stderr before the summary (also suppressed by --quiet).

Arguments:
  <bundle>  Optional bundle root directory before <query>, equivalent to --bundle <path> (default: .)
  <query>   Plain-text search query as a single argument (quote multi-word queries; use -- before terms starting with -) (required)

Options:
  --bundle <path>  Bundle root directory, cannot combine with <bundle> (default: .)
  --limit <n>      Maximum number of results >= 1 (default: 20)
  --no-index       Disable automatic index build/refresh; fail if index is missing or stale (default: disabled)
  --explain        Print Japanese/English query tokens and per-token hit counts to stderr before the summary (default: disabled)
  --quiet          Suppress the stderr explanation and summary lines (default: disabled)
  --format <fmt>   Output format: text or json (default: text)
  -h, --help       Display help for search and exit

Exit Status:
  0  Query succeeded (ranked results or JSON report on stdout; optional --explain and stderr summary unless --quiet)
  2  Operational, missing/stale (--no-index) or corrupt/inaccessible index, invalid --limit/query, or CLI usage error reported on stderr (JSON error object with --format json)

Examples:
  # Return at most 5 ranked results from the docs/ bundle (building or refreshing the cache index automatically)
  okfq search --limit 5 docs validation

  # Search strictly read-only without building or rebuilding the index
  okfq search --no-index docs validation

  # Inspect Japanese/English query tokenization and per-token hit counts on stderr
  okfq search --explain docs validation

  # Search for a term starting with - using -- to end option parsing
  okfq search -- --check
";

const HELP_HELP: &str = "\
okfq help - Display global CLI usage or subcommand-specific help

Usage:
  okfq help [<subcommand>]
  okfq --help
  okfq -h
  okfq <subcommand> --help
  okfq <subcommand> -h

Summary:
  Displays deterministic global CLI usage or subcommand-specific help on stdout
  without accessing the filesystem or resolving the current working directory.
  Accepts no options (such as --format or --quiet) beyond --help and -h.

Arguments:
  <subcommand>  Optional subcommand topic: deadlinks, validate, format, find, links, toc, index, search, help, or version (default: global help)

Options:
  -h, --help  Display help for help and exit

Exit Status:
  0  Help text written to stdout with empty stderr
  2  Unknown help topic, unexpected arguments, or stdout write error reported on stderr

Examples:
  # Display the global CLI synopsis and subcommand list
  okfq help

  # Display detailed help, defaults, and examples for search
  okfq help search
";

const VERSION_HELP: &str = "\
okfq version - Display the installed okfq semantic version

Usage:
  okfq version
  okfq --version
  okfq -V
  okfq version <--help|-h>

Summary:
  Displays the installed okfq semantic version (okfq <version>) on stdout
  without accessing the filesystem or resolving the current working directory.
  Accepts no options or positional arguments beyond --help and -h (rejects
  --format and --quiet).

Options:
  -h, --help  Display help for version and exit

Exit Status:
  0  Version line (or version help) written to stdout with empty stderr
  2  Unexpected arguments or stdout write error reported on stderr

Examples:
  # Print the installed okfq semantic version
  okfq version

  # Print the version using the short flag
  okfq -V
";

/// Returns the deterministic LF-terminated global help text.
#[must_use]
pub const fn render_global_help() -> &'static str {
    GLOBAL_HELP
}

/// Returns the deterministic LF-terminated help text for one supported subcommand.
#[must_use]
pub const fn render_subcommand_help(topic: HelpTopic) -> &'static str {
    match topic {
        HelpTopic::Deadlinks => DEADLINKS_HELP,
        HelpTopic::Validate => VALIDATE_HELP,
        HelpTopic::Format => FORMAT_HELP,
        HelpTopic::Find => FIND_HELP,
        HelpTopic::Links => LINKS_HELP,
        HelpTopic::Toc => TOC_HELP,
        HelpTopic::Index => INDEX_HELP,
        HelpTopic::Search => SEARCH_HELP,
        HelpTopic::Help => HELP_HELP,
        HelpTopic::Version => VERSION_HELP,
    }
}

/// Returns global help when `topic` is `None`, or subcommand help when `topic` is `Some`.
#[must_use]
pub const fn render_help(topic: Option<HelpTopic>) -> &'static str {
    match topic {
        None => render_global_help(),
        Some(topic) => render_subcommand_help(topic),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{HelpTopic, render_global_help, render_help, render_subcommand_help};

    const ALL_TOPICS: [HelpTopic; 10] = [
        HelpTopic::Deadlinks,
        HelpTopic::Validate,
        HelpTopic::Format,
        HelpTopic::Find,
        HelpTopic::Links,
        HelpTopic::Toc,
        HelpTopic::Index,
        HelpTopic::Search,
        HelpTopic::Help,
        HelpTopic::Version,
    ];

    #[test]
    fn from_os_str_matches_all_supported_topics_case_sensitively() {
        for (name, expected) in [
            ("deadlinks", HelpTopic::Deadlinks),
            ("validate", HelpTopic::Validate),
            ("format", HelpTopic::Format),
            ("find", HelpTopic::Find),
            ("links", HelpTopic::Links),
            ("toc", HelpTopic::Toc),
            ("index", HelpTopic::Index),
            ("search", HelpTopic::Search),
            ("help", HelpTopic::Help),
            ("version", HelpTopic::Version),
        ] {
            assert_eq!(HelpTopic::from_os_str(OsStr::new(name)), Some(expected));
        }

        for unknown in [
            "",
            "DEADLINKS",
            "Validate",
            "FORMAT",
            "FIND",
            "Links",
            "TOC",
            "Index",
            "INDEX",
            "Search",
            "SEARCH",
            "Help",
            "HELP",
            "Version",
            "VERSION",
            "unknown",
            "--help",
            "-h",
            "--version",
            "-V",
            "-v",
        ] {
            assert_eq!(
                HelpTopic::from_os_str(OsStr::new(unknown)),
                None,
                "unexpected match for {unknown:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn from_os_str_rejects_non_utf8_without_panicking() {
        use std::os::unix::ffi::OsStrExt;

        let raw = OsStr::from_bytes(b"deadlinks-\xff");
        assert_eq!(HelpTopic::from_os_str(raw), None);
    }

    #[test]
    fn global_help_contains_synopsis_flags_all_ten_subcommands_and_guidance() {
        let text = render_global_help();
        assert_eq!(render_help(None), text);
        assert!(text.is_ascii());
        assert!(text.ends_with('\n'));
        assert!(!text.contains('\r'));

        for needle in [
            "Usage:",
            "okfq <subcommand>",
            "--help",
            "-h",
            "--version",
            "-V",
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "index",
            "search",
            "help",
            "version",
            "okfq help <subcommand>",
            "okfq <subcommand> --help",
        ] {
            assert!(
                text.contains(needle),
                "global help must contain {needle:?}:\n{text}"
            );
        }
    }

    #[test]
    fn subcommand_help_pages_cover_synopses_options_defaults_summaries_and_exit_statuses() {
        let expectations: [(HelpTopic, &[&str], bool); 10] = [
            (
                HelpTopic::Deadlinks,
                &[
                    "okfq deadlinks [--bundle <path> | <bundle>] [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "--bundle <path>",
                    "default: .",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "okfq deadlinks: <N>",
                    "-h, --help",
                    "Read-only",
                    "<path>:<line>: <kind>: <target>",
                    "  0  ",
                    "  1  ",
                    "  2  ",
                    "Examples:",
                    "\n  okfq deadlinks\n",
                    "okfq deadlinks docs",
                ],
                true,
            ),
            (
                HelpTopic::Validate,
                &[
                    "okfq validate [--bundle <path> | <bundle>] [--strict] [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "--bundle <path>",
                    "default: .",
                    "--strict",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "--strict: warnings fail",
                    "Automatically applies each JSON Schema in .schema/*.json at the bundle root",
                    "to concepts whose type equals the schema's x-okf-type",
                    "Schema violations are reported as errors.",
                    "-h, --help",
                    "OKF v0.3",
                    "Read-only",
                    "<path>:<line>: <severity>: <rule>: <target>: <message>",
                    "  0  ",
                    "  1  ",
                    "  2  ",
                    "Examples:",
                    "\n  okfq validate\n",
                    "okfq validate docs",
                    "okfq validate --strict docs",
                ],
                true,
            ),
            (
                HelpTopic::Format,
                &[
                    "okfq format [--bundle <path> | <bundle>] [--check] [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "--bundle <path>",
                    "default: .",
                    "--check",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "write mode",
                    "check mode",
                    "all-or-nothing",
                    "formatted: <path>",
                    "YAML 1.2",
                    "UAX #11",
                    "<path>:<line>: <reason>",
                    "invalid: <path>:<line>: <cause>",
                    "-h, --help",
                    "  0  ",
                    "  1  ",
                    "  2  ",
                    "Examples:",
                    "okfq format --check docs",
                ],
                true,
            ),
            (
                HelpTopic::Find,
                &[
                    "okfq find [--bundle <path> | <bundle>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>]... [--trust <tier>] [--stale] [--list-types] [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "--bundle <path>",
                    "default: .",
                    "--tag <tag>",
                    "--type <type>",
                    "--where <field=value>",
                    "--match <pattern>",
                    "--regex",
                    "--status <status>",
                    "--trust <tier>",
                    "--stale",
                    "--list-types",
                    "--quiet",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "see 'okfq find --list-types'.",
                    "-h, --help",
                    "Read-only",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq find docs --list-types",
                    "okfq find --where generated.by=human:alice",
                    "okfq find --match deadlinks --regex",
                    "okfq find docs --type Behavior --tag okfq",
                ],
                false,
            ),
            (
                HelpTopic::Links,
                &[
                    "okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>] [--quiet] [--format <fmt>]",
                    "Pass the\n  bundle root with --bundle only because the positional slot is reserved for\n  <concept>.",
                    "<concept>",
                    "host path inside the bundle root",
                    "required",
                    "--bundle <path>",
                    "default: .",
                    "--depth <n>",
                    "default: 1",
                    "--direction <dir>",
                    "default: both",
                    "--edge <kind>",
                    "default: all",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "-h, --help",
                    "Read-only",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq links --edge path-field --direction in",
                    "okfq links --bundle docs docs/use-cases/validate-bundle.md",
                ],
                false,
            ),
            (
                HelpTopic::Toc,
                &[
                    "okfq toc [--bundle <path>] [<subdir>] [--depth <n>] [--quiet] [--format <fmt>]",
                    "Pass the bundle root with --bundle only because the positional slot is\n  reserved for <subdir>.",
                    "<subdir>",
                    "host path inside the bundle root",
                    "default: bundle root",
                    "--bundle <path>",
                    "default: .",
                    "--depth <n>",
                    "0 = names only (default: unlimited)",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "okfq toc: <N> concepts",
                    "With --depth 0",
                    "-h, --help",
                    "Read-only",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq toc constraints --depth 1",
                    "okfq toc --bundle docs docs/constraints",
                ],
                false,
            ),
            (
                HelpTopic::Index,
                &[
                    "okfq index [--bundle <path> | <bundle>] [--force] [--quiet] [--format <fmt>]",
                    "okfq index --list [--quiet] [--format <fmt>]",
                    "okfq index --remove <bundle> [--quiet] [--format <fmt>]",
                    "okfq index --prune [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "<bundle-key> is the first 16\n  lowercase hex characters of the SHA-256 hash of the canonical bundle root\n  path",
                    "--bundle <path>",
                    "default: .",
                    "--force",
                    "--list",
                    "--remove <bundle>",
                    "--prune",
                    "--quiet",
                    "default: disabled",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "okfq index:\n  <N> concepts (built|rebuilt|up to date)",
                    "okfq index: <K> indexes",
                    "okfq index: <R> removed",
                    "okfq index: <P> pruned, <K> kept",
                    "CJK bigram",
                    "en_stem",
                    "cache directory",
                    "-h, --help",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq index docs",
                    "okfq index --force",
                    "okfq index --list",
                    "okfq index --remove docs",
                    "okfq index --prune",
                ],
                false,
            ),
            (
                HelpTopic::Search,
                &[
                    "okfq search [--bundle <path> | <bundle>] <query> [--limit <n>] [--no-index] [--explain] [--quiet] [--format <fmt>]",
                    "<bundle>",
                    "<query>",
                    "required",
                    "--bundle <path>",
                    "default: .",
                    "--limit <n>",
                    "default: 20",
                    "--no-index",
                    "--explain",
                    "default: disabled",
                    "--quiet",
                    "--format <fmt>",
                    "Output format: text or json (default: text)",
                    "wrapped in [[ ]]",
                    "escaped as [\\[ and [\\]]",
                    "escaped as \\:",
                    "tokens(ja), tokens(en), hits(ja), and hits(en)",
                    "okfq search: <R> results\n  (index: built|rebuilt|up to date)",
                    "read-only",
                    "<bundle-relative-path>: <snippet>",
                    "automatically builds or rebuilds",
                    "-h, --help",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq search --limit 5 docs validation",
                    "okfq search --no-index docs validation",
                    "okfq search --explain docs validation",
                ],
                false,
            ),
            (
                HelpTopic::Help,
                &[
                    "okfq help [<subcommand>]",
                    "okfq --help",
                    "okfq -h",
                    "okfq <subcommand> --help",
                    "okfq <subcommand> -h",
                    "<subcommand>",
                    "index",
                    "search",
                    "version",
                    "default: global help",
                    "Accepts no options (such as --format or --quiet)",
                    "-h, --help",
                    "filesystem",
                    "current working directory",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq help search",
                ],
                false,
            ),
            (
                HelpTopic::Version,
                &[
                    "okfq version",
                    "okfq --version",
                    "okfq -V",
                    "okfq version <--help|-h>",
                    "semantic version",
                    "Accepts no options or positional arguments beyond --help and -h",
                    "--format and --quiet",
                    "-h, --help",
                    "filesystem",
                    "current working directory",
                    "  0  ",
                    "  2  ",
                    "Examples:",
                    "okfq version",
                    "okfq -V",
                ],
                false,
            ),
        ];

        for (topic, needles, has_exit_1) in expectations {
            let text = render_subcommand_help(topic);
            assert_eq!(render_help(Some(topic)), text);
            assert!(text.is_ascii());
            assert!(text.ends_with('\n'));
            assert!(!text.contains('\r'));
            for needle in needles {
                assert!(
                    text.contains(needle),
                    "help for {topic:?} must contain {needle:?}:\n{text}"
                );
            }
            assert_eq!(
                text.contains("  1  "),
                has_exit_1,
                "exit status 1 presence mismatch for {topic:?}:\n{text}"
            );
        }

        // Every topic renders a distinct page different from global help.
        let global = render_global_help();
        for (i, topic_a) in ALL_TOPICS.iter().enumerate() {
            let text_a = render_subcommand_help(*topic_a);
            assert_ne!(text_a, global);
            for topic_b in ALL_TOPICS.iter().skip(i + 1) {
                assert_ne!(text_a, render_subcommand_help(*topic_b));
            }
        }
    }
}
