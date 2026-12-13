//! Thin CLI adapter wiring `okfq deadlinks [--bundle <path>]`, `okfq validate [--bundle <path>]`,
//! `okfq format [--bundle <path>] [--check]`,
//! `okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]`,
//! `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`,
//! `okfq toc [--bundle <path>] [<subdir>] [--depth <n>]`,
//! `okfq help [<subcommand>]` / `--help` / `-h`,
//! and `okfq version` / `--version` / `-V`
//! to `okfq::bundle` and `okfq::core`.
//!
//! This adapter handles command-line argument parsing, static global and subcommand help rendering
//! and compile-time semantic version rendering (without accessing the filesystem or resolving the
//! current working directory), resolving omitted `--bundle` to the current working directory (`.`),
//! reading the current UTC timestamp once per `find` invocation via `std::time::SystemTime::now()`,
//! delegating read-only bundle loading, pure core checking / formatting / filtering / graph
//! traversal / TOC rendering, and scoped bundle-confined writing (solely in `format` write mode)
//! to the library, formatting output to standard output and operational errors to standard error,
//! and mapping outcomes to exit statuses `0`, `1`, and `2` without panicking.

mod args;
mod help;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use okfq::bundle::write_formatted_bundle;
use okfq::{
    BundleRoot, BundleSnapshot, DeadLinkFinding, FindQuery, FindQueryError, FormatError,
    LinksQuery, LinksQueryError, OperationalError, TocQuery, TocQueryError, UtcTimestamp,
    ValidationFinding, check_deadlinks, find_concepts, format_bundle, load_bundle,
    render_bundle_toc, traverse_links, validate_bundle,
};

use crate::cli::args::{Command, USAGE, UsageError, parse_args};
use crate::cli::help::render_help;

const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// Compile-time single source of truth for `okfq version`, `okfq --version`, and `okfq -V`
/// output, derived directly from `Cargo.toml` package metadata.
const VERSION_OUTPUT: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");

/// Exit status when the command succeeds with no blocking findings (or warnings only for
/// `validate`).
pub const EXIT_OK: u8 = 0;

/// Exit status when the command reports blocking bundle findings (broken in-bundle links for
/// `deadlinks`, conformance errors for `validate`, unformatted files in `format --check`, or
/// formatting errors for `format`).
pub const EXIT_FINDINGS: u8 = 1;

/// Exit status when an operational error or invalid CLI invocation occurs.
pub const EXIT_OPERATIONAL_ERROR: u8 = 2;

/// Typed formatting finding emitted to standard output by `okfq format` (`REQ-FMT-06`).
enum FormatFinding {
    /// An in-bundle `.md` file that differs from its formatted output (reported in `--check` mode).
    Unformatted { path: String },
    /// An in-bundle `.md` file with invalid/duplicate-key YAML or illegal reserved-file
    /// frontmatter.
    Error(FormatError),
}

impl FormatFinding {
    fn path(&self) -> &str {
        match self {
            Self::Unformatted { path } => path,
            Self::Error(error) => &error.path,
        }
    }
}

impl fmt::Display for FormatFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unformatted { path } => write!(f, "{path}: unformatted"),
            Self::Error(error) => write!(f, "{error}"),
        }
    }
}

