//! Command-line argument parsing for `okfq deadlinks [--bundle <path> | <bundle>] [--quiet] [--format <fmt>]`,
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
//! and `okfq version` / `--version` / `-V`.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::iter::Peekable;
use std::num::{IntErrorKind, NonZeroUsize};
use std::path::PathBuf;

use okfq::{RawFindQuery, RawLinksQuery, RawTocQuery};

use crate::cli::help::HelpTopic;

/// Default maximum number of results emitted by `okfq search` when `--limit` is omitted (`20`).
pub const DEFAULT_SEARCH_LIMIT: NonZeroUsize = NonZeroUsize::MIN.saturating_add(19);

/// Canonical one-line help guidance emitted as the second line of CLI usage diagnostics.
pub const USAGE_HINT: &str =
    "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.";

/// Output format selected by `--format <fmt>` (`text` default or `json`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OutputFormat {
    /// Default human-readable text output and plain-text diagnostics.
    #[default]
    Text,
    /// Single compact JSON object (`"schema": 1`) on stdout and structured JSON errors on stderr.
    Json,
}

/// Execution mode for `okfq index` (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexMode {
    /// Build or update the per-bundle search index under the platform cache directory for
    /// `bundle` (or `.` when `None`), optionally forcing a rebuild when `force == true`.
    Build {
        bundle: Option<PathBuf>,
        force: bool,
    },
    /// List cached per-bundle search indexes under `<cache_dir>/index/` strictly read-only.
    List,
    /// Remove the cached per-bundle search index under `<cache_dir>/index/<bundle-key>/` for
    /// one named `bundle`, leaving the bundle directory untouched.
    Remove { bundle: PathBuf },
    /// Remove cached per-bundle search indexes under `<cache_dir>/index/` whose recorded canonical
    /// bundle path no longer exists on disk or whose metadata cannot be read.
    Prune,
}

/// Parsed `okfq` CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Check in-bundle Markdown links and OKF path fields under `bundle` (or the current working
    /// directory `.` when `None`), suppressing the stderr summary when `quiet == true`.
    Deadlinks {
        bundle: Option<PathBuf>,
        quiet: bool,
        format: OutputFormat,
    },
    /// Check OKF v0.3 bundle conformance and report errors and warnings under `bundle` (or the
    /// current working directory `.` when `None`), failing with exit status `1` on warnings when
    /// `strict == true` and suppressing the stderr summary when `quiet == true`.
    Validate {
        bundle: Option<PathBuf>,
        strict: bool,
        quiet: bool,
        format: OutputFormat,
    },
    /// Format all in-bundle `.md` files under `bundle` (or the current working directory `.` when
    /// `None`) in place (`check == false`) or check formatting read-only (`check == true`),
    /// suppressing the stderr summary when `quiet == true`.
    Format {
        bundle: Option<PathBuf>,
        check: bool,
        quiet: bool,
        format: OutputFormat,
    },
    /// List concepts under `bundle` (or the current working directory `.` when `None`) that
    /// satisfy every filter in `query` (or list distinct concept `type` counts among matched
    /// concepts when `list_types == true`), strictly read-only, suppressing the stderr summary and
    /// `note:` hints when `quiet == true`.
    Find {
        bundle: Option<PathBuf>,
        query: RawFindQuery,
        list_types: bool,
        quiet: bool,
        format: OutputFormat,
    },
    /// Traverse concept-to-concept edges under `bundle` (or the current working directory `.` when
    /// `None`) starting from `query.concept`, strictly read-only, suppressing the stderr summary
    /// when `quiet == true`.
    Links {
        bundle: Option<PathBuf>,
        query: RawLinksQuery,
        quiet: bool,
        format: OutputFormat,
    },
    /// Display a deterministic nested Markdown table of contents under `bundle` (or the current
    /// working directory `.` when `None`), optionally scoped to `query.subdir` and expanded to
    /// `query.depth` child-directory levels, strictly read-only, suppressing the stderr summary
    /// when `quiet == true`.
    Toc {
        bundle: Option<PathBuf>,
        query: RawTocQuery,
        quiet: bool,
        format: OutputFormat,
    },
    /// Build, update, list (`--list`), remove (`--remove <bundle>`), or prune (`--prune`)
    /// per-bundle Japanese/English BM25 search indexes under the platform cache directory,
    /// suppressing the stderr summary when `quiet == true`.
    Index {
        mode: IndexMode,
        quiet: bool,
        format: OutputFormat,
    },
    /// Run a weighted Japanese/English BM25 full-text query against the per-bundle search index
    /// for `bundle` (or the current working directory `.` when `None`), automatically building or
    /// rebuilding the index under the platform cache directory when missing or stale unless
    /// `no_index == true` (staying strictly read-only), emitting at most `limit` ranked
    /// `<bundle-relative-path>: <snippet>` lines (with `[[ ]]` markers in text mode, or JSON
    /// `"matches"` offsets in JSON mode), optionally printing query tokenization and per-token hit
    /// counts on stderr before the summary when `explain == true`, and suppressing the explanation
    /// and stderr summary when `quiet == true`.
    Search {
        bundle: Option<PathBuf>,
        query: String,
        limit: NonZeroUsize,
        no_index: bool,
        explain: bool,
        quiet: bool,
        format: OutputFormat,
    },
    /// Display global CLI usage (`topic == None`) or subcommand-specific help
    /// (`topic == Some(...)`) without accessing the filesystem or resolving the current working
    /// directory.
    Help { topic: Option<HelpTopic> },
    /// Display the installed `okfq` semantic version (`okfq <version>`) without accessing the
    /// filesystem or resolving the current working directory.
    Version,
}

impl Command {
    /// Returns the canonical lowercase subcommand name for diagnostics and JSON output envelopes.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Deadlinks { .. } => "deadlinks",
            Self::Validate { .. } => "validate",
            Self::Format { .. } => "format",
            Self::Find { .. } => "find",
            Self::Links { .. } => "links",
            Self::Toc { .. } => "toc",
            Self::Index { .. } => "index",
            Self::Search { .. } => "search",
            Self::Help { .. } => "help",
            Self::Version => "version",
        }
    }

    /// Returns the selected [`OutputFormat`] (`Text` for `help` and `version`).
    #[must_use]
    pub const fn output_format(&self) -> OutputFormat {
        match self {
            Self::Deadlinks { format, .. }
            | Self::Validate { format, .. }
            | Self::Format { format, .. }
            | Self::Find { format, .. }
            | Self::Links { format, .. }
            | Self::Toc { format, .. }
            | Self::Index { format, .. }
            | Self::Search { format, .. } => *format,
            Self::Help { .. } | Self::Version => OutputFormat::Text,
        }
    }
}

/// Error context returned by [`parse_args_with_context`] so the CLI adapter can emit a structured
/// JSON error object on stderr when `--format json` was requested on a domain subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseUsageError {
    /// Recognized domain subcommand name if one was provided before parsing failed.
    pub command: Option<&'static str>,
    /// Output format active for error rendering (`Json` only when a domain subcommand was invoked
    /// with `--format json` or `--format=json`).
    pub format: OutputFormat,
    /// Underlying typed usage error.
    pub error: UsageError,
}

/// Specific reason a `search --limit <n>` value is invalid (`docs/behaviors/search.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitErrorKind {
    /// The value was empty.
    Empty,
    /// The value was `0`.
    Zero,
    /// The value was a negative integer.
    Negative,
    /// The value overflowed the supported positive integer range (`usize`).
    Overflow,
    /// The value was not a positive base-10 integer.
    NotAnInteger,
}

impl fmt::Display for LimitErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("value is empty"),
            Self::Zero => f.write_str("value must be at least 1"),
            Self::Negative => f.write_str("value must not be negative"),
            Self::Overflow => f.write_str("value exceeds supported integer range"),
            Self::NotAnInteger => f.write_str("value is not a positive base-10 integer"),
        }
    }
}

/// Typed CLI argument-parsing error for invalid invocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageError {
    /// No subcommand was provided after the program name.
    MissingCommand,
    /// An unrecognized subcommand was provided.
    UnknownCommand { command: String },
    /// An unrecognized subcommand topic was passed to `okfq help <topic>`.
    UnknownHelpTopic { topic: String },
    /// `--bundle` was provided without a following `<path>` argument.
    MissingBundlePath,
    /// `--bundle` was provided more than once.
    DuplicateBundleFlag,
    /// Both `--bundle <path>` and a positional `<bundle>` were provided.
    ConflictingBundle { positional: String },
    /// Two mutually exclusive flags or options were provided together (for example, `--list` with
    /// `--bundle`, positional `<bundle>`, `--force`, or `--prune`).
    ConflictingOptions {
        first: &'static str,
        second: &'static str,
    },
    /// `--check` was provided more than once.
    DuplicateCheckFlag,
    /// A value-taking flag was provided without a following argument.
    MissingFlagValue { flag: &'static str },
    /// A single-occurrence flag was provided more than once.
    DuplicateFlag { flag: &'static str },
    /// A UTF-8 text flag received a non-UTF-8 argument value.
    NonUtf8FlagValue { flag: &'static str, value: String },
    /// `--format <fmt>` was neither `text` nor `json`.
    InvalidFormat { value: String },
    /// `--limit <n>` on `search` was not a positive base-10 integer within `usize` range.
    InvalidLimit { value: String, kind: LimitErrorKind },
    /// The required `<concept>` positional argument for `links` was omitted.
    MissingConcept,
    /// Zero query positional arguments were provided to `search`.
    MissingQuery,
    /// One or more query positional arguments were provided to `search`, but their space-joined
    /// string was empty or contained only Unicode whitespace characters.
    WhitespaceOnlyQuery,
    /// More positional arguments were provided than the subcommand accepts.
    ExtraPositionalArgument {
        argument: String,
        expected: &'static str,
    },
    /// A UTF-8 positional argument received a non-UTF-8 value.
    NonUtf8PositionalArgument { name: &'static str, value: String },
    /// An unrecognized flag or positional argument was provided after the subcommand.
    UnexpectedArgument { argument: String },
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCommand => f.write_str("missing subcommand"),
            Self::UnknownCommand { command } => {
                write!(
                    f,
                    "unknown subcommand '{command}' (expected 'deadlinks', 'validate', 'format', 'find', 'links', 'toc', 'index', 'search', 'help', or 'version')"
                )
            }
            Self::UnknownHelpTopic { topic } => {
                write!(
                    f,
                    "unknown help topic '{topic}' (expected 'deadlinks', 'validate', 'format', 'find', 'links', 'toc', 'index', 'search', 'help', or 'version')"
                )
            }
            Self::MissingBundlePath => f.write_str("missing value for --bundle path"),
            Self::DuplicateBundleFlag => f.write_str("duplicate --bundle path option"),
            Self::ConflictingBundle { positional } => write!(
                f,
                "cannot specify both --bundle and positional <bundle> '{positional}'"
            ),
            Self::ConflictingOptions { first, second } => {
                write!(f, "cannot combine {first} and {second}")
            }
            Self::DuplicateCheckFlag => f.write_str("duplicate --check option"),
            Self::MissingFlagValue { flag } => write!(f, "missing value for {flag}"),
            Self::DuplicateFlag { flag } => write!(f, "duplicate {flag} option"),
            Self::NonUtf8FlagValue { flag, value } => {
                write!(f, "non-UTF-8 value '{value}' for {flag}")
            }
            Self::InvalidFormat { value } => {
                write!(
                    f,
                    "invalid --format value '{value}': expected 'text' or 'json'"
                )
            }
            Self::InvalidLimit { value, kind } => write!(
                f,
                "invalid --limit value '{value}': expected a positive base-10 integer >= 1 ({kind})"
            ),
            Self::MissingConcept => f.write_str("missing required <concept> positional argument"),
            Self::MissingQuery => f.write_str("missing required <query> positional argument"),
            Self::WhitespaceOnlyQuery => f.write_str(
                "empty or whitespace-only <query> argument (expected non-empty search text)",
            ),
            Self::ExtraPositionalArgument { argument, expected } => write!(
                f,
                "unexpected extra positional argument '{argument}' (expected {expected})"
            ),
            Self::NonUtf8PositionalArgument { name, value } => {
                write!(f, "non-UTF-8 value '{value}' for {name}")
            }
            Self::UnexpectedArgument { argument } => {
                write!(f, "unexpected argument '{argument}'")
            }
        }
    }
}

impl Error for UsageError {}

/// Parses process arguments (`argv`, including `argv[0]`) and returns either a parsed [`Command`]
/// or a [`ParseUsageError`] retaining the domain subcommand name and whether `--format json` was
/// requested so error rendering can emit a structured JSON error object on stderr.
pub fn parse_args_with_context<I>(args: I) -> Result<Command, ParseUsageError>
where
    I: IntoIterator<Item = OsString>,
{
    let argv: Vec<OsString> = args.into_iter().collect();
    match parse_args_inner(argv.iter().cloned()) {
        Ok(command) => Ok(command),
        Err(error) => {
            let (command, format) = detect_error_context(&argv);
            Err(ParseUsageError {
                command,
                format,
                error,
            })
        }
    }
}

/// Parses process arguments (`argv`, including `argv[0]`) into a [`Command`], returning the raw
/// [`UsageError`] on invalid invocations (used by unit tests).
#[cfg(test)]
pub fn parse_args<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    parse_args_with_context(args).map_err(|err| err.error)
}

