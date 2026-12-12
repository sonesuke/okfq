//! Command-line argument parsing for `okfq <deadlinks|validate> [--bundle <path>]`,
//! `okfq format [--bundle <path>] [--check]`,
//! `okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]`,
//! and `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

use okfq::{RawFindQuery, RawLinksQuery};

/// Canonical CLI usage reported on invalid invocation.
pub const USAGE: &str = "\
usage: okfq <deadlinks|validate> [--bundle <path>]
       okfq format [--bundle <path>] [--check]
       okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]
       okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]";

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
    /// List concepts under `bundle` (or the current working directory `.` when `None`) that
    /// satisfy every filter in `query`, strictly read-only.
    Find {
        bundle: Option<PathBuf>,
        query: RawFindQuery,
    },
    /// Traverse concept-to-concept edges under `bundle` (or the current working directory `.` when
    /// `None`) starting from `query.concept`, strictly read-only.
    Links {
        bundle: Option<PathBuf>,
        query: RawLinksQuery,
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
    /// A value-taking flag was provided without a following argument.
    MissingFlagValue { flag: &'static str },
    /// A single-occurrence flag was provided more than once.
    DuplicateFlag { flag: &'static str },
    /// A UTF-8 text flag received a non-UTF-8 argument value.
    NonUtf8FlagValue { flag: &'static str, value: String },
    /// The required `<concept>` positional argument for `links` was omitted.
    MissingConcept,
    /// More than one positional `<concept>` argument was provided to `links`.
    ExtraPositionalArgument { argument: String },
    /// The `<concept>` positional argument received a non-UTF-8 value.
    NonUtf8Concept { value: String },
    /// An unrecognized flag or positional argument was provided after the subcommand.
    UnexpectedArgument { argument: String },
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCommand => f.write_str(
                "missing subcommand (expected 'deadlinks', 'validate', 'format', 'find', or 'links')",
            ),
            Self::UnknownCommand { command } => {
                write!(
                    f,
                    "unknown subcommand '{command}' (expected 'deadlinks', 'validate', 'format', 'find', or 'links')"
                )
            }
            Self::MissingBundlePath => f.write_str("missing value for --bundle path"),
            Self::DuplicateBundleFlag => f.write_str("duplicate --bundle path option"),
            Self::DuplicateCheckFlag => f.write_str("duplicate --check option"),
            Self::MissingFlagValue { flag } => write!(f, "missing value for {flag}"),
            Self::DuplicateFlag { flag } => write!(f, "duplicate {flag} option"),
            Self::NonUtf8FlagValue { flag, value } => {
                write!(f, "non-UTF-8 value '{value}' for {flag}")
            }
            Self::MissingConcept => f.write_str("missing required <concept> positional argument"),
            Self::ExtraPositionalArgument { argument } => write!(
                f,
                "unexpected extra positional argument '{argument}' (expected a single <concept>)"
            ),
            Self::NonUtf8Concept { value } => {
                write!(f, "non-UTF-8 value '{value}' for <concept>")
            }
            Self::UnexpectedArgument { argument } => {
                write!(f, "unexpected argument '{argument}'")
            }
        }
    }
}

impl Error for UsageError {}

/// Parses process arguments (`argv`, including `argv[0]`) for
/// `okfq <deadlinks|validate> [--bundle <path>]`, `okfq format [--bundle <path>] [--check]`,
/// `okfq find [--bundle <path>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>] [--trust <tier>] [--stale]`,
/// and `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`.
///
/// Supports both `--flag <value>` and `--flag=<value>` forms for value-taking options, accepts
/// options and positional `<concept>` in any order after the subcommand, preserves raw OS path
/// bytes for `--bundle`, and reports non-UTF-8 text values and invalid usage as typed
/// [`UsageError`] values without panicking.
pub fn parse_args<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut iter = args.into_iter();
    // Skip argv[0] (executable name) if present.
    let _program = iter.next();

    let Some(subcommand) = iter.next() else {
        return Err(UsageError::MissingCommand);
    };

    if subcommand == OsStr::new("deadlinks") {
        let bundle = parse_bundle_only_args(&mut iter)?;
        Ok(Command::Deadlinks { bundle })
    } else if subcommand == OsStr::new("validate") {
        let bundle = parse_bundle_only_args(&mut iter)?;
        Ok(Command::Validate { bundle })
    } else if subcommand == OsStr::new("format") {
        parse_format_args(&mut iter)
    } else if subcommand == OsStr::new("find") {
        parse_find_args(&mut iter)
    } else if subcommand == OsStr::new("links") {
        parse_links_args(&mut iter)
    } else {
        Err(UsageError::UnknownCommand {
            command: subcommand.to_string_lossy().into_owned(),
        })
    }
}

