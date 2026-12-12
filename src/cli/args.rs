//! Command-line argument parsing for `okfq <deadlinks|validate> [--bundle <path>]` and
//! `okfq format [--bundle <path>] [--check]`.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

/// Canonical CLI usage reported on invalid invocation.
pub const USAGE: &str = "\
usage: okfq <deadlinks|validate> [--bundle <path>]
       okfq format [--bundle <path>] [--check]";

/// Parsed `okfq` CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Check in-bundle Markdown links and OKF path fields under `bundle` (or the current working
    /// directory `.` when `None`).
    Deadlinks { bundle: Option<PathBuf> },
    /// Check OKF v0.3 bundle conformance and report errors and warnings under `bundle` (or the
    /// current working directory `.` when `None`).
    Validate { bundle: Option<PathBuf> },
    /// Format all in-bundle `.md` files under `bundle` (or the current working directory `.` when
    /// `None`) in place (`check == false`) or check formatting read-only (`check == true`).
    Format {
        bundle: Option<PathBuf>,
        check: bool,
    },
}

/// Typed CLI argument-parsing error for invalid invocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// No subcommand was provided after the program name.
    MissingCommand,
    /// An unrecognized subcommand was provided.
    UnknownCommand { command: String },
    /// `--bundle` was provided without a following `<path>` argument.
    MissingBundlePath,
    /// `--bundle` was provided more than once.
    DuplicateBundleFlag,
    /// `--check` was provided more than once.
    DuplicateCheckFlag,
    /// An unrecognized flag or positional argument was provided after the subcommand.
    UnexpectedArgument { argument: String },
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCommand => {
                f.write_str("missing subcommand (expected 'deadlinks', 'validate', or 'format')")
            }
            Self::UnknownCommand { command } => {
                write!(
                    f,
                    "unknown subcommand '{command}' (expected 'deadlinks', 'validate', or 'format')"
                )
            }
            Self::MissingBundlePath => f.write_str("missing value for --bundle path"),
            Self::DuplicateBundleFlag => f.write_str("duplicate --bundle path option"),
            Self::DuplicateCheckFlag => f.write_str("duplicate --check option"),
            Self::UnexpectedArgument { argument } => {
                write!(f, "unexpected argument '{argument}'")
            }
        }
    }
}

impl Error for UsageError {}

/// Parses process arguments (`argv`, including `argv[0]`) for
/// `okfq <deadlinks|validate> [--bundle <path>]` and `okfq format [--bundle <path>] [--check]`.
///
/// Supports both `--bundle <path>` and `--bundle=<path>`, accepts `--check` in any order relative
/// to `--bundle` for `format`, and preserves raw OS path bytes without panicking on invalid or
/// non-UTF-8 arguments.
pub fn parse_args<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    enum Subcommand {
        Deadlinks,
        Validate,
        Format,
    }

    let mut iter = args.into_iter();
    // Skip argv[0] (executable name) if present.
    let _program = iter.next();

    let Some(subcommand) = iter.next() else {
        return Err(UsageError::MissingCommand);
    };

    let kind = if subcommand == OsStr::new("deadlinks") {
        Subcommand::Deadlinks
    } else if subcommand == OsStr::new("validate") {
        Subcommand::Validate
    } else if subcommand == OsStr::new("format") {
        Subcommand::Format
    } else {
        return Err(UsageError::UnknownCommand {
            command: subcommand.to_string_lossy().into_owned(),
        });
    };

    let mut bundle: Option<PathBuf> = None;
    let mut check = false;

    while let Some(arg) = iter.next() {
        if arg == OsStr::new("--bundle") {
            if bundle.is_some() {
                return Err(UsageError::DuplicateBundleFlag);
            }
            let Some(path) = iter.next() else {
                return Err(UsageError::MissingBundlePath);
            };
            bundle = Some(PathBuf::from(path));
        } else if let Some(path) = strip_bundle_equals_prefix(&arg) {
            if bundle.is_some() {
                return Err(UsageError::DuplicateBundleFlag);
            }
            bundle = Some(path);
        } else if matches!(kind, Subcommand::Format) && arg == OsStr::new("--check") {
            if check {
                return Err(UsageError::DuplicateCheckFlag);
            }
            check = true;
        } else {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
    }

    Ok(match kind {
        Subcommand::Deadlinks => Command::Deadlinks { bundle },
        Subcommand::Validate => Command::Validate { bundle },
        Subcommand::Format => Command::Format { bundle, check },
    })
}