fn parse_args_inner<I>(args: I) -> Result<Command, UsageError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut iter = args.into_iter().peekable();
    // Skip argv[0] (executable name) if present.
    let _program = iter.next();

    let Some(subcommand) = iter.next() else {
        return Err(UsageError::MissingCommand);
    };

    if is_help_flag(&subcommand) {
        parse_no_more_args(&mut iter)?;
        return Ok(Command::Help { topic: None });
    }

    if is_version_flag(&subcommand) {
        parse_no_more_args(&mut iter)?;
        return Ok(Command::Version);
    }

    if subcommand == OsStr::new("help") {
        return parse_help_args(&mut iter);
    }

    if subcommand == OsStr::new("version") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Version, &mut iter)? {
            return Ok(help);
        }
        parse_no_more_args(&mut iter)?;
        return Ok(Command::Version);
    }

    if subcommand == OsStr::new("deadlinks") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Deadlinks, &mut iter)? {
            return Ok(help);
        }
        parse_deadlinks_args(&mut iter)
    } else if subcommand == OsStr::new("validate") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Validate, &mut iter)? {
            return Ok(help);
        }
        parse_validate_args(&mut iter)
    } else if subcommand == OsStr::new("format") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Format, &mut iter)? {
            return Ok(help);
        }
        parse_format_args(&mut iter)
    } else if subcommand == OsStr::new("find") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Find, &mut iter)? {
            return Ok(help);
        }
        parse_find_args(&mut iter)
    } else if subcommand == OsStr::new("links") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Links, &mut iter)? {
            return Ok(help);
        }
        parse_links_args(&mut iter)
    } else if subcommand == OsStr::new("toc") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Toc, &mut iter)? {
            return Ok(help);
        }
        parse_toc_args(&mut iter)
    } else if subcommand == OsStr::new("index") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Index, &mut iter)? {
            return Ok(help);
        }
        parse_index_args(&mut iter)
    } else if subcommand == OsStr::new("search") {
        if let Some(help) = try_parse_subcommand_help(HelpTopic::Search, &mut iter)? {
            return Ok(help);
        }
        parse_search_args(&mut iter)
    } else {
        Err(UsageError::UnknownCommand {
            command: subcommand.to_string_lossy().into_owned(),
        })
    }
}

fn domain_subcommand_name(arg: &OsStr) -> Option<&'static str> {
    match arg.to_str()? {
        "deadlinks" => Some("deadlinks"),
        "validate" => Some("validate"),
        "format" => Some("format"),
        "find" => Some("find"),
        "links" => Some("links"),
        "toc" => Some("toc"),
        "index" => Some("index"),
        "search" => Some("search"),
        _ => None,
    }
}

fn is_value_flag_for(command: &str, arg: &OsStr) -> bool {
    if arg == OsStr::new("--bundle") {
        return true;
    }
    match command {
        "find" => matches!(
            arg.to_str(),
            Some("--tag" | "--type" | "--where" | "--match" | "--status" | "--trust")
        ),
        "links" => matches!(arg.to_str(), Some("--depth" | "--direction" | "--edge")),
        "toc" => arg == OsStr::new("--depth"),
        "index" => arg == OsStr::new("--remove"),
        "search" => arg == OsStr::new("--limit"),
        _ => false,
    }
}

fn detect_error_context(argv: &[OsString]) -> (Option<&'static str>, OutputFormat) {
    let Some(subcommand) = argv.get(1).and_then(|arg| domain_subcommand_name(arg)) else {
        return (None, OutputFormat::Text);
    };

    let Some(rest) = argv.get(2..) else {
        return (Some(subcommand), OutputFormat::Text);
    };

    if rest.first().is_some_and(|first| is_help_flag(first)) {
        return (Some(subcommand), OutputFormat::Text);
    }

    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        if subcommand == "search" && arg == OsStr::new("--") {
            break;
        }
        if arg == OsStr::new("--format") {
            let format = match iter.next() {
                Some(value) if value == OsStr::new("json") => OutputFormat::Json,
                _ => OutputFormat::Text,
            };
            return (Some(subcommand), format);
        }
        if let Some(value) = strip_flag_equals_prefix(arg, "--format=") {
            let format = if value == OsStr::new("json") {
                OutputFormat::Json
            } else {
                OutputFormat::Text
            };
            return (Some(subcommand), format);
        }
        if is_value_flag_for(subcommand, arg) {
            let _flag_value = iter.next();
        }
    }

    (Some(subcommand), OutputFormat::Text)
}

fn is_help_flag(arg: &OsStr) -> bool {
    arg == OsStr::new("--help") || arg == OsStr::new("-h")
}

fn is_version_flag(arg: &OsStr) -> bool {
    arg == OsStr::new("--version") || arg == OsStr::new("-V")
}

fn parse_no_more_args<I>(iter: &mut I) -> Result<(), UsageError>
where
    I: Iterator<Item = OsString>,
{
    if let Some(extra) = iter.next() {
        return Err(UsageError::UnexpectedArgument {
            argument: extra.to_string_lossy().into_owned(),
        });
    }
    Ok(())
}

fn parse_help_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let Some(arg) = iter.next() else {
        return Ok(Command::Help { topic: None });
    };

    if is_help_flag(&arg) {
        parse_no_more_args(iter)?;
        return Ok(Command::Help {
            topic: Some(HelpTopic::Help),
        });
    }

    if arg.as_encoded_bytes().starts_with(b"-") {
        return Err(UsageError::UnexpectedArgument {
            argument: arg.to_string_lossy().into_owned(),
        });
    }

    let Some(topic) = HelpTopic::from_os_str(&arg) else {
        return Err(UsageError::UnknownHelpTopic {
            topic: arg.to_string_lossy().into_owned(),
        });
    };

    parse_no_more_args(iter)?;
    Ok(Command::Help { topic: Some(topic) })
}

fn try_parse_subcommand_help<I>(
    topic: HelpTopic,
    iter: &mut Peekable<I>,
) -> Result<Option<Command>, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let Some(first) = iter.peek() else {
        return Ok(None);
    };
    if !is_help_flag(first) {
        return Ok(None);
    }
    let _flag = iter.next();
    parse_no_more_args(iter)?;
    Ok(Some(Command::Help { topic: Some(topic) }))
}

#[derive(Default)]
enum BundleSlot {
    #[default]
    None,
    Flag(PathBuf),
    Positional(PathBuf),
}

impl BundleSlot {
    fn into_option(self) -> Option<PathBuf> {
        match self {
            Self::None => None,
            Self::Flag(path) | Self::Positional(path) => Some(path),
        }
    }

    fn try_parse_flag<I>(&mut self, arg: &OsStr, iter: &mut I) -> Result<bool, UsageError>
    where
        I: Iterator<Item = OsString>,
    {
        if arg == OsStr::new("--bundle") {
            match self {
                Self::Flag(_) => return Err(UsageError::DuplicateBundleFlag),
                Self::Positional(pos) => {
                    return Err(UsageError::ConflictingBundle {
                        positional: pos.to_string_lossy().into_owned(),
                    });
                }
                Self::None => {}
            }
            let Some(path) = iter.next() else {
                return Err(UsageError::MissingBundlePath);
            };
            *self = Self::Flag(PathBuf::from(path));
            return Ok(true);
        }
        if let Some(path) = strip_flag_equals_prefix(arg, "--bundle=").map(PathBuf::from) {
            match self {
                Self::Flag(_) => return Err(UsageError::DuplicateBundleFlag),
                Self::Positional(pos) => {
                    return Err(UsageError::ConflictingBundle {
                        positional: pos.to_string_lossy().into_owned(),
                    });
                }
                Self::None => {}
            }
            *self = Self::Flag(path);
            return Ok(true);
        }
        Ok(false)
    }

    fn assign_positional(&mut self, arg: OsString) -> Result<(), UsageError> {
        if arg.as_encoded_bytes().starts_with(b"-") {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
        match self {
            Self::None => {
                *self = Self::Positional(PathBuf::from(arg));
                Ok(())
            }
            Self::Flag(_) => Err(UsageError::ConflictingBundle {
                positional: arg.to_string_lossy().into_owned(),
            }),
            Self::Positional(_) => Err(UsageError::ExtraPositionalArgument {
                argument: arg.to_string_lossy().into_owned(),
                expected: "at most one <bundle>",
            }),
        }
    }
}

fn try_parse_bool_flag(
    slot: &mut bool,
    arg: &OsStr,
    flag: &'static str,
) -> Result<bool, UsageError> {
    if arg == OsStr::new(flag) {
        if *slot {
            return Err(UsageError::DuplicateFlag { flag });
        }
        *slot = true;
        return Ok(true);
    }
    Ok(false)
}

fn try_parse_format_arg<I>(
    slot: &mut Option<OutputFormat>,
    arg: &OsStr,
    iter: &mut I,
) -> Result<bool, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let matches_separate = arg == OsStr::new("--format");
    let equals_value = if matches_separate {
        None
    } else {
        strip_flag_equals_prefix(arg, "--format=")
    };
    if !matches_separate && equals_value.is_none() {
        return Ok(false);
    }
    if slot.is_some() {
        return Err(UsageError::DuplicateFlag { flag: "--format" });
    }
    let raw = match equals_value {
        Some(value) => value,
        None => iter
            .next()
            .ok_or(UsageError::MissingFlagValue { flag: "--format" })?,
    };
    let text = os_string_to_utf8("--format", raw)?;
    let parsed = match text.as_str() {
        "text" => OutputFormat::Text,
        "json" => OutputFormat::Json,
        _ => return Err(UsageError::InvalidFormat { value: text }),
    };
    *slot = Some(parsed);
    Ok(true)
}