/// Typed result of executing a parsed CLI subcommand.
enum CommandOutcome {
    Deadlinks(Vec<DeadLinkFinding>),
    Validate(Vec<ValidationFinding>),
    Format(Vec<FormatFinding>),
    Find(Vec<String>),
    Links(Vec<String>),
    Toc(String),
    Help(&'static str),
    Version(&'static str),
}

/// Validated bundle root and in-memory snapshot loaded for one CLI invocation.
struct LoadedBundle {
    root: BundleRoot,
    snapshot: BundleSnapshot,
    used_default_cwd: bool,
}

/// Operational failure while converting the host system clock into a [`UtcTimestamp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemClockError {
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
enum CliError {
    /// Invalid CLI invocation.
    Usage(UsageError),
    /// Invalid `find` filter query arguments (`docs/behaviors/find.md`, `REQ-FIND-06`).
    FindQuery(FindQueryError),
    /// Invalid `links` traversal options or starting `<concept>` (`docs/behaviors/links.md`,
    /// `REQ-LNK-02`, `REQ-LNK-05`, `REQ-LNK-07`).
    LinksQuery(LinksQueryError),
    /// Invalid `toc` depth option or `<subdir>` target (`docs/behaviors/toc.md`,
    /// `REQ-TOC-02`, `REQ-TOC-03`, `REQ-TOC-07`).
    TocQuery(TocQueryError),
    /// The host system clock could not be converted into a UTC timestamp.
    SystemClock(SystemClockError),
    /// The current working directory could not be resolved or read when `--bundle` was omitted.
    CurrentDirUnresolvable {
        path: Option<PathBuf>,
        source: io::Error,
    },
    /// Operational failure reported by the bundle filesystem adapter.
    Bundle(OperationalError),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => write!(f, "error: {error}\n{USAGE}"),
            Self::FindQuery(error) => write!(f, "error: {error}"),
            Self::LinksQuery(error) => write!(f, "error: {error}"),
            Self::TocQuery(error) => write!(f, "error: {error}"),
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
        }
    }
}

impl Error for CliError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Usage(error) => Some(error),
            Self::FindQuery(error) => Some(error),
            Self::LinksQuery(error) => Some(error),
            Self::TocQuery(error) => Some(error),
            Self::SystemClock(error) => Some(error),
            Self::CurrentDirUnresolvable { source, .. } => Some(source),
            Self::Bundle(error) => Some(error),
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
/// `help` / `--help` / `-h` invocation writing help text to `stdout`, and every valid
/// `version` / `--version` / `-V` invocation writing the semantic version line to `stdout`),
/// `1` (blocking findings written to `stdout`: broken links for `deadlinks`, conformance errors
/// alongside any warnings for `validate`, unformatted files in `format --check`, or formatting
/// errors for `format`), or `2` (operational, `find` / `links` / `toc` query, or CLI usage
/// diagnostic written to `stderr`). Returns `Err(io::Error)` only if writing diagnostics to
/// `stderr` itself fails.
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
    run_with_env(
        args,
        env::current_dir,
        current_utc_timestamp,
        stdout,
        stderr,
    )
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
    WOut: Write,
    WErr: Write,
{
    let outcome = match execute(args, get_cwd, get_now) {
        Ok(outcome) => outcome,
        Err(error) => {
            writeln!(stderr, "{error}")?;
            stderr.flush()?;
            return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
        }
    };

    match outcome {
        CommandOutcome::Deadlinks(findings) => {
            emit_lines(&findings, EXIT_FINDINGS, "findings", stdout, stderr)
        }
        CommandOutcome::Validate(findings) => {
            let exit_code = if findings.iter().any(ValidationFinding::is_error) {
                EXIT_FINDINGS
            } else {
                EXIT_OK
            };
            emit_lines(&findings, exit_code, "findings", stdout, stderr)
        }
        CommandOutcome::Format(findings) => {
            emit_lines(&findings, EXIT_FINDINGS, "findings", stdout, stderr)
        }
        CommandOutcome::Find(paths) | CommandOutcome::Links(paths) => {
            emit_lines(&paths, EXIT_OK, "concept paths", stdout, stderr)
        }
        CommandOutcome::Toc(rendered) => emit_text(&rendered, "table of contents", stdout, stderr),
        CommandOutcome::Help(rendered) => emit_text(rendered, "help text", stdout, stderr),
        CommandOutcome::Version(rendered) => emit_text(rendered, "version output", stdout, stderr),
    }
}