#[cfg(unix)]
fn strip_bundle_equals_prefix(arg: &OsStr) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    arg.as_bytes()
        .strip_prefix(b"--bundle=")
        .map(|rest| PathBuf::from(OsStr::from_bytes(rest)))
}

#[cfg(not(unix))]
fn strip_bundle_equals_prefix(arg: &OsStr) -> Option<PathBuf> {
    arg.to_str()
        .and_then(|text| text.strip_prefix("--bundle="))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Command, UsageError, parse_args};

    fn os_args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_deadlinks_with_omitted_and_explicit_bundle_forms() {
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks"])),
            Ok(Command::Deadlinks { bundle: None })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", "docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle=./docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("./docs")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", ""])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle="])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("")),
            })
        );
    }

    #[test]
    fn parses_validate_with_omitted_and_explicit_bundle_forms() {
        assert_eq!(
            parse_args(os_args(&["okfq", "validate"])),
            Ok(Command::Validate { bundle: None })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", "docs"])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle=./docs"])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("./docs")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", ""])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("")),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle="])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("")),
            })
        );
    }

    #[test]
    fn parses_format_with_omitted_explicit_bundle_and_check_in_any_order() {
        assert_eq!(
            parse_args(os_args(&["okfq", "format"])),
            Ok(Command::Format {
                bundle: None,
                check: false,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check"])),
            Ok(Command::Format {
                bundle: None,
                check: true,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: false,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle=./docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: false,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--bundle", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle=./docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: true,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--bundle=./docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: true,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", ""])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("")),
                check: false,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle="])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("")),
                check: false,
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_utf8_paths_in_bundle_flag() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_eq = OsStr::from_bytes(b"--bundle=dir-\xff-name");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from(raw_path)),
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                raw_eq.to_os_string(),
            ]),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from(raw_path)),
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("validate"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from(raw_path)),
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("validate"),
                raw_eq.to_os_string(),
            ]),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from(raw_path)),
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("format"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Format {
                bundle: Some(PathBuf::from(raw_path)),
                check: false,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("format"),
                OsString::from("--check"),
                raw_eq.to_os_string(),
            ]),
            Ok(Command::Format {
                bundle: Some(PathBuf::from(raw_path)),
                check: true,
            })
        );
    }

    #[test]
    fn rejects_invalid_cli_invocations_with_typed_usage_errors() {
        assert_eq!(parse_args(Vec::new()), Err(UsageError::MissingCommand));
        assert_eq!(
            parse_args(os_args(&["okfq"])),
            Err(UsageError::MissingCommand)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "unknown"])),
            Err(UsageError::UnknownCommand {
                command: "unknown".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "--bundle", "docs", "deadlinks"])),
            Err(UsageError::UnknownCommand {
                command: "--bundle".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "--bundle", "docs", "validate"])),
            Err(UsageError::UnknownCommand {
                command: "--bundle".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "--check", "format"])),
            Err(UsageError::UnknownCommand {
                command: "--check".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "deadlinks",
                "--bundle",
                "a",
                "--bundle",
                "b"
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle=a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "validate", "--bundle", "a", "--bundle", "b"
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle=a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "format", "--bundle", "a", "--bundle", "b"
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle=a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--check"])),
            Err(UsageError::DuplicateCheckFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--check"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--check".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--check"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--check".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--unknown"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--unknown".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--strict"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--strict".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--json"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--json".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--now", "2026-12-12"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--now".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--write"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--write".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "extra"])),
            Err(UsageError::UnexpectedArgument {
                argument: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", "docs", "extra"])),
            Err(UsageError::UnexpectedArgument {
                argument: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", "docs", "extra"])),
            Err(UsageError::UnexpectedArgument {
                argument: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs", "extra"])),
            Err(UsageError::UnexpectedArgument {
                argument: "extra".into(),
            })
        );
    }
}
