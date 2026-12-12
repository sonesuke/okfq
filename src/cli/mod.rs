//! Thin CLI adapter wiring `okfq deadlinks [--bundle <path>]`, `okfq validate [--bundle <path>]`,
//! and `okfq format [--bundle <path>] [--check]` to `okfq::bundle` and `okfq::core`.
//!
//! This adapter handles command-line argument parsing, resolving omitted `--bundle` to the current
//! working directory (`.`), delegating read-only bundle loading, pure core checking/formatting,
//! and scoped bundle-confined writing (solely in `format` write mode) to the library, formatting
//! findings to standard output and operational errors to standard error, and mapping outcomes to
//! exit statuses `0`, `1`, and `2` without panicking.

mod args;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use okfq::bundle::write_formatted_bundle;
use okfq::{
    BundleRoot, BundleSnapshot, DeadLinkFinding, FormatError, OperationalError, ValidationFinding,
    check_deadlinks, format_bundle, load_bundle, validate_bundle,
};

use crate::cli::args::{Command, USAGE, UsageError, parse_args};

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

/// Typed result of executing a parsed CLI subcommand against a loaded bundle snapshot.
enum CommandOutcome {
    Deadlinks(Vec<DeadLinkFinding>),
    Validate(Vec<ValidationFinding>),
    Format(Vec<FormatFinding>),
}

/// Validated bundle root and in-memory snapshot loaded for one CLI invocation.
struct LoadedBundle {
    root: BundleRoot,
    snapshot: BundleSnapshot,
    used_default_cwd: bool,
}

/// Operational or CLI usage failure surfaced by the thin CLI adapter (exit status `2`).
#[derive(Debug)]
enum CliError {
    /// Invalid CLI invocation.
    Usage(UsageError),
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
            Self::CurrentDirUnresolvable { source, .. } => Some(source),
            Self::Bundle(error) => Some(error),
        }
    }
}

/// Runs the `okfq` CLI with process arguments and explicit standard output / standard error
/// writers.
///
/// Returns `Ok(ExitCode)` with status `0` (no blocking findings, including `validate` warnings
/// written to `stdout` and `format` write mode when all in-bundle `.md` files format cleanly),
/// `1` (blocking findings written to `stdout`: broken links for `deadlinks`, conformance errors
/// alongside any warnings for `validate`, unformatted files in `format --check`, or formatting
/// errors for `format`), or `2` (operational or CLI usage diagnostic written to `stderr`).
/// Returns `Err(io::Error)` only if writing diagnostics to `stderr` itself fails.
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
    run_with_cwd(args, env::current_dir, stdout, stderr)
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
    WOut: Write,
    WErr: Write,
{
    let outcome = match execute(args, get_cwd) {
        Ok(outcome) => outcome,
        Err(error) => {
            writeln!(stderr, "{error}")?;
            stderr.flush()?;
            return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
        }
    };

    match outcome {
        CommandOutcome::Deadlinks(findings) => {
            emit_findings(&findings, EXIT_FINDINGS, stdout, stderr)
        }
        CommandOutcome::Validate(findings) => {
            let exit_code = if findings.iter().any(ValidationFinding::is_error) {
                EXIT_FINDINGS
            } else {
                EXIT_OK
            };
            emit_findings(&findings, exit_code, stdout, stderr)
        }
        CommandOutcome::Format(findings) => emit_findings(&findings, EXIT_FINDINGS, stdout, stderr),
    }
}

fn execute<I, FCwd>(args: I, get_cwd: FCwd) -> Result<CommandOutcome, CliError>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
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

fn emit_findings<T, WOut, WErr>(
    findings: &[T],
    non_empty_exit: u8,
    stdout: &mut WOut,
    stderr: &mut WErr,
) -> Result<ExitCode, io::Error>
where
    T: fmt::Display,
    WOut: Write,
    WErr: Write,
{
    if findings.is_empty() {
        return Ok(ExitCode::from(EXIT_OK));
    }

    if let Err(io_err) = write_findings(stdout, findings) {
        writeln!(
            stderr,
            "error: failed to write findings to standard output: {io_err}"
        )?;
        stderr.flush()?;
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }

    Ok(ExitCode::from(non_empty_exit))
}

fn write_findings<T: fmt::Display>(stdout: &mut impl Write, findings: &[T]) -> io::Result<()> {
    for finding in findings {
        writeln!(stdout, "{finding}")?;
    }
    stdout.flush()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::ffi::OsString;
    use std::io;
    use std::path::PathBuf;
    use std::process::ExitCode;

    use super::{CliError, EXIT_FINDINGS, EXIT_OK, EXIT_OPERATIONAL_ERROR, run_with_cwd};

    fn os_args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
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
        for subcommand in ["deadlinks", "validate", "format"] {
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

        let cases: [(&[&str], &PathBuf, u8, &str); 5] = [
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
}