fn execute<I, FCwd, FNow>(args: I, get_cwd: FCwd, get_now: FNow) -> Result<CommandOutcome, CliError>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
    FNow: FnOnce() -> Result<UtcTimestamp, SystemClockError>,
{
    let command = parse_args(args).map_err(CliError::Usage)?;

    match command {
        Command::Deadlinks { bundle } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            Ok(CommandOutcome::Deadlinks(check_deadlinks(&loaded.snapshot)))
        }
        Command::Validate { bundle } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            Ok(CommandOutcome::Validate(validate_bundle(&loaded.snapshot)))
        }
        Command::Format { bundle, check } => {
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let formatted = format_bundle(&loaded.snapshot);
            if check {
                let mut findings = Vec::new();
                for file in formatted.changed_files() {
                    findings.push(FormatFinding::Unformatted {
                        path: file.path.clone(),
                    });
                }
                for error in formatted.errors {
                    findings.push(FormatFinding::Error(error));
                }
                findings.sort_by(|left, right| left.path().cmp(right.path()));
                Ok(CommandOutcome::Format(findings))
            } else {
                let _written = write_formatted_bundle(&loaded.root, &formatted)
                    .map_err(|error| map_bundle_error(error, loaded.used_default_cwd))?;
                let findings = formatted
                    .errors
                    .into_iter()
                    .map(FormatFinding::Error)
                    .collect();
                Ok(CommandOutcome::Format(findings))
            }
        }
        Command::Find { bundle, query } => {
            // Validate filter arguments from the command line before touching the filesystem
            // (`docs/behaviors/find.md`).
            let query = FindQuery::from_raw(query).map_err(CliError::FindQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let now = get_now().map_err(CliError::SystemClock)?;
            Ok(CommandOutcome::Find(find_concepts(
                &loaded.snapshot,
                &query,
                now,
            )))
        }
        Command::Links { bundle, query } => {
            // Validate traversal options from the command line before touching the filesystem
            // (`docs/behaviors/links.md`).
            let query = LinksQuery::from_raw(query).map_err(CliError::LinksQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let paths = traverse_links(&loaded.snapshot, &query).map_err(CliError::LinksQuery)?;
            Ok(CommandOutcome::Links(paths))
        }
        Command::Toc { bundle, query } => {
            // Validate TOC options from the command line before touching the filesystem
            // (`docs/behaviors/toc.md`).
            let query = TocQuery::from_raw(query).map_err(CliError::TocQuery)?;
            let loaded = load_command_bundle(bundle, get_cwd)?;
            let rendered =
                render_bundle_toc(&loaded.snapshot, &query).map_err(CliError::TocQuery)?;
            Ok(CommandOutcome::Toc(rendered))
        }
        Command::Help { topic } => Ok(CommandOutcome::Help(render_help(topic))),
        Command::Version => Ok(CommandOutcome::Version(VERSION_OUTPUT)),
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
    Ok(LoadedBundle {
        root,
        snapshot,
        used_default_cwd,
    })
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

fn emit_lines<T, WOut, WErr>(
    lines: &[T],
    non_empty_exit: u8,
    kind_label: &str,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    T: fmt::Display,
    WOut: Write,
    WErr: Write,
{
    if lines.is_empty() {
        return Ok(ExitCode::from(EXIT_OK));
    }

    if let Err(io_err) = write_lines(stdout, lines) {
        writeln!(
            stderr,
            "error: failed to write {kind_label} to standard output: {io_err}"
        )?;
        stderr.flush()?;
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }

    Ok(ExitCode::from(non_empty_exit))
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

fn write_text(stdout: &mut impl Write, text: &str) -> io::Result<()> {
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::ffi::OsString;
    use std::io;
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::{Duration, UNIX_EPOCH};

    use okfq::{
        DepthErrorKind, FindQueryError, FrontmatterError, LinksQueryError, TocDepthErrorKind,
        TocQueryError, TocSubdirErrorKind, UnknownConceptReason, UtcTimestamp,
    };

    use super::{
        CliError, EXIT_FINDINGS, EXIT_OK, EXIT_OPERATIONAL_ERROR, SystemClockError,
        current_utc_timestamp, run_with_env, system_time_to_utc,
    };

    fn os_args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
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
    fn invalid_usage_exits_2_with_usage_on_stderr_and_empty_stdout() {
        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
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
            assert!(err_text.contains("--unknown"));
            assert!(err_text.contains("usage: okfq <deadlinks|validate> [--bundle <path>]"));
            assert!(err_text.contains("okfq format [--bundle <path>] [--check]"));
            assert!(err_text.contains("okfq find [--bundle <path>]"));
            assert!(err_text.contains("okfq links [--bundle <path>] <concept>"));
            assert!(err_text.contains("okfq toc [--bundle <path>] [<subdir>] [--depth <n>]"));
            assert!(err_text.contains("okfq help [<subcommand>]"));
            assert!(err_text.contains("okfq version"));
            assert!(err_text.contains("okfq <--help|-h|--version|-V>"));
            assert!(err_text.contains("Run 'okfq help' for more information."));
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
        for subcommand in ["deadlinks", "validate"] {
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
            assert!(stderr.is_empty());
        }

        // Verify broken stderr propagates Err without panicking.
        let mut stdout = Vec::new();
        let err_result = run_with_cwd(
            os_args(&["okfq"]),
            || Ok(PathBuf::from(".")),
            &mut stdout,
            &mut FailingWriter,
        );
        assert!(err_result.is_err());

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

        let cases: [(&[&str], &PathBuf, u8, &str); 8] = [
            (
                &["deadlinks"],
                &deadlinks_dir,
                EXIT_FINDINGS,
                "index.md: markdown link: missing.md\n",
            ),
            (
                &["validate"],
                &warnings_dir,
                EXIT_OK,
                "README.md: warning: non-concept .md file:",
            ),
            (
                &["validate"],
                &errors_dir,
                EXIT_FINDINGS,
                "bad.md: error: invalid YAML frontmatter:",
            ),
            (
                &["format", "--check"],
                &unformatted_dir,
                EXIT_FINDINGS,
                "note.md: unformatted\n",
            ),
            (
                &["format"],
                &errors_dir,
                EXIT_FINDINGS,
                "bad.md: invalid YAML 1.2 frontmatter:",
            ),
            (
                &["find", "--type", "Actor"],
                &docs_dir,
                EXIT_OK,
                "actors/developer.md\n",
            ),
            (
                &["links", "use-cases/check-deadlinks"],
                &docs_dir,
                EXIT_OK,
                "actors/developer.md\n",
            ),
            (&["toc", "--depth", "0"], &docs_dir, EXIT_OK, "- actors/\n"),
        ];

        for (cmd_args, dir, expected_ok_code, expected_substring) in cases {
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
            assert!(String::from_utf8_lossy(&err_buf).contains("broken pipe"));
            assert_eq!(ok_code, ExitCode::from(expected_ok_code));
            let rendered = String::from_utf8(ok_out).expect("UTF-8 stdout");
            assert!(
                rendered.contains(expected_substring),
                "expected stdout {rendered:?} to contain {expected_substring:?}"
            );
            assert!(ok_err.is_empty());
        }
    }

    #[test]
    fn validate_maps_warnings_only_to_0_and_errors_with_warnings_to_1() {
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-validate-exit-{}", std::process::id())),
        );
        let warn_dir = temp.0.join("warn-only");
        let mixed_dir = temp.0.join("err-and-warn");
        std::fs::create_dir_all(&warn_dir).expect("warn dir creatable");
        std::fs::create_dir_all(&mixed_dir).expect("mixed dir creatable");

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
        assert!(warn_err.is_empty());
        let warn_text = String::from_utf8(warn_out).expect("UTF-8 stdout");
        assert!(warn_text.contains("README.md: warning: non-concept .md file:"));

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
        assert!(mixed_err.is_empty());
        let mixed_text = String::from_utf8(mixed_out).expect("UTF-8 stdout");
        assert!(mixed_text.contains("README.md: warning: non-concept .md file:"));
        assert!(mixed_text.contains("dup.md: error: duplicate frontmatter keys:"));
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

        // Valid schema + OKF warning only still exits 0.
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
        assert!(warn_err.is_empty());
        let warn_text = String::from_utf8(warn_out).expect("UTF-8 stdout");
        assert!(warn_text.contains("metric.md: warning: unknown vocabulary value: status:"));
        assert!(!warn_text.contains(": error:"));

        // Schema definition error + frontmatter violation + unrepresentable YAML + OKF warnings
        // exit 1 with all findings rendered on stdout and empty stderr.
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
        assert!(mixed_err.is_empty());
        let mixed_text = String::from_utf8(mixed_out).expect("UTF-8 stdout");
        assert!(mixed_text.contains(".schema/broken.json: error: invalid JSON schema file: json:"));
        assert!(mixed_text.contains("README.md: warning: non-concept .md file: frontmatter:"));
        assert!(mixed_text.contains("bad-metric.md: warning: unknown vocabulary value: status:"));
        assert!(
            mixed_text.contains("bad-metric.md: error: frontmatter schema violation: required:")
        );
        assert!(mixed_text.contains(".schema/metric.json"));
        assert!(
            mixed_text.contains("unrep.md: error: unrepresentable YAML frontmatter value: ratio:")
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
    fn format_check_reports_sorted_unformatted_and_errors_without_writing_and_write_updates_valid_only()
     {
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

        // Check mode reports both in sorted path order without modifying either file.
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
        assert!(check_err.is_empty());
        let check_text = String::from_utf8(check_out).expect("UTF-8 stdout");
        let check_lines: Vec<&str> = check_text.lines().collect();
        assert_eq!(check_lines.len(), 2);
        assert!(check_lines[0].starts_with("a_invalid.md: duplicate key in YAML frontmatter:"));
        assert_eq!(check_lines[1], "z_valid.md: unformatted");
        assert_eq!(
            std::fs::read_to_string(&valid_path).expect("valid readable"),
            "#   Heading\n"
        );
        assert_eq!(
            std::fs::read_to_string(&invalid_path).expect("invalid readable"),
            "---\ntype: A\ntype: B\n---\n"
        );

        // Write mode formats only valid files, leaves invalid files untouched, and reports errors.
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
        assert!(write_err.is_empty());
        let write_text = String::from_utf8(write_out).expect("UTF-8 stdout");
        let write_lines: Vec<&str> = write_text.lines().collect();
        assert_eq!(write_lines.len(), 1);
        assert!(write_lines[0].starts_with("a_invalid.md: duplicate key in YAML frontmatter:"));
        assert_eq!(
            std::fs::read_to_string(&valid_path).expect("valid readable"),
            "# Heading\n"
        );
        assert_eq!(
            std::fs::read_to_string(&invalid_path).expect("invalid readable"),
            "---\ntype: A\ntype: B\n---\n"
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
        assert!(before_err.is_empty());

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
        assert!(at_err.is_empty());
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
        assert!(iso_err.is_empty());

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
        assert!(adj_err.is_empty());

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
        assert!(empty_err.is_empty());

        // `--depth 0` lists direct concepts and unexpanded concept-bearing child directory names.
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
        assert!(depth0_err.is_empty());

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

        // 2. All 8 subcommand help forms (`help <cmd>`, `<cmd> --help`, `<cmd> -h`) produce
        //    byte-for-byte identical stdout per topic, exit 0, empty stderr, and never call
        //    `get_cwd` or `get_now`.
        for (name, topic) in [
            ("deadlinks", HelpTopic::Deadlinks),
            ("validate", HelpTopic::Validate),
            ("format", HelpTopic::Format),
            ("find", HelpTopic::Find),
            ("links", HelpTopic::Links),
            ("toc", HelpTopic::Toc),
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
                assert!(stderr.is_empty());
                assert_eq!(String::from_utf8(stdout).expect("UTF-8 stdout"), expected);
            }
        }

        // 3. Bare `okfq`, unknown topics, and invalid help arguments exit 2 with empty stdout,
        //    stderr naming the cause and guiding to `okfq help`, and never call `get_cwd` or
        //    `get_now`.
        for (argv, expected_needle) in [
            (vec!["okfq"], "missing subcommand"),
            (vec!["okfq", "help", "unknown"], "'unknown'"),
            (vec!["okfq", "help", "VERSION"], "'VERSION'"),
            (vec!["okfq", "unknown", "--help"], "'unknown'"),
            (vec!["okfq", "unknown", "-h"], "'unknown'"),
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
            assert!(
                err_text.contains(expected_needle),
                "stderr for {argv:?} must contain {expected_needle:?}: {err_text}"
            );
            assert!(
                err_text.contains("okfq help"),
                "stderr for {argv:?} must guide to `okfq help`: {err_text}"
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
}