fn parse_bundle_only_args<I>(iter: &mut I) -> Result<Option<PathBuf>, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle: Option<PathBuf> = None;
    while let Some(arg) = iter.next() {
        if !try_parse_bundle_arg(&mut bundle, &arg, iter)? {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
    }
    Ok(bundle)
}

fn parse_format_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle: Option<PathBuf> = None;
    let mut check = false;

    while let Some(arg) = iter.next() {
        if try_parse_bundle_arg(&mut bundle, &arg, iter)? {
            continue;
        }
        if arg == OsStr::new("--check") {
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

    Ok(Command::Format { bundle, check })
}

fn parse_find_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle: Option<PathBuf> = None;
    let mut query = RawFindQuery::default();

    while let Some(arg) = iter.next() {
        if try_parse_bundle_arg(&mut bundle, &arg, iter)? {
            continue;
        }
        if let Some(tag) = take_utf8_flag_value(&arg, iter, "--tag", "--tag=")? {
            query.tags.push(tag);
            continue;
        }
        if let Some(concept_type) = take_utf8_flag_value(&arg, iter, "--type", "--type=")? {
            query.types.push(concept_type);
            continue;
        }
        if let Some(predicate) = take_utf8_flag_value(&arg, iter, "--where", "--where=")? {
            query.where_predicates.push(predicate);
            continue;
        }
        if assign_single_utf8_flag(&mut query.match_pattern, &arg, iter, "--match", "--match=")? {
            continue;
        }
        if assign_single_utf8_flag(&mut query.status, &arg, iter, "--status", "--status=")? {
            continue;
        }
        if assign_single_utf8_flag(&mut query.trust, &arg, iter, "--trust", "--trust=")? {
            continue;
        }
        if arg == OsStr::new("--regex") {
            if query.use_regex {
                return Err(UsageError::DuplicateFlag { flag: "--regex" });
            }
            query.use_regex = true;
        } else if arg == OsStr::new("--stale") {
            if query.stale {
                return Err(UsageError::DuplicateFlag { flag: "--stale" });
            }
            query.stale = true;
        } else {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
    }

    Ok(Command::Find { bundle, query })
}

fn parse_links_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle: Option<PathBuf> = None;
    let mut concept: Option<String> = None;
    let mut depth: Option<String> = None;
    let mut direction: Option<String> = None;
    let mut edge: Option<String> = None;

    while let Some(arg) = iter.next() {
        if try_parse_bundle_arg(&mut bundle, &arg, iter)? {
            continue;
        }
        if assign_single_utf8_flag(&mut depth, &arg, iter, "--depth", "--depth=")? {
            continue;
        }
        if assign_single_utf8_flag(&mut direction, &arg, iter, "--direction", "--direction=")? {
            continue;
        }
        if assign_single_utf8_flag(&mut edge, &arg, iter, "--edge", "--edge=")? {
            continue;
        }
        if arg.as_encoded_bytes().starts_with(b"-") {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
        if concept.is_some() {
            return Err(UsageError::ExtraPositionalArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
        let value = arg
            .into_string()
            .map_err(|raw| UsageError::NonUtf8Concept {
                value: raw.to_string_lossy().into_owned(),
            })?;
        concept = Some(value);
    }

    let Some(concept) = concept else {
        return Err(UsageError::MissingConcept);
    };

    Ok(Command::Links {
        bundle,
        query: RawLinksQuery {
            concept,
            depth,
            direction,
            edge,
        },
    })
}

fn try_parse_bundle_arg<I>(
    bundle: &mut Option<PathBuf>,
    arg: &OsStr,
    iter: &mut I,
) -> Result<bool, UsageError>
where
    I: Iterator<Item = OsString>,
{
    if arg == OsStr::new("--bundle") {
        if bundle.is_some() {
            return Err(UsageError::DuplicateBundleFlag);
        }
        let Some(path) = iter.next() else {
            return Err(UsageError::MissingBundlePath);
        };
        *bundle = Some(PathBuf::from(path));
        return Ok(true);
    }
    if let Some(path) = strip_flag_equals_prefix(arg, "--bundle=").map(PathBuf::from) {
        if bundle.is_some() {
            return Err(UsageError::DuplicateBundleFlag);
        }
        *bundle = Some(path);
        return Ok(true);
    }
    Ok(false)
}

fn take_utf8_flag_value<I>(
    arg: &OsStr,
    iter: &mut I,
    flag: &'static str,
    equals_prefix: &str,
) -> Result<Option<String>, UsageError>
where
    I: Iterator<Item = OsString>,
{
    if arg == OsStr::new(flag) {
        let Some(raw) = iter.next() else {
            return Err(UsageError::MissingFlagValue { flag });
        };
        return os_string_to_utf8(flag, raw).map(Some);
    }
    if let Some(raw) = strip_flag_equals_prefix(arg, equals_prefix) {
        return os_string_to_utf8(flag, raw).map(Some);
    }
    Ok(None)
}

fn assign_single_utf8_flag<I>(
    slot: &mut Option<String>,
    arg: &OsStr,
    iter: &mut I,
    flag: &'static str,
    equals_prefix: &str,
) -> Result<bool, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let matches_separate = arg == OsStr::new(flag);
    let equals_value = if matches_separate {
        None
    } else {
        strip_flag_equals_prefix(arg, equals_prefix)
    };
    if !matches_separate && equals_value.is_none() {
        return Ok(false);
    }
    if slot.is_some() {
        return Err(UsageError::DuplicateFlag { flag });
    }
    let raw = match equals_value {
        Some(value) => value,
        None => iter.next().ok_or(UsageError::MissingFlagValue { flag })?,
    };
    *slot = Some(os_string_to_utf8(flag, raw)?);
    Ok(true)
}

fn os_string_to_utf8(flag: &'static str, raw: OsString) -> Result<String, UsageError> {
    raw.into_string()
        .map_err(|raw| UsageError::NonUtf8FlagValue {
            flag,
            value: raw.to_string_lossy().into_owned(),
        })
}

#[cfg(unix)]
fn strip_flag_equals_prefix(arg: &OsStr, prefix: &str) -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt;
    arg.as_bytes()
        .strip_prefix(prefix.as_bytes())
        .map(|rest| OsStr::from_bytes(rest).to_os_string())
}

#[cfg(not(unix))]
fn strip_flag_equals_prefix(arg: &OsStr, prefix: &str) -> Option<OsString> {
    arg.to_str()
        .and_then(|text| text.strip_prefix(prefix))
        .map(OsString::from)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use okfq::{RawFindQuery, RawLinksQuery};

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

    #[test]
    fn parses_find_with_omitted_explicit_bundle_and_all_filter_flags_in_both_forms() {
        assert_eq!(
            parse_args(os_args(&["okfq", "find"])),
            Ok(Command::Find {
                bundle: None,
                query: RawFindQuery::default(),
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "find",
                "--stale",
                "--tag",
                "okfq",
                "--tag=find",
                "--type",
                "Behavior",
                "--type=Rule",
                "--where",
                "x-owner=team-a",
                "--where=x-query=a=1&b=2",
                "--regex",
                "--match",
                "^dead[a-z]+",
                "--status",
                "stable",
                "--trust",
                "human-reviewed",
                "--bundle",
                "./docs",
            ])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("./docs")),
                query: RawFindQuery {
                    tags: vec!["okfq".into(), "find".into()],
                    types: vec!["Behavior".into(), "Rule".into()],
                    where_predicates: vec!["x-owner=team-a".into(), "x-query=a=1&b=2".into()],
                    match_pattern: Some("^dead[a-z]+".into()),
                    use_regex: true,
                    status: Some("stable".into()),
                    trust: Some("human-reviewed".into()),
                    stale: true,
                },
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "find",
                "--bundle=./docs",
                "--match=DEADLINK",
                "--status=draft",
                "--trust=unverified",
            ])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("./docs")),
                query: RawFindQuery {
                    match_pattern: Some("DEADLINK".into()),
                    status: Some("draft".into()),
                    trust: Some("unverified".into()),
                    ..RawFindQuery::default()
                },
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn find_preserves_non_utf8_bundle_path_and_rejects_non_utf8_text_flags() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_bundle_eq = OsStr::from_bytes(b"--bundle=dir-\xff-name");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("find"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Find {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawFindQuery::default(),
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("find"),
                raw_bundle_eq.to_os_string(),
            ]),
            Ok(Command::Find {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawFindQuery::default(),
            })
        );

        for flag in [
            "--tag", "--type", "--where", "--match", "--status", "--trust",
        ] {
            let err = parse_args(vec![
                OsString::from("okfq"),
                OsString::from("find"),
                OsString::from(flag),
                raw_path.to_os_string(),
            ])
            .expect_err("non-UTF-8 text value must fail");
            assert!(
                matches!(err, UsageError::NonUtf8FlagValue { flag: f, .. } if f == flag),
                "unexpected error for {flag}: {err:?}"
            );
            assert!(err.to_string().contains(flag));

            let mut raw_eq = flag.as_bytes().to_vec();
            raw_eq.push(b'=');
            raw_eq.extend_from_slice(b"bad-\xff");
            let eq_err = parse_args(vec![
                OsString::from("okfq"),
                OsString::from("find"),
                OsStr::from_bytes(&raw_eq).to_os_string(),
            ])
            .expect_err("non-UTF-8 --flag=value must fail");
            assert!(
                matches!(eq_err, UsageError::NonUtf8FlagValue { flag: f, .. } if f == flag),
                "unexpected equals error for {flag}: {eq_err:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_find_usage_and_find_only_flags_on_other_subcommands() {
        // Missing values for every value-taking find flag.
        assert_eq!(
            parse_args(os_args(&["okfq", "find", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        for flag in [
            "--tag", "--type", "--where", "--match", "--status", "--trust",
        ] {
            let err = parse_args(os_args(&["okfq", "find", flag]))
                .expect_err("missing flag value must fail");
            assert_eq!(err, UsageError::MissingFlagValue { flag });
            assert!(err.to_string().contains(flag));
        }

        // Single-occurrence flags repeated more than once.
        assert_eq!(
            parse_args(os_args(&["okfq", "find", "--bundle", "a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        for (argv, flag) in [
            (
                vec!["okfq", "find", "--match", "a", "--match", "b"],
                "--match",
            ),
            (vec!["okfq", "find", "--match=a", "--match=b"], "--match"),
            (vec!["okfq", "find", "--regex", "--regex"], "--regex"),
            (
                vec!["okfq", "find", "--status", "draft", "--status=stable"],
                "--status",
            ),
            (
                vec![
                    "okfq",
                    "find",
                    "--trust",
                    "unverified",
                    "--trust=human-reviewed",
                ],
                "--trust",
            ),
            (vec!["okfq", "find", "--stale", "--stale"], "--stale"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("duplicate single flag must fail");
            assert_eq!(err, UsageError::DuplicateFlag { flag });
            assert!(err.to_string().contains(flag));
        }

        // Disallowed flags and positional arguments on find.
        for (argv, bad_arg) in [
            (
                vec!["okfq", "find", "--now", "2026-06-30T00:00:00Z"],
                "--now",
            ),
            (vec!["okfq", "find", "--check"], "--check"),
            (vec!["okfq", "find", "--regex=true"], "--regex=true"),
            (vec!["okfq", "find", "--stale=true"], "--stale=true"),
            (vec!["okfq", "find", "--json"], "--json"),
            (vec!["okfq", "find", "extra-positional"], "extra-positional"),
            (vec!["okfq", "--stale", "find"], "--stale"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("disallowed find arg must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' must name '{bad_arg}'"
            );
        }

        // Find-only flags rejected on deadlinks, validate, format, and links.
        for subcommand in ["deadlinks", "validate", "format", "links"] {
            for flag in [
                "--tag",
                "--tag=okfq",
                "--type",
                "--type=Behavior",
                "--where",
                "--where=a=b",
                "--match",
                "--match=foo",
                "--regex",
                "--status",
                "--status=stable",
                "--trust",
                "--trust=unverified",
                "--stale",
            ] {
                assert_eq!(
                    parse_args(os_args(&["okfq", subcommand, flag])),
                    Err(UsageError::UnexpectedArgument {
                        argument: flag.into(),
                    }),
                    "{subcommand} must reject find-only flag {flag}"
                );
            }
        }
    }

    #[test]
    fn parses_links_with_omitted_explicit_bundle_concept_and_all_flags_in_any_order() {
        assert_eq!(
            parse_args(os_args(&["okfq", "links", "use-cases/check-deadlinks"])),
            Ok(Command::Links {
                bundle: None,
                query: RawLinksQuery {
                    concept: "use-cases/check-deadlinks".into(),
                    depth: None,
                    direction: None,
                    edge: None,
                },
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "links",
                "--bundle",
                "./docs",
                "use-cases/check-deadlinks.md",
                "--depth",
                "2",
                "--direction",
                "out",
                "--edge",
                "link",
            ])),
            Ok(Command::Links {
                bundle: Some(PathBuf::from("./docs")),
                query: RawLinksQuery {
                    concept: "use-cases/check-deadlinks.md".into(),
                    depth: Some("2".into()),
                    direction: Some("out".into()),
                    edge: Some("link".into()),
                },
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "links",
                "--edge=path-field",
                "--direction=in",
                "--depth=3",
                "/use-cases/check-deadlinks",
                "--bundle=./docs",
            ])),
            Ok(Command::Links {
                bundle: Some(PathBuf::from("./docs")),
                query: RawLinksQuery {
                    concept: "/use-cases/check-deadlinks".into(),
                    depth: Some("3".into()),
                    direction: Some("in".into()),
                    edge: Some("path-field".into()),
                },
            })
        );

        // Negative `--depth -1` and empty `<concept>` are passed through to pure-core query validation.
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "links", "./a.md", "--depth", "-1", "--edge=",
            ])),
            Ok(Command::Links {
                bundle: None,
                query: RawLinksQuery {
                    concept: "./a.md".into(),
                    depth: Some("-1".into()),
                    direction: None,
                    edge: Some(String::new()),
                },
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "links", ""])),
            Ok(Command::Links {
                bundle: None,
                query: RawLinksQuery {
                    concept: String::new(),
                    depth: None,
                    direction: None,
                    edge: None,
                },
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_preserves_non_utf8_bundle_path_and_rejects_non_utf8_text_arguments() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_bundle_eq = OsStr::from_bytes(b"--bundle=dir-\xff-name");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("links"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
                OsString::from("a/b"),
            ]),
            Ok(Command::Links {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawLinksQuery {
                    concept: "a/b".into(),
                    ..RawLinksQuery::default()
                },
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("links"),
                raw_bundle_eq.to_os_string(),
                OsString::from("a/b"),
            ]),
            Ok(Command::Links {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawLinksQuery {
                    concept: "a/b".into(),
                    ..RawLinksQuery::default()
                },
            })
        );

        // Non-UTF-8 `<concept>` fails with typed `NonUtf8Concept`.
        let concept_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("links"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 concept must fail");
        assert!(matches!(concept_err, UsageError::NonUtf8Concept { .. }));
        assert!(concept_err.to_string().contains("<concept>"));

        // Non-UTF-8 unknown flag fails as `UnexpectedArgument`.
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");
        let flag_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("links"),
            raw_flag.to_os_string(),
        ])
        .expect_err("non-UTF-8 unknown flag must fail");
        assert!(matches!(flag_err, UsageError::UnexpectedArgument { .. }));

        // Non-UTF-8 extra positional fails as `ExtraPositionalArgument`.
        let extra_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("links"),
            OsString::from("a/b"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 extra positional must fail");
        assert!(matches!(
            extra_err,
            UsageError::ExtraPositionalArgument { .. }
        ));

        for flag in ["--depth", "--direction", "--edge"] {
            let err = parse_args(vec![
                OsString::from("okfq"),
                OsString::from("links"),
                OsString::from("a/b"),
                OsString::from(flag),
                raw_path.to_os_string(),
            ])
            .expect_err("non-UTF-8 text value must fail");
            assert!(
                matches!(err, UsageError::NonUtf8FlagValue { flag: f, .. } if f == flag),
                "unexpected error for {flag}: {err:?}"
            );
            assert!(err.to_string().contains(flag));

            let mut raw_eq = flag.as_bytes().to_vec();
            raw_eq.push(b'=');
            raw_eq.extend_from_slice(b"bad-\xff");
            let eq_err = parse_args(vec![
                OsString::from("okfq"),
                OsString::from("links"),
                OsString::from("a/b"),
                OsStr::from_bytes(&raw_eq).to_os_string(),
            ])
            .expect_err("non-UTF-8 --flag=value must fail");
            assert!(
                matches!(eq_err, UsageError::NonUtf8FlagValue { flag: f, .. } if f == flag),
                "unexpected equals error for {flag}: {eq_err:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_links_usage_and_links_only_flags_on_other_subcommands() {
        // Missing `<concept>` positional argument.
        for argv in [
            vec!["okfq", "links"],
            vec!["okfq", "links", "--bundle", "docs"],
            vec!["okfq", "links", "--depth", "2", "--direction", "out"],
        ] {
            let err = parse_args(os_args(&argv)).expect_err("missing concept must fail");
            assert_eq!(err, UsageError::MissingConcept);
            assert!(err.to_string().contains("<concept>"));
        }

        // Extra positional argument.
        let extra = parse_args(os_args(&[
            "okfq", "links", "--bundle", "docs", "a/one", "a/two",
        ]))
        .expect_err("extra positional must fail");
        assert_eq!(
            extra,
            UsageError::ExtraPositionalArgument {
                argument: "a/two".into(),
            }
        );
        assert!(extra.to_string().contains("a/two"));
        assert!(extra.to_string().contains("positional"));

        // Missing values for value-taking flags.
        assert_eq!(
            parse_args(os_args(&["okfq", "links", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        for flag in ["--depth", "--direction", "--edge"] {
            let err = parse_args(os_args(&["okfq", "links", "a/b", flag]))
                .expect_err("missing flag value must fail");
            assert_eq!(err, UsageError::MissingFlagValue { flag });
            assert!(err.to_string().contains(flag));
        }

        // Duplicate single-occurrence flags.
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "links",
                "--bundle",
                "a",
                "--bundle=b",
                "c",
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        for (argv, flag) in [
            (
                vec!["okfq", "links", "a/b", "--depth", "1", "--depth", "2"],
                "--depth",
            ),
            (
                vec!["okfq", "links", "a/b", "--depth=1", "--depth=2"],
                "--depth",
            ),
            (
                vec![
                    "okfq",
                    "links",
                    "a/b",
                    "--direction",
                    "out",
                    "--direction=in",
                ],
                "--direction",
            ),
            (
                vec!["okfq", "links", "a/b", "--edge", "link", "--edge=all"],
                "--edge",
            ),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("duplicate flag must fail");
            assert_eq!(err, UsageError::DuplicateFlag { flag });
            assert!(err.to_string().contains(flag));
        }

        // Unknown flags on `links`.
        for (argv, bad_arg) in [
            (vec!["okfq", "links", "a/b", "--unknown"], "--unknown"),
            (vec!["okfq", "links", "a/b", "-d"], "-d"),
            (vec!["okfq", "links", "a/b", "--"], "--"),
            (vec!["okfq", "links", "a/b", "--check"], "--check"),
            (vec!["okfq", "links", "a/b", "--json"], "--json"),
            (vec!["okfq", "links", "a/b", "--dot"], "--dot"),
            (vec!["okfq", "links", "a/b", "--mermaid"], "--mermaid"),
            (vec!["okfq", "--depth", "2", "links", "a/b"], "--depth"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("unknown arg must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' must name '{bad_arg}'"
            );
        }

        // Links-only flags rejected on deadlinks, validate, format, and find.
        for subcommand in ["deadlinks", "validate", "format", "find"] {
            for flag in [
                "--depth",
                "--depth=2",
                "--direction",
                "--direction=out",
                "--edge",
                "--edge=link",
            ] {
                assert_eq!(
                    parse_args(os_args(&["okfq", subcommand, flag])),
                    Err(UsageError::UnexpectedArgument {
                        argument: flag.into(),
                    }),
                    "{subcommand} must reject links-only flag {flag}"
                );
            }
        }
    }
}