fn parse_deadlinks_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle = BundleSlot::None;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if bundle.try_parse_flag(&arg, iter)?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
            continue;
        }
        bundle.assign_positional(arg)?;
    }

    Ok(Command::Deadlinks {
        bundle: bundle.into_option(),
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_validate_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle = BundleSlot::None;
    let mut strict = false;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if bundle.try_parse_flag(&arg, iter)?
            || try_parse_bool_flag(&mut strict, &arg, "--strict")?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
            continue;
        }
        bundle.assign_positional(arg)?;
    }

    Ok(Command::Validate {
        bundle: bundle.into_option(),
        strict,
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_format_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle = BundleSlot::None;
    let mut check = false;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if bundle.try_parse_flag(&arg, iter)?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
            continue;
        }
        if arg == OsStr::new("--check") {
            if check {
                return Err(UsageError::DuplicateCheckFlag);
            }
            check = true;
        } else {
            bundle.assign_positional(arg)?;
        }
    }

    Ok(Command::Format {
        bundle: bundle.into_option(),
        check,
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_find_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle = BundleSlot::None;
    let mut query = RawFindQuery::default();
    let mut list_types = false;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if bundle.try_parse_flag(&arg, iter)?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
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
        if let Some(status) = take_utf8_flag_value(&arg, iter, "--status", "--status=")? {
            query.statuses.push(status);
            continue;
        }
        if assign_single_utf8_flag(&mut query.trust, &arg, iter, "--trust", "--trust=")? {
            continue;
        }
        if try_parse_bool_flag(&mut query.use_regex, &arg, "--regex")?
            || try_parse_bool_flag(&mut query.stale, &arg, "--stale")?
            || try_parse_bool_flag(&mut list_types, &arg, "--list-types")?
        {
            continue;
        }
        bundle.assign_positional(arg)?;
    }

    Ok(Command::Find {
        bundle: bundle.into_option(),
        query,
        list_types,
        quiet,
        format: format.unwrap_or_default(),
    })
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
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if try_parse_bundle_arg(&mut bundle, &arg, iter)?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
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
                expected: "a single <concept>",
            });
        }
        let value = arg
            .into_string()
            .map_err(|raw| UsageError::NonUtf8PositionalArgument {
                name: "<concept>",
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
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_toc_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle: Option<PathBuf> = None;
    let mut subdir: Option<String> = None;
    let mut depth: Option<String> = None;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if try_parse_bundle_arg(&mut bundle, &arg, iter)?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
            continue;
        }
        if assign_single_utf8_flag(&mut depth, &arg, iter, "--depth", "--depth=")? {
            continue;
        }
        if arg.as_encoded_bytes().starts_with(b"-") {
            return Err(UsageError::UnexpectedArgument {
                argument: arg.to_string_lossy().into_owned(),
            });
        }
        if subdir.is_some() {
            return Err(UsageError::ExtraPositionalArgument {
                argument: arg.to_string_lossy().into_owned(),
                expected: "at most one <subdir>",
            });
        }
        let value = arg
            .into_string()
            .map_err(|raw| UsageError::NonUtf8PositionalArgument {
                name: "<subdir>",
                value: raw.to_string_lossy().into_owned(),
            })?;
        subdir = Some(value);
    }

    Ok(Command::Toc {
        bundle,
        query: RawTocQuery { subdir, depth },
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_index_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut bundle = BundleSlot::None;
    let mut force = false;
    let mut list = false;
    let mut remove: Option<PathBuf> = None;
    let mut prune = false;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;

    while let Some(arg) = iter.next() {
        if bundle.try_parse_flag(&arg, iter)?
            || try_parse_bool_flag(&mut force, &arg, "--force")?
            || try_parse_bool_flag(&mut list, &arg, "--list")?
            || try_parse_bool_flag(&mut prune, &arg, "--prune")?
            || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
            || try_parse_format_arg(&mut format, &arg, iter)?
        {
            continue;
        }
        if arg == OsStr::new("--remove") {
            if remove.is_some() {
                return Err(UsageError::DuplicateFlag { flag: "--remove" });
            }
            let Some(path) = iter.next() else {
                return Err(UsageError::MissingFlagValue { flag: "--remove" });
            };
            remove = Some(PathBuf::from(path));
            continue;
        }
        if let Some(path) = strip_flag_equals_prefix(&arg, "--remove=").map(PathBuf::from) {
            if remove.is_some() {
                return Err(UsageError::DuplicateFlag { flag: "--remove" });
            }
            remove = Some(path);
            continue;
        }
        bundle.assign_positional(arg)?;
    }

    if list && prune {
        return Err(UsageError::ConflictingOptions {
            first: "--list",
            second: "--prune",
        });
    }
    let cache_mode = if list {
        Some(("--list", IndexMode::List))
    } else if prune {
        Some(("--prune", IndexMode::Prune))
    } else {
        None
    };
    let cache_mode = match (cache_mode, remove) {
        (Some((first, _)), Some(_)) => {
            return Err(UsageError::ConflictingOptions {
                first,
                second: "--remove",
            });
        }
        (None, Some(bundle)) => Some(("--remove", IndexMode::Remove { bundle })),
        (mode, None) => mode,
    };

    let mode = if let Some((mode_flag, mode)) = cache_mode {
        match &bundle {
            BundleSlot::Flag(_) => {
                return Err(UsageError::ConflictingOptions {
                    first: mode_flag,
                    second: "--bundle",
                });
            }
            BundleSlot::Positional(_) => {
                return Err(UsageError::ConflictingOptions {
                    first: mode_flag,
                    second: "positional <bundle>",
                });
            }
            BundleSlot::None => {}
        }
        if force {
            return Err(UsageError::ConflictingOptions {
                first: mode_flag,
                second: "--force",
            });
        }
        mode
    } else {
        IndexMode::Build {
            bundle: bundle.into_option(),
            force,
        }
    };

    Ok(Command::Index {
        mode,
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_search_args<I>(iter: &mut I) -> Result<Command, UsageError>
where
    I: Iterator<Item = OsString>,
{
    let mut flag_bundle: Option<PathBuf> = None;
    let mut raw_limit: Option<String> = None;
    let mut no_index = false;
    let mut explain = false;
    let mut quiet = false;
    let mut format: Option<OutputFormat> = None;
    let mut positionals: Vec<OsString> = Vec::new();
    let mut end_of_options = false;

    while let Some(arg) = iter.next() {
        if !end_of_options {
            if arg == OsStr::new("--") {
                end_of_options = true;
                continue;
            }
            if try_parse_bundle_arg(&mut flag_bundle, &arg, iter)?
                || try_parse_bool_flag(&mut no_index, &arg, "--no-index")?
                || try_parse_bool_flag(&mut explain, &arg, "--explain")?
                || try_parse_bool_flag(&mut quiet, &arg, "--quiet")?
                || try_parse_format_arg(&mut format, &arg, iter)?
            {
                continue;
            }
            if assign_single_utf8_flag(&mut raw_limit, &arg, iter, "--limit", "--limit=")? {
                continue;
            }
            if arg.as_encoded_bytes().starts_with(b"-") {
                return Err(UsageError::UnexpectedArgument {
                    argument: arg.to_string_lossy().into_owned(),
                });
            }
        }

        positionals.push(arg);
    }

    // Validate `--limit` before `<query>` presence/emptiness so `invalid --limit` takes precedence
    // over `missing query` / `whitespace-only query` per `docs/behaviors/search.md`.
    let limit = match raw_limit {
        Some(raw) => parse_search_limit(&raw)?,
        None => DEFAULT_SEARCH_LIMIT,
    };

    let mut pos_iter = positionals.into_iter();
    let Some(first) = pos_iter.next() else {
        return Err(UsageError::MissingQuery);
    };

    let (bundle, raw_query) = match pos_iter.next() {
        None => (flag_bundle, first),
        Some(second) => {
            if let Some(extra) = pos_iter.next() {
                return Err(UsageError::ExtraPositionalArgument {
                    argument: extra.to_string_lossy().into_owned(),
                    expected: "[<bundle>] <query>",
                });
            }
            if flag_bundle.is_some() {
                return Err(UsageError::ConflictingBundle {
                    positional: first.to_string_lossy().into_owned(),
                });
            }
            (Some(PathBuf::from(first)), second)
        }
    };

    let query = raw_query
        .into_string()
        .map_err(|raw| UsageError::NonUtf8PositionalArgument {
            name: "<query>",
            value: raw.to_string_lossy().into_owned(),
        })?;
    if query.chars().all(char::is_whitespace) {
        return Err(UsageError::WhitespaceOnlyQuery);
    }

    Ok(Command::Search {
        bundle,
        query,
        limit,
        no_index,
        explain,
        quiet,
        format: format.unwrap_or_default(),
    })
}

fn parse_search_limit(raw: &str) -> Result<NonZeroUsize, UsageError> {
    let invalid = |kind| UsageError::InvalidLimit {
        value: raw.to_owned(),
        kind,
    };

    if raw.is_empty() {
        return Err(invalid(LimitErrorKind::Empty));
    }

    if let Some(digits) = raw.strip_prefix('-') {
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid(LimitErrorKind::NotAnInteger));
        }
        return Err(invalid(LimitErrorKind::Negative));
    }

    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid(LimitErrorKind::NotAnInteger));
    }

    match raw.parse::<usize>() {
        Ok(value) => NonZeroUsize::new(value).ok_or_else(|| invalid(LimitErrorKind::Zero)),
        Err(err) if *err.kind() == IntErrorKind::PosOverflow => {
            Err(invalid(LimitErrorKind::Overflow))
        }
        Err(_) => Err(invalid(LimitErrorKind::NotAnInteger)),
    }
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
    use std::num::NonZeroUsize;
    use std::path::PathBuf;

    use okfq::{RawFindQuery, RawLinksQuery, RawTocQuery};

    use super::{
        Command, DEFAULT_SEARCH_LIMIT, IndexMode, LimitErrorKind, OutputFormat, ParseUsageError,
        USAGE_HINT, UsageError, parse_args, parse_args_with_context,
    };
    use crate::cli::help::HelpTopic;

    fn os_args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_deadlinks_with_omitted_and_explicit_bundle_forms() {
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks"])),
            Ok(Command::Deadlinks {
                bundle: None,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", "docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle=./docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("./docs")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", ""])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle="])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", ""])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--quiet"])),
            Ok(Command::Deadlinks {
                bundle: None,
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--quiet", "docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "docs", "--quiet"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "deadlinks",
                "--bundle",
                "docs",
                "--quiet",
            ])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: true,
                format: OutputFormat::Text,
            })
        );
    }

    #[test]
    fn parses_validate_with_omitted_and_explicit_bundle_forms() {
        assert_eq!(
            parse_args(os_args(&["okfq", "validate"])),
            Ok(Command::Validate {
                bundle: None,
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", "docs"])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle=./docs"])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("./docs")),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", ""])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("")),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle="])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("")),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "docs"])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--strict"])),
            Ok(Command::Validate {
                bundle: None,
                strict: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--quiet"])),
            Ok(Command::Validate {
                bundle: None,
                strict: false,
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "validate", "--strict", "docs", "--quiet"
            ])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
                strict: true,
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "validate", "--quiet", "--bundle", "docs", "--strict",
            ])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
                strict: true,
                quiet: true,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check"])),
            Ok(Command::Format {
                bundle: None,
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle=./docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--bundle", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle=./docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "--bundle=./docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("./docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", ""])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("")),
                check: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle="])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("")),
                check: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--check", "docs"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--quiet", "docs", "--check"])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: true,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("deadlinks"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from(raw_path)),
                quiet: false,
                format: OutputFormat::Text,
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
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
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
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("validate"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from(raw_path)),
                strict: false,
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("format"),
                OsString::from("--check"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Format {
                bundle: Some(PathBuf::from(raw_path)),
                check: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
    }

    #[test]
    fn usage_hint_and_usage_errors_are_single_line_and_bare_missing_subcommand_is_exact() {
        assert_eq!(
            USAGE_HINT,
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details."
        );
        assert!(!USAGE_HINT.contains('\n'));
        assert!(!USAGE_HINT.contains('\r'));

        assert_eq!(UsageError::MissingCommand.to_string(), "missing subcommand");

        let unknown_topic = UsageError::UnknownHelpTopic {
            topic: "frobnicate".into(),
        };
        let topic_text = unknown_topic.to_string();
        assert!(!topic_text.contains('\n'));
        assert!(topic_text.contains("'frobnicate'"));
        for valid in [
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
            assert!(topic_text.contains(valid));
        }

        let all_variants = [
            UsageError::MissingCommand,
            UsageError::UnknownCommand {
                command: "bogus".into(),
            },
            UsageError::UnknownHelpTopic {
                topic: "frobnicate".into(),
            },
            UsageError::MissingBundlePath,
            UsageError::DuplicateBundleFlag,
            UsageError::ConflictingBundle {
                positional: "docs".into(),
            },
            UsageError::DuplicateCheckFlag,
            UsageError::MissingFlagValue { flag: "--limit" },
            UsageError::DuplicateFlag { flag: "--force" },
            UsageError::NonUtf8FlagValue {
                flag: "--tag",
                value: "bad".into(),
            },
            UsageError::InvalidLimit {
                value: "0".into(),
                kind: LimitErrorKind::Zero,
            },
            UsageError::MissingConcept,
            UsageError::MissingQuery,
            UsageError::WhitespaceOnlyQuery,
            UsageError::ExtraPositionalArgument {
                argument: "extra".into(),
                expected: "a single <concept>",
            },
            UsageError::NonUtf8PositionalArgument {
                name: "<concept>",
                value: "bad".into(),
            },
            UsageError::UnexpectedArgument {
                argument: "docs".into(),
            },
        ];
        for variant in all_variants {
            let rendered = variant.to_string();
            assert!(!rendered.is_empty());
            assert!(
                !rendered.contains('\n'),
                "UsageError display must be a single line: {rendered:?}"
            );
            assert!(
                !rendered.contains('\r'),
                "UsageError display must not contain CR: {rendered:?}"
            );
        }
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
            parse_args(os_args(&["okfq", "validate", "--strict", "--strict"])),
            Err(UsageError::DuplicateFlag { flag: "--strict" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--strict=true"])),
            Err(UsageError::UnexpectedArgument {
                argument: "--strict=true".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--strict="])),
            Err(UsageError::UnexpectedArgument {
                argument: "--strict=".into(),
            })
        );
        for subcommand in [
            "deadlinks",
            "format",
            "find",
            "links",
            "toc",
            "index",
            "search",
            "help",
            "version",
        ] {
            assert_eq!(
                parse_args(os_args(&["okfq", subcommand, "--strict"])),
                Err(UsageError::UnexpectedArgument {
                    argument: "--strict".into(),
                }),
                "{subcommand} must reject --strict"
            );
        }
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
            parse_args(os_args(&["okfq", "deadlinks", "docs", "extra"])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "extra".into(),
                expected: "at most one <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "docs", "extra"])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "extra".into(),
                expected: "at most one <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "docs", "extra"])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "extra".into(),
                expected: "at most one <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", "docs", "extra"])),
            Err(UsageError::ConflictingBundle {
                positional: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "docs", "--bundle", "other"])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "--bundle", "docs", "extra"])),
            Err(UsageError::ConflictingBundle {
                positional: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "validate", "docs", "--bundle=other"])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "format", "--bundle", "docs", "extra"])),
            Err(UsageError::ConflictingBundle {
                positional: "extra".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "format", "docs", "--check", "--bundle", "other"
            ])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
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
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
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
                "--status=draft",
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
                    statuses: vec!["stable".into(), "draft".into()],
                    trust: Some("human-reviewed".into()),
                    stale: true,
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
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
                    statuses: vec!["draft".into()],
                    trust: Some("unverified".into()),
                    ..RawFindQuery::default()
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // Positional `<bundle>` before, between, and after filter flags.
        assert_eq!(
            parse_args(os_args(&["okfq", "find", "./docs", "--type", "Behavior"])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("./docs")),
                query: RawFindQuery {
                    types: vec!["Behavior".into()],
                    ..RawFindQuery::default()
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "find", "--tag", "okfq", "./docs", "--stale"
            ])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("./docs")),
                query: RawFindQuery {
                    tags: vec!["okfq".into()],
                    stale: true,
                    ..RawFindQuery::default()
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // `--list-types` alone, with positional `<bundle>`, and combined with filter flags and `--quiet`.
        assert_eq!(
            parse_args(os_args(&["okfq", "find", "--list-types"])),
            Ok(Command::Find {
                bundle: None,
                query: RawFindQuery::default(),
                list_types: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "find", "docs", "--list-types"])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("docs")),
                query: RawFindQuery::default(),
                list_types: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "find",
                "--list-types",
                "--tag",
                "okfq",
                "docs",
                "--quiet",
            ])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("docs")),
                query: RawFindQuery {
                    tags: vec!["okfq".into()],
                    ..RawFindQuery::default()
                },
                list_types: true,
                quiet: true,
                format: OutputFormat::Text,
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
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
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
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("find"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Find {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawFindQuery::default(),
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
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
            (
                vec!["okfq", "find", "--list-types", "--list-types"],
                "--list-types",
            ),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("duplicate single flag must fail");
            assert_eq!(err, UsageError::DuplicateFlag { flag });
            assert!(err.to_string().contains(flag));
        }

        // Disallowed flags and conflicting/extra positional arguments on find.
        for (argv, bad_arg) in [
            (
                vec!["okfq", "find", "--now", "2026-06-30T00:00:00Z"],
                "--now",
            ),
            (vec!["okfq", "find", "--check"], "--check"),
            (vec!["okfq", "find", "--regex=true"], "--regex=true"),
            (vec!["okfq", "find", "--stale=true"], "--stale=true"),
            (
                vec!["okfq", "find", "--list-types=true"],
                "--list-types=true",
            ),
            (vec!["okfq", "find", "--json"], "--json"),
            (
                vec!["okfq", "find", "--bundle", "docs", "extra-positional"],
                "extra-positional",
            ),
            (
                vec!["okfq", "find", "docs", "extra-positional"],
                "extra-positional",
            ),
            (
                vec!["okfq", "find", "docs", "--list-types", "extra-positional"],
                "extra-positional",
            ),
            (vec!["okfq", "find", "docs", "--bundle", "other"], "docs"),
            (vec!["okfq", "--stale", "find"], "--stale"),
            (vec!["okfq", "--list-types", "find"], "--list-types"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("disallowed find arg must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' must name '{bad_arg}'"
            );
        }

        // Find-only flags rejected on deadlinks, validate, format, links, and toc.
        for subcommand in ["deadlinks", "validate", "format", "links", "toc"] {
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
                "--list-types",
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
                quiet: false,
                format: OutputFormat::Text,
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
                "--quiet",
            ])),
            Ok(Command::Links {
                bundle: Some(PathBuf::from("./docs")),
                query: RawLinksQuery {
                    concept: "use-cases/check-deadlinks.md".into(),
                    depth: Some("2".into()),
                    direction: Some("out".into()),
                    edge: Some("link".into()),
                },
                quiet: true,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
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
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // Non-UTF-8 `<concept>` fails with typed `NonUtf8PositionalArgument`.
        let concept_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("links"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 concept must fail");
        assert!(matches!(
            concept_err,
            UsageError::NonUtf8PositionalArgument {
                name: "<concept>",
                ..
            }
        ));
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
                expected: "a single <concept>",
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

    #[test]
    fn parses_toc_with_omitted_explicit_bundle_subdir_and_depth_in_any_order() {
        assert_eq!(
            parse_args(os_args(&["okfq", "toc"])),
            Ok(Command::Toc {
                bundle: None,
                query: RawTocQuery::default(),
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--bundle", "docs"])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("docs")),
                query: RawTocQuery::default(),
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--bundle=./docs", "--depth=0"])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("./docs")),
                query: RawTocQuery {
                    subdir: None,
                    depth: Some("0".into()),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "toc",
                "--bundle",
                "./docs",
                "constraints",
                "--depth",
                "1",
                "--quiet",
            ])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("./docs")),
                query: RawTocQuery {
                    subdir: Some("constraints".into()),
                    depth: Some("1".into()),
                },
                quiet: true,
                format: OutputFormat::Text,
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "toc",
                "--depth",
                "2",
                "./constraints/local/",
                "--bundle=./docs",
            ])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("./docs")),
                query: RawTocQuery {
                    subdir: Some("./constraints/local/".into()),
                    depth: Some("2".into()),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "/constraints", "--depth=0"])),
            Ok(Command::Toc {
                bundle: None,
                query: RawTocQuery {
                    subdir: Some("/constraints".into()),
                    depth: Some("0".into()),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // Negative `--depth -1`, empty `--depth=`, and empty `<subdir>` pass through to pure-core
        // query validation (`TocQuery::from_raw` / `resolve_toc_subdir`).
        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "", "--depth", "-1"])),
            Ok(Command::Toc {
                bundle: None,
                query: RawTocQuery {
                    subdir: Some(String::new()),
                    depth: Some("-1".into()),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--depth="])),
            Ok(Command::Toc {
                bundle: None,
                query: RawTocQuery {
                    subdir: None,
                    depth: Some(String::new()),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--bundle="])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("")),
                query: RawTocQuery::default(),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn toc_preserves_non_utf8_bundle_path_and_rejects_non_utf8_text_arguments() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_bundle_eq = OsStr::from_bytes(b"--bundle=dir-\xff-name");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("toc"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawTocQuery::default(),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("toc"),
                raw_bundle_eq.to_os_string(),
                OsString::from("constraints"),
            ]),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from(raw_path)),
                query: RawTocQuery {
                    subdir: Some("constraints".into()),
                    depth: None,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // Non-UTF-8 `<subdir>` fails with typed `NonUtf8PositionalArgument`.
        let subdir_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("toc"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 subdir must fail");
        assert!(matches!(
            subdir_err,
            UsageError::NonUtf8PositionalArgument {
                name: "<subdir>",
                ..
            }
        ));
        assert!(subdir_err.to_string().contains("<subdir>"));

        // Non-UTF-8 unknown flag fails as `UnexpectedArgument`.
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");
        let flag_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("toc"),
            raw_flag.to_os_string(),
        ])
        .expect_err("non-UTF-8 unknown flag must fail");
        assert!(matches!(flag_err, UsageError::UnexpectedArgument { .. }));

        // Non-UTF-8 extra positional fails as `ExtraPositionalArgument`.
        let extra_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("toc"),
            OsString::from("constraints"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 extra positional must fail");
        assert!(matches!(
            extra_err,
            UsageError::ExtraPositionalArgument {
                expected: "at most one <subdir>",
                ..
            }
        ));

        // Non-UTF-8 `--depth` value fails with typed `NonUtf8FlagValue`.
        let depth_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("toc"),
            OsString::from("--depth"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 --depth value must fail");
        assert!(matches!(
            depth_err,
            UsageError::NonUtf8FlagValue {
                flag: "--depth",
                ..
            }
        ));
        assert!(depth_err.to_string().contains("--depth"));

        let depth_eq = OsStr::from_bytes(b"--depth=bad-\xff");
        let depth_eq_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("toc"),
            depth_eq.to_os_string(),
        ])
        .expect_err("non-UTF-8 --depth=value must fail");
        assert!(matches!(
            depth_eq_err,
            UsageError::NonUtf8FlagValue {
                flag: "--depth",
                ..
            }
        ));
    }

    #[test]
    fn rejects_invalid_toc_usage_and_other_subcommand_flags() {
        // Extra positional argument.
        let extra = parse_args(os_args(&[
            "okfq",
            "toc",
            "--bundle",
            "docs",
            "constraints",
            "behaviors",
        ]))
        .expect_err("extra positional must fail");
        assert_eq!(
            extra,
            UsageError::ExtraPositionalArgument {
                argument: "behaviors".into(),
                expected: "at most one <subdir>",
            }
        );
        assert!(extra.to_string().contains("behaviors"));
        assert!(extra.to_string().contains("positional"));
        assert!(extra.to_string().contains("<subdir>"));

        // Missing flag values.
        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        let missing_depth =
            parse_args(os_args(&["okfq", "toc", "--depth"])).expect_err("missing --depth value");
        assert_eq!(
            missing_depth,
            UsageError::MissingFlagValue { flag: "--depth" }
        );
        assert!(missing_depth.to_string().contains("--depth"));

        // Duplicate single-occurrence flags.
        assert_eq!(
            parse_args(os_args(&["okfq", "toc", "--bundle", "a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        for argv in [
            vec!["okfq", "toc", "--depth", "0", "--depth", "1"],
            vec!["okfq", "toc", "--depth=0", "--depth=1"],
            vec!["okfq", "toc", "constraints", "--depth", "0", "--depth=2"],
        ] {
            let err = parse_args(os_args(&argv)).expect_err("duplicate --depth must fail");
            assert_eq!(err, UsageError::DuplicateFlag { flag: "--depth" });
            assert!(err.to_string().contains("--depth"));
        }

        // Unknown flags and flags belonging only to other subcommands.
        for (argv, bad_arg) in [
            (vec!["okfq", "toc", "--unknown"], "--unknown"),
            (vec!["okfq", "toc", "-d"], "-d"),
            (vec!["okfq", "toc", "--"], "--"),
            (vec!["okfq", "toc", "--check"], "--check"),
            (vec!["okfq", "toc", "--direction", "out"], "--direction"),
            (vec!["okfq", "toc", "--direction=both"], "--direction=both"),
            (vec!["okfq", "toc", "--edge", "link"], "--edge"),
            (vec!["okfq", "toc", "--edge=all"], "--edge=all"),
            (vec!["okfq", "toc", "--json"], "--json"),
            (vec!["okfq", "toc", "--write"], "--write"),
            (vec!["okfq", "--depth", "1", "toc"], "--depth"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("disallowed toc arg must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' must name '{bad_arg}'"
            );
        }
    }

    #[test]
    fn parses_global_and_subcommand_help_forms_for_all_ten_subcommands() {
        for argv in [
            vec!["okfq", "help"],
            vec!["okfq", "--help"],
            vec!["okfq", "-h"],
        ] {
            assert_eq!(
                parse_args(os_args(&argv)),
                Ok(Command::Help { topic: None }),
                "expected global help for {argv:?}"
            );
        }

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
            assert_eq!(
                parse_args(os_args(&["okfq", "help", name])),
                Ok(Command::Help { topic: Some(topic) }),
                "expected subcommand help for `okfq help {name}`"
            );
            assert_eq!(
                parse_args(os_args(&["okfq", name, "--help"])),
                Ok(Command::Help { topic: Some(topic) }),
                "expected subcommand help for `okfq {name} --help`"
            );
            assert_eq!(
                parse_args(os_args(&["okfq", name, "-h"])),
                Ok(Command::Help { topic: Some(topic) }),
                "expected subcommand help for `okfq {name} -h`"
            );
        }

        // Value-taking flags on `find` still accept `--help` / `-h` as flag values rather than
        // intercepting them as help requests.
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "find", "--match", "--help", "--tag", "-h"
            ])),
            Ok(Command::Find {
                bundle: None,
                query: RawFindQuery {
                    tags: vec!["-h".into()],
                    match_pattern: Some("--help".into()),
                    ..RawFindQuery::default()
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
    }

    #[test]
    fn rejects_unknown_help_topics_and_invalid_help_arguments() {
        // Unknown topics passed to `okfq help <unknown>` (including empty and case-mismatched).
        for unknown in [
            "unknown",
            "",
            "DEADLINKS",
            "INDEX",
            "SEARCH",
            "Help",
            "VERSION",
            "Version",
        ] {
            let err = parse_args(os_args(&["okfq", "help", unknown]))
                .expect_err("unknown help topic must fail");
            assert_eq!(
                err,
                UsageError::UnknownHelpTopic {
                    topic: unknown.into(),
                }
            );
            assert!(err.to_string().contains(&format!("'{unknown}'")));
        }

        // Unknown subcommands before `--help` or `-h`.
        for unknown in [
            "unknown",
            "",
            "DEADLINKS",
            "INDEX",
            "SEARCH",
            "VERSION",
            "Version",
            "-v",
        ] {
            for flag in ["--help", "-h"] {
                let err = parse_args(os_args(&["okfq", unknown, flag]))
                    .expect_err("unknown subcommand before help flag must fail");
                assert_eq!(
                    err,
                    UsageError::UnknownCommand {
                        command: unknown.into(),
                    }
                );
                assert!(err.to_string().contains(&format!("'{unknown}'")));
            }
        }

        // Extra arguments or flags on any help invocation.
        for (argv, bad_arg) in [
            (vec!["okfq", "help", "deadlinks", "extra"], "extra"),
            (vec!["okfq", "help", "help", "extra"], "extra"),
            (vec!["okfq", "help", "version", "extra"], "extra"),
            (vec!["okfq", "help", "--bundle", "./docs"], "--bundle"),
            (vec!["okfq", "help", "--unknown"], "--unknown"),
            (vec!["okfq", "help", "--version"], "--version"),
            (vec!["okfq", "help", "-V"], "-V"),
            (vec!["okfq", "help", "-"], "-"),
            (vec!["okfq", "help", "--"], "--"),
            (vec!["okfq", "help", "--help=foo"], "--help=foo"),
            (vec!["okfq", "help", "deadlinks", "--help"], "--help"),
            (vec!["okfq", "help", "deadlinks", "-h"], "-h"),
            (vec!["okfq", "help", "help", "--help"], "--help"),
            (vec!["okfq", "help", "version", "--help"], "--help"),
            (vec!["okfq", "help", "version", "-h"], "-h"),
            (vec!["okfq", "help", "--help", "extra"], "extra"),
            (vec!["okfq", "help", "-h", "extra"], "extra"),
            (vec!["okfq", "--help", "extra"], "extra"),
            (vec!["okfq", "-h", "extra"], "extra"),
            (vec!["okfq", "--help", "deadlinks"], "deadlinks"),
            (vec!["okfq", "--help", "--help"], "--help"),
            (vec!["okfq", "-h", "-h"], "-h"),
            (vec!["okfq", "--help", "-h"], "-h"),
            (vec!["okfq", "--help", "--version"], "--version"),
            (vec!["okfq", "-h", "-V"], "-V"),
            (vec!["okfq", "--help=foo"], "--help=foo"),
            (vec!["okfq", "deadlinks", "--help", "extra"], "extra"),
            (
                vec!["okfq", "deadlinks", "-h", "--bundle", "./docs"],
                "--bundle",
            ),
            (
                vec!["okfq", "deadlinks", "--bundle", "./docs", "--help"],
                "--help",
            ),
            (vec!["okfq", "deadlinks", "--bundle", "./docs", "-h"], "-h"),
            (vec!["okfq", "deadlinks", "--help=foo"], "--help=foo"),
            (vec!["okfq", "validate", "--help", "extra"], "extra"),
            (vec!["okfq", "format", "--check", "--help"], "--help"),
            (vec!["okfq", "format", "--help", "--check"], "--check"),
            (vec!["okfq", "find", "--tag", "okfq", "--help"], "--help"),
            (vec!["okfq", "find", "-h", "--stale"], "--stale"),
            (
                vec!["okfq", "links", "actors/developer", "--help"],
                "--help",
            ),
            (
                vec!["okfq", "links", "--help", "actors/developer"],
                "actors/developer",
            ),
            (vec!["okfq", "toc", "constraints", "--help"], "--help"),
            (vec!["okfq", "toc", "-h", "--depth", "0"], "--depth"),
            (vec!["okfq", "version", "--help", "extra"], "extra"),
            (vec!["okfq", "version", "-h", "extra"], "extra"),
            (
                vec!["okfq", "version", "--help", "--bundle", "./docs"],
                "--bundle",
            ),
            (
                vec!["okfq", "version", "-h", "--bundle", "./docs"],
                "--bundle",
            ),
            (vec!["okfq", "version", "--help=foo"], "--help=foo"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("invalid help invocation must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' for {argv:?} must name '{bad_arg}'"
            );
        }
    }

    #[test]
    fn parses_version_forms_case_sensitively_and_preserves_flag_values_on_other_subcommands() {
        for argv in [
            vec!["okfq", "version"],
            vec!["okfq", "--version"],
            vec!["okfq", "-V"],
        ] {
            assert_eq!(
                parse_args(os_args(&argv)),
                Ok(Command::Version),
                "expected Command::Version for {argv:?}"
            );
        }

        // Value-taking flags on other subcommands preserve `--version` and `-V` as values.
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "find",
                "--match",
                "--version",
                "--tag",
                "-V",
            ])),
            Ok(Command::Find {
                bundle: None,
                query: RawFindQuery {
                    tags: vec!["-V".into()],
                    match_pattern: Some("--version".into()),
                    ..RawFindQuery::default()
                },
                list_types: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--bundle", "--version"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("--version")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
    }

    #[test]
    fn rejects_case_mismatched_and_invalid_version_invocations() {
        // Case-mismatched or malformed top-level version forms are not version invocations.
        for bad_cmd in [
            "-v",
            "--VERSION",
            "VERSION",
            "Version",
            "--Version",
            "--version=0.1.0",
            "-V=0.1.0",
        ] {
            let err = parse_args(os_args(&["okfq", bad_cmd]))
                .expect_err("case-mismatched version form must fail");
            assert_eq!(
                err,
                UsageError::UnknownCommand {
                    command: bad_cmd.into(),
                }
            );
            assert!(err.to_string().contains(&format!("'{bad_cmd}'")));
        }

        // Extra arguments or flags on any version invocation.
        for (argv, bad_arg) in [
            (vec!["okfq", "version", "extra"], "extra"),
            (vec!["okfq", "--version", "extra"], "extra"),
            (vec!["okfq", "-V", "extra"], "extra"),
            (vec!["okfq", "version", "--bundle", "./docs"], "--bundle"),
            (vec!["okfq", "version", "--unknown"], "--unknown"),
            (vec!["okfq", "version", "--version"], "--version"),
            (vec!["okfq", "version", "-V"], "-V"),
            (vec!["okfq", "version", "-"], "-"),
            (vec!["okfq", "version", "--"], "--"),
            (vec!["okfq", "version", "--help", "extra"], "extra"),
            (vec!["okfq", "version", "-h", "extra"], "extra"),
            (
                vec!["okfq", "version", "--help", "--bundle", "./docs"],
                "--bundle",
            ),
            (
                vec!["okfq", "version", "-h", "--bundle", "./docs"],
                "--bundle",
            ),
            (vec!["okfq", "version", "--help=foo"], "--help=foo"),
            (vec!["okfq", "--version", "--help"], "--help"),
            (vec!["okfq", "--version", "-h"], "-h"),
            (vec!["okfq", "-V", "--help"], "--help"),
            (vec!["okfq", "-V", "-h"], "-h"),
            (vec!["okfq", "--version", "-V"], "-V"),
            (vec!["okfq", "-V", "--version"], "--version"),
            (vec!["okfq", "--version", "--version"], "--version"),
            (vec!["okfq", "-V", "-V"], "-V"),
            (vec!["okfq", "--version", "--bundle", "./docs"], "--bundle"),
            (vec!["okfq", "-V", "--bundle", "./docs"], "--bundle"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("invalid version invocation must fail");
            assert_eq!(
                err,
                UsageError::UnexpectedArgument {
                    argument: bad_arg.into(),
                },
                "unexpected error variant for {argv:?}"
            );
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' for {argv:?} must name '{bad_arg}'"
            );
        }

        // Top-level version flags are rejected as unexpected arguments on other subcommands.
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
        ] {
            for flag in ["--version", "-V"] {
                assert_eq!(
                    parse_args(os_args(&["okfq", subcommand, flag])),
                    Err(UsageError::UnexpectedArgument {
                        argument: flag.into(),
                    }),
                    "{subcommand} must reject {flag}"
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_version_arguments_without_panicking() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_extra = OsStr::from_bytes(b"extra-\xff");
        let raw_flag = OsStr::from_bytes(b"--flag-\xff");

        for argv in [
            vec![
                OsString::from("okfq"),
                OsString::from("version"),
                raw_extra.to_os_string(),
            ],
            vec![
                OsString::from("okfq"),
                OsString::from("version"),
                raw_flag.to_os_string(),
            ],
            vec![
                OsString::from("okfq"),
                OsString::from("--version"),
                raw_extra.to_os_string(),
            ],
            vec![
                OsString::from("okfq"),
                OsString::from("-V"),
                raw_extra.to_os_string(),
            ],
            vec![
                OsString::from("okfq"),
                OsString::from("version"),
                OsString::from("--help"),
                raw_extra.to_os_string(),
            ],
            vec![
                OsString::from("okfq"),
                OsString::from("version"),
                OsString::from("-h"),
                raw_extra.to_os_string(),
            ],
        ] {
            let err = parse_args(argv).expect_err("non-UTF-8 version arg must fail");
            assert!(matches!(err, UsageError::UnexpectedArgument { .. }));
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_help_topics_and_extra_arguments_without_panicking() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_topic = OsStr::from_bytes(b"topic-\xff");
        let raw_flag = OsStr::from_bytes(b"--flag-\xff");

        let topic_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("help"),
            raw_topic.to_os_string(),
        ])
        .expect_err("non-UTF-8 help topic must fail");
        assert!(matches!(topic_err, UsageError::UnknownHelpTopic { .. }));
        assert!(topic_err.to_string().contains("topic-"));

        let flag_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("help"),
            raw_flag.to_os_string(),
        ])
        .expect_err("non-UTF-8 help flag must fail");
        assert!(matches!(flag_err, UsageError::UnexpectedArgument { .. }));
        assert!(flag_err.to_string().contains("--flag-"));

        let cmd_err = parse_args(vec![
            OsString::from("okfq"),
            raw_topic.to_os_string(),
            OsString::from("--help"),
        ])
        .expect_err("non-UTF-8 unknown subcommand before --help must fail");
        assert!(matches!(cmd_err, UsageError::UnknownCommand { .. }));

        let extra_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("--help"),
            raw_topic.to_os_string(),
        ])
        .expect_err("non-UTF-8 extra arg after --help must fail");
        assert!(matches!(extra_err, UsageError::UnexpectedArgument { .. }));
    }

    #[test]
    fn parses_index_with_omitted_explicit_bundle_and_force_in_any_order() {
        assert_eq!(
            parse_args(os_args(&["okfq", "index"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: None,
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: None,
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle", "docs"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle=./docs"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("./docs")),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle", "docs", "--force"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "--bundle", "docs"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "--bundle=./docs"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("./docs")),
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle="])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("")),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "docs"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "docs", "--force"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "docs", "--quiet"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from("docs")),
                    force: true,
                },
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list"])),
            Ok(Command::Index {
                mode: IndexMode::List,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "index", "--quiet", "--list", "--format", "json"
            ])),
            Ok(Command::Index {
                mode: IndexMode::List,
                quiet: true,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune"])),
            Ok(Command::Index {
                mode: IndexMode::Prune,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--remove", "docs"])),
            Ok(Command::Index {
                mode: IndexMode::Remove {
                    bundle: PathBuf::from("docs"),
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "index",
                "--quiet",
                "--remove=docs",
                "--format",
                "json"
            ])),
            Ok(Command::Index {
                mode: IndexMode::Remove {
                    bundle: PathBuf::from("docs"),
                },
                quiet: true,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "index",
                "--format=json",
                "--prune",
                "--quiet",
            ])),
            Ok(Command::Index {
                mode: IndexMode::Prune,
                quiet: true,
                format: OutputFormat::Json,
            })
        );
    }

    #[test]
    fn rejects_invalid_index_usage_and_index_only_flags_on_other_subcommands() {
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "index", "--bundle", "a", "--bundle", "b"
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle=a", "--bundle=b"])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle", "docs", "other"])),
            Err(UsageError::ConflictingBundle {
                positional: "other".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "docs", "--bundle", "other"])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "docs", "extra"])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "extra".into(),
                expected: "at most one <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "--force"])),
            Err(UsageError::DuplicateFlag { flag: "--force" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "--list"])),
            Err(UsageError::DuplicateFlag { flag: "--list" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "--prune"])),
            Err(UsageError::DuplicateFlag { flag: "--prune" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--remove"])),
            Err(UsageError::MissingFlagValue { flag: "--remove" })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "index", "--remove", "a", "--remove", "b"
            ])),
            Err(UsageError::DuplicateFlag { flag: "--remove" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--remove=a", "--remove=b"])),
            Err(UsageError::DuplicateFlag { flag: "--remove" })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "--remove", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--remove",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "--remove", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--prune",
                second: "--remove",
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "index", "--remove", "docs", "--bundle", "docs"
            ])),
            Err(UsageError::ConflictingOptions {
                first: "--remove",
                second: "--bundle",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--remove", "docs", "other"])),
            Err(UsageError::ConflictingOptions {
                first: "--remove",
                second: "positional <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--remove", "docs", "--force"])),
            Err(UsageError::ConflictingOptions {
                first: "--remove",
                second: "--force",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "--prune"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--prune",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "--list"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--prune",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "--bundle", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--bundle",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--bundle=docs", "--list"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--bundle",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "positional <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "docs", "--list"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "positional <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--list", "--force"])),
            Err(UsageError::ConflictingOptions {
                first: "--list",
                second: "--force",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "--bundle", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--prune",
                second: "--bundle",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "docs"])),
            Err(UsageError::ConflictingOptions {
                first: "--prune",
                second: "positional <bundle>",
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--prune", "--force"])),
            Err(UsageError::ConflictingOptions {
                first: "--prune",
                second: "--force",
            })
        );
        assert_eq!(
            parse_args_with_context(os_args(&[
                "okfq", "index", "--list", "--bundle", "docs", "--format", "json",
            ])),
            Err(ParseUsageError {
                command: Some("index"),
                format: OutputFormat::Json,
                error: UsageError::ConflictingOptions {
                    first: "--list",
                    second: "--bundle",
                },
            })
        );

        for (argv, bad_arg) in [
            (vec!["okfq", "index", "--check"], "--check"),
            (vec!["okfq", "index", "--unknown"], "--unknown"),
            (vec!["okfq", "index", "--limit", "10"], "--limit"),
            (vec!["okfq", "index", "--json"], "--json"),
            (vec!["okfq", "index", "--force=true"], "--force=true"),
            (vec!["okfq", "index", "--list=true"], "--list=true"),
            (vec!["okfq", "index", "--prune=true"], "--prune=true"),
            (vec!["okfq", "index", "-f"], "-f"),
            (vec!["okfq", "index", "--"], "--"),
            (vec!["okfq", "index", "docs", "extra"], "extra"),
            (vec!["okfq", "index", "--bundle", "docs", "extra"], "extra"),
            (vec!["okfq", "index", "--help", "--force"], "--force"),
            (vec!["okfq", "index", "--force", "--help"], "--help"),
            (vec!["okfq", "index", "--help", "--list"], "--list"),
            (vec!["okfq", "index", "--list", "--help"], "--help"),
            (vec!["okfq", "index", "--help", "--prune"], "--prune"),
            (vec!["okfq", "index", "--prune", "--help"], "--help"),
            (vec!["okfq", "--force", "index"], "--force"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("invalid index usage must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' for {argv:?} must name '{bad_arg}'"
            );
        }

        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "search",
            "help",
            "version",
        ] {
            for flag in ["--force", "--list", "--prune"] {
                assert_eq!(
                    parse_args(os_args(&["okfq", subcommand, flag])),
                    Err(UsageError::UnexpectedArgument {
                        argument: flag.into(),
                    }),
                    "{subcommand} must reject {flag}"
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn index_preserves_non_utf8_bundle_and_rejects_non_utf8_unexpected_args() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_eq = OsStr::from_bytes(b"--bundle=dir-\xff-name");
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("index"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from(raw_path)),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("index"),
                OsString::from("--force"),
                raw_eq.to_os_string(),
            ]),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from(raw_path)),
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("index"),
                raw_path.to_os_string(),
            ]),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: Some(PathBuf::from(raw_path)),
                    force: false,
                },
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        let flag_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("index"),
            raw_flag.to_os_string(),
        ])
        .expect_err("non-UTF-8 unknown flag must fail");
        assert!(matches!(flag_err, UsageError::UnexpectedArgument { .. }));

        let extra_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("index"),
            OsString::from("docs"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 extra positional must fail");
        assert!(matches!(
            extra_err,
            UsageError::ExtraPositionalArgument { .. }
        ));
    }

    #[test]
    fn parses_search_with_flags_in_any_order_positional_bundle_and_double_dash() {
        assert_eq!(DEFAULT_SEARCH_LIMIT.get(), 20);

        assert_eq!(
            parse_args(os_args(&["okfq", "search", "validation"])),
            Ok(Command::Search {
                bundle: None,
                query: "validation".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--bundle",
                "./docs",
                "検索 engine",
                "--limit",
                "5",
                "--no-index",
                "--explain",
                "--quiet",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "検索 engine".into(),
                limit: NonZeroUsize::new(5).expect("5 is non-zero"),
                no_index: true,
                explain: true,
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "検索 engine bm25",
                "--limit=1",
                "--bundle=./docs",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "検索 engine bm25".into(),
                limit: NonZeroUsize::MIN,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        // Positional `<bundle> <query>` in exact order with flags in any position.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "./docs", "validation"])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "validation".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--limit",
                "5",
                "./docs",
                "検索 engine",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "検索 engine".into(),
                limit: NonZeroUsize::new(5).expect("5 is non-zero"),
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "./docs",
                "--limit=3",
                "--no-index",
                "validation",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "validation".into(),
                limit: NonZeroUsize::new(3).expect("3 is non-zero"),
                no_index: true,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--bundle",
                "./docs",
                "--limit",
                "20",
                "--",
                "--help -flag --limit 0",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("./docs")),
                query: "--help -flag --limit 0".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--", "--"])),
            Ok(Command::Search {
                bundle: None,
                query: "--".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "docs", "--", "-bar"])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("docs")),
                query: "-bar".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        // After `--`, `--quiet`, `--no-index`, and `--explain` are parsed as `<query>` rather than
        // as flags.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--", "--quiet"])),
            Ok(Command::Search {
                bundle: None,
                query: "--quiet".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--quiet", "--", "--quiet"])),
            Ok(Command::Search {
                bundle: None,
                query: "--quiet".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: true,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--", "--no-index"])),
            Ok(Command::Search {
                bundle: None,
                query: "--no-index".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--no-index",
                "--",
                "--no-index",
            ])),
            Ok(Command::Search {
                bundle: None,
                query: "--no-index".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: true,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--", "--explain"])),
            Ok(Command::Search {
                bundle: None,
                query: "--explain".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--explain", "--", "--explain"])),
            Ok(Command::Search {
                bundle: None,
                query: "--explain".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        // Punctuation and special characters are preserved verbatim as plain-text query.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "title:foo (a OR b) !!!"])),
            Ok(Command::Search {
                bundle: None,
                query: "title:foo (a OR b) !!!".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
    }

    #[test]
    fn rejects_invalid_search_limit_query_and_usage() {
        // Invalid `--limit` values (including precedence over missing/whitespace-only query).
        for (raw, expected_kind) in [
            ("", LimitErrorKind::Empty),
            ("0", LimitErrorKind::Zero),
            ("00", LimitErrorKind::Zero),
            ("-1", LimitErrorKind::Negative),
            ("-0", LimitErrorKind::Negative),
            (
                "99999999999999999999999999999999999",
                LimitErrorKind::Overflow,
            ),
            ("abc", LimitErrorKind::NotAnInteger),
            ("1.5", LimitErrorKind::NotAnInteger),
            ("+5", LimitErrorKind::NotAnInteger),
            (" 5", LimitErrorKind::NotAnInteger),
            ("-", LimitErrorKind::NotAnInteger),
            ("-abc", LimitErrorKind::NotAnInteger),
        ] {
            let err = parse_args(os_args(&["okfq", "search", "--limit", raw, "term"]))
                .expect_err("invalid --limit must fail");
            assert_eq!(
                err,
                UsageError::InvalidLimit {
                    value: raw.into(),
                    kind: expected_kind,
                }
            );
            let rendered = err.to_string();
            assert!(rendered.contains("--limit"));
            assert!(rendered.contains(&format!("'{raw}'")));

            // Equals form and missing-query precedence.
            let eq_arg = format!("--limit={raw}");
            let eq_err = parse_args(os_args(&["okfq", "search", &eq_arg]))
                .expect_err("invalid --limit= must fail before missing query");
            assert_eq!(
                eq_err,
                UsageError::InvalidLimit {
                    value: raw.into(),
                    kind: expected_kind,
                }
            );
        }

        // Missing query.
        for argv in [
            vec!["okfq", "search"],
            vec!["okfq", "search", "--bundle", "./docs"],
            vec!["okfq", "search", "--limit", "5"],
            vec!["okfq", "search", "--bundle", "./docs", "--"],
        ] {
            let err = parse_args(os_args(&argv)).expect_err("missing query must fail");
            assert_eq!(err, UsageError::MissingQuery);
            assert!(err.to_string().contains("<query>"));
        }

        // Whitespace-only query (ASCII and Unicode whitespace, with 1 or 2 positionals).
        for argv in [
            vec!["okfq", "search", ""],
            vec!["okfq", "search", "   "],
            vec!["okfq", "search", "\t\n\r"],
            vec!["okfq", "search", "\u{3000}"],
            vec!["okfq", "search", "docs", "   "],
            vec!["okfq", "search", "--", "   "],
        ] {
            let err = parse_args(os_args(&argv)).expect_err("whitespace-only query must fail");
            assert_eq!(err, UsageError::WhitespaceOnlyQuery);
            assert!(err.to_string().contains("<query>"));
        }

        // Conflict between `--bundle` and positional `<bundle>` (2 positionals + `--bundle`).
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--bundle",
                "docs",
                "docs",
                "validation",
            ])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "docs",
                "validation",
                "--bundle=other",
            ])),
            Err(UsageError::ConflictingBundle {
                positional: "docs".into(),
            })
        );

        // Three or more positional arguments.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "docs", "foo", "bar"])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "bar".into(),
                expected: "[<bundle>] <query>",
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "search", "--bundle", "docs", "foo", "bar", "baz"
            ])),
            Err(UsageError::ExtraPositionalArgument {
                argument: "baz".into(),
                expected: "[<bundle>] <query>",
            })
        );

        // Missing values and duplicate single-occurrence flags.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--bundle"])),
            Err(UsageError::MissingBundlePath)
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "term", "--limit"])),
            Err(UsageError::MissingFlagValue { flag: "--limit" })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--bundle",
                "a",
                "--bundle=b",
                "term",
            ])),
            Err(UsageError::DuplicateBundleFlag)
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "term",
                "--limit",
                "5",
                "--limit=10",
            ])),
            Err(UsageError::DuplicateFlag { flag: "--limit" })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--no-index",
                "term",
                "--no-index",
            ])),
            Err(UsageError::DuplicateFlag { flag: "--no-index" })
        );

        // Unsupported flags.
        for (argv, bad_arg) in [
            (vec!["okfq", "search", "term", "--force"], "--force"),
            (vec!["okfq", "search", "term", "--json"], "--json"),
            (vec!["okfq", "search", "term", "--regex"], "--regex"),
            (vec!["okfq", "search", "term", "--check"], "--check"),
            (
                vec!["okfq", "search", "--no-index=true", "term"],
                "--no-index=true",
            ),
            (vec!["okfq", "search", "--no-index=", "term"], "--no-index="),
            (vec!["okfq", "search", "term", "--unknown"], "--unknown"),
            (vec!["okfq", "search", "-n", "5", "term"], "-n"),
            (vec!["okfq", "search", "-"], "-"),
            (vec!["okfq", "search", "--help", "term"], "term"),
            (vec!["okfq", "search", "term", "--help"], "--help"),
            (vec!["okfq", "search", "--limit", "5", "--help"], "--help"),
            (vec!["okfq", "search", "--no-index", "--help"], "--help"),
            (vec!["okfq", "--limit", "5", "search", "term"], "--limit"),
            (vec!["okfq", "--no-index", "search", "term"], "--no-index"),
        ] {
            let err = parse_args(os_args(&argv)).expect_err("invalid search flag must fail");
            assert!(
                err.to_string().contains(bad_arg),
                "diagnostic '{err}' for {argv:?} must name '{bad_arg}'"
            );
        }

        // Search-only flags rejected on all other subcommands.
        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "index",
            "help",
            "version",
        ] {
            for flag in ["--limit", "--limit=5", "--no-index", "--no-index=true"] {
                assert_eq!(
                    parse_args(os_args(&["okfq", subcommand, flag])),
                    Err(UsageError::UnexpectedArgument {
                        argument: flag.into(),
                    }),
                    "{subcommand} must reject {flag}"
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn search_preserves_non_utf8_bundle_and_rejects_non_utf8_limit_query_and_flags() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw_path = OsStr::from_bytes(b"dir-\xff-name");
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");

        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("search"),
                OsString::from("--bundle"),
                raw_path.to_os_string(),
                OsString::from("term"),
            ]),
            Ok(Command::Search {
                bundle: Some(PathBuf::from(raw_path)),
                query: "term".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        // Positional `<bundle> <query>` preserves non-UTF-8 `<bundle>` bytes.
        assert_eq!(
            parse_args(vec![
                OsString::from("okfq"),
                OsString::from("search"),
                raw_path.to_os_string(),
                OsString::from("term"),
            ]),
            Ok(Command::Search {
                bundle: Some(PathBuf::from(raw_path)),
                query: "term".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        // Non-UTF-8 `<query>` in 2-positional form still fails.
        let pos_query_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            OsString::from("docs"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 <query> in 2-positional form must fail");
        assert!(matches!(
            pos_query_err,
            UsageError::NonUtf8PositionalArgument {
                name: "<query>",
                ..
            }
        ));

        let limit_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            OsString::from("--limit"),
            raw_path.to_os_string(),
            OsString::from("term"),
        ])
        .expect_err("non-UTF-8 --limit must fail");
        assert!(matches!(
            limit_err,
            UsageError::NonUtf8FlagValue {
                flag: "--limit",
                ..
            }
        ));

        let limit_eq_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            OsStr::from_bytes(b"--limit=5-\xff").to_os_string(),
            OsString::from("term"),
        ])
        .expect_err("non-UTF-8 --limit= must fail");
        assert!(matches!(
            limit_eq_err,
            UsageError::NonUtf8FlagValue {
                flag: "--limit",
                ..
            }
        ));

        let query_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 query positional must fail");
        assert!(matches!(
            query_err,
            UsageError::NonUtf8PositionalArgument {
                name: "<query>",
                ..
            }
        ));

        let after_dd_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            OsString::from("--"),
            raw_path.to_os_string(),
        ])
        .expect_err("non-UTF-8 query after -- must fail");
        assert!(matches!(
            after_dd_err,
            UsageError::NonUtf8PositionalArgument {
                name: "<query>",
                ..
            }
        ));

        let flag_err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("search"),
            raw_flag.to_os_string(),
        ])
        .expect_err("non-UTF-8 unknown flag must fail");
        assert!(matches!(flag_err, UsageError::UnexpectedArgument { .. }));
    }

    #[test]
    fn enforces_single_occurrence_quiet_on_all_eight_commands_and_rejects_on_help_and_version() {
        for argv in [
            vec!["okfq", "deadlinks", "--quiet", "--quiet"],
            vec!["okfq", "validate", "--quiet", "--quiet"],
            vec!["okfq", "format", "--quiet", "--quiet"],
            vec!["okfq", "find", "--quiet", "--quiet"],
            vec!["okfq", "links", "--quiet", "a/b", "--quiet"],
            vec!["okfq", "toc", "--quiet", "--quiet"],
            vec!["okfq", "index", "--quiet", "--quiet"],
            vec!["okfq", "search", "--quiet", "term", "--quiet"],
        ] {
            assert_eq!(
                parse_args(os_args(&argv)),
                Err(UsageError::DuplicateFlag { flag: "--quiet" }),
                "duplicate --quiet must fail for {argv:?}"
            );
        }

        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "index",
            "search",
        ] {
            for bad in ["--quiet=true", "--quiet=", "-q"] {
                let mut argv = vec!["okfq", subcommand, bad];
                if subcommand == "links" {
                    argv.push("a/b");
                } else if subcommand == "search" {
                    argv.push("term");
                }
                assert_eq!(
                    parse_args(os_args(&argv)),
                    Err(UsageError::UnexpectedArgument {
                        argument: bad.into(),
                    }),
                    "{subcommand} must reject {bad}"
                );
            }
        }

        for argv in [
            vec!["okfq", "help", "--quiet"],
            vec!["okfq", "help", "validate", "--quiet"],
            vec!["okfq", "--help", "--quiet"],
            vec!["okfq", "-h", "--quiet"],
            vec!["okfq", "validate", "--help", "--quiet"],
            vec!["okfq", "validate", "--quiet", "--help"],
            vec!["okfq", "version", "--quiet"],
            vec!["okfq", "--version", "--quiet"],
            vec!["okfq", "-V", "--quiet"],
        ] {
            assert!(
                matches!(
                    parse_args(os_args(&argv)),
                    Err(UsageError::UnexpectedArgument { .. })
                ),
                "help/version must reject --quiet for {argv:?}"
            );
        }

        assert_eq!(
            parse_args(os_args(&["okfq", "--quiet", "validate"])),
            Err(UsageError::UnknownCommand {
                command: "--quiet".into(),
            })
        );
    }

    #[test]
    fn parses_format_flag_on_all_eight_domain_commands_and_rejects_invalid_and_help_version() {
        // Every domain subcommand accepts `--format text`, `--format=text`, `--format json`,
        // `--format=json` in any flag position.
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "--format", "json", "docs"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "deadlinks", "docs", "--format=text"])),
            Ok(Command::Deadlinks {
                bundle: Some(PathBuf::from("docs")),
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "validate", "--strict", "--format", "json", "--quiet", "docs",
            ])),
            Ok(Command::Validate {
                bundle: Some(PathBuf::from("docs")),
                strict: true,
                quiet: true,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "format",
                "--check",
                "--format=json",
                "docs",
            ])),
            Ok(Command::Format {
                bundle: Some(PathBuf::from("docs")),
                check: true,
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "find",
                "--format",
                "json",
                "--list-types",
                "docs",
            ])),
            Ok(Command::Find {
                bundle: Some(PathBuf::from("docs")),
                query: RawFindQuery::default(),
                list_types: true,
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "links", "--bundle", "docs", "a/b", "--format", "json",
            ])),
            Ok(Command::Links {
                bundle: Some(PathBuf::from("docs")),
                query: RawLinksQuery {
                    concept: "a/b".into(),
                    depth: None,
                    direction: None,
                    edge: None,
                },
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "toc",
                "--bundle",
                "docs",
                "--depth",
                "0",
                "--format=json",
            ])),
            Ok(Command::Toc {
                bundle: Some(PathBuf::from("docs")),
                query: RawTocQuery {
                    subdir: None,
                    depth: Some("0".into()),
                },
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&["okfq", "index", "--force", "--format", "json"])),
            Ok(Command::Index {
                mode: IndexMode::Build {
                    bundle: None,
                    force: true,
                },
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq", "search", "--format", "json", "docs", "query",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("docs")),
                query: "query".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Json,
            })
        );
        // After `--`, `--format` is treated as positional query text, not an option.
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--", "--format"])),
            Ok(Command::Search {
                bundle: None,
                query: "--format".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: false,
                quiet: false,
                format: OutputFormat::Text,
            })
        );

        // Invalid values, missing values, and duplicate `--format` flags are rejected on all 8.
        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "index",
            "search",
        ] {
            for bad in ["yaml", "JSON", "Text", ""] {
                let mut argv = vec!["okfq", subcommand, "--format", bad];
                if subcommand == "links" {
                    argv.push("a/b");
                } else if subcommand == "search" {
                    argv.push("term");
                }
                assert_eq!(
                    parse_args(os_args(&argv)),
                    Err(UsageError::InvalidFormat { value: bad.into() }),
                    "{subcommand} must reject --format {bad:?}"
                );
            }

            assert_eq!(
                parse_args(os_args(&["okfq", subcommand, "--format"])),
                Err(UsageError::MissingFlagValue { flag: "--format" }),
                "{subcommand} must reject missing --format value"
            );

            let mut dup_argv = vec!["okfq", subcommand, "--format", "json", "--format", "text"];
            if subcommand == "links" {
                dup_argv.push("a/b");
            } else if subcommand == "search" {
                dup_argv.push("term");
            }
            assert_eq!(
                parse_args(os_args(&dup_argv)),
                Err(UsageError::DuplicateFlag { flag: "--format" }),
                "{subcommand} must reject duplicate --format"
            );
        }

        // `help` and `version` reject `--format` with `UnexpectedArgument`.
        for argv in [
            vec!["okfq", "help", "--format", "json"],
            vec!["okfq", "help", "--format=json"],
            vec!["okfq", "help", "validate", "--format", "json"],
            vec!["okfq", "--help", "--format", "json"],
            vec!["okfq", "-h", "--format", "json"],
            vec!["okfq", "validate", "--help", "--format", "json"],
            vec!["okfq", "version", "--format", "json"],
            vec!["okfq", "version", "--format=json"],
            vec!["okfq", "--version", "--format", "json"],
            vec!["okfq", "-V", "--format", "json"],
        ] {
            assert!(
                matches!(
                    parse_args(os_args(&argv)),
                    Err(UsageError::UnexpectedArgument { .. })
                ),
                "help/version must reject --format for {argv:?}"
            );
        }
    }

    #[test]
    fn parse_args_with_context_detects_json_error_mode_precisely() {
        // Usage error with `--format json` before or after the bad token yields Json context.
        assert_eq!(
            parse_args_with_context(os_args(&[
                "okfq",
                "validate",
                "--format",
                "json",
                "--unknown",
            ])),
            Err(ParseUsageError {
                command: Some("validate"),
                format: OutputFormat::Json,
                error: UsageError::UnexpectedArgument {
                    argument: "--unknown".into(),
                },
            })
        );
        assert_eq!(
            parse_args_with_context(os_args(
                &["okfq", "validate", "--unknown", "--format=json",]
            )),
            Err(ParseUsageError {
                command: Some("validate"),
                format: OutputFormat::Json,
                error: UsageError::UnexpectedArgument {
                    argument: "--unknown".into(),
                },
            })
        );
        assert_eq!(
            parse_args_with_context(os_args(&["okfq", "search", "--format", "json"])),
            Err(ParseUsageError {
                command: Some("search"),
                format: OutputFormat::Json,
                error: UsageError::MissingQuery,
            })
        );
        assert_eq!(
            parse_args_with_context(os_args(&[
                "okfq", "validate", "--format", "json", "--format", "yaml",
            ])),
            Err(ParseUsageError {
                command: Some("validate"),
                format: OutputFormat::Json,
                error: UsageError::DuplicateFlag { flag: "--format" },
            })
        );

        // Invalid `--format yaml` (never entered JSON mode) stays Text.
        assert_eq!(
            parse_args_with_context(os_args(&["okfq", "validate", "docs", "--format", "yaml"])),
            Err(ParseUsageError {
                command: Some("validate"),
                format: OutputFormat::Text,
                error: UsageError::InvalidFormat {
                    value: "yaml".into(),
                },
            })
        );

        // `help` / `version` with `--format json` stay Text.
        assert_eq!(
            parse_args_with_context(os_args(&["okfq", "help", "--format", "json"])),
            Err(ParseUsageError {
                command: None,
                format: OutputFormat::Text,
                error: UsageError::UnexpectedArgument {
                    argument: "--format".into(),
                },
            })
        );
        assert_eq!(
            parse_args_with_context(os_args(
                &["okfq", "validate", "--help", "--format", "json",]
            )),
            Err(ParseUsageError {
                command: Some("validate"),
                format: OutputFormat::Text,
                error: UsageError::UnexpectedArgument {
                    argument: "--format".into(),
                },
            })
        );

        // `--format json` after `--` on `search` is positional, not JSON mode.
        assert_eq!(
            parse_args_with_context(os_args(&[
                "okfq", "search", "--bundle", "docs", "--", "--format", "json",
            ])),
            Err(ParseUsageError {
                command: Some("search"),
                format: OutputFormat::Text,
                error: UsageError::ConflictingBundle {
                    positional: "--format".into(),
                },
            })
        );

        // Value of `--match` literally equal to `--format` does not trigger JSON mode.
        assert_eq!(
            parse_args_with_context(os_args(&[
                "okfq",
                "find",
                "--match",
                "--format",
                "json",
                "--unknown",
            ])),
            Err(ParseUsageError {
                command: Some("find"),
                format: OutputFormat::Text,
                error: UsageError::UnexpectedArgument {
                    argument: "--unknown".into(),
                },
            })
        );
    }

    #[test]
    fn enforces_single_occurrence_explain_on_search_and_rejects_elsewhere() {
        assert_eq!(
            parse_args(os_args(&["okfq", "search", "--explain", "docs", "query"])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("docs")),
                query: "query".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: true,
                quiet: false,
                format: OutputFormat::Text,
            })
        );
        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "docs",
                "query",
                "--explain",
                "--format",
                "json",
            ])),
            Ok(Command::Search {
                bundle: Some(PathBuf::from("docs")),
                query: "query".into(),
                limit: DEFAULT_SEARCH_LIMIT,
                no_index: false,
                explain: true,
                quiet: false,
                format: OutputFormat::Json,
            })
        );

        assert_eq!(
            parse_args(os_args(&[
                "okfq",
                "search",
                "--explain",
                "query",
                "--explain",
            ])),
            Err(UsageError::DuplicateFlag { flag: "--explain" })
        );
        for bad in ["--explain=true", "--explain="] {
            assert_eq!(
                parse_args(os_args(&["okfq", "search", bad, "query"])),
                Err(UsageError::UnexpectedArgument {
                    argument: bad.into(),
                })
            );
        }

        // Rejected on every subcommand other than `search` (including `--format json` context).
        for subcommand in [
            "deadlinks",
            "validate",
            "format",
            "find",
            "links",
            "toc",
            "index",
        ] {
            let mut argv = vec!["okfq", subcommand, "--explain"];
            if subcommand == "links" {
                argv.push("a/b");
            }
            assert_eq!(
                parse_args(os_args(&argv)),
                Err(UsageError::UnexpectedArgument {
                    argument: "--explain".into(),
                }),
                "{subcommand} must reject --explain"
            );

            let mut json_argv = vec!["okfq", subcommand, "--format", "json", "--explain"];
            if subcommand == "links" {
                json_argv.push("a/b");
            }
            assert_eq!(
                parse_args_with_context(os_args(&json_argv)),
                Err(ParseUsageError {
                    command: Some(subcommand),
                    format: OutputFormat::Json,
                    error: UsageError::UnexpectedArgument {
                        argument: "--explain".into(),
                    },
                }),
                "{subcommand} --format json must classify --explain as JSON usage error"
            );
        }

        for argv in [
            vec!["okfq", "help", "--explain"],
            vec!["okfq", "help", "search", "--explain"],
            vec!["okfq", "--help", "--explain"],
            vec!["okfq", "version", "--explain"],
            vec!["okfq", "--version", "--explain"],
        ] {
            assert_eq!(
                parse_args(os_args(&argv)),
                Err(UsageError::UnexpectedArgument {
                    argument: "--explain".into(),
                }),
                "help/version must reject --explain for {argv:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_format_value_returns_typed_error_without_panicking() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let raw = OsStr::from_bytes(b"json-\xff");
        let err = parse_args(vec![
            OsString::from("okfq"),
            OsString::from("validate"),
            OsString::from("--format"),
            raw.to_os_string(),
        ])
        .expect_err("non-UTF-8 --format value must fail");
        assert!(matches!(
            err,
            UsageError::NonUtf8FlagValue {
                flag: "--format",
                ..
            }
        ));
    }
}
