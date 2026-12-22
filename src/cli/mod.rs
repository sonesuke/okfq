//! Thin CLI adapter wiring `okfq deadlinks [--bundle <path> | <bundle>] [--quiet] [--format <fmt>]`,
//! `okfq validate [--bundle <path> | <bundle>] [--strict] [--quiet] [--format <fmt>]`,
//! `okfq format [--bundle <path> | <bundle>] [--check] [--quiet] [--format <fmt>]`,
//! `okfq find [--bundle <path> | <bundle>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>]... [--trust <tier>] [--stale] [--list-types] [--quiet] [--format <fmt>]`,
//! `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>] [--quiet] [--format <fmt>]`,
//! `okfq toc [--bundle <path>] [<subdir>] [--depth <n>] [--quiet] [--format <fmt>]`,
//! `okfq index [--bundle <path> | <bundle>] [--force] [--quiet] [--format <fmt>]`,
//! `okfq index --list [--quiet] [--format <fmt>]`,
//! `okfq index --remove <bundle> [--quiet] [--format <fmt>]`,
//! `okfq index --prune [--quiet] [--format <fmt>]`,
//! `okfq search [--bundle <path> | <bundle>] <query> [--limit <n>] [--no-index] [--explain] [--quiet] [--format <fmt>]`,
//! `okfq help [<subcommand>]` / `--help` / `-h`,
//! and `okfq version` / `--version` / `-V`
//! to `okfq::bundle`, `okfq::core`, and `okfq::index`.
//!
//! This adapter handles command-line argument parsing, static global and subcommand help rendering
//! and compile-time semantic version rendering (without accessing the filesystem or resolving the
//! current working directory), resolving omitted `--bundle` to the current working directory (`.`),
//! resolving host-path `<concept>` and `<subdir>` operands inside the canonical bundle root via
//! [`BundleRoot`], reading the current UTC timestamp once per `find` invocation via
//! `std::time::SystemTime::now()`, delegating read-only bundle loading, pure core checking /
//! formatting / filtering / graph traversal / TOC rendering / search-document extraction, scoped
//! bundle-confined writing (solely in `format` write mode), and per-bundle index building/reading
//! (solely via `okfq::index`) to the library, formatting text or compact JSON (`--format json`)
//! output to standard output and summaries/notes/errors (or structured JSON error objects on
//! exit `2` in JSON mode) to standard error (suppressing summaries and `note:` hints when
//! `--quiet` is active), and mapping outcomes to exit statuses `0`, `1`, and `2` without
//! panicking.

mod args;
mod help;
mod json;

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use okfq::bundle::{BundleWriteError, HostPathResolution, write_formatted_bundle};
use okfq::{
    AbsentFilterValue, BundleRoot, BundleSnapshot, CachedIndexEntry, ConceptGraph,
    DeadLinkDiagnostic, FindQuery, FindQueryError, FormatCheckFinding, FormatError,
    FormattedBundle, IndexCache, IndexDirectory, IndexError, IndexState, LinksQuery,
    LinksQueryError, OperationalError, PruneReport, QueryExplanation, ReachedConcept, SearchHit,
    TocNode, TocQuery, TocQueryError, TocSubdirErrorKind, TypeCount, UnknownConceptReason,
    UtcTimestamp, ValidationFinding, build_toc, compare_freshness, diagnose_deadlinks,
    evaluate_find, evaluate_links, extract_search_documents, format_bundle, load_bundle,
    render_toc, resolve_starting_concept, resolve_toc_subdir, validate_bundle,
};

use crate::cli::args::{
    Command, IndexMode, OutputFormat, USAGE_HINT, UsageError, parse_args_with_context,
};
use crate::cli::help::render_help;

const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// Compile-time single source of truth for `okfq version`, `okfq --version`, and `okfq -V`
/// output, derived directly from `Cargo.toml` package metadata.
const VERSION_OUTPUT: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");

/// Single-line guidance appended to `okfq links` diagnostics when `<concept>` resolves to a
/// reserved file (`index.md`, `log.md`), non-concept target, or missing target
/// (`docs/behaviors/links.md`).
const CONCEPT_HINT: &str =
    "Run 'okfq toc' to list concepts, or 'okfq find' to search by type or field.";

/// Exit status when the command succeeds with no blocking findings (or warnings only for
/// `validate` when `--strict` is not set).
pub const EXIT_OK: u8 = 0;

/// Exit status when the command reports blocking bundle findings (broken in-bundle links for
/// `deadlinks`, conformance errors or warnings with `--strict` for `validate`, unformatted files
/// in `format --check`, or formatting errors for `format`).
pub const EXIT_FINDINGS: u8 = 1;

/// Exit status when an operational error or invalid CLI invocation occurs.
pub const EXIT_OPERATIONAL_ERROR: u8 = 2;

/// Typed formatting finding emitted to standard output by `okfq format` (`REQ-FMT-06`,
/// `REQ-FMT-08`, `REQ-FMT-10`).
pub(crate) enum FormatFinding {
    /// An in-bundle `.md` file that differs from its formatted output (reported in `--check` mode).
    Unformatted(FormatCheckFinding),
    /// An in-bundle `.md` file with invalid/duplicate-key YAML or illegal reserved-file
    /// frontmatter.
    Error(FormatError),
}

impl FormatFinding {
    fn path(&self) -> &str {
        match self {
            Self::Unformatted(finding) => &finding.path,
            Self::Error(error) => &error.path,
        }
    }
}

impl fmt::Display for FormatFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unformatted(finding) => write!(f, "{finding}"),
            Self::Error(error) => write!(f, "invalid: {error}"),
        }
    }
}

/// Single `formatted: <path>` line emitted to standard output by `okfq format` in write mode
/// when every file is valid and `<path>` was overwritten (`docs/behaviors/format.md`,
/// `REQ-FMT-06`, `REQ-FMT-11`).
struct FormattedPathLine<'a>(&'a str);

impl fmt::Display for FormattedPathLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "formatted: {}", self.0)
    }
}

/// Returns `singular` when `count` is exactly one and `plural` otherwise, so that every stderr
/// summary line uses the singular noun for a count of one (`1 result`, `1 dead link`).
const fn noun(count: usize, singular: &'static str, plural: &'static str) -> &'static str {
    if count == 1 { singular } else { plural }
}

/// Structured stderr summary counts for `okfq format` in write mode and `--check` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatSummary {
    Write {
        formatted: usize,
        unchanged: usize,
        invalid: usize,
    },
    Check {
        formatted: usize,
        need_formatting: usize,
        invalid: usize,
    },
}

impl fmt::Display for FormatSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Write {
                formatted,
                unchanged,
                invalid,
            } => write!(
                f,
                "okfq format: {formatted} formatted, {unchanged} unchanged, {invalid} invalid"
            ),
            Self::Check {
                formatted,
                need_formatting,
                invalid,
            } => write!(
                f,
                "okfq format: {formatted} already formatted, {need_formatting} need formatting, {invalid} invalid"
            ),
        }
    }
}

/// Typed result of executing `okfq index` (`docs/behaviors/build-index.md`).
struct IndexOutcome {
    indexed_count: usize,
    index_path: PathBuf,
    state: IndexState,
}

impl IndexOutcome {
    fn render_summary(&self) -> String {
        let noun = if self.indexed_count == 1 {
            "concept"
        } else {
            "concepts"
        };
        if self.state.was_written() {
            format!(
                "indexed {} {noun} in {}\n",
                self.indexed_count,
                self.index_path.display()
            )
        } else {
            format!(
                "index already up to date ({} {noun}) in {}\n",
                self.indexed_count,
                self.index_path.display()
            )
        }
    }
}

/// Single `<canonical bundle path>\t<bundle-key>\t<built_at>\t<concepts>` line emitted on
/// standard output by `okfq index --list` in text mode (`docs/behaviors/build-index.md`,
/// `REQ-IDX-11`).
struct CachedIndexLine<'a>(&'a CachedIndexEntry);

impl fmt::Display for CachedIndexLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bundle = self.0.bundle.as_deref().unwrap_or("unknown");
        let built_at = self.0.built_at.as_deref().unwrap_or("unknown");
        match self.0.concepts {
            Some(count) => write!(
                f,
                "{bundle}\t{}\t{built_at}\t{count} concepts",
                self.0.bundle_key
            ),
            None => write!(f, "{bundle}\t{}\t{built_at}\tunknown", self.0.bundle_key),
        }
    }
}

/// Single `pruned: <bundle path> (<bundle-key>)` line emitted on standard output by
/// `okfq index --prune` in text mode (`docs/behaviors/build-index.md`, `REQ-IDX-12`).
struct PrunedIndexLine<'a>(&'a CachedIndexEntry);

impl fmt::Display for PrunedIndexLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bundle = self.0.bundle.as_deref().unwrap_or("unknown");
        write!(f, "pruned: {bundle} ({})", self.0.bundle_key)
    }
}

/// Single `<bundle-relative-path>: <snippet>` line emitted by `okfq search` in text mode,
/// rendering the marked snippet (`[[ ]]` around matched terms, literal `[` / `]` escaped as
/// `[\[` / `[\]]`) with `:` replaced by `\:` so consumers can split on the first unescaped `:`
/// (`docs/behaviors/search.md`, `REQ-SRCH-04`, `REQ-SRCH-10`).
struct SearchHitLine<'a>(&'a SearchHit);

impl fmt::Display for SearchHitLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}",
            self.0.path,
            escape_search_snippet(&self.0.marked_snippet)
        )
    }
}

fn escape_search_snippet(snippet: &str) -> String {
    snippet.replace(':', "\\:")
}

/// Single `<type>\t<count>` line rendered to stdout by `okfq find --list-types` in text mode
/// (`docs/behaviors/find.md`, `REQ-FIND-08`).
struct TypeCountLine<'a>(&'a TypeCount);

impl fmt::Display for TypeCountLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\t{}", self.0.concept_type, self.0.count)
    }
}

/// Single-line stderr note rendered by `okfq find` when a `--type`, `--status`, or `--trust`
/// filter value occurs on zero concepts in the bundle (`docs/behaviors/find.md`, `REQ-FIND-09`).
struct AbsentFilterNote(AbsentFilterValue);

impl fmt::Display for AbsentFilterNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            AbsentFilterValue::Type(value) => write!(
                f,
                "note: no concept has type '{value}'; see 'okfq find --list-types'."
            ),
            AbsentFilterValue::Status(value) => write!(
                f,
                "note: no concept has status '{value}'; known values are 'draft', 'stable', 'deprecated'."
            ),
            AbsentFilterValue::Trust(tier) => write!(
                f,
                "note: no concept has trust '{tier}'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'."
            ),
        }
    }
}

/// Structured stdout payload for `okfq find`, kept distinct from stderr notes so pipelines and
/// `--format json` keep stdout cleanly parseable.
enum FindOutput {
    Paths(Vec<String>),
    TypeCounts(Vec<TypeCount>),
}

/// Typed result of executing `okfq search` (`docs/behaviors/search.md`).
struct SearchOutcome {
    bundle: PathBuf,
    hits: Vec<SearchHit>,
    explanation: Option<QueryExplanation>,
    index_state: IndexState,
    bundle_key: String,
    quiet: bool,
    format: OutputFormat,
}

/// Typed result of executing a parsed CLI subcommand.
enum CommandOutcome {
    Deadlinks {
        bundle: PathBuf,
        findings: Vec<DeadLinkDiagnostic>,
        concept_count: usize,
        quiet: bool,
        format: OutputFormat,
    },
    Validate {
        bundle: PathBuf,
        findings: Vec<ValidationFinding>,
        concept_count: usize,
        strict: bool,
        quiet: bool,
        format: OutputFormat,
    },
    Format {
        bundle: PathBuf,
        changed: Vec<String>,
        unchanged: Vec<String>,
        invalid: Vec<String>,
        findings: Vec<FormatFinding>,
        summary: FormatSummary,
        quiet: bool,
        format: OutputFormat,
    },
    Find {
        bundle: PathBuf,
        output: FindOutput,
        notes: Vec<AbsentFilterNote>,
        quiet: bool,
        format: OutputFormat,
    },
    Links {
        bundle: PathBuf,
        results: Vec<ReachedConcept>,
        quiet: bool,
        format: OutputFormat,
    },
    Toc {
        bundle: PathBuf,
        nodes: Vec<TocNode>,
        /// Number of concepts present in `nodes` (those the table of contents shows).
        concept_count: usize,
        /// Number of concepts under the target directory that `--depth` leaves unexpanded.
        hidden_count: usize,
        quiet: bool,
        format: OutputFormat,
    },
    Index {
        bundle: PathBuf,
        outcome: IndexOutcome,
        quiet: bool,
        format: OutputFormat,
    },
    IndexList {
        entries: Vec<CachedIndexEntry>,
        quiet: bool,
        format: OutputFormat,
    },
    IndexRemove {
        bundle: PathBuf,
        bundle_key: String,
        index_path: PathBuf,
        removed: bool,
        quiet: bool,
        format: OutputFormat,
    },
    IndexPrune {
        report: PruneReport,
        quiet: bool,
        format: OutputFormat,
    },
    Search(SearchOutcome),
    Help(&'static str),
    Version(&'static str),
}

/// Operational or CLI usage failure paired with the active command and output format so stderr
/// rendering can emit a structured JSON error object in `--format json` mode.
struct CliFailure {
    command: Option<&'static str>,
    format: OutputFormat,
    error: CliError,
}

/// Validated bundle root and in-memory snapshot loaded for one CLI invocation.
struct LoadedBundle {
    root: BundleRoot,
    snapshot: BundleSnapshot,
    used_default_cwd: bool,
    /// One-line `note:` naming the nearest ancestor directory whose `index.md` declares
    /// `okf_version` when the selected bundle root has no `index.md` (the bundle root resolution
    /// shared by every bundle-reading subcommand).
    root_note: Option<String>,
}

/// A successfully executed subcommand paired with the bundle-root note to write to `stderr`.
struct ExecutedCommand {
    /// The outcome to render.
    outcome: CommandOutcome,
    root_note: Option<String>,
}

impl CommandOutcome {
    /// Returns whether `--quiet` is active for this subcommand (`false` for `help` and `version`).
    fn quiet(&self) -> bool {
        match self {
            Self::Deadlinks { quiet, .. }
            | Self::Validate { quiet, .. }
            | Self::Format { quiet, .. }
            | Self::Find { quiet, .. }
            | Self::Links { quiet, .. }
            | Self::Toc { quiet, .. }
            | Self::Index { quiet, .. }
            | Self::IndexList { quiet, .. }
            | Self::IndexRemove { quiet, .. }
            | Self::IndexPrune { quiet, .. } => *quiet,
            Self::Search(outcome) => outcome.quiet,
            Self::Help(_) | Self::Version(_) => false,
        }
    }
}

/// Operational failure while converting the host system clock into a [`UtcTimestamp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemClockError {
    /// System clock value lies outside the representable UTC timestamp range.
    OutOfRange,
}

impl fmt::Display for SystemClockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange => {
                f.write_str("system clock timestamp is outside representable UTC range")
            }
        }
    }
}

impl Error for SystemClockError {}

/// Operational or CLI usage failure surfaced by the thin CLI adapter (exit status `2`).
#[derive(Debug)]
pub(crate) enum CliError {
    /// Invalid CLI invocation.
    Usage(UsageError),
    /// Invalid `find` filter query arguments (`docs/behaviors/find.md`, `REQ-FIND-06`).
    FindQuery(FindQueryError),
    /// Invalid `links` traversal options or starting `<concept>` (`docs/behaviors/links.md`,
    /// `REQ-LNK-02`, `REQ-LNK-05`, `REQ-LNK-07`).
    LinksQuery(LinksQueryError),
    /// A `links <concept>` operand escaped or resolved outside the canonical bundle root.
    LinksOutsideBundle {
        concept: String,
        bundle_root: PathBuf,
    },
    /// Invalid `toc` depth option or `<subdir>` target (`docs/behaviors/toc.md`,
    /// `REQ-TOC-02`, `REQ-TOC-03`, `REQ-TOC-07`).
    TocQuery(TocQueryError),
    /// A `toc <subdir>` operand escaped or resolved outside the canonical bundle root.
    TocOutsideBundle {
        subdir: String,
        bundle_root: PathBuf,
    },
    /// The host system clock could not be converted into a UTC timestamp.
    SystemClock(SystemClockError),
    /// The current working directory could not be resolved or read when `--bundle` was omitted.
    CurrentDirUnresolvable {
        path: Option<PathBuf>,
        source: io::Error,
    },
    /// Operational failure reported by the bundle filesystem adapter.
    Bundle(OperationalError),
    /// Operational failure reported by the bundle-confined Markdown writer during the final write
    /// phase (retaining any files already written before the failure).
    BundleWrite(BundleWriteError),
    /// Operational or data-integrity failure reported by the search index adapter.
    Index(IndexError),
    /// No up-to-date search index exists for the bundle when running `okfq search --no-index`
    /// (`docs/behaviors/search.md`, `REQ-SRCH-05`, `REQ-SRCH-06`).
    IndexMissingOrStale { index_path: PathBuf },
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => write!(f, "error: {error}\n{USAGE_HINT}"),
            Self::FindQuery(error) => write!(f, "error: {error}"),
            Self::LinksQuery(error) => {
                if should_append_concept_hint(error) {
                    write!(f, "error: {error}\n{CONCEPT_HINT}")
                } else {
                    write!(f, "error: {error}")
                }
            }
            Self::LinksOutsideBundle {
                concept,
                bundle_root,
            } => write!(
                f,
                "error: invalid <concept> '{concept}': path resolves outside the bundle root '{}'",
                bundle_root.display()
            ),
            Self::TocQuery(error) => write!(f, "error: {error}"),
            Self::TocOutsideBundle {
                subdir,
                bundle_root,
            } => write!(
                f,
                "error: invalid <subdir> '{subdir}': path resolves outside the bundle root '{}'",
                bundle_root.display()
            ),
            Self::SystemClock(error) => write!(f, "error: cannot read current UTC time: {error}"),
            Self::CurrentDirUnresolvable { path: None, source } => write!(
                f,
                "error: cannot resolve current working directory for --bundle path (default '.'): {source}"
            ),
            Self::CurrentDirUnresolvable {
                path: Some(path),
                source,
            } => write!(
                f,
                "error: cannot resolve or read current working directory '{}' for --bundle path (default '.'): {source}",
                path.display()
            ),
            Self::Bundle(error) => write!(f, "error: {error}"),
            Self::BundleWrite(error) => write!(f, "error: {error}"),
            Self::Index(error) => write!(f, "error: {error}"),
            Self::IndexMissingOrStale { .. } => {
                f.write_str("error: index is missing or stale; run 'okfq index' or drop --no-index")
            }
        }
    }
}

