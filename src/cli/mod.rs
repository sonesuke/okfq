//! Thin CLI adapter wiring `okfq deadlinks [--bundle <path>]` to `okfq::bundle` and
//! `okfq::core`.
//!
//! This adapter handles command-line argument parsing, resolving omitted `--bundle` to the current
//! working directory (`.`), delegating filesystem loading and dead-link checking to the library,
//! formatting findings to standard output and operational errors to standard error, and mapping
//! outcomes to exit statuses `0`, `1`, and `2` without panicking.

mod args;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use okfq::{BundleRoot, DeadLinkFinding, OperationalError, check_deadlinks, load_bundle};

use crate::cli::args::{Command, USAGE, UsageError, parse_args};

/// Exit status when the bundle check succeeds with no broken in-bundle links.
pub const EXIT_NO_FINDINGS: u8 = 0;

/// Exit status when the bundle check reports one or more broken in-bundle links.
pub const EXIT_DEAD_LINKS: u8 = 1;

/// Exit status when an operational error or invalid CLI invocation occurs.
pub const EXIT_OPERATIONAL_ERROR: u8 = 2;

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
    /// Operational failure reported by the read-only bundle filesystem adapter.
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
/// Returns `Ok(ExitCode)` with status `0` (no findings), `1` (dead-link findings written to
/// `stdout`), or `2` (operational or CLI usage diagnostic written to `stderr`). Returns
/// `Err(io::Error)` only if writing diagnostics to `stderr` itself fails.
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
    let findings = match execute_deadlinks(args, get_cwd) {
        Ok(findings) => findings,
        Err(error) => {
            writeln!(stderr, "{error}")?;
            stderr.flush()?;
            return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
        }
    };

    if findings.is_empty() {
        return Ok(ExitCode::from(EXIT_NO_FINDINGS));
    }

    if let Err(io_err) = write_findings(stdout, &findings) {
        writeln!(
            stderr,
            "error: failed to write findings to standard output: {io_err}"
        )?;
        stderr.flush()?;
        return Ok(ExitCode::from(EXIT_OPERATIONAL_ERROR));
    }

    Ok(ExitCode::from(EXIT_DEAD_LINKS))
}

fn execute_deadlinks<I, FCwd>(args: I, get_cwd: FCwd) -> Result<Vec<DeadLinkFinding>, CliError>
where
    I: IntoIterator<Item = OsString>,
    FCwd: FnOnce() -> io::Result<PathBuf>,
{
    let Command::Deadlinks { bundle } = parse_args(args).map_err(CliError::Usage)?;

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

    Ok(check_deadlinks(&snapshot))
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

fn write_findings(stdout: &mut impl Write, findings: &[DeadLinkFinding]) -> io::Result<()> {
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

    use super::{
        CliError, EXIT_DEAD_LINKS, EXIT_NO_FINDINGS, EXIT_OPERATIONAL_ERROR, run_with_cwd,
    };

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
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let code = run_with_cwd(
            os_args(&["okfq", "deadlinks"]),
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

    #[test]
    fn invalid_usage_exits_2_with_usage_on_stderr_and_empty_stdout() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let code = run_with_cwd(
            os_args(&["okfq", "deadlinks", "--unknown"]),
            || Ok(PathBuf::from(".")),
            &mut stdout,
            &mut stderr,
        )
        .expect("writing to Vec stderr must succeed");

        assert_eq!(code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(stdout.is_empty());
        let err_text = String::from_utf8(stderr).expect("UTF-8 stderr");
        assert!(err_text.contains("--unknown"));
        assert!(err_text.contains("usage: okfq deadlinks [--bundle <path>]"));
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
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let ok_code = run_with_cwd(
            vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                OsString::from("--bundle"),
                docs_dir.into_os_string(),
            ],
            || Ok(PathBuf::from(".")),
            &mut stdout,
            &mut stderr,
        )
        .expect("writing to Vec must succeed");
        assert_eq!(ok_code, ExitCode::from(EXIT_NO_FINDINGS));
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());

        // Verify broken stderr propagates Err without panicking.
        let err_result = run_with_cwd(
            os_args(&["okfq"]),
            || Ok(PathBuf::from(".")),
            &mut stdout,
            &mut FailingWriter,
        );
        assert!(err_result.is_err());

        // Verify broken stdout while writing findings returns exit 2 and reports to stderr.
        let temp = TempTestDir(
            std::env::temp_dir().join(format!("okfq-cli-broken-stdout-{}", std::process::id())),
        );
        std::fs::create_dir_all(&temp.0).expect("temp dir creatable");
        std::fs::write(temp.0.join("index.md"), "See [broken](missing.md).\n")
            .expect("fixture writable");

        let mut err_buf = Vec::new();
        let fail_code = run_with_cwd(
            vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                OsString::from("--bundle"),
                temp.0.as_os_str().to_os_string(),
            ],
            || Ok(PathBuf::from(".")),
            &mut FailingWriter,
            &mut err_buf,
        )
        .expect("writing error to Vec stderr must succeed");

        let mut ok_out = Vec::new();
        let mut ok_err = Vec::new();
        let dead_code = run_with_cwd(
            vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                OsString::from("--bundle"),
                temp.0.as_os_str().to_os_string(),
            ],
            || Ok(PathBuf::from(".")),
            &mut ok_out,
            &mut ok_err,
        )
        .expect("writing findings to Vec must succeed");

        assert_eq!(fail_code, ExitCode::from(EXIT_OPERATIONAL_ERROR));
        assert!(String::from_utf8_lossy(&err_buf).contains("broken pipe"));
        assert_eq!(dead_code, ExitCode::from(EXIT_DEAD_LINKS));
        assert_eq!(
            String::from_utf8(ok_out).expect("UTF-8 stdout"),
            "index.md: markdown link: missing.md\n"
        );
        assert!(ok_err.is_empty());
    }
}