impl Error for CliError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Usage(error) => Some(error),
            Self::FindQuery(error) => Some(error),
            Self::LinksQuery(error) => Some(error),
            Self::LinksOutsideBundle { .. } => None,
            Self::TocQuery(error) => Some(error),
            Self::TocOutsideBundle { .. } => None,
            Self::SystemClock(error) => Some(error),
            Self::CurrentDirUnresolvable { source, .. } => Some(source),
            Self::Bundle(error) => Some(error),
            Self::BundleWrite(error) => Some(error),
            Self::Index(error) => Some(error),
            Self::IndexMissingOrStale { .. } => None,
        }
    }
}

/// Runs the `okfq` CLI with process arguments and explicit standard output / standard error
/// writers.
///
/// Returns `Ok(ExitCode)` with status `0` (no blocking findings, including `validate` warnings
/// written to `stdout`, `format` write mode when all in-bundle `.md` files format cleanly, every
/// valid `find` or `links` invocation with zero or more concept paths written to `stdout`, every
/// valid `toc` invocation with a nested Markdown bullet list or empty `stdout`, every valid
/// `index` invocation writing a built or already-up-to-date summary to `stdout`, every valid
/// `search` invocation writing ranked `<path>: <snippet>` lines or empty `stdout` plus a one-line
/// summary on `stderr`, every valid `help` / `--help` / `-h` invocation
/// writing help text to `stdout`, and every valid `version` / `--version` / `-V` invocation
/// writing the semantic version line to `stdout`), `1` (blocking findings written to `stdout`:
/// broken links for `deadlinks`, conformance errors alongside any warnings for `validate`,
/// unformatted files in `format --check`, or formatting errors for `format`), or `2` (operational,
/// `find` / `links` / `toc` / `search` query, missing/stale `--no-index` or corrupt/inaccessible
/// index, or CLI usage diagnostic written to `stderr`). Returns `Err(io::Error)` only if writing
/// diagnostics to `stderr` itself fails.
pub fn run<I, WOut, WErr>(
    args: I,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    I: IntoIterator<Item = OsString>,
    WOut: Write,
    WErr: Write,
{
    run_with_deps(
        args,
        env::current_dir,
        current_utc_timestamp,
        IndexDirectory::for_bundle,
        stdout,
        stderr,
    )
}

struct CliDeps<FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle> {
    get_cwd: FCwd,
    get_now: FNow,
    resolve_index_dir: FIndexDir,
    resolve_index_cache: FIndexCache,
    write_bundle: FWriteBundle,
}

fn run_with_deps<I, FCwd, FNow, FIndexDir, WOut, WErr>(
    args: I,
    get_cwd: FCwd,
    get_now: FNow,
    resolve_index_dir: FIndexDir,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
    FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
    FIndexDir: FnOnce(&BundleRoot) -> Result<IndexDirectory, IndexError>,
    WOut: Write,
    WErr: Write,
{
    run_with_all_deps(
        args,
        CliDeps {
            get_cwd,
            get_now,
            resolve_index_dir,
            resolve_index_cache: IndexCache::for_platform,
            write_bundle: write_formatted_bundle,
        },
        stdout,
        stderr,
    )
}

fn run_with_all_deps<I, FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle, WOut, WErr>(
    args: I,
    deps: CliDeps<FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle>,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
    FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
    FIndexDir: FnOnce(&BundleRoot) -> Result<IndexDirectory, IndexError>,
    FIndexCache: FnOnce() -> Result<IndexCache, IndexError>,
    FWriteBundle: FnOnce(&BundleRoot, &FormattedBundle) -> Result<Vec<String>, BundleWriteError>,
    WOut: Write,
    WErr: Write,
{
    let executed = match execute(args, deps) {
        Ok(executed) => executed,
        Err(failure) => {
            match (failure.format, failure.command) {
                (OutputFormat::Json, Some(command)) => {
                    json::write_cli_error(command, &failure.error, stderr)?;
                }
                _ => {
                    writeln!(stderr, "{}", failure.error)?;
                    stderr.flush()?;
                }
            }
            return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
        }
    };
    let ExecutedCommand { outcome, root_note } = executed;

    if let Some(note) = root_note.as_deref().filter(|_| !outcome.quiet()) {
        writeln!(stderr, "{note}")?;
        stderr.flush()?;
    }

    match outcome {
        CommandOutcome::Deadlinks {
            bundle,
            findings,
            concept_count,
            quiet,
            format,
        } => {
            let summary = format!(
                "okfq deadlinks: {concept_count} {}, {} {}",
                noun(concept_count, "concept", "concepts"),
                findings.len(),
                noun(findings.len(), "dead link", "dead links")
            );
            match format {
                OutputFormat::Text => emit_lines_with_summary(
                    &findings,
                    EXIT_FINDINGS,
                    "findings",
                    &summary,
                    quiet,
                    stdout,
                    stderr,
                ),
                OutputFormat::Json => {
                    let exit_code = if findings.is_empty() {
                        EXIT_OK
                    } else {
                        EXIT_FINDINGS
                    };
                    emit_json_with_summary(
                        "deadlinks",
                        json::serialize_deadlinks(&bundle, &findings),
                        exit_code,
                        &summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
            }
        }
        CommandOutcome::Validate {
            bundle,
            findings,
            concept_count,
            strict,
            quiet,
            format,
        } => {
            let error_count = findings.iter().filter(|finding| finding.is_error()).count();
            let warning_count = findings
                .iter()
                .filter(|finding| finding.is_warning())
                .count();
            let has_blocking_findings = error_count > 0 || (strict && warning_count > 0);
            let exit_code = if has_blocking_findings {
                EXIT_FINDINGS
            } else {
                EXIT_OK
            };
            let counts = format!(
                "{concept_count} {}, {error_count} {}, {warning_count} {}",
                noun(concept_count, "concept", "concepts"),
                noun(error_count, "error", "errors"),
                noun(warning_count, "warning", "warnings"),
            );
            let summary = if strict {
                format!("okfq validate: {counts} (--strict: warnings fail)")
            } else {
                format!("okfq validate: {counts}")
            };
            match format {
                OutputFormat::Text => emit_lines_with_summary(
                    &findings, exit_code, "findings", &summary, quiet, stdout, stderr,
                ),
                OutputFormat::Json => emit_json_with_summary(
                    "validate",
                    json::serialize_validate(&bundle, &findings, has_blocking_findings),
                    exit_code,
                    &summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::Format {
            bundle,
            changed,
            unchanged,
            invalid,
            findings,
            summary,
            quiet,
            format,
        } => {
            let summary_line = summary.to_string();
            match format {
                OutputFormat::Text => {
                    if findings.is_empty() {
                        if matches!(summary, FormatSummary::Write { .. }) {
                            let lines: Vec<FormattedPathLine<'_>> =
                                changed.iter().map(|path| FormattedPathLine(path)).collect();
                            emit_lines_with_summary(
                                &lines,
                                EXIT_OK,
                                "formatted files",
                                &summary_line,
                                quiet,
                                stdout,
                                stderr,
                            )
                        } else {
                            emit_summary(stderr, &summary_line, quiet)?;
                            Ok(ExitCode::from(EXIT_OK))
                        }
                    } else {
                        emit_lines_with_summary(
                            &findings,
                            EXIT_FINDINGS,
                            "findings",
                            &summary_line,
                            quiet,
                            stdout,
                            stderr,
                        )
                    }
                }
                OutputFormat::Json => {
                    let exit_code = if findings.is_empty() {
                        EXIT_OK
                    } else {
                        EXIT_FINDINGS
                    };
                    emit_json_with_summary(
                        "format",
                        json::serialize_format(&bundle, &changed, &unchanged, &invalid, &findings),
                        exit_code,
                        &summary_line,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
            }
        }
        CommandOutcome::Find {
            bundle,
            output,
            notes,
            quiet,
            format,
        } => emit_find_results(&bundle, &output, &notes, quiet, format, stdout, stderr),
        CommandOutcome::Links {
            bundle,
            results,
            quiet,
            format,
        } => {
            let summary = format!(
                "okfq links: {} {}",
                results.len(),
                noun(results.len(), "result", "results")
            );
            match format {
                OutputFormat::Text => emit_lines_with_summary(
                    &results,
                    EXIT_OK,
                    "concept paths",
                    &summary,
                    quiet,
                    stdout,
                    stderr,
                ),
                OutputFormat::Json => emit_json_with_summary(
                    "links",
                    json::serialize_links(&bundle, &results),
                    EXIT_OK,
                    &summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::Toc {
            bundle,
            nodes,
            concept_count,
            hidden_count,
            quiet,
            format,
        } => {
            let shown = noun(concept_count, "concept", "concepts");
            let summary = if hidden_count == 0 {
                format!("okfq toc: {concept_count} {shown}")
            } else {
                format!("okfq toc: {concept_count} {shown} shown, {hidden_count} hidden by --depth")
            };
            match format {
                OutputFormat::Text => {
                    let rendered = render_toc(&nodes);
                    emit_text_with_summary(
                        &rendered,
                        "table of contents",
                        &summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
                OutputFormat::Json => emit_json_with_summary(
                    "toc",
                    json::serialize_toc(&bundle, &nodes),
                    EXIT_OK,
                    &summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::Index {
            bundle,
            outcome,
            quiet,
            format,
        } => {
            let stderr_summary = format!(
                "okfq index: {} {} ({})",
                outcome.indexed_count,
                noun(outcome.indexed_count, "concept", "concepts"),
                outcome.state
            );
            match format {
                OutputFormat::Text => {
                    let stdout_summary = outcome.render_summary();
                    emit_text_with_summary(
                        &stdout_summary,
                        "index summary",
                        &stderr_summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
                OutputFormat::Json => emit_json_with_summary(
                    "index",
                    json::serialize_index(
                        &bundle,
                        outcome.indexed_count,
                        &outcome.index_path,
                        outcome.state.was_written(),
                    ),
                    EXIT_OK,
                    &stderr_summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::IndexList {
            entries,
            quiet,
            format,
        } => {
            let stderr_summary = format!(
                "okfq index: {} {}",
                entries.len(),
                noun(entries.len(), "index", "indexes")
            );
            match format {
                OutputFormat::Text => {
                    let lines: Vec<CachedIndexLine<'_>> =
                        entries.iter().map(CachedIndexLine).collect();
                    emit_lines_with_summary(
                        &lines,
                        EXIT_OK,
                        "index list",
                        &stderr_summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
                OutputFormat::Json => emit_json_with_summary(
                    "index",
                    json::serialize_index_list(&entries),
                    EXIT_OK,
                    &stderr_summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::IndexRemove {
            bundle,
            bundle_key,
            index_path,
            removed,
            quiet,
            format,
        } => {
            let removed_count = usize::from(removed);
            let stderr_summary = format!("okfq index: {removed_count} removed");
            match format {
                OutputFormat::Text => {
                    let line = if removed {
                        format!("removed: {} ({bundle_key})\n", bundle.display())
                    } else {
                        String::new()
                    };
                    emit_text_with_summary(
                        &line,
                        "remove report",
                        &stderr_summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
                OutputFormat::Json => emit_json_with_summary(
                    "index",
                    json::serialize_index_remove(&bundle, &bundle_key, &index_path, removed),
                    EXIT_OK,
                    &stderr_summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::IndexPrune {
            report,
            quiet,
            format,
        } => {
            let stderr_summary = format!(
                "okfq index: {} pruned, {} kept",
                report.pruned.len(),
                report.kept.len()
            );
            match format {
                OutputFormat::Text => {
                    let lines: Vec<PrunedIndexLine<'_>> =
                        report.pruned.iter().map(PrunedIndexLine).collect();
                    emit_lines_with_summary(
                        &lines,
                        EXIT_OK,
                        "prune report",
                        &stderr_summary,
                        quiet,
                        stdout,
                        stderr,
                    )
                }
                OutputFormat::Json => emit_json_with_summary(
                    "index",
                    json::serialize_index_prune(&report),
                    EXIT_OK,
                    &stderr_summary,
                    quiet,
                    stdout,
                    stderr,
                ),
            }
        }
        CommandOutcome::Search(outcome) => emit_search_results(&outcome, stdout, stderr),
        CommandOutcome::Help(rendered) => emit_text(rendered, "help text", stdout, stderr),
        CommandOutcome::Version(rendered) => emit_text(rendered, "version output", stdout, stderr),
    }
}

fn execute<I, FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle>(
    args: I,
    deps: CliDeps<FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle>,
) -> Result<ExecutedCommand, CliFailure>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
    FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
    FIndexDir: FnOnce(&BundleRoot) -> Result<IndexDirectory, IndexError>,
    FIndexCache: FnOnce() -> Result<IndexCache, IndexError>,
    FWriteBundle: FnOnce(&BundleRoot, &FormattedBundle) -> Result<Vec<String>, BundleWriteError>,
{
    let command = parse_args_with_context(args).map_err(|parse_err| CliFailure {
        command: parse_err.command,
        format: parse_err.format,
        error: CliError::Usage(parse_err.error),
    })?;
    let command_name = command.name();
    let output_format = command.output_format();
    execute_command(command, deps).map_err(|error| CliFailure {
        command: Some(command_name),
        format: output_format,
        error,
    })
}

fn execute_command<FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle>(
    command: Command,
    deps: CliDeps<FCwd, FNow, FIndexDir, FIndexCache, FWriteBundle>,
) -> Result<ExecutedCommand, CliError>
where
    FCwd: FnOnce() -> io::Result<PathBuf>,
    FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
    FIndexDir: FnOnce(&BundleRoot) -> Result<IndexDirectory, IndexError>,
    FIndexCache: FnOnce() -> Result<IndexCache, IndexError>,
    FWriteBundle: FnOnce(&BundleRoot, &FormattedBundle) -> Result<Vec<String>, BundleWriteError>,
{
    let CliDeps {
        get_cwd,
        get_now,
        resolve_index_dir,
        resolve_index_cache,
        write_bundle,
    } = deps;
    match command {
        Command::Deadlinks {
            bundle,
            quiet,
            format,
        } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let concept_count = ConceptGraph::build(&loaded.snapshot).node_count();
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Deadlinks {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    findings: diagnose_deadlinks(&loaded.snapshot),
                    concept_count,
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Validate {
            bundle,
            strict,
            quiet,
            format,
        } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let concept_count = ConceptGraph::build(&loaded.snapshot).node_count();
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Validate {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    findings: validate_bundle(&loaded.snapshot),
                    concept_count,
                    strict,
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Format {
            bundle,
            check,
            quiet,
            format,
        } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let bundle_canonical = loaded.root.canonical_path().to_path_buf();
            let formatted = format_bundle(&loaded.snapshot);
            if check {
                let mut changed = Vec::new();
                let mut unchanged = Vec::new();
                for file in &formatted.files {
                    if file.changed {
                        changed.push(file.path.clone());
                    } else {
                        unchanged.push(file.path.clone());
                    }
                }
                let invalid: Vec<String> = formatted
                    .errors
                    .iter()
                    .map(|error| error.path.clone())
                    .collect();
                let need_formatting = changed.len();
                let already_formatted = unchanged.len();
                let invalid_count = invalid.len();
                let mut findings = Vec::new();
                for finding in formatted.check_findings() {
                    findings.push(FormatFinding::Unformatted(finding));
                }
                for error in formatted.errors {
                    findings.push(FormatFinding::Error(error));
                }
                findings.sort_by(|left, right| left.path().cmp(right.path()));
                Ok(ExecutedCommand {
                    outcome: CommandOutcome::Format {
                        bundle: bundle_canonical,
                        changed,
                        unchanged,
                        invalid,
                        findings,
                        summary: FormatSummary::Check {
                            formatted: already_formatted,
                            need_formatting,
                            invalid: invalid_count,
                        },
                        quiet,
                        format,
                    },
                    root_note: loaded.root_note,
                })
            } else {
                let written = if formatted.has_errors() {
                    Vec::new()
                } else {
                    write_bundle(&loaded.root, &formatted).map_err(CliError::BundleWrite)?
                };
                let written_set: BTreeSet<&str> = written.iter().map(String::as_str).collect();
                let unchanged: Vec<String> = formatted
                    .files
                    .iter()
                    .filter(|file| !written_set.contains(file.path.as_str()))
                    .map(|file| file.path.clone())
                    .collect();
                let invalid: Vec<String> = formatted
                    .errors
                    .iter()
                    .map(|error| error.path.clone())
                    .collect();
                let formatted_count = written.len();
                let unchanged_count = unchanged.len();
                let invalid_count = invalid.len();
                let findings = formatted
                    .errors
                    .into_iter()
                    .map(FormatFinding::Error)
                    .collect();
                Ok(ExecutedCommand {
                    outcome: CommandOutcome::Format {
                        bundle: bundle_canonical,
                        changed: written,
                        unchanged,
                        invalid,
                        findings,
                        summary: FormatSummary::Write {
                            formatted: formatted_count,
                            unchanged: unchanged_count,
                            invalid: invalid_count,
                        },
                        quiet,
                        format,
                    },
                    root_note: loaded.root_note,
                })
            }
        }
        Command::Find {
            bundle,
            query,
            list_types,
            quiet,
            format,
        } => {
            // Validate filter arguments from the command line before touching the filesystem
            // (`docs/behaviors/find.md`).
            let query = FindQuery::from_raw(query).map_err(CliError::FindQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let now = get_now().map_err(CliError::SystemClock)?;
            let report = evaluate_find(&loaded.snapshot, &query, now);
            let output = if list_types {
                FindOutput::TypeCounts(report.type_counts)
            } else {
                FindOutput::Paths(report.paths)
            };
            let notes = report
                .absent_filter_values
                .into_iter()
                .map(AbsentFilterNote)
                .collect();
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Find {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    output,
                    notes,
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Links {
            bundle,
            query,
            quiet,
            format,
        } => {
            // Validate traversal options from the command line before touching the filesystem
            // (`docs/behaviors/links.md`).
            let query = LinksQuery::from_raw(query).map_err(CliError::LinksQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let query = resolve_links_query(&loaded, query)?;
            let results = evaluate_links(&loaded.snapshot, &query).map_err(CliError::LinksQuery)?;
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Links {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    results,
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Toc {
            bundle,
            query,
            quiet,
            format,
        } => {
            // Validate TOC options from the command line before touching the filesystem
            // (`docs/behaviors/toc.md`).
            let query = TocQuery::from_raw(query).map_err(CliError::TocQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let query = resolve_toc_query(&loaded, query)?;
            let nodes = build_toc(&loaded.snapshot, &query).map_err(CliError::TocQuery)?;
            let shown_count = count_toc_concepts(&nodes);
            let concept_count = if query.depth.is_some() {
                let full_query = TocQuery {
                    subdir: query.subdir,
                    depth: None,
                };
                let full_nodes =
                    build_toc(&loaded.snapshot, &full_query).map_err(CliError::TocQuery)?;
                count_toc_concepts(&full_nodes)
            } else {
                count_toc_concepts(&nodes)
            };
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Toc {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    nodes,
                    concept_count: shown_count,
                    hidden_count: concept_count.saturating_sub(shown_count),
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Index {
            mode: IndexMode::Build { bundle, force },
            quiet,
            format,
        } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let documents = extract_search_documents(&loaded.snapshot);
            let index_dir = resolve_index_dir(&loaded.root).map_err(CliError::Index)?;
            let built_at = get_now().map_err(CliError::SystemClock)?;
            let (metadata, state) = index_dir
                .sync_at(&documents, force, built_at)
                .map_err(CliError::Index)?;
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Index {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    outcome: IndexOutcome {
                        indexed_count: metadata.documents.len(),
                        index_path: index_dir.path().to_path_buf(),
                        state,
                    },
                    quiet,
                    format,
                },
                root_note: loaded.root_note,
            })
        }
        Command::Index {
            mode: IndexMode::List,
            quiet,
            format,
        } => {
            let cache = resolve_index_cache().map_err(CliError::Index)?;
            let entries = cache.list_indexes().map_err(CliError::Index)?;
            Ok(without_root_note(CommandOutcome::IndexList {
                entries,
                quiet,
                format,
            }))
        }
        Command::Index {
            mode: IndexMode::Remove { bundle },
            quiet,
            format,
        } => {
            let root = BundleRoot::new(&bundle).map_err(CliError::Bundle)?;
            let index_dir = resolve_index_dir(&root).map_err(CliError::Index)?;
            let removed = index_dir.remove().map_err(CliError::Index)?;
            Ok(without_root_note(CommandOutcome::IndexRemove {
                bundle: root.canonical_path().to_path_buf(),
                bundle_key: index_dir.bundle_key().to_owned(),
                index_path: index_dir.path().to_path_buf(),
                removed,
                quiet,
                format,
            }))
        }
        Command::Index {
            mode: IndexMode::Prune,
            quiet,
            format,
        } => {
            let cache = resolve_index_cache().map_err(CliError::Index)?;
            let report = cache.prune_indexes().map_err(CliError::Index)?;
            Ok(without_root_note(CommandOutcome::IndexPrune {
                report,
                quiet,
                format,
            }))
        }
        Command::Search {
            bundle,
            query,
            limit,
            no_index,
            explain,
            quiet,
            format,
        } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let current_documents = extract_search_documents(&loaded.snapshot);
            let index_dir = resolve_index_dir(&loaded.root).map_err(CliError::Index)?;
            let (index, index_state) = if no_index {
                let Some(index) = index_dir.open().map_err(CliError::Index)? else {
                    return Err(CliError::IndexMissingOrStale {
                        index_path: index_dir.path().to_path_buf(),
                    });
                };
                if compare_freshness(index.metadata(), &current_documents).is_stale() {
                    return Err(CliError::IndexMissingOrStale {
                        index_path: index_dir.path().to_path_buf(),
                    });
                }
                (index, IndexState::UpToDate)
            } else {
                let built_at = get_now().map_err(CliError::SystemClock)?;
                index_dir
                    .open_or_build_at(&current_documents, built_at)
                    .map_err(CliError::Index)?
            };
            let hits = index.search(&query, limit.get()).map_err(CliError::Index)?;
            let explanation = if explain {
                Some(index.explain_query(&query).map_err(CliError::Index)?)
            } else {
                None
            };
            Ok(ExecutedCommand {
                outcome: CommandOutcome::Search(SearchOutcome {
                    bundle: loaded.root.canonical_path().to_path_buf(),
                    hits,
                    explanation,
                    index_state,
                    bundle_key: index_dir.bundle_key().to_owned(),
                    quiet,
                    format,
                }),
                root_note: loaded.root_note,
            })
        }
        Command::Help { topic } => Ok(without_root_note(CommandOutcome::Help(render_help(topic)))),
        Command::Version => Ok(without_root_note(CommandOutcome::Version(VERSION_OUTPUT))),
    }
}

fn without_root_note(outcome: CommandOutcome) -> ExecutedCommand {
    ExecutedCommand {
        outcome,
        root_note: None,
    }
}

fn count_toc_concepts(nodes: &[TocNode]) -> usize {
    let mut count = 0usize;
    for node in nodes {
        match node {
            TocNode::Concept { .. } => {
                count = count.saturating_add(1);
            }
            TocNode::Directory { children, .. } => {
                count = count.saturating_add(count_toc_concepts(children));
            }
        }
    }
    count
}

fn should_append_concept_hint(error: &LinksQueryError) -> bool {
    matches!(
        error,
        LinksQueryError::UnknownConcept {
            reason: UnknownConceptReason::Missing
                | UnknownConceptReason::ReservedFile
                | UnknownConceptReason::NonConceptMarkdown
                | UnknownConceptReason::NonMarkdownAsset
                | UnknownConceptReason::Directory,
            ..
        }
    )
}

fn host_path_candidate(loaded: &LoadedBundle, raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains("//") {
        return None;
    }
    let raw_path = Path::new(raw);
    if raw_path.is_absolute() || !loaded.used_default_cwd {
        Some(raw_path.to_path_buf())
    } else {
        Some(loaded.root.input_path().join(raw_path))
    }
}

fn is_leading_root_segment_in_snapshot(snapshot: &BundleSnapshot, raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix('/') else {
        return false;
    };
    let Some(first_seg) = rest.split('/').next().filter(|seg| !seg.is_empty()) else {
        return false;
    };
    snapshot.contains_directory(first_seg) || snapshot.contains_file(first_seg)
}

fn resolve_links_query(
    loaded: &LoadedBundle,
    mut query: LinksQuery,
) -> Result<LinksQuery, CliError> {
    match resolve_starting_concept(&loaded.snapshot, &query.concept) {
        Ok(_) => Ok(query),
        Err(LinksQueryError::UnknownConcept { concept, reason })
            if matches!(
                reason,
                UnknownConceptReason::Missing
                    | UnknownConceptReason::OutsideBundleRoot
                    | UnknownConceptReason::DotPath
            ) =>
        {
            let Some(candidate) = host_path_candidate(loaded, &concept) else {
                return if reason == UnknownConceptReason::OutsideBundleRoot {
                    Err(CliError::LinksOutsideBundle {
                        concept,
                        bundle_root: loaded.root.canonical_path().to_path_buf(),
                    })
                } else {
                    Err(CliError::LinksQuery(LinksQueryError::UnknownConcept {
                        concept,
                        reason,
                    }))
                };
            };
            match loaded.root.resolve_host_concept_path(&candidate, &concept) {
                HostPathResolution::InsideBundle(stripped) => {
                    match resolve_starting_concept(&loaded.snapshot, &stripped) {
                        Ok(_) => {
                            query.concept = stripped;
                            Ok(query)
                        }
                        Err(LinksQueryError::UnknownConcept {
                            reason: UnknownConceptReason::OutsideBundleRoot,
                            ..
                        }) => Err(CliError::LinksOutsideBundle {
                            concept,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        }),
                        Err(LinksQueryError::UnknownConcept {
                            reason: stripped_reason,
                            ..
                        }) => Err(CliError::LinksQuery(LinksQueryError::UnknownConcept {
                            concept,
                            reason: stripped_reason,
                        })),
                        Err(other) => Err(CliError::LinksQuery(other)),
                    }
                }
                HostPathResolution::OutsideBundleRoot => {
                    if reason == UnknownConceptReason::DotPath && !Path::new(&concept).is_absolute()
                    {
                        Err(CliError::LinksQuery(LinksQueryError::UnknownConcept {
                            concept,
                            reason,
                        }))
                    } else {
                        Err(CliError::LinksOutsideBundle {
                            concept,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    }
                }
                HostPathResolution::OutsideBundleRootAncestor => {
                    if (reason == UnknownConceptReason::DotPath
                        && !Path::new(&concept).is_absolute())
                        || (reason == UnknownConceptReason::Missing
                            && is_leading_root_segment_in_snapshot(&loaded.snapshot, &concept))
                    {
                        Err(CliError::LinksQuery(LinksQueryError::UnknownConcept {
                            concept,
                            reason,
                        }))
                    } else {
                        Err(CliError::LinksOutsideBundle {
                            concept,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    }
                }
                HostPathResolution::NotMatched => {
                    if reason == UnknownConceptReason::OutsideBundleRoot {
                        Err(CliError::LinksOutsideBundle {
                            concept,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    } else {
                        Err(CliError::LinksQuery(LinksQueryError::UnknownConcept {
                            concept,
                            reason,
                        }))
                    }
                }
            }
        }
        Err(other) => Err(CliError::LinksQuery(other)),
    }
}

fn resolve_toc_query(loaded: &LoadedBundle, mut query: TocQuery) -> Result<TocQuery, CliError> {
    let Some(raw_subdir) = query.subdir.as_deref() else {
        return Ok(query);
    };

    match resolve_toc_subdir(&loaded.snapshot, raw_subdir) {
        Ok(_) => Ok(query),
        Err(TocQueryError::InvalidSubdir { subdir, kind })
            if matches!(
                kind,
                TocSubdirErrorKind::Missing
                    | TocSubdirErrorKind::OutsideBundleRoot
                    | TocSubdirErrorKind::DotPath
            ) =>
        {
            let Some(candidate) = host_path_candidate(loaded, &subdir) else {
                return if kind == TocSubdirErrorKind::OutsideBundleRoot {
                    Err(CliError::TocOutsideBundle {
                        subdir,
                        bundle_root: loaded.root.canonical_path().to_path_buf(),
                    })
                } else {
                    Err(CliError::TocQuery(TocQueryError::InvalidSubdir {
                        subdir,
                        kind,
                    }))
                };
            };
            match loaded.root.resolve_host_path(&candidate) {
                HostPathResolution::InsideBundle(stripped) => {
                    if stripped.is_empty() {
                        query.subdir = None;
                        return Ok(query);
                    }
                    match resolve_toc_subdir(&loaded.snapshot, &stripped) {
                        Ok(_) => {
                            query.subdir = Some(stripped);
                            Ok(query)
                        }
                        Err(TocQueryError::InvalidSubdir {
                            kind: TocSubdirErrorKind::OutsideBundleRoot,
                            ..
                        }) => Err(CliError::TocOutsideBundle {
                            subdir,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        }),
                        Err(TocQueryError::InvalidSubdir {
                            kind: stripped_kind,
                            ..
                        }) => Err(CliError::TocQuery(TocQueryError::InvalidSubdir {
                            subdir,
                            kind: stripped_kind,
                        })),
                        Err(other) => Err(CliError::TocQuery(other)),
                    }
                }
                HostPathResolution::OutsideBundleRoot => {
                    if kind == TocSubdirErrorKind::DotPath && !Path::new(&subdir).is_absolute() {
                        Err(CliError::TocQuery(TocQueryError::InvalidSubdir {
                            subdir,
                            kind,
                        }))
                    } else {
                        Err(CliError::TocOutsideBundle {
                            subdir,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    }
                }
                HostPathResolution::OutsideBundleRootAncestor => {
                    if (kind == TocSubdirErrorKind::DotPath && !Path::new(&subdir).is_absolute())
                        || (kind == TocSubdirErrorKind::Missing
                            && is_leading_root_segment_in_snapshot(&loaded.snapshot, &subdir))
                    {
                        Err(CliError::TocQuery(TocQueryError::InvalidSubdir {
                            subdir,
                            kind,
                        }))
                    } else {
                        Err(CliError::TocOutsideBundle {
                            subdir,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    }
                }
                HostPathResolution::NotMatched => {
                    if kind == TocSubdirErrorKind::OutsideBundleRoot {
                        Err(CliError::TocOutsideBundle {
                            subdir,
                            bundle_root: loaded.root.canonical_path().to_path_buf(),
                        })
                    } else {
                        Err(CliError::TocQuery(TocQueryError::InvalidSubdir {
                            subdir,
                            kind,
                        }))
                    }
                }
            }
        }
        Err(other) => Err(CliError::TocQuery(other)),
    }
}

fn current_utc_timestamp() -> Result<UtcTimestamp, SystemClockError> {
    system_time_to_utc(SystemTime::now())
}

fn system_time_to_utc(time: SystemTime) -> Result<UtcTimestamp, SystemClockError> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            let unix_seconds =
                i64::try_from(duration.as_secs()).map_err(|_| SystemClockError::OutOfRange)?;
            UtcTimestamp::from_unix_secs_nanos(unix_seconds, duration.subsec_nanos())
                .ok_or(SystemClockError::OutOfRange)
        }
        Err(before_epoch) => {
            let delta = before_epoch.duration();
            let secs = delta.as_secs();
            let nanos = delta.subsec_nanos();
            let (unix_i128, subsec_nanos) = if nanos == 0 {
                (-i128::from(secs), 0)
            } else {
                let subsec_nanos = NANOS_PER_SECOND
                    .checked_sub(nanos)
                    .ok_or(SystemClockError::OutOfRange)?;
                (-(i128::from(secs) + 1), subsec_nanos)
            };
            let unix_seconds =
                i64::try_from(unix_i128).map_err(|_| SystemClockError::OutOfRange)?;
            UtcTimestamp::from_unix_secs_nanos(unix_seconds, subsec_nanos)
                .ok_or(SystemClockError::OutOfRange)
        }
    }
}

fn load_command_bundle<FCwd>(
    bundle: Option<PathBuf>,
    get_cwd: FCwd,
) -> Result<LoadedBundle, CliError>
where
    FCwd: FnOnce() -> io::Result<PathBuf>,
{
    let (bundle_path, used_default_cwd) = match bundle {
        Some(path) => (path, false),
        None => {
            let cwd = get_cwd()
                .map_err(|source| CliError::CurrentDirUnresolvable { path: None, source })?;
            (cwd, true)
        }
    };

    let root =
        BundleRoot::new(&bundle_path).map_err(|error| map_bundle_error(error, used_default_cwd))?;
    let snapshot = load_bundle(&root).map_err(|error| map_bundle_error(error, used_default_cwd))?;
    let root_note = root
        .find_ancestor_declaring_okf_version()
        .map(|hint| bundle_root_note(&root, &hint.directory));
    Ok(LoadedBundle {
        root,
        snapshot,
        used_default_cwd,
        root_note,
    })
}

fn bundle_root_note(root: &BundleRoot, ancestor: &Path) -> String {
    format!(
        "note: bundle root '{}' has no index.md; ancestor '{}' has an index.md declaring \
         okf_version; use --bundle '{}' if that is the bundle root",
        root.canonical_path().display(),
        ancestor.display(),
        ancestor.display()
    )
}

fn map_bundle_error(error: OperationalError, used_default_cwd: bool) -> CliError {
    if used_default_cwd {
        match error {
            OperationalError::BundleRootNotFound { path, source }
            | OperationalError::BundleRootUnreadable { path, source } => {
                return CliError::CurrentDirUnresolvable {
                    path: Some(path),
                    source,
                };
            }
            other => return CliError::Bundle(other),
        }
    }
    CliError::Bundle(error)
}

fn emit_summary<WErr: Write>(
    stderr: &mut WErr,
    summary: &str,
    quiet: bool,
) -> Result<(), io::Error> {
    if !quiet {
        writeln!(stderr, "{summary}")?;
        stderr.flush()?;
    }
    Ok(())
}

fn emit_lines_with_summary<T, WOut, WErr>(
    lines: &[T],
    non_empty_exit: u8,
    kind_label: &str,
    summary: &str,
    quiet: bool,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    T: fmt::Display,
    WOut: Write,
    WErr: Write,
{
    let exit_code = if lines.is_empty() {
        EXIT_OK
    } else {
        if let Err(io_err) = write_lines(stdout, lines) {
            writeln!(
                stderr,
                "error: failed to write {kind_label} to standard output: {io_err}"
            )?;
            stderr.flush()?;
            return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
        }
        non_empty_exit
    };

    emit_summary(stderr, summary, quiet)?;
    Ok(ExitCode::from(exit_code))
}

fn write_lines<T: fmt::Display>(stdout: &mut impl Write, lines: &[T]) -> io::Result<()> {
    for line in lines {
        writeln!(stdout, "{line}")?;
    }
    stdout.flush()
}

fn emit_text<WOut, WErr>(
    text: &str,
    kind_label: &str,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    if text.is_empty() {
        return Ok(ExitCode::from(EXIT_OK));
    }

    if let Err(io_err) = write_text(stdout, text) {
        writeln!(
            stderr,
            "error: failed to write {kind_label} to standard output: {io_err}"
        )?;
        stderr.flush()?;
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }

    Ok(ExitCode::from(EXIT_OK))
}

fn emit_text_with_summary<WOut, WErr>(
    text: &str,
    kind_label: &str,
    summary: &str,
    quiet: bool,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    if !text.is_empty()
        && let Err(io_err) = write_text(stdout, text)
    {
        writeln!(
            stderr,
            "error: failed to write {kind_label} to standard output: {io_err}"
        )?;
        stderr.flush()?;
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }

    emit_summary(stderr, summary, quiet)?;
    Ok(ExitCode::from(EXIT_OK))
}

fn write_text(stdout: &mut impl Write, text: &str) -> io::Result<()> {
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

fn emit_json_payload<WOut, WErr>(
    command: &'static str,
    serialized: Result<String, serde_json::Error>,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<bool, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    let json_line = match serialized {
        Ok(text) => text,
        Err(ser_err) => {
            json::write_error_envelope(
                command,
                "json_serialization",
                &format!("failed to serialize JSON output: {ser_err}"),
                None,
                stderr,
            )?;
            return Ok(false);
        }
    };
    if let Err(io_err) = write_json_line(stdout, &json_line) {
        json::write_error_envelope(
            command,
            "stdout_write",
            &format!("failed to write JSON output to standard output: {io_err}"),
            None,
            stderr,
        )?;
        return Ok(false);
    }
    Ok(true)
}

fn write_json_line(stdout: &mut impl Write, json_line: &str) -> io::Result<()> {
    writeln!(stdout, "{json_line}")?;
    stdout.flush()
}

fn emit_json_with_summary<WOut, WErr>(
    command: &'static str,
    serialized: Result<String, serde_json::Error>,
    exit_code: u8,
    summary: &str,
    quiet: bool,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    if !emit_json_payload(command, serialized, stdout, stderr)? {
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }
    emit_summary(stderr, summary, quiet)?;
    Ok(ExitCode::from(exit_code))
}

fn emit_find_results<WOut, WErr>(
    bundle: &Path,
    output: &FindOutput,
    notes: &[AbsentFilterNote],
    quiet: bool,
    format: OutputFormat,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    let summary = match output {
        FindOutput::Paths(paths) => {
            format!(
                "okfq find: {} {}",
                paths.len(),
                noun(paths.len(), "result", "results")
            )
        }
        FindOutput::TypeCounts(counts) => {
            let concepts = counts
                .iter()
                .fold(0usize, |total, entry| total.saturating_add(entry.count));
            format!(
                "okfq find: {} {} ({concepts} {})",
                counts.len(),
                noun(counts.len(), "type", "types"),
                noun(concepts, "concept", "concepts")
            )
        }
    };

    match format {
        OutputFormat::Text => {
            let write_result = match output {
                FindOutput::Paths(paths) if paths.is_empty() => Ok(()),
                FindOutput::Paths(paths) => {
                    write_lines(stdout, paths).map_err(|io_err| ("concept paths", io_err))
                }
                FindOutput::TypeCounts(counts) if counts.is_empty() => Ok(()),
                FindOutput::TypeCounts(counts) => {
                    let lines: Vec<TypeCountLine<'_>> = counts.iter().map(TypeCountLine).collect();
                    write_lines(stdout, &lines).map_err(|io_err| ("concept type counts", io_err))
                }
            };
            if let Err((kind_label, io_err)) = write_result {
                writeln!(
                    stderr,
                    "error: failed to write {kind_label} to standard output: {io_err}"
                )?;
                stderr.flush()?;
                return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
            }
        }
        OutputFormat::Json => {
            let serialized = match output {
                FindOutput::Paths(paths) => json::serialize_find_paths(bundle, paths),
                FindOutput::TypeCounts(counts) => json::serialize_find_types(bundle, counts),
            };
            if !emit_json_payload("find", serialized, stdout, stderr)? {
                return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
            }
        }
    }

    if !quiet {
        for note in notes {
            writeln!(stderr, "{note}")?;
        }
        writeln!(stderr, "{summary}")?;
        stderr.flush()?;
    }

    Ok(ExitCode::from(EXIT_OK))
}

fn emit_search_results<WOut, WErr>(
    outcome: &SearchOutcome,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    WOut: Write,
    WErr: Write,
{
    match outcome.format {
        OutputFormat::Text => {
            if !outcome.hits.is_empty() {
                let lines: Vec<SearchHitLine<'_>> =
                    outcome.hits.iter().map(SearchHitLine).collect();
                if let Err(io_err) = write_lines(stdout, &lines) {
                    writeln!(
                        stderr,
                        "error: failed to write search results to standard output: {io_err}"
                    )?;
                    stderr.flush()?;
                    return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
                }
            }
        }
        OutputFormat::Json => {
            let serialized = json::serialize_search(
                &outcome.bundle,
                &outcome.hits,
                outcome.index_state,
                &outcome.bundle_key,
            );
            if !emit_json_payload("search", serialized, stdout, stderr)? {
                return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
            }
        }
    }

    if !outcome.quiet {
        if let Some(explanation) = &outcome.explanation {
            stderr.write_all(explanation.render_lines().as_bytes())?;
        }
        writeln!(
            stderr,
            "okfq search: {} {} (index: {})",
            outcome.hits.len(),
            noun(outcome.hits.len(), "result", "results"),
            outcome.index_state
        )?;
        stderr.flush()?;
    }

    Ok(ExitCode::from(EXIT_OK))
}

#[cfg(test)]
mod tests {
    mod docs {
        include!("../../tests/common/docs.rs");
    }
    use docs::DOCS;
    use std::error::Error;
    use std::ffi::OsString;
    use std::io;
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::{Duration, UNIX_EPOCH};

    use okfq::bundle::{BundleWriteError, write_formatted_bundle};
    use okfq::{
        BundleRoot, DepthErrorKind, FindQueryError, FormattedBundle, FrontmatterError,
        INDEX_METADATA_FILENAME, IndexCache, IndexDirectory, IndexError, LinksQueryError,
        OperationalError, TocDepthErrorKind, TocQueryError, TocSubdirErrorKind,
        UnknownConceptReason, UtcTimestamp,
    };

    use super::{
        CliDeps, CliError, EXIT_FINDINGS, EXIT_OK, EXIT_OPERATIONAL_ERROR, SystemClockError,
        current_utc_timestamp, run_with_all_deps, run_with_deps, system_time_to_utc,
    };

    fn os_args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    fn run_with_env<I, FCwd, FNow, WOut, WErr>(
        args: I,
        get_cwd: FCwd,
        get_now: FNow,
        stdout: &mut WOut,
        stderr: &mut WErr,
    ) -> Result<ExitCode, io::Error>
    where
        I: IntoIterator<Item = OsString>,
        FCwd: FnOnce() -> io::Result<PathBuf>,
        FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
        WOut: io::Write,
        WErr: io::Write,
    {
        run_with_deps(
            args,
            get_cwd,
            get_now,
            IndexDirectory::for_bundle,
            stdout,
            stderr,
        )
    }

    fn run_with_cwd<I, FCwd, WOut, WErr>(
        args: I,
        get_cwd: FCwd,
        stdout: &mut WOut,
        stderr: &mut WErr,
    ) -> Result<ExitCode, io::Error>
    where
        I: IntoIterator<Item = OsString>,
        FCwd: FnOnce() -> io::Result<PathBuf>,
        WOut: io::Write,
        WErr: io::Write,
    {
        run_with_env(args, get_cwd, current_utc_timestamp, stdout, stderr)
    }

    struct FailingWriter;

    impl io::Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
        }
    }

    #[test]
    fn unresolvable_current_dir_exits_2_and_reports_diagnostic_to_stderr() {
        for args in [
            vec!["okfq", "deadlinks"],
            vec!["okfq", "validate"],
            vec!["okfq", "format"],
            vec!["okfq", "format", "--check"],
            vec!["okfq", "find"],
            vec!["okfq", "find", "--tag", "okfq"],
            vec!["okfq", "links", "use-cases/check-deadlinks"],
            vec!["okfq", "links", "use-cases/check-deadlinks", "--depth", "2"],
            vec!["okfq", "toc"],
            vec!["okfq", "toc", "constraints", "--depth", "0"],
            vec!["okfq", "index"],
            vec!["okfq", "index", "--force"],
            vec!["okfq", "search", "validation"],
            vec!["okfq", "search", "validation", "--limit", "5"],
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();

            let code = run_with_cwd(
                os_args(&args),
                || Err(io::Error::new(io::ErrorKind::NotFound, "cwd removed")),
                &mut stdout,
                &mut stderr,
            )
            .expect("writing to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            assert!(
                err_text.contains("current working directory"),
                "diagnostic should identify unresolvable current working directory: {err_text}"
            );
            assert!(
                err_text.contains("--bundle path"),
                "diagnostic should name --bundle path: {err_text}"
            );
            assert!(err_text.contains("cwd removed"));
        }
    }

    #[test]
    fn invalid_usage_exits_2_with_two_line_diagnostic_on_stderr_and_empty_stdout() {
        for subcommand in [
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
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();

            let code = run_with_cwd(
                os_args(&["okfq", subcommand, "--unknown"]),
                || Ok(PathBuf::from(".")),
                &mut stdout,
                &mut stderr,
            )
            .expect("writing to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            assert!(err_text.ends_with('\n'));
            assert!(!err_text.contains('\r'));
            let lines: Vec<&str> = err_text.lines().collect();
            assert_eq!(
                lines,
                vec![
                    "error: unexpected argument '--unknown'",
                    "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
                ],
                "expected exact two-line usage diagnostic for {subcommand}: {err_text:?}"
            );
            assert!(!err_text.contains("usage: okfq"));
        }
    }

    #[test]
    fn cli_error_variants_expose_underlying_source() {
        let cwd_err = CliError::CurrentDirUnresolvable {
            path: Some(PathBuf::from("/gone")),
            source: io::Error::new(io::ErrorKind::NotFound, "removed"),
        };
        assert!(cwd_err.source().is_some());
        let rendered = cwd_err.to_string();
        assert!(rendered.contains("/gone"));
        assert!(rendered.contains("current working directory"));
        assert!(rendered.contains("--bundle path"));

        let query_err = CliError::FindQuery(FindQueryError::RegexWithoutMatch);
        assert!(query_err.source().is_some());
        assert!(query_err.to_string().contains("--regex"));
        assert!(query_err.to_string().contains("--match"));

        let links_depth_err = CliError::LinksQuery(LinksQueryError::InvalidDepth {
            value: "0".into(),
            kind: DepthErrorKind::Zero,
        });
        assert!(links_depth_err.source().is_some());
        assert!(links_depth_err.to_string().contains("--depth"));
        assert!(links_depth_err.to_string().contains("'0'"));

        let links_fm_err = CliError::LinksQuery(LinksQueryError::UnknownConcept {
            concept: "broken.md".into(),
            reason: UnknownConceptReason::MalformedFrontmatter {
                cause: FrontmatterError::UnclosedDelimiter,
            },
        });
        assert!(links_fm_err.source().is_some());
        assert!(links_fm_err.source().and_then(Error::source).is_some());
        assert!(links_fm_err.to_string().contains("broken.md"));
        assert!(!links_fm_err.to_string().contains("Run 'okfq toc'"));

        let links_reserved_err = CliError::LinksQuery(LinksQueryError::UnknownConcept {
            concept: "index.md".into(),
            reason: UnknownConceptReason::ReservedFile,
        });
        assert!(links_reserved_err.to_string().contains(
            "Run 'okfq toc' to list concepts, or 'okfq find' to search by type or field."
        ));

        let links_outside_err = CliError::LinksOutsideBundle {
            concept: "/tmp/outside.md".into(),
            bundle_root: PathBuf::from("/repo/docs"),
        };
        assert!(links_outside_err.source().is_none());
        assert!(links_outside_err.to_string().contains("/tmp/outside.md"));
        assert!(links_outside_err.to_string().contains("/repo/docs"));
        assert!(
            links_outside_err
                .to_string()
                .contains("outside the bundle root")
        );

        let toc_outside_err = CliError::TocOutsideBundle {
            subdir: "/tmp/outside".into(),
            bundle_root: PathBuf::from("/repo/docs"),
        };
        assert!(toc_outside_err.source().is_none());
        assert!(toc_outside_err.to_string().contains("/tmp/outside"));
        assert!(toc_outside_err.to_string().contains("/repo/docs"));
        assert!(
            toc_outside_err
                .to_string()
                .contains("outside the bundle root")
        );

        let toc_depth_err = CliError::TocQuery(TocQueryError::InvalidDepth {
            value: "-1".into(),
            kind: TocDepthErrorKind::Negative,
        });
        assert!(toc_depth_err.source().is_some());
        assert!(toc_depth_err.to_string().contains("--depth"));
        assert!(toc_depth_err.to_string().contains("'-1'"));

        let toc_subdir_err = CliError::TocQuery(TocQueryError::InvalidSubdir {
            subdir: "missing".into(),
            kind: TocSubdirErrorKind::Missing,
        });
        assert!(toc_subdir_err.source().is_some());
        assert!(toc_subdir_err.to_string().contains("missing"));

        let clock_err = CliError::SystemClock(SystemClockError::OutOfRange);
        assert!(clock_err.source().is_some());
        assert!(clock_err.to_string().contains("current UTC time"));

        let index_err = CliError::Index(IndexError::Io {
            path: PathBuf::from("/tmp/cache/index/0123456789abcdef"),
            operation: "create index directory",
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        });
        assert!(index_err.source().is_some());
        assert!(index_err.source().and_then(Error::source).is_some());
        assert!(
            index_err
                .to_string()
                .contains("/tmp/cache/index/0123456789abcdef")
        );

        let missing_or_stale_err = CliError::IndexMissingOrStale {
            index_path: PathBuf::from("/tmp/cache/index/0123456789abcdef"),
        };
        assert!(missing_or_stale_err.source().is_none());
        assert_eq!(
            missing_or_stale_err.to_string(),
            "error: index is missing or stale; run 'okfq index' or drop --no-index"
        );
    }

    struct TempTestDir(PathBuf);

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.0) {
                eprintln!(
                    "failed to remove temporary test directory {}: {error}",
                    self.0.display()
                );
            }
        }
    }

    #[test]
    fn broken_stdout_while_writing_findings_reports_operational_error_on_stderr() {
        let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
        for (subcommand, expected_summary) in [
            (
                "deadlinks",
                format!("okfq deadlinks: {} concepts, 0 dead links\n", DOCS.concepts),
            ),
            (
                "validate",
                format!(
                    "okfq validate: {} concepts, 0 errors, 0 warnings\n",
                    DOCS.concepts
                ),
            ),
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let ok_code = run_with_cwd(
                vec![
                    OsString::from("okfq"),
                    OsString::from(subcommand),
                    OsString::from("--bundle"),
                    docs_dir.as_os_str().to_os_string(),
                ],
                || Ok(PathBuf::from(".")),
                &mut stdout,
                &mut stderr,
            )
            .expect("writing to Vec must succeed");
            assert_eq!(ok_code, ExitCode::from(EXIT_OK));
            assert!(stdout.is_empty());
            assert_eq!(
                String::from_utf8(stderr).expect("UTF-8 stderr"),
                expected_summary
            );

            // `--quiet` suppresses the summary line.
            let mut quiet_out = Vec::new();
            let mut quiet_err = Vec::new();
            let quiet_code = run_with_cwd(
                vec![
                    OsString::from("okfq"),
                    OsString::from(subcommand),
                    OsString::from("--quiet"),
                    OsString::from("--bundle"),
                    docs_dir.as_os_str().to_os_string(),
                ],
                || Ok(PathBuf::from(".")),
                &mut quiet_out,
                &mut quiet_err,
            )
            .expect("writing to Vec must succeed");
            assert_eq!(quiet_code, ExitCode::from(EXIT_OK));
            assert!(quiet_out.is_empty());
            assert!(quiet_err.is_empty());
        }

        // Verify broken stderr propagates Err without panicking (both on usage error and summary).
        let mut stdout = Vec::new();
        let err_result = run_with_cwd(
            os_args(&["okfq"]),
            || Ok(PathBuf::from(".")),
            &mut stdout,
            &mut FailingWriter,
        );
        assert!(err_result.is_err());

        let mut summary_out = Vec::new();
        let summary_err_result = run_with_cwd(
            vec![
                OsString::from("okfq"),
                OsString::from("validate"),
                OsString::from("--bundle"),
                docs_dir.as_os_str().to_os_string(),
            ],
            || Ok(PathBuf::from(".")),
            &mut summary_out,
            &mut FailingWriter,
        );
        assert!(summary_err_result.is_err());

        // Verify broken stdout while writing findings returns exit 2 and reports to stderr for
        // deadlinks, validate warnings-only, and validate conformance errors.
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-broken-stdout-{}", std::process::id())),
        );
        let deadlinks_dir = temp.0.join("deadlinks");
        let warnings_dir = temp.0.join("warnings");
        let errors_dir = temp.0.join("errors");
        let unformatted_dir = temp.0.join("unformatted");
        std::fs::create_dir_all(&deadlinks_dir).expect("deadlinks dir creatable");
        std::fs::create_dir_all(&warnings_dir).expect("warnings dir creatable");
        std::fs::create_dir_all(&errors_dir).expect("errors dir creatable");
        std::fs::create_dir_all(&unformatted_dir).expect("unformatted dir creatable");
        std::fs::write(
            deadlinks_dir.join("index.md"),
            "See [broken](missing.md).\n",
        )
        .expect("deadlinks fixture writable");
        std::fs::write(warnings_dir.join("README.md"), "# Plain non-concept\n")
            .expect("warnings fixture writable");
        std::fs::write(errors_dir.join("bad.md"), "---\ntype: [unclosed\n---\n")
            .expect("errors fixture writable");
        std::fs::write(unformatted_dir.join("note.md"), "#   Heading\n")
            .expect("unformatted fixture writable");

        let cases: [(&[&str], &PathBuf, u8, &str, &str); 8] = [
            (
                &["deadlinks"],
                &deadlinks_dir,
                EXIT_FINDINGS,
                "index.md:1: markdown link: missing.md\n",
                "okfq deadlinks: 0 concepts, 1 dead link\n",
            ),
            (
                &["validate"],
                &warnings_dir,
                EXIT_OK,
                "README.md:1: warning: non-concept .md file:",
                "okfq validate: 0 concepts, 0 errors, 1 warning\n",
            ),
            (
                &["validate"],
                &errors_dir,
                EXIT_FINDINGS,
                "bad.md:3: error: invalid YAML frontmatter:",
                "okfq validate: 0 concepts, 1 error, 0 warnings\n",
            ),
            (
                &["format", "--check"],
                &unformatted_dir,
                EXIT_FINDINGS,
                "note.md:1: trailing whitespace\n",
                "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
            ),
            (
                &["format"],
                &errors_dir,
                EXIT_FINDINGS,
                "invalid: bad.md:3: invalid YAML 1.2 frontmatter:",
                "okfq format: 0 formatted, 0 unchanged, 1 invalid\n",
            ),
            (
                &["find", "--type", "Actor"],
                &docs_dir,
                EXIT_OK,
                "actors/developer.md\n",
                "okfq find: 1 result\n",
            ),
            (
                &["links", "use-cases/check-deadlinks"],
                &docs_dir,
                EXIT_OK,
                "actors/developer.md\n",
                "okfq links: 4 results\n",
            ),
            (
                &["toc", "--depth", "0"],
                &docs_dir,
                EXIT_OK,
                "- actors/\n",
                &format!(
                    "okfq toc: 0 concepts shown, {} hidden by --depth\n",
                    DOCS.concepts
                ),
            ),
        ];

        for (cmd_args, dir, expected_ok_code, expected_substring, expected_stderr) in cases {
            let mut argv = vec![OsString::from("okfq")];
            argv.extend(cmd_args.iter().map(OsString::from));
            argv.push(OsString::from("--bundle"));
            argv.push(dir.as_os_str().to_os_string());

            let mut err_buf = Vec::new();
            let fail_code = run_with_cwd(
                argv.clone(),
                || Ok(PathBuf::from(".")),
                &mut FailingWriter,
                &mut err_buf,
            )
            .expect("writing error to Vec stderr must succeed");

            let mut ok_out = Vec::new();
            let mut ok_err = Vec::new();
            let ok_code = run_with_cwd(argv, || Ok(PathBuf::from(".")), &mut ok_out, &mut ok_err)
                .expect("writing findings to Vec must succeed");

            assert_eq!(fail_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            let err_text = String::from_utf8(err_buf).expect("UTF-8 stderr");
            assert!(err_text.contains("broken pipe"));
            assert!(
                !err_text.contains(expected_stderr.trim_end()),
                "broken stdout operational error must not emit summary: {err_text:?}"
            );
            assert_eq!(ok_code, ExitCode::from(expected_ok_code));
            let rendered = String::from_utf8(ok_out).expect("UTF-8 stdout");
            assert!(
                rendered.contains(expected_substring),
                "expected stdout {rendered:?} to contain {expected_substring:?}"
            );
            assert_eq!(
                String::from_utf8(ok_err).expect("UTF-8 stderr"),
                expected_stderr
            );
        }
    }

    #[test]
    fn validate_maps_warnings_only_to_0_and_errors_with_warnings_to_1() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-validate-exit-{}", std::process::id())),
        );
        let clean_dir = temp.0.join("clean");
        let warn_dir = temp.0.join("warn-only");
        let mixed_dir = temp.0.join("err-and-warn");
        std::fs::create_dir_all(&clean_dir).expect("clean dir creatable");
        std::fs::create_dir_all(&warn_dir).expect("warn dir creatable");
        std::fs::create_dir_all(&mixed_dir).expect("mixed dir creatable");

        std::fs::write(
            clean_dir.join("ok.md"),
            "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n",
        )
        .expect("clean fixture writable");
        std::fs::write(warn_dir.join("README.md"), "# Non-concept\n")
            .expect("warn fixture writable");
        std::fs::write(mixed_dir.join("README.md"), "# Non-concept\n")
            .expect("mixed warn fixture writable");
        std::fs::write(mixed_dir.join("dup.md"), "---\ntype: A\ntype: B\n---\n")
            .expect("mixed error fixture writable");

        let mut warn_out = Vec::new();
        let mut warn_err = Vec::new();
        let warn_code = run_with_cwd(
            os_args(&["okfq", "validate"]),
            || Ok(warn_dir.clone()),
            &mut warn_out,
            &mut warn_err,
        )
        .expect("writing warnings must succeed");
        assert_eq!(warn_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(warn_err).expect("UTF-8 stderr"),
            "okfq validate: 0 concepts, 0 errors, 1 warning\n"
        );
        let warn_text = String::from_utf8(warn_out).expect("UTF-8 stdout");
        assert!(warn_text.contains("README.md:1: warning: non-concept .md file:"));

        // `--strict` turns warnings-only into exit 1 and annotates the stderr summary.
        let mut strict_warn_out = Vec::new();
        let mut strict_warn_err = Vec::new();
        let strict_warn_code = run_with_cwd(
            os_args(&["okfq", "validate", "--strict"]),
            || Ok(warn_dir.clone()),
            &mut strict_warn_out,
            &mut strict_warn_err,
        )
        .expect("writing strict warnings must succeed");
        assert_eq!(strict_warn_code, ExitCode::from(EXIT_FINDINGS));
        assert_eq!(
            String::from_utf8(strict_warn_err).expect("UTF-8 stderr"),
            "okfq validate: 0 concepts, 0 errors, 1 warning (--strict: warnings fail)\n"
        );
        assert_eq!(
            String::from_utf8(strict_warn_out).expect("UTF-8 stdout"),
            warn_text
        );

        // `--strict --quiet` still exits 1 and preserves stdout findings while silencing stderr.
        let mut sq_out = Vec::new();
        let mut sq_err = Vec::new();
        let sq_code = run_with_cwd(
            os_args(&["okfq", "validate", "--strict", "--quiet"]),
            || Ok(warn_dir),
            &mut sq_out,
            &mut sq_err,
        )
        .expect("writing strict quiet warnings must succeed");
        assert_eq!(sq_code, ExitCode::from(EXIT_FINDINGS));
        assert!(sq_err.is_empty());
        assert_eq!(String::from_utf8(sq_out).expect("UTF-8 stdout"), warn_text);

        // `--strict` on a clean bundle exits 0 and annotates the stderr summary.
        let mut clean_out = Vec::new();
        let mut clean_err = Vec::new();
        let clean_code = run_with_cwd(
            os_args(&["okfq", "validate", "--strict"]),
            || Ok(clean_dir),
            &mut clean_out,
            &mut clean_err,
        )
        .expect("writing clean strict summary must succeed");
        assert_eq!(clean_code, ExitCode::from(EXIT_OK));
        assert!(clean_out.is_empty());
        assert_eq!(
            String::from_utf8(clean_err).expect("UTF-8 stderr"),
            "okfq validate: 1 concept, 0 errors, 0 warnings (--strict: warnings fail)\n"
        );

        let mut mixed_out = Vec::new();
        let mut mixed_err = Vec::new();
        let mixed_code = run_with_cwd(
            os_args(&["okfq", "validate"]),
            || Ok(mixed_dir.clone()),
            &mut mixed_out,
            &mut mixed_err,
        )
        .expect("writing mixed findings must succeed");
        assert_eq!(mixed_code, ExitCode::from(EXIT_FINDINGS));
        assert_eq!(
            String::from_utf8(mixed_err).expect("UTF-8 stderr"),
            "okfq validate: 0 concepts, 1 error, 1 warning\n"
        );
        let mixed_text = String::from_utf8(mixed_out).expect("UTF-8 stdout");
        assert!(mixed_text.contains("README.md:1: warning: non-concept .md file:"));
        assert!(mixed_text.contains("dup.md:3: error: duplicate frontmatter keys:"));
        assert!(mixed_text.contains("line 2"));
    }

    #[test]
    fn validate_maps_schema_errors_coexisting_warnings_and_broken_stdout() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-validate-schema-{}", std::process::id())),
        );
        let warn_only_dir = temp.0.join("schema-warn-only");
        let mixed_dir = temp.0.join("schema-errors-and-warnings");
        std::fs::create_dir_all(warn_only_dir.join(".schema"))
            .expect("warn_only .schema dir creatable");
        std::fs::create_dir_all(mixed_dir.join(".schema")).expect("mixed .schema dir creatable");

        let metric_schema =
            r#"{"x-okf-type":"Metric","type":"object","required":["title","tags"]}"#;
        std::fs::write(warn_only_dir.join(".schema/metric.json"), metric_schema)
            .expect("metric schema writable");
        std::fs::write(
            warn_only_dir.join("metric.md"),
            "---\ntype: Metric\ntitle: Revenue\ntags:\n  - finance\nstatus: archived\n---\n",
        )
        .expect("conforming metric writable");

        std::fs::write(mixed_dir.join(".schema/metric.json"), metric_schema)
            .expect("mixed metric schema writable");
        std::fs::write(mixed_dir.join(".schema/broken.json"), "{not valid json")
            .expect("broken schema writable");
        std::fs::write(mixed_dir.join("README.md"), "# Non-concept\n")
            .expect("readme fixture writable");
        std::fs::write(
            mixed_dir.join("bad-metric.md"),
            "---\ntype: Metric\ntags: finance\nstatus: archived\n---\n",
        )
        .expect("violating metric writable");
        std::fs::write(
            mixed_dir.join("unrep.md"),
            "---\ntype: Metric\ntitle: Ratio\ntags:\n  - kpi\nratio: .nan\n---\n",
        )
        .expect("unrepresentable metric writable");

        // Valid schema + OKF warning only still exits 0 and emits the stderr summary.
        let mut warn_out = Vec::new();
        let mut warn_err = Vec::new();
        let warn_code = run_with_cwd(
            os_args(&["okfq", "validate"]),
            || Ok(warn_only_dir),
            &mut warn_out,
            &mut warn_err,
        )
        .expect("writing warnings must succeed");
        assert_eq!(warn_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(warn_err).expect("UTF-8 stderr"),
            "okfq validate: 1 concept, 0 errors, 1 warning\n"
        );
        let warn_text = String::from_utf8(warn_out).expect("UTF-8 stdout");
        assert!(warn_text.contains("metric.md:6: warning: unknown vocabulary value: status:"));
        assert!(!warn_text.contains(": error:"));

        // Schema definition error + frontmatter violation + unrepresentable YAML + OKF warnings
        // exit 1 with all findings rendered on stdout and exact stderr summary.
        let mut mixed_out = Vec::new();
        let mut mixed_err = Vec::new();
        let mixed_code = run_with_cwd(
            os_args(&["okfq", "validate"]),
            || Ok(mixed_dir.clone()),
            &mut mixed_out,
            &mut mixed_err,
        )
        .expect("writing mixed schema findings must succeed");
        assert_eq!(mixed_code, ExitCode::from(EXIT_FINDINGS));
        assert_eq!(
            String::from_utf8(mixed_err).expect("UTF-8 stderr"),
            "okfq validate: 2 concepts, 3 errors, 2 warnings\n"
        );
        let mixed_text = String::from_utf8(mixed_out).expect("UTF-8 stdout");
        assert!(
            mixed_text.contains(".schema/broken.json:1: error: invalid JSON schema file: json:")
        );
        assert!(mixed_text.contains("README.md:1: warning: non-concept .md file: frontmatter:"));
        assert!(mixed_text.contains("bad-metric.md:4: warning: unknown vocabulary value: status:"));
        assert!(
            mixed_text.contains("bad-metric.md:1: error: frontmatter schema violation: required:")
        );
        assert!(mixed_text.contains(".schema/metric.json"));
        assert!(
            mixed_text
                .contains("unrep.md:6: error: unrepresentable YAML frontmatter value: ratio:")
        );

        // Broken stdout while emitting schema findings reports operational error (exit 2).
        let mut broken_err = Vec::new();
        let broken_code = run_with_cwd(
            os_args(&["okfq", "validate"]),
            || Ok(mixed_dir),
            &mut FailingWriter,
            &mut broken_err,
        )
        .expect("writing broken-stdout diagnostic must succeed");
        assert_eq!(broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&broken_err).contains("broken pipe"));
    }

    #[test]
    fn format_check_separates_invalid_from_unformatted_and_write_mode_is_all_or_nothing() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-format-modes-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");

        let valid_path = bundle_dir.join("z_valid.md");
        let invalid_path = bundle_dir.join("a_invalid.md");
        std::fs::write(&valid_path, "#   Heading\n").expect("valid fixture writable");
        std::fs::write(&invalid_path, "---\ntype: A\ntype: B\n---\n")
            .expect("invalid fixture writable");

        // Check mode reports both in sorted path order, prefixing invalid entries with `invalid: `,
        // without modifying either file.
        let mut check_out = Vec::new();
        let mut check_err = Vec::new();
        let check_code = run_with_cwd(
            os_args(&["okfq", "format", "--check"]),
            || Ok(bundle_dir.clone()),
            &mut check_out,
            &mut check_err,
        )
        .expect("check output writable");
        assert_eq!(check_code, ExitCode::from(EXIT_FINDINGS));
        assert_eq!(
            String::from_utf8(check_err).expect("UTF-8 stderr"),
            "okfq format: 0 already formatted, 1 need formatting, 1 invalid\n"
        );
        let check_text = String::from_utf8(check_out).expect("UTF-8 stdout");
        let check_lines: Vec<&str> = check_text.lines().collect();
        assert_eq!(check_lines.len(), 2);
        assert!(
            check_lines[0]
                .starts_with("invalid: a_invalid.md:3: duplicate key in YAML frontmatter:")
        );
        assert!(check_lines[0].contains("line 2"));
        assert_eq!(check_lines[1], "z_valid.md:1: trailing whitespace");
        assert_eq!(
            std::fs::read_to_string(&valid_path).expect("valid readable"),
            "#   Heading\n"
        );
        assert_eq!(
            std::fs::read_to_string(&invalid_path).expect("invalid readable"),
            "---\ntype: A\ntype: B\n---\n"
        );

        // Write mode is all-or-nothing: when any file is invalid, zero files are modified and
        // only `invalid:` lines are emitted on stdout.
        let mut write_out = Vec::new();
        let mut write_err = Vec::new();
        let write_code = run_with_cwd(
            os_args(&["okfq", "format"]),
            || Ok(bundle_dir.clone()),
            &mut write_out,
            &mut write_err,
        )
        .expect("write output writable");
        assert_eq!(write_code, ExitCode::from(EXIT_FINDINGS));
        assert_eq!(
            String::from_utf8(write_err).expect("UTF-8 stderr"),
            "okfq format: 0 formatted, 1 unchanged, 1 invalid\n"
        );
        let write_text = String::from_utf8(write_out).expect("UTF-8 stdout");
        let write_lines: Vec<&str> = write_text.lines().collect();
        assert_eq!(write_lines.len(), 1);
        assert!(
            write_lines[0]
                .starts_with("invalid: a_invalid.md:3: duplicate key in YAML frontmatter:")
        );
        assert!(write_lines[0].contains("line 2"));
        assert_eq!(
            std::fs::read_to_string(&valid_path).expect("valid readable"),
            "#   Heading\n"
        );
        assert_eq!(
            std::fs::read_to_string(&invalid_path).expect("invalid readable"),
            "---\ntype: A\ntype: B\n---\n"
        );

        // Once the invalid file is removed, write mode formats changed files and prints
        // `formatted: <path>` lines on stdout with exit 0; broken stdout reports exit 2.
        std::fs::remove_file(&invalid_path).expect("invalid removable");
        let mut broken_err = Vec::new();
        let broken_code = run_with_cwd(
            os_args(&["okfq", "format"]),
            || Ok(bundle_dir.clone()),
            &mut FailingWriter,
            &mut broken_err,
        )
        .expect("broken stdout diagnostic writable");
        assert_eq!(broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&broken_err).contains("broken pipe"));
        // File was formatted in the write phase before stdout broke; restore and test clean run.
        std::fs::write(&valid_path, "#   Heading\n").expect("valid fixture re-writable");
        std::fs::write(bundle_dir.join("clean.md"), "# Clean\n").expect("clean fixture writable");

        let mut ok_out = Vec::new();
        let mut ok_err = Vec::new();
        let ok_code = run_with_cwd(
            os_args(&["okfq", "format"]),
            || Ok(bundle_dir.clone()),
            &mut ok_out,
            &mut ok_err,
        )
        .expect("ok output writable");
        assert_eq!(ok_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(ok_out).expect("UTF-8 stdout"),
            "formatted: z_valid.md\n"
        );
        assert_eq!(
            String::from_utf8(ok_err).expect("UTF-8 stderr"),
            "okfq format: 1 formatted, 1 unchanged, 0 invalid\n"
        );
        assert_eq!(
            std::fs::read_to_string(&valid_path).expect("valid readable"),
            "# Heading\n"
        );
    }

    #[test]
    fn format_injected_partial_write_failure_reports_already_written_in_text_and_json_modes() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-format-partial-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(bundle_dir.join("a.md"), "#   A\n").expect("a.md writable");
        std::fs::write(bundle_dir.join("b.md"), "#   B\n").expect("b.md writable");

        let failing_writer = |root: &BundleRoot, _formatted: &FormattedBundle| {
            Err(BundleWriteError {
                error: OperationalError::FileUnwritable {
                    path: root.input_path().join("b.md"),
                    source: io::Error::new(io::ErrorKind::PermissionDenied, "injected EACCES"),
                },
                already_written: vec!["a.md".to_owned()],
            })
        };

        // Text mode (with `--quiet` to verify operational errors are never suppressed).
        let mut text_out = Vec::new();
        let mut text_err = Vec::new();
        let text_code = run_with_all_deps(
            os_args(&["okfq", "format", "--quiet"]),
            CliDeps {
                get_cwd: || Ok(bundle_dir.clone()),
                get_now: || Ok(UtcTimestamp::parse("2026-06-30T00:00:00Z").expect("valid")),
                resolve_index_dir: IndexDirectory::for_bundle,
                resolve_index_cache: IndexCache::for_platform,
                write_bundle: failing_writer,
            },
            &mut text_out,
            &mut text_err,
        )
        .expect("stderr writable");
        assert_eq!(text_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(text_out.is_empty());
        let text_stderr = String::from_utf8(text_err).expect("UTF-8 stderr");
        assert!(text_stderr.contains("error:"));
        assert!(text_stderr.contains("b.md"));
        assert!(text_stderr.contains("(already written: a.md)"));
        assert!(!text_stderr.contains("okfq format:"));

        // JSON mode (with `--quiet`) emits structured JSON error object naming already_written.
        let mut json_out = Vec::new();
        let mut json_err = Vec::new();
        let json_code = run_with_all_deps(
            os_args(&["okfq", "format", "--format", "json", "--quiet"]),
            CliDeps {
                get_cwd: || Ok(bundle_dir.clone()),
                get_now: || Ok(UtcTimestamp::parse("2026-06-30T00:00:00Z").expect("valid")),
                resolve_index_dir: IndexDirectory::for_bundle,
                resolve_index_cache: IndexCache::for_platform,
                write_bundle: failing_writer,
            },
            &mut json_out,
            &mut json_err,
        )
        .expect("stderr writable");
        assert_eq!(json_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(json_out.is_empty());
        let json_stderr = String::from_utf8(json_err).expect("UTF-8 stderr");
        assert!(json_stderr.ends_with('\n') && !json_stderr.contains('\r'));
        assert_eq!(json_stderr.lines().count(), 1);
        let parsed: serde_json::Value =
            serde_json::from_str(&json_stderr).expect("valid JSON error object");
        assert_eq!(parsed["schema"], 1);
        assert_eq!(parsed["command"], "format");
        assert_eq!(parsed["status"], "error");
        assert_eq!(parsed["error"]["kind"], "file_unwritable");
        assert_eq!(
            parsed["error"]["path"],
            bundle_dir.join("b.md").to_string_lossy().as_ref()
        );
        assert_eq!(
            parsed["error"]["already_written"],
            serde_json::json!(["a.md"])
        );
        assert!(
            parsed["error"]["message"]
                .as_str()
                .expect("message string")
                .contains("(already written: a.md)")
        );
    }

    #[test]
    fn system_time_to_utc_handles_epoch_post_epoch_and_pre_epoch_without_panicking() {
        assert_eq!(
            system_time_to_utc(UNIX_EPOCH),
            Ok(UtcTimestamp::parse("1970-01-01T00:00:00Z").expect("valid"))
        );

        let post_epoch = UNIX_EPOCH + Duration::new(1, 500_000_000);
        assert_eq!(
            system_time_to_utc(post_epoch),
            Ok(UtcTimestamp::parse("1970-01-01T00:00:01.5Z").expect("valid"))
        );

        if let Some(one_sec_before) = UNIX_EPOCH.checked_sub(Duration::from_secs(1)) {
            assert_eq!(
                system_time_to_utc(one_sec_before),
                Ok(UtcTimestamp::parse("1969-12-31T23:59:59Z").expect("valid"))
            );
        }

        if let Some(subsec_before) = UNIX_EPOCH.checked_sub(Duration::new(1, 250_000_000)) {
            assert_eq!(
                system_time_to_utc(subsec_before),
                Ok(UtcTimestamp::parse("1969-12-31T23:59:58.75Z").expect("valid"))
            );
        }

        if let Some(one_ns_before) = UNIX_EPOCH.checked_sub(Duration::from_nanos(1)) {
            assert_eq!(
                system_time_to_utc(one_ns_before),
                Ok(UtcTimestamp::parse("1969-12-31T23:59:59.999999999Z").expect("valid"))
            );
        }

        assert!(current_utc_timestamp().is_ok());
    }

    #[test]
    fn find_validates_query_before_touching_filesystem_and_injects_explicit_now_and_handles_clock_error()
     {
        // Invalid query fails from CLI alone without resolving cwd or reading the bundle.
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let query_fail_code = run_with_env(
            os_args(&["okfq", "find", "--trust", "verified"]),
            || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
            || Err(SystemClockError::OutOfRange),
            &mut stdout,
            &mut stderr,
        )
        .expect("stderr writable");
        assert_eq!(query_fail_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(stdout.is_empty());
        let query_err = String::from_utf8(stderr).expect("UTF-8 stderr");
        assert!(query_err.contains("--trust"));
        assert!(query_err.contains("verified"));

        // Clock failure reports operational error on stderr and exits 2 with empty stdout.
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-find-clock-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("boundary.md"),
            "---\ntype: Concept\nstale_after: 2026-06-30\n---\n",
        )
        .expect("boundary fixture writable");

        let mut clock_out = Vec::new();
        let mut clock_err = Vec::new();
        let clock_code = run_with_env(
            os_args(&["okfq", "find", "--stale"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            &mut clock_out,
            &mut clock_err,
        )
        .expect("stderr writable");
        assert_eq!(clock_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(clock_out.is_empty());
        let clock_err_text = String::from_utf8(clock_err).expect("UTF-8 stderr");
        assert!(clock_err_text.contains("current UTC time"));

        // Explicit `now` injected once per invocation governs exact `--stale` boundary.
        let before = UtcTimestamp::parse("2026-06-29T23:59:59Z").expect("valid");
        let at_boundary = UtcTimestamp::parse("2026-06-30T00:00:00Z").expect("valid");

        let mut before_out = Vec::new();
        let mut before_err = Vec::new();
        let before_code = run_with_env(
            os_args(&["okfq", "find", "--stale"]),
            || Ok(bundle_dir.clone()),
            || Ok(before),
            &mut before_out,
            &mut before_err,
        )
        .expect("stdout writable");
        assert_eq!(before_code, ExitCode::from(EXIT_OK));
        assert!(before_out.is_empty());
        assert_eq!(
            String::from_utf8(before_err).expect("UTF-8 stderr"),
            "okfq find: 0 results\n"
        );

        let mut at_out = Vec::new();
        let mut at_err = Vec::new();
        let at_code = run_with_env(
            os_args(&["okfq", "find", "--stale"]),
            || Ok(bundle_dir),
            || Ok(at_boundary),
            &mut at_out,
            &mut at_err,
        )
        .expect("stdout writable");
        assert_eq!(at_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(at_out).expect("UTF-8 stdout"),
            "boundary.md\n"
        );
        assert_eq!(
            String::from_utf8(at_err).expect("UTF-8 stderr"),
            "okfq find: 1 result\n"
        );
    }

    #[test]
    fn links_validates_traversal_options_before_touching_filesystem_and_does_not_read_clock() {
        // Invalid `--depth`, `--direction`, and `--edge` fail from CLI alone without resolving cwd
        // or touching the filesystem or system clock.
        for (argv, expected_flag, expected_val) in [
            (
                vec!["okfq", "links", "a/b", "--depth", "0"],
                "--depth",
                "'0'",
            ),
            (
                vec!["okfq", "links", "a/b", "--direction", "sideways"],
                "--direction",
                "'sideways'",
            ),
            (
                vec!["okfq", "links", "a/b", "--edge", "wikilink"],
                "--edge",
                "'wikilink'",
            ),
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
                || Err(SystemClockError::OutOfRange),
                &mut stdout,
                &mut stderr,
            )
            .expect("stderr writable");
            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            assert!(err_text.contains(expected_flag));
            assert!(err_text.contains(expected_val));
        }

        // Valid `links` never invokes `get_now`, returns empty stdout + exit 0 for isolated
        // concepts, sorted paths + exit 0 for adjacent concepts, and exit 2 + stderr diagnostic
        // for unknown starting concepts.
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-links-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("isolated.md"),
            "---\ntype: Concept\n---\n\n# Isolated\n",
        )
        .expect("isolated fixture writable");
        std::fs::write(
            bundle_dir.join("start.md"),
            "---\ntype: Concept\n---\n\nSee [target](target.md).\n",
        )
        .expect("start fixture writable");
        std::fs::write(
            bundle_dir.join("target.md"),
            "---\ntype: Concept\n---\n\n# Target\n",
        )
        .expect("target fixture writable");

        let mut iso_out = Vec::new();
        let mut iso_err = Vec::new();
        let iso_code = run_with_env(
            os_args(&["okfq", "links", "isolated"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            &mut iso_out,
            &mut iso_err,
        )
        .expect("stdout writable");
        assert_eq!(iso_code, ExitCode::from(EXIT_OK));
        assert!(iso_out.is_empty());
        assert_eq!(
            String::from_utf8(iso_err).expect("UTF-8 stderr"),
            "okfq links: 0 results\n"
        );

        let mut adj_out = Vec::new();
        let mut adj_err = Vec::new();
        let adj_code = run_with_env(
            os_args(&["okfq", "links", "start"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            &mut adj_out,
            &mut adj_err,
        )
        .expect("stdout writable");
        assert_eq!(adj_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(adj_out).expect("UTF-8 stdout"),
            "target.md\n"
        );
        assert_eq!(
            String::from_utf8(adj_err).expect("UTF-8 stderr"),
            "okfq links: 1 result\n"
        );

        let mut miss_out = Vec::new();
        let mut miss_err = Vec::new();
        let miss_code = run_with_env(
            os_args(&["okfq", "links", "no-such-concept"]),
            || Ok(bundle_dir),
            || Err(SystemClockError::OutOfRange),
            &mut miss_out,
            &mut miss_err,
        )
        .expect("stderr writable");
        assert_eq!(miss_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(miss_out.is_empty());
        let miss_err_text = String::from_utf8(miss_err).expect("UTF-8 stderr");
        assert!(miss_err_text.contains("no-such-concept"));
        assert!(miss_err_text.contains(
            "Run 'okfq toc' to list concepts, or 'okfq find' to search by type or field."
        ));
    }

    #[test]
    fn toc_validates_depth_before_touching_filesystem_and_does_not_read_clock() {
        // Invalid `--depth` fails from CLI alone without resolving cwd or reading the clock.
        for (argv, expected_val) in [
            (vec!["okfq", "toc", "--depth", "-1"], "'-1'"),
            (vec!["okfq", "toc", "--depth=abc"], "'abc'"),
            (vec!["okfq", "toc", "missing", "--depth="], "''"),
        ] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
                || Err(SystemClockError::OutOfRange),
                &mut stdout,
                &mut stderr,
            )
            .expect("stderr writable");
            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            assert!(err_text.contains("--depth"));
            assert!(err_text.contains(expected_val));
        }

        // Valid `toc` never invokes `get_now`, returns empty stdout + exit 0 for concept-free
        // directories (without touching stdout), emits deterministic nested Markdown + exit 0 for
        // populated directories (accepting `--depth 0`), and exits 2 + stderr diagnostic for
        // invalid `<subdir>`.
        let temp =
            TempTestDir(std::env::temp_dir().join(format!("okfq-cli-toc-{}", std::process::id())));
        let empty_dir = temp.0.join("empty");
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&empty_dir).expect("empty dir creatable");
        std::fs::create_dir_all(bundle_dir.join("sub")).expect("sub dir creatable");
        std::fs::write(
            bundle_dir.join("root.md"),
            "---\ntype: Concept\ntitle: Root\ndescription: Top entry.\n---\n",
        )
        .expect("root fixture writable");
        std::fs::write(
            bundle_dir.join("sub/child.md"),
            "---\ntype: Concept\ntitle: Child\n---\n",
        )
        .expect("child fixture writable");

        // Empty TOC does not even write to stdout (succeeds with FailingWriter).
        let mut empty_err = Vec::new();
        let empty_code = run_with_env(
            os_args(&["okfq", "toc"]),
            || Ok(empty_dir),
            || Err(SystemClockError::OutOfRange),
            &mut FailingWriter,
            &mut empty_err,
        )
        .expect("stderr writable");
        assert_eq!(empty_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(empty_err).expect("UTF-8 stderr"),
            "okfq toc: 0 concepts\n"
        );

        // `--depth 0` lists direct concepts and unexpanded concept-bearing child directory names
        // while reporting the shown and hidden concept counts on stderr.
        let mut depth0_out = Vec::new();
        let mut depth0_err = Vec::new();
        let depth0_code = run_with_env(
            os_args(&["okfq", "toc", "--depth", "0"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            &mut depth0_out,
            &mut depth0_err,
        )
        .expect("stdout writable");
        assert_eq!(depth0_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(depth0_out).expect("UTF-8 stdout"),
            "- [Root](root.md) - Top entry.\n- sub/\n"
        );
        assert_eq!(
            String::from_utf8(depth0_err).expect("UTF-8 stderr"),
            "okfq toc: 1 concept shown, 1 hidden by --depth\n"
        );

        // Invalid `<subdir>` exits 2 with empty stdout and diagnostic naming `<subdir>`.
        let mut miss_out = Vec::new();
        let mut miss_err = Vec::new();
        let miss_code = run_with_env(
            os_args(&["okfq", "toc", "no-such-dir"]),
            || Ok(bundle_dir),
            || Err(SystemClockError::OutOfRange),
            &mut miss_out,
            &mut miss_err,
        )
        .expect("stderr writable");
        assert_eq!(miss_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(miss_out.is_empty());
        let miss_err_text = String::from_utf8(miss_err).expect("UTF-8 stderr");
        assert!(miss_err_text.contains("no-such-dir"));
    }

    #[test]
    fn help_never_invokes_current_dir_or_clock_and_handles_invalid_forms_and_broken_stdout() {
        use std::sync::atomic::{AtomicBool, Ordering};

        use crate::cli::help::{HelpTopic, render_global_help, render_subcommand_help};

        // 1. Global help forms produce byte-for-byte identical stdout, exit 0, empty stderr,
        //    and never call `get_cwd` or `get_now`.
        let expected_global = render_global_help();
        for argv in [
            vec!["okfq", "help"],
            vec!["okfq", "--help"],
            vec!["okfq", "-h"],
        ] {
            let cwd_called = AtomicBool::new(false);
            let now_called = AtomicBool::new(false);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || {
                    cwd_called.store(true, Ordering::SeqCst);
                    Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                },
                || {
                    now_called.store(true, Ordering::SeqCst);
                    Err(SystemClockError::OutOfRange)
                },
                &mut stdout,
                &mut stderr,
            )
            .expect("writing help to Vec must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OK));
            assert!(
                !cwd_called.load(Ordering::SeqCst),
                "cwd called for {argv:?}"
            );
            assert!(
                !now_called.load(Ordering::SeqCst),
                "now called for {argv:?}"
            );
            assert!(stderr.is_empty());
            assert_eq!(
                String::from_utf8(stdout).expect("UTF-8 stdout"),
                expected_global
            );
        }

        // 2. All 10 subcommand help forms (`help <cmd>`, `<cmd> --help`, `<cmd> -h`) produce
        //    byte-for-byte identical stdout per topic, exit 0, empty stderr, and never call
        //    `get_cwd`, `get_now`, or `resolve_index_dir`.
        for (name, topic) in [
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
            let expected = render_subcommand_help(topic);
            for argv in [
                vec!["okfq", "help", name],
                vec!["okfq", name, "--help"],
                vec!["okfq", name, "-h"],
            ] {
                let cwd_called = AtomicBool::new(false);
                let now_called = AtomicBool::new(false);
                let idx_called = AtomicBool::new(false);
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                let code = run_with_deps(
                    os_args(&argv),
                    || {
                        cwd_called.store(true, Ordering::SeqCst);
                        Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                    },
                    || {
                        now_called.store(true, Ordering::SeqCst);
                        Err(SystemClockError::OutOfRange)
                    },
                    |root| {
                        idx_called.store(true, Ordering::SeqCst);
                        IndexDirectory::for_bundle(root)
                    },
                    &mut stdout,
                    &mut stderr,
                )
                .expect("writing subcommand help to Vec must succeed");

                assert_eq!(code, ExitCode::from(EXIT_OK));
                assert!(
                    !cwd_called.load(Ordering::SeqCst),
                    "cwd called for {argv:?}"
                );
                assert!(
                    !now_called.load(Ordering::SeqCst),
                    "now called for {argv:?}"
                );
                assert!(
                    !idx_called.load(Ordering::SeqCst),
                    "index dir resolver called for {argv:?}"
                );
                assert!(stderr.is_empty());
                assert_eq!(String::from_utf8(stdout).expect("UTF-8 stdout"), expected);
            }
        }

        // 3. Bare `okfq`, unknown topics, and invalid CLI invocations exit 2 with empty stdout,
        //    an exact two-line diagnostic on stderr without a multi-line synopsis, and never call
        //    `get_cwd` or `get_now`.
        for (argv, expected_needle) in [
            (vec!["okfq"], "error: missing subcommand"),
            (vec!["okfq", "help", "unknown"], "'unknown'"),
            (vec!["okfq", "help", "frobnicate"], "'frobnicate'"),
            (vec!["okfq", "help", "VERSION"], "'VERSION'"),
            (vec!["okfq", "unknown", "--help"], "'unknown'"),
            (vec!["okfq", "unknown", "-h"], "'unknown'"),
            (
                vec!["okfq", "validate", "--bundle", "docs", "docs"],
                "'docs'",
            ),
            (vec!["okfq", "validate", "docs", "extra"], "'extra'"),
            (vec!["okfq", "deadlinks", "--unknown"], "'--unknown'"),
            (vec!["okfq", "help", "deadlinks", "extra"], "'extra'"),
            (vec!["okfq", "help", "version", "extra"], "'extra'"),
            (vec!["okfq", "help", "--bundle", "./docs"], "'--bundle'"),
            (vec!["okfq", "--help", "extra"], "'extra'"),
            (vec!["okfq", "deadlinks", "--help", "extra"], "'extra'"),
            (
                vec!["okfq", "deadlinks", "-h", "--bundle", "./docs"],
                "'--bundle'",
            ),
            (vec!["okfq", "help", "--help", "extra"], "'extra'"),
            (vec!["okfq", "version", "--help", "extra"], "'extra'"),
        ] {
            let cwd_called = AtomicBool::new(false);
            let now_called = AtomicBool::new(false);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || {
                    cwd_called.store(true, Ordering::SeqCst);
                    Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                },
                || {
                    now_called.store(true, Ordering::SeqCst);
                    Err(SystemClockError::OutOfRange)
                },
                &mut stdout,
                &mut stderr,
            )
            .expect("writing diagnostic to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(
                !cwd_called.load(Ordering::SeqCst),
                "cwd called for {argv:?}"
            );
            assert!(
                !now_called.load(Ordering::SeqCst),
                "now called for {argv:?}"
            );
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            let lines: Vec<&str> = err_text.lines().collect();
            assert_eq!(
                lines.len(),
                2,
                "stderr for {argv:?} must have exactly two lines: {err_text:?}"
            );
            assert!(
                lines[0].contains(expected_needle),
                "line 1 for {argv:?} must contain {expected_needle:?}: {err_text}"
            );
            if argv.len() == 1 {
                assert_eq!(lines[0], "error: missing subcommand");
            }
            assert_eq!(
                lines[1],
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
                "line 2 for {argv:?} must match guidance line: {err_text}"
            );
            assert!(
                !err_text.contains("usage: okfq"),
                "stderr for {argv:?} must not print multi-line synopsis: {err_text}"
            );
        }

        // 4. Broken stdout while writing global or subcommand help returns exit 2 with a stderr
        //    diagnostic without panicking, and broken stderr propagates `Err` without panicking.
        for argv in [
            vec!["okfq", "help"],
            vec!["okfq", "--help"],
            vec!["okfq", "-h"],
            vec!["okfq", "help", "deadlinks"],
            vec!["okfq", "toc", "--help"],
            vec!["okfq", "help", "-h"],
            vec!["okfq", "help", "version"],
            vec!["okfq", "version", "--help"],
            vec!["okfq", "version", "-h"],
        ] {
            let mut err_buf = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
                || Err(SystemClockError::OutOfRange),
                &mut FailingWriter,
                &mut err_buf,
            )
            .expect("writing broken-stdout diagnostic to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            let err_text = String::from_utf8(err_buf).expect("UTF-8 stderr");
            assert!(err_text.contains("help text"));
            assert!(err_text.contains("broken pipe"));
        }

        let mut ok_stdout = Vec::new();
        let err_write_fail = run_with_env(
            os_args(&["okfq", "help", "unknown"]),
            || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
            || Err(SystemClockError::OutOfRange),
            &mut ok_stdout,
            &mut FailingWriter,
        );
        assert!(err_write_fail.is_err());
        assert!(ok_stdout.is_empty());
    }

    #[test]
    fn every_subcommand_help_example_is_a_valid_invocation_of_the_parser_and_query_validators() {
        use okfq::{FindQuery, LinksQuery, TocQuery};

        use crate::cli::args::{Command, parse_args};
        use crate::cli::help::{HelpTopic, render_subcommand_help};

        let all_topics = [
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

        for topic in all_topics {
            let text = render_subcommand_help(topic);
            let (_, examples_section) = text
                .split_once("\nExamples:\n")
                .expect("every subcommand help must end with an Examples: block");

            let lines: Vec<&str> = examples_section.lines().collect();
            let mut command_count = 0usize;
            for (idx, line) in lines.iter().enumerate() {
                let Some(cmd_line) = line.strip_prefix("  okfq") else {
                    continue;
                };
                command_count += 1;
                let prev = idx
                    .checked_sub(1)
                    .and_then(|i| lines.get(i))
                    .copied()
                    .unwrap_or("");
                assert!(
                    prev.starts_with("  # ") && prev.len() > 4,
                    "example in {topic:?} must have a one-line comment above it: {line:?}"
                );

                let full_cmd = format!("okfq{cmd_line}");
                let argv: Vec<OsString> = full_cmd
                    .split_ascii_whitespace()
                    .map(OsString::from)
                    .collect();
                let parsed = parse_args(argv).unwrap_or_else(|err| {
                    panic!("example {full_cmd:?} in {topic:?} failed to parse: {err}")
                });
                match parsed {
                    Command::Find { query, .. } => {
                        FindQuery::from_raw(query).unwrap_or_else(|err| {
                            panic!("find example {full_cmd:?} failed query validation: {err}")
                        });
                    }
                    Command::Links { query, .. } => {
                        LinksQuery::from_raw(query).unwrap_or_else(|err| {
                            panic!("links example {full_cmd:?} failed query validation: {err}")
                        });
                    }
                    Command::Toc { query, .. } => {
                        TocQuery::from_raw(query).unwrap_or_else(|err| {
                            panic!("toc example {full_cmd:?} failed query validation: {err}")
                        });
                    }
                    Command::Deadlinks { .. }
                    | Command::Validate { .. }
                    | Command::Format { .. }
                    | Command::Index { .. }
                    | Command::Search { .. }
                    | Command::Help { .. }
                    | Command::Version => {}
                }
            }
            assert!(
                command_count >= 2,
                "help for {topic:?} must provide at least 2 concrete examples, found {command_count}"
            );
        }
    }

    #[test]
    fn version_never_invokes_current_dir_or_clock_and_handles_invalid_forms_and_broken_stdout() {
        use std::sync::atomic::{AtomicBool, Ordering};

        use crate::cli::help::{HelpTopic, render_subcommand_help};

        let expected_version =
            format!("{} {}\n", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));

        // 1. All three version invocation forms produce byte-for-byte identical single-line
        //    output matching `Cargo.toml` metadata, exit 0, empty stderr, and never call
        //    `get_cwd` or `get_now`.
        for argv in [
            vec!["okfq", "version"],
            vec!["okfq", "--version"],
            vec!["okfq", "-V"],
        ] {
            let cwd_called = AtomicBool::new(false);
            let now_called = AtomicBool::new(false);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || {
                    cwd_called.store(true, Ordering::SeqCst);
                    Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                },
                || {
                    now_called.store(true, Ordering::SeqCst);
                    Err(SystemClockError::OutOfRange)
                },
                &mut stdout,
                &mut stderr,
            )
            .expect("writing version output to Vec must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OK));
            assert!(
                !cwd_called.load(Ordering::SeqCst),
                "cwd called for {argv:?}"
            );
            assert!(
                !now_called.load(Ordering::SeqCst),
                "now called for {argv:?}"
            );
            assert!(stderr.is_empty());
            assert_eq!(
                String::from_utf8(stdout).expect("UTF-8 stdout"),
                expected_version
            );
        }

        // 2. `okfq version --help`, `okfq version -h`, and `okfq help version` produce
        //    byte-for-byte identical `version` subcommand help, exit 0, empty stderr, and never
        //    call `get_cwd` or `get_now`.
        let expected_help = render_subcommand_help(HelpTopic::Version);
        for argv in [
            vec!["okfq", "version", "--help"],
            vec!["okfq", "version", "-h"],
            vec!["okfq", "help", "version"],
        ] {
            let cwd_called = AtomicBool::new(false);
            let now_called = AtomicBool::new(false);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || {
                    cwd_called.store(true, Ordering::SeqCst);
                    Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                },
                || {
                    now_called.store(true, Ordering::SeqCst);
                    Err(SystemClockError::OutOfRange)
                },
                &mut stdout,
                &mut stderr,
            )
            .expect("writing version help to Vec must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OK));
            assert!(
                !cwd_called.load(Ordering::SeqCst),
                "cwd called for {argv:?}"
            );
            assert!(
                !now_called.load(Ordering::SeqCst),
                "now called for {argv:?}"
            );
            assert!(stderr.is_empty());
            assert_eq!(
                String::from_utf8(stdout).expect("UTF-8 stdout"),
                expected_help
            );
        }

        // 3. Case-mismatched and invalid version invocations exit 2 with empty stdout, stderr
        //    naming the offending argument/flag and guiding to `okfq help`, and never call
        //    `get_cwd` or `get_now`.
        for (argv, expected_needle) in [
            (vec!["okfq", "-v"], "'-v'"),
            (vec!["okfq", "--VERSION"], "'--VERSION'"),
            (vec!["okfq", "VERSION"], "'VERSION'"),
            (vec!["okfq", "version", "extra"], "'extra'"),
            (vec!["okfq", "--version", "extra"], "'extra'"),
            (vec!["okfq", "-V", "extra"], "'extra'"),
            (vec!["okfq", "version", "--bundle", "./docs"], "'--bundle'"),
            (vec!["okfq", "version", "--version"], "'--version'"),
            (vec!["okfq", "version", "-V"], "'-V'"),
            (vec!["okfq", "--version", "--help"], "'--help'"),
            (vec!["okfq", "--version", "-h"], "'-h'"),
            (vec!["okfq", "-V", "--help"], "'--help'"),
            (vec!["okfq", "-V", "-h"], "'-h'"),
            (vec!["okfq", "--version", "-V"], "'-V'"),
            (vec!["okfq", "-V", "--version"], "'--version'"),
            (
                vec!["okfq", "--version", "--bundle", "./docs"],
                "'--bundle'",
            ),
            (vec!["okfq", "version", "--help", "extra"], "'extra'"),
            (vec!["okfq", "version", "-h", "extra"], "'extra'"),
            (
                vec!["okfq", "version", "--help", "--bundle", "./docs"],
                "'--bundle'",
            ),
        ] {
            let cwd_called = AtomicBool::new(false);
            let now_called = AtomicBool::new(false);
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || {
                    cwd_called.store(true, Ordering::SeqCst);
                    Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run"))
                },
                || {
                    now_called.store(true, Ordering::SeqCst);
                    Err(SystemClockError::OutOfRange)
                },
                &mut stdout,
                &mut stderr,
            )
            .expect("writing diagnostic to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(
                !cwd_called.load(Ordering::SeqCst),
                "cwd called for {argv:?}"
            );
            assert!(
                !now_called.load(Ordering::SeqCst),
                "now called for {argv:?}"
            );
            assert!(stdout.is_empty());
            let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
            assert!(
                err_text.contains(expected_needle),
                "stderr for {argv:?} must contain {expected_needle:?}: {err_text}"
            );
            assert!(
                err_text.contains("okfq help"),
                "stderr for {argv:?} must guide to `okfq help`: {err_text}"
            );
        }

        // 4. Broken stdout while writing version output returns exit 2 with a stderr diagnostic
        //    without panicking, and broken stderr propagates `Err` without panicking.
        for argv in [
            vec!["okfq", "version"],
            vec!["okfq", "--version"],
            vec!["okfq", "-V"],
        ] {
            let mut err_buf = Vec::new();
            let code = run_with_env(
                os_args(&argv),
                || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
                || Err(SystemClockError::OutOfRange),
                &mut FailingWriter,
                &mut err_buf,
            )
            .expect("writing broken-stdout diagnostic to Vec stderr must succeed");

            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            let err_text = String::from_utf8(err_buf).expect("UTF-8 stderr");
            assert!(err_text.contains("version output"));
            assert!(err_text.contains("broken pipe"));
        }

        let mut ok_stdout = Vec::new();
        let err_write_fail = run_with_env(
            os_args(&["okfq", "version", "extra"]),
            || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
            || Err(SystemClockError::OutOfRange),
            &mut ok_stdout,
            &mut FailingWriter,
        );
        assert!(err_write_fail.is_err());
        assert!(ok_stdout.is_empty());
    }

    #[test]
    fn index_and_search_lifecycle_freshness_stale_corrupt_inaccessible_and_broken_stdout() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-index-search-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        let cache_dir = temp.0.join("cache");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("search.md"),
            "---\ntype: Concept\ntitle: Fulltext Search\ndescription: BM25 search guide\n---\n\n# Overview\n\nRanked Japanese and English BM25 search.\n",
        )
        .expect("concept fixture writable");

        // 1. `search --no-index` before indexing exits 2 with exact diagnostic and never creates
        //    cache directories or invokes `get_now`.
        let mut absent_out = Vec::new();
        let mut absent_err = Vec::new();
        let absent_code = run_with_deps(
            os_args(&["okfq", "search", "--no-index", "BM25"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut absent_out,
            &mut absent_err,
        )
        .expect("stderr writable");
        assert_eq!(absent_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(absent_out.is_empty());
        assert_eq!(
            String::from_utf8(absent_err).expect("UTF-8 stderr"),
            "error: index is missing or stale; run 'okfq index' or drop --no-index\n"
        );
        assert!(!cache_dir.exists());

        let fixed_now =
            UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 20, 57, 49).expect("valid UTC timestamp");

        // 2. First `okfq index` builds the index and reports singular `1 concept` + path on stdout
        //    and `okfq index: 1 concept (built)` on stderr.
        let mut build_out = Vec::new();
        let mut build_err = Vec::new();
        let build_code = run_with_deps(
            os_args(&["okfq", "index"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut build_out,
            &mut build_err,
        )
        .expect("stdout writable");
        assert_eq!(build_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(build_err).expect("UTF-8 stderr"),
            "okfq index: 1 concept (built)\n"
        );
        let build_text = String::from_utf8(build_out).expect("UTF-8 stdout");
        assert!(build_text.starts_with("indexed 1 concept in "));
        assert!(build_text.ends_with('\n'));

        // 3. Second `okfq index` reports already up to date; `--force` rebuilds; `--quiet` silences stderr.
        let mut noop_out = Vec::new();
        let mut noop_err = Vec::new();
        let noop_code = run_with_deps(
            os_args(&["okfq", "index"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut noop_out,
            &mut noop_err,
        )
        .expect("stdout writable");
        assert_eq!(noop_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(noop_err).expect("UTF-8 stderr"),
            "okfq index: 1 concept (up to date)\n"
        );
        let noop_text = String::from_utf8(noop_out).expect("UTF-8 stdout");
        assert!(noop_text.starts_with("index already up to date (1 concept) in "));

        let mut force_out = Vec::new();
        let mut force_err = Vec::new();
        let force_code = run_with_deps(
            os_args(&["okfq", "index", "--force", "--quiet"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut force_out,
            &mut force_err,
        )
        .expect("stdout writable");
        assert_eq!(force_code, ExitCode::from(EXIT_OK));
        assert!(force_err.is_empty());
        let force_text = String::from_utf8(force_out).expect("UTF-8 stdout");
        assert!(force_text.starts_with("indexed 1 concept in "));

        // 4. Up-to-date `okfq search` (default and `--no-index`) returns `<path>: <snippet>` with
        //    `index: up to date` stderr summary; zero matches returns empty stdout and succeeds
        //    even with `FailingWriter`.
        for (argv, expect_no_clock) in [
            (vec!["okfq", "search", "BM25"], false),
            (vec!["okfq", "search", "--no-index", "BM25"], true),
        ] {
            let mut search_out = Vec::new();
            let mut search_err = Vec::new();
            let search_code = run_with_deps(
                os_args(&argv),
                || Ok(bundle_dir.clone()),
                || {
                    if expect_no_clock {
                        Err(SystemClockError::OutOfRange)
                    } else {
                        Ok(fixed_now)
                    }
                },
                |root| IndexDirectory::new_in(&cache_dir, root),
                &mut search_out,
                &mut search_err,
            )
            .expect("stdout writable");
            assert_eq!(search_code, ExitCode::from(EXIT_OK));
            assert_eq!(
                String::from_utf8(search_err).expect("UTF-8 stderr"),
                "okfq search: 1 result (index: up to date)\n"
            );
            let search_text = String::from_utf8(search_out).expect("UTF-8 stdout");
            assert!(search_text.starts_with("search.md: "));
            assert!(search_text.contains("BM25"));
        }

        let mut zero_err = Vec::new();
        let zero_code = run_with_deps(
            os_args(&["okfq", "search", "nomatchtoken"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut FailingWriter,
            &mut zero_err,
        )
        .expect("stderr writable");
        assert_eq!(zero_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(zero_err).expect("UTF-8 stderr"),
            "okfq search: 0 results (index: up to date)\n"
        );

        // 5. Modifying the concept makes `--no-index` exit 2 with the exact diagnostic, while
        //    default `okfq search` rebuilds automatically (`index: rebuilt`) and finds new content.
        std::fs::write(
            bundle_dir.join("search.md"),
            "---\ntype: Concept\ntitle: Updated Search\n---\n\nFresh content.\n",
        )
        .expect("updated concept writable");

        let mut no_idx_stale_out = Vec::new();
        let mut no_idx_stale_err = Vec::new();
        let no_idx_stale_code = run_with_deps(
            os_args(&["okfq", "search", "--no-index", "--quiet", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut no_idx_stale_out,
            &mut no_idx_stale_err,
        )
        .expect("stderr writable");
        assert_eq!(no_idx_stale_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(no_idx_stale_out.is_empty());
        assert_eq!(
            String::from_utf8(no_idx_stale_err).expect("UTF-8 stderr"),
            "error: index is missing or stale; run 'okfq index' or drop --no-index\n"
        );

        let mut rebuilt_out = Vec::new();
        let mut rebuilt_err = Vec::new();
        let rebuilt_code = run_with_deps(
            os_args(&["okfq", "search", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut rebuilt_out,
            &mut rebuilt_err,
        )
        .expect("stdout writable");
        assert_eq!(rebuilt_code, ExitCode::from(EXIT_OK));
        assert!(
            String::from_utf8(rebuilt_out)
                .expect("UTF-8 stdout")
                .starts_with("search.md: ")
        );
        assert_eq!(
            String::from_utf8(rebuilt_err).expect("UTF-8 stderr"),
            "okfq search: 1 result (index: rebuilt)\n"
        );

        // 5b. Auto-build from a fresh empty cache reports `index: built` (and `--quiet` silences
        //     stderr while keeping hits).
        let fresh_cache = temp.0.join("fresh-cache");
        let mut auto_built_out = Vec::new();
        let mut auto_built_err = Vec::new();
        let auto_built_code = run_with_deps(
            os_args(&["okfq", "search", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&fresh_cache, root),
            &mut auto_built_out,
            &mut auto_built_err,
        )
        .expect("stdout writable");
        assert_eq!(auto_built_code, ExitCode::from(EXIT_OK));
        assert!(
            String::from_utf8(auto_built_out)
                .expect("UTF-8 stdout")
                .starts_with("search.md: ")
        );
        assert_eq!(
            String::from_utf8(auto_built_err).expect("UTF-8 stderr"),
            "okfq search: 1 result (index: built)\n"
        );

        let mut quiet_out = Vec::new();
        let mut quiet_err = Vec::new();
        let quiet_code = run_with_deps(
            os_args(&["okfq", "search", "--quiet", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&fresh_cache, root),
            &mut quiet_out,
            &mut quiet_err,
        )
        .expect("stdout writable");
        assert_eq!(quiet_code, ExitCode::from(EXIT_OK));
        assert!(
            String::from_utf8(quiet_out)
                .expect("UTF-8 stdout")
                .starts_with("search.md: ")
        );
        assert!(quiet_err.is_empty());

        // 6. Broken stdout on `index` summary and non-empty `search` results reports exit 2.
        let mut idx_broken_err = Vec::new();
        let idx_broken_code = run_with_deps(
            os_args(&["okfq", "index"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut FailingWriter,
            &mut idx_broken_err,
        )
        .expect("stderr writable");
        assert_eq!(idx_broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&idx_broken_err).contains("index summary"));

        let mut srch_broken_err = Vec::new();
        let srch_broken_code = run_with_deps(
            os_args(&["okfq", "search", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut FailingWriter,
            &mut srch_broken_err,
        )
        .expect("stderr writable");
        assert_eq!(srch_broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&srch_broken_err).contains("search results"));

        // 7. Corrupt metadata is rejected by `search --no-index` (exit 2), auto-rebuilt by default
        //    `search` (`index: rebuilt`), and rebuilt by `index` (`rebuilt`).
        let root = okfq::BundleRoot::new(&bundle_dir).expect("bundle validates");
        let idx_dir = IndexDirectory::new_in(&cache_dir, &root).expect("index dir resolves");
        std::fs::write(idx_dir.path().join(INDEX_METADATA_FILENAME), b"{corrupt")
            .expect("corrupt metadata writable");

        let mut corrupt_out = Vec::new();
        let mut corrupt_err = Vec::new();
        let corrupt_code = run_with_deps(
            os_args(&["okfq", "search", "--no-index", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Err(SystemClockError::OutOfRange),
            |r| IndexDirectory::new_in(&cache_dir, r),
            &mut corrupt_out,
            &mut corrupt_err,
        )
        .expect("stderr writable");
        assert_eq!(corrupt_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(corrupt_out.is_empty());
        assert!(
            String::from_utf8_lossy(&corrupt_err).contains(&idx_dir.path().display().to_string())
        );

        let mut auto_repair_out = Vec::new();
        let mut auto_repair_err = Vec::new();
        let auto_repair_code = run_with_deps(
            os_args(&["okfq", "search", "Fresh"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |r| IndexDirectory::new_in(&cache_dir, r),
            &mut auto_repair_out,
            &mut auto_repair_err,
        )
        .expect("stdout writable");
        assert_eq!(auto_repair_code, ExitCode::from(EXIT_OK));
        assert!(
            String::from_utf8(auto_repair_out)
                .expect("UTF-8 stdout")
                .starts_with("search.md: ")
        );
        assert_eq!(
            String::from_utf8(auto_repair_err).expect("UTF-8 stderr"),
            "okfq search: 1 result (index: rebuilt)\n"
        );

        std::fs::write(idx_dir.path().join(INDEX_METADATA_FILENAME), b"{corrupt")
            .expect("corrupt metadata re-writable");
        let mut rebuild_out = Vec::new();
        let mut rebuild_err = Vec::new();
        let rebuild_code = run_with_deps(
            os_args(&["okfq", "index"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |r| IndexDirectory::new_in(&cache_dir, r),
            &mut rebuild_out,
            &mut rebuild_err,
        )
        .expect("stdout writable");
        assert_eq!(rebuild_code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(rebuild_err).expect("UTF-8 stderr"),
            "okfq index: 1 concept (rebuilt)\n"
        );
        assert!(
            String::from_utf8(rebuild_out)
                .expect("UTF-8 stdout")
                .starts_with("indexed 1 concept in ")
        );

        // 8. CacheDirUnavailable reports operational error (exit 2) for `index` and `search` (with
        //    and without `--no-index`).
        for argv in [
            vec!["okfq", "index"],
            vec!["okfq", "index", "--force"],
            vec!["okfq", "search", "Fresh"],
            vec!["okfq", "search", "--no-index", "Fresh"],
        ] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run_with_deps(
                os_args(&argv),
                || Ok(bundle_dir.clone()),
                || Err(SystemClockError::OutOfRange),
                |_| {
                    Err(IndexError::CacheDirUnavailable {
                        source: etcetera::HomeDirError,
                    })
                },
                &mut out,
                &mut err,
            )
            .expect("stderr writable");
            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(out.is_empty());
            assert!(String::from_utf8_lossy(&err).contains("cache directory"));
        }
    }

    #[test]
    fn find_list_types_and_absent_filter_notes_route_streams_and_handle_broken_io() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-find-notes-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("b.md"),
            "---\ntype: Behavior\ntags: [okfq]\n---\n",
        )
        .expect("behavior writable");
        std::fs::write(
            bundle_dir.join("u.md"),
            "---\ntype: Use Case\ntags: [other]\n---\n",
        )
        .expect("use case writable");

        // 1. `--list-types` emits sorted `<type>\t<count>` lines on stdout and stderr summary.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_with_cwd(
            os_args(&["okfq", "find", "--list-types"]),
            || Ok(bundle_dir.clone()),
            &mut out,
            &mut err,
        )
        .expect("writable");
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(out).expect("UTF-8 stdout"),
            "Behavior\t1\nUse Case\t1\n"
        );
        assert_eq!(
            String::from_utf8(err).expect("UTF-8 stderr"),
            "okfq find: 2 types (2 concepts)\n"
        );

        // 2. Broken stdout while writing `--list-types` reports exit 2 on stderr.
        let mut broken_err = Vec::new();
        let broken_code = run_with_cwd(
            os_args(&["okfq", "find", "--list-types"]),
            || Ok(bundle_dir.clone()),
            &mut FailingWriter,
            &mut broken_err,
        )
        .expect("stderr writable");
        assert_eq!(broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&broken_err).contains("concept type counts"));

        // 3. Zero-match absent `--type`, `--status`, and `--trust` never touch stdout (even with
        //    `FailingWriter`) and write exact note + summary to stderr with exit 0; `--quiet`
        //    suppresses both the note and the summary.
        for (args, expected_note) in [
            (
                vec!["okfq", "find", "--type", "behavior"],
                "note: no concept has type 'behavior'; see 'okfq find --list-types'.\n",
            ),
            (
                vec!["okfq", "find", "--status", "archived"],
                "note: no concept has status 'archived'; known values are 'draft', 'stable', 'deprecated'.\n",
            ),
            (
                vec!["okfq", "find", "--trust", "human-reviewed"],
                "note: no concept has trust 'human-reviewed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.\n",
            ),
        ] {
            let mut note_err = Vec::new();
            let note_code = run_with_cwd(
                os_args(&args),
                || Ok(bundle_dir.clone()),
                &mut FailingWriter,
                &mut note_err,
            )
            .expect("stderr writable");
            assert_eq!(note_code, ExitCode::from(EXIT_OK));
            assert_eq!(
                String::from_utf8(note_err).expect("UTF-8 stderr"),
                format!("{expected_note}okfq find: 0 results\n")
            );

            let mut quiet_args = args.clone();
            quiet_args.push("--quiet");
            let mut quiet_err = Vec::new();
            let quiet_code = run_with_cwd(
                os_args(&quiet_args),
                || Ok(bundle_dir.clone()),
                &mut FailingWriter,
                &mut quiet_err,
            )
            .expect("stderr writable");
            assert_eq!(quiet_code, ExitCode::from(EXIT_OK));
            assert!(quiet_err.is_empty());
        }

        // 4. Broken stderr while emitting absent-value note propagates `Err` without panicking.
        let mut ok_out = Vec::new();
        let err_fail = run_with_cwd(
            os_args(&["okfq", "find", "--type", "behavior"]),
            || Ok(bundle_dir),
            &mut ok_out,
            &mut FailingWriter,
        );
        assert!(err_fail.is_err());
        assert!(ok_out.is_empty());
    }

    #[test]
    fn json_mode_handles_broken_stdout_unresolvable_cwd_and_search_colon_escaping() {
        let base = std::env::temp_dir().join(format!("okfq-cli-json-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let bundle_dir = base.join("bundle");
        let cache_dir = base.join("cache");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("note.md"),
            "---\ntype: Note\ntitle: Colon Example\n---\n\nCheck key: value and foo:bar here.\n",
        )
        .expect("concept writable");

        // 1. Broken stdout in JSON mode emits structured JSON error on stderr and exits 2.
        let mut broken_err = Vec::new();
        let broken_code = run_with_cwd(
            os_args(&["okfq", "validate", "--format", "json"]),
            || Ok(bundle_dir.clone()),
            &mut FailingWriter,
            &mut broken_err,
        )
        .expect("stderr writable");
        assert_eq!(broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        let broken_text = String::from_utf8(broken_err).expect("UTF-8 stderr");
        assert!(broken_text.ends_with('\n'));
        assert_eq!(broken_text.lines().count(), 1);
        let broken_json: serde_json::Value =
            serde_json::from_str(&broken_text).expect("valid JSON error");
        assert_eq!(broken_json["schema"], 1);
        assert_eq!(broken_json["command"], "validate");
        assert_eq!(broken_json["status"], "error");
        assert_eq!(broken_json["error"]["kind"], "stdout_write");
        assert!(
            broken_json["error"]["message"]
                .as_str()
                .expect("message string")
                .contains("standard output")
        );

        // 2. Unresolvable CWD in JSON mode emits structured JSON error on stderr and empty stdout.
        let mut cwd_out = Vec::new();
        let mut cwd_err = Vec::new();
        let cwd_code = run_with_cwd(
            os_args(&["okfq", "deadlinks", "--format", "json", "--quiet"]),
            || Err(io::Error::new(io::ErrorKind::NotFound, "removed cwd")),
            &mut cwd_out,
            &mut cwd_err,
        )
        .expect("stderr writable");
        assert_eq!(cwd_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(cwd_out.is_empty());
        let cwd_json: serde_json::Value =
            serde_json::from_slice(&cwd_err).expect("valid JSON error");
        assert_eq!(cwd_json["schema"], 1);
        assert_eq!(cwd_json["command"], "deadlinks");
        assert_eq!(cwd_json["status"], "error");
        assert_eq!(cwd_json["error"]["kind"], "current_dir_unresolvable");

        // 3. `search` escapes `:` as `\:` in text mode while keeping raw `:` in JSON mode.
        let fixed_now =
            UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 21, 0, 0).expect("valid UTC timestamp");
        let mut idx_out = Vec::new();
        let mut idx_err = Vec::new();
        let idx_code = run_with_deps(
            os_args(&["okfq", "index", "--format", "json"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut idx_out,
            &mut idx_err,
        )
        .expect("index writable");
        assert_eq!(idx_code, ExitCode::from(EXIT_OK));

        let mut text_out = Vec::new();
        let mut text_err = Vec::new();
        let text_code = run_with_deps(
            os_args(&["okfq", "search", "foo"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut text_out,
            &mut text_err,
        )
        .expect("search writable");
        assert_eq!(text_code, ExitCode::from(EXIT_OK));
        let text_stdout = String::from_utf8(text_out).expect("UTF-8 stdout");
        assert!(
            text_stdout.contains("key\\: value") && text_stdout.contains("[[foo]]\\:bar"),
            "text snippet must mark matched term and escape ':' as '\\:': {text_stdout:?}"
        );

        let mut json_out = Vec::new();
        let mut json_err = Vec::new();
        let json_code = run_with_deps(
            os_args(&["okfq", "search", "--format", "json", "foo"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut json_out,
            &mut json_err,
        )
        .expect("search writable");
        assert_eq!(json_code, ExitCode::from(EXIT_OK));
        let json_val: serde_json::Value =
            serde_json::from_slice(&json_out).expect("valid search JSON");
        let snippet = json_val["results"][0]["snippet"]
            .as_str()
            .expect("snippet string");
        assert!(
            snippet.contains("key: value")
                && snippet.contains("foo:bar")
                && !snippet.contains("\\:")
                && !snippet.contains("[[")
                && !snippet.contains("]]"),
            "JSON snippet must stay raw unmarked and unescaped: {snippet:?}"
        );
        let matches = json_val["results"][0]["matches"]
            .as_array()
            .expect("matches array");
        assert!(
            matches
                .iter()
                .any(|m| m["field"] == "body" && m["term"] == "foo"),
            "JSON matches must include body match for foo: {matches:?}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn index_list_and_prune_ignore_cwd_and_clock_and_render_text_json_and_errors() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-index-list-prune-{}", std::process::id())),
        );
        let cache_dir = temp.0.join("cache");
        let bundle_b = temp.0.join("z-bundle");
        let bundle_a = temp.0.join("a-bundle");
        std::fs::create_dir_all(&bundle_a).expect("bundle_a creatable");
        std::fs::create_dir_all(&bundle_b).expect("bundle_b creatable");
        std::fs::write(
            bundle_a.join("one.md"),
            "---\ntype: Concept\ntitle: One\n---\nBody one.\n",
        )
        .expect("one.md writable");
        std::fs::write(
            bundle_a.join("two.md"),
            "---\ntype: Concept\ntitle: Two\n---\nBody two.\n",
        )
        .expect("two.md writable");
        std::fs::write(
            bundle_b.join("only.md"),
            "---\ntype: Concept\ntitle: Only\n---\nBody only.\n",
        )
        .expect("only.md writable");

        let run_cache_cmd = |argv: &[&str], out: &mut dyn io::Write, err: &mut dyn io::Write| {
            let mut out_wrap = out;
            let mut err_wrap = err;
            run_with_all_deps(
                os_args(argv),
                CliDeps {
                    get_cwd: || Err(io::Error::new(io::ErrorKind::NotFound, "cwd must not run")),
                    get_now: || Err(SystemClockError::OutOfRange),
                    resolve_index_dir: |root: &BundleRoot| IndexDirectory::new_in(&cache_dir, root),
                    resolve_index_cache: || IndexCache::new_in(&cache_dir),
                    write_bundle: write_formatted_bundle,
                },
                &mut out_wrap,
                &mut err_wrap,
            )
            .expect("streams writable")
        };

        // 1. Empty cache: `--list` and `--prune` succeed without touching cwd/clock or creating dirs.
        let mut empty_list_out = Vec::new();
        let mut empty_list_err = Vec::new();
        let code = run_cache_cmd(
            &["okfq", "index", "--list"],
            &mut empty_list_out,
            &mut empty_list_err,
        );
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert!(empty_list_out.is_empty());
        assert_eq!(
            String::from_utf8(empty_list_err).expect("UTF-8"),
            "okfq index: 0 indexes\n"
        );
        assert!(!cache_dir.exists());

        let mut empty_prune_out = Vec::new();
        let mut empty_prune_err = Vec::new();
        let code = run_cache_cmd(
            &["okfq", "index", "--prune", "--format", "json", "--quiet"],
            &mut empty_prune_out,
            &mut empty_prune_err,
        );
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert!(empty_prune_err.is_empty());
        let empty_prune_json: serde_json::Value =
            serde_json::from_slice(&empty_prune_out).expect("valid JSON");
        assert_eq!(empty_prune_json["schema"], 1);
        assert_eq!(empty_prune_json["command"], "index");
        assert_eq!(empty_prune_json["status"], "ok");
        assert_eq!(empty_prune_json["pruned"], serde_json::json!([]));
        assert_eq!(empty_prune_json["kept"], serde_json::json!([]));

        // 2. Index bundle_b first, then bundle_a at deterministic UTC timestamps; verify `--list`
        //    sorts ascending by canonical bundle path (a before z) and renders exact TSV + JSON.
        let ts_b = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 10, 0, 0).expect("ts_b");
        let ts_a = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 11, 22, 33).expect("ts_a");
        for (dir, ts) in [(&bundle_b, ts_b), (&bundle_a, ts_a)] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let dir_str = dir.to_string_lossy().into_owned();
            let code = run_with_deps(
                os_args(&["okfq", "index", &dir_str]),
                || Err(io::Error::new(io::ErrorKind::NotFound, "unused")),
                || Ok(ts),
                |root| IndexDirectory::new_in(&cache_dir, root),
                &mut out,
                &mut err,
            )
            .expect("writable");
            assert_eq!(code, ExitCode::from(EXIT_OK));
        }

        let root_a = BundleRoot::new(&bundle_a).expect("root_a");
        let root_b = BundleRoot::new(&bundle_b).expect("root_b");
        let canon_a = root_a.canonical_path().to_string_lossy().into_owned();
        let canon_b = root_b.canonical_path().to_string_lossy().into_owned();
        let key_a = okfq::derive_bundle_key(&root_a);
        let key_b = okfq::derive_bundle_key(&root_b);

        // Add one corrupt directory under `<cache>/index/corruptkey`.
        let corrupt_dir = cache_dir.join("index").join("corruptkey");
        std::fs::create_dir_all(&corrupt_dir).expect("corrupt dir creatable");
        std::fs::write(corrupt_dir.join(INDEX_METADATA_FILENAME), b"{broken").expect("write");

        let mut list_out = Vec::new();
        let mut list_err = Vec::new();
        let code = run_cache_cmd(&["okfq", "index", "--list"], &mut list_out, &mut list_err);
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(list_err).expect("UTF-8"),
            "okfq index: 3 indexes\n"
        );
        assert_eq!(
            String::from_utf8(list_out).expect("UTF-8"),
            format!(
                "{canon_a}\t{key_a}\t2026-12-13T11:22:33Z\t2 concepts\n{canon_b}\t{key_b}\t2026-12-13T10:00:00Z\t1 concepts\nunknown\tcorruptkey\tunknown\tunknown\n"
            )
        );

        let mut list_json_out = Vec::new();
        let mut list_json_err = Vec::new();
        let code = run_cache_cmd(
            &["okfq", "index", "--list", "--format", "json", "--quiet"],
            &mut list_json_out,
            &mut list_json_err,
        );
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert!(list_json_err.is_empty());
        let list_val: serde_json::Value =
            serde_json::from_slice(&list_json_out).expect("valid list JSON");
        assert_eq!(list_val["indexes"].as_array().expect("array").len(), 3);
        assert_eq!(list_val["indexes"][0]["bundle"], canon_a);
        assert_eq!(list_val["indexes"][0]["bundle_key"], key_a);
        assert_eq!(list_val["indexes"][0]["built_at"], "2026-12-13T11:22:33Z");
        assert_eq!(list_val["indexes"][0]["concepts"], 2);
        assert_eq!(list_val["indexes"][2]["bundle"], serde_json::Value::Null);
        assert_eq!(list_val["indexes"][2]["bundle_key"], "corruptkey");
        assert_eq!(list_val["indexes"][2]["built_at"], serde_json::Value::Null);
        assert_eq!(list_val["indexes"][2]["concepts"], serde_json::Value::Null);

        // 3. Broken stdout on `--list` exits 2 with diagnostic.
        let mut broken_list_err = Vec::new();
        let code = run_cache_cmd(
            &["okfq", "index", "--list"],
            &mut FailingWriter,
            &mut broken_list_err,
        );
        assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&broken_list_err).contains("index list"));

        // 4. Delete `bundle_b`, run `--prune`, verify `bundle_b` and `corruptkey` are pruned while
        //    `bundle_a` is kept.
        std::fs::remove_dir_all(&bundle_b).expect("remove bundle_b");
        let mut prune_out = Vec::new();
        let mut prune_err = Vec::new();
        let code = run_cache_cmd(
            &["okfq", "index", "--prune"],
            &mut prune_out,
            &mut prune_err,
        );
        assert_eq!(code, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(prune_out).expect("UTF-8"),
            format!("pruned: {canon_b} ({key_b})\npruned: unknown (corruptkey)\n")
        );
        assert_eq!(
            String::from_utf8(prune_err).expect("UTF-8"),
            "okfq index: 2 pruned, 1 kept\n"
        );
        assert!(!corrupt_dir.exists());
        assert!(cache_dir.join("index").join(&key_a).is_dir());

        // 5. `CacheDirUnavailable` on `--list` and `--prune` exits 2 (both text and JSON).
        for (argv, expect_json) in [
            (vec!["okfq", "index", "--list"], false),
            (vec!["okfq", "index", "--prune"], false),
            (vec!["okfq", "index", "--list", "--format", "json"], true),
            (vec!["okfq", "index", "--prune", "--format", "json"], true),
        ] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let code = run_with_all_deps(
                os_args(&argv),
                CliDeps {
                    get_cwd: || Err(io::Error::new(io::ErrorKind::NotFound, "cwd unused")),
                    get_now: || Err(SystemClockError::OutOfRange),
                    resolve_index_dir: IndexDirectory::for_bundle,
                    resolve_index_cache: || {
                        Err(IndexError::CacheDirUnavailable {
                            source: etcetera::HomeDirError,
                        })
                    },
                    write_bundle: write_formatted_bundle,
                },
                &mut out,
                &mut err,
            )
            .expect("stderr writable");
            assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
            assert!(out.is_empty());
            if expect_json {
                let val: serde_json::Value =
                    serde_json::from_slice(&err).expect("valid JSON error");
                assert_eq!(val["error"]["kind"], "cache_dir_unavailable");
            } else {
                assert!(String::from_utf8_lossy(&err).contains("cache directory"));
            }
        }
    }

    #[test]
    fn search_explain_writes_before_summary_respects_quiet_and_handles_broken_stdout() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-search-explain-{}", std::process::id())),
        );
        let bundle_dir = temp.0.join("bundle");
        let cache_dir = temp.0.join("cache");
        std::fs::create_dir_all(&bundle_dir).expect("bundle dir creatable");
        std::fs::write(
            bundle_dir.join("doc.md"),
            "---\ntype: Concept\ntitle: Fulltext Search\n---\n\nEach table aligns cells.\n",
        )
        .expect("doc writable");
        let fixed_now =
            UtcTimestamp::from_utc_ymd_hms(2026, 12, 14, 12, 0, 0).expect("valid UTC timestamp");

        // 1. `--explain` on first search writes 4 explanation lines before `index: built` summary.
        let mut out1 = Vec::new();
        let mut err1 = Vec::new();
        let code1 = run_with_deps(
            os_args(&["okfq", "search", "--explain", "tables"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut out1,
            &mut err1,
        )
        .expect("writable");
        assert_eq!(code1, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(out1).expect("UTF-8 stdout"),
            "doc.md: Each [[table]] aligns cells.\n"
        );
        assert_eq!(
            String::from_utf8(err1).expect("UTF-8 stderr"),
            "tokens(ja): tables\ntokens(en): tabl\nhits(ja): tables=0\nhits(en): tabl=1\nokfq search: 1 result (index: built)\n"
        );

        // 2. `--explain --quiet` suppresses both explanation and summary while keeping stdout.
        let mut out2 = Vec::new();
        let mut err2 = Vec::new();
        let code2 = run_with_deps(
            os_args(&["okfq", "search", "--explain", "--quiet", "tables"]),
            || Ok(bundle_dir.clone()),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut out2,
            &mut err2,
        )
        .expect("writable");
        assert_eq!(code2, ExitCode::from(EXIT_OK));
        assert_eq!(
            String::from_utf8(out2).expect("UTF-8 stdout"),
            "doc.md: Each [[table]] aligns cells.\n"
        );
        assert!(err2.is_empty());

        // 3. Broken stdout with `--explain` exits 2 and emits operational error without explanation.
        let mut broken_err = Vec::new();
        let broken_code = run_with_deps(
            os_args(&["okfq", "search", "--explain", "tables"]),
            || Ok(bundle_dir),
            || Ok(fixed_now),
            |root| IndexDirectory::new_in(&cache_dir, root),
            &mut FailingWriter,
            &mut broken_err,
        )
        .expect("stderr writable");
        assert_eq!(broken_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        let broken_text = String::from_utf8(broken_err).expect("UTF-8 stderr");
        assert!(broken_text.contains("error: failed to write search results"));
        assert!(!broken_text.contains("tokens(ja):"));
    }
}
