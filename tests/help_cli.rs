//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq help [<subcommand>]`, `okfq --help`, `okfq -h`, `okfq <subcommand> --help`,
//! `okfq <subcommand> -h`, and bare `okfq`.
//!
//! Verifies every expected-value row and requirement (`REQ-HLP-01` through `REQ-HLP-09`) in
//! `docs/behaviors/help.md` for all ten supported subcommands (`deadlinks`, `validate`, `format`,
//! `find`, `links`, `toc`, `index`, `search`, `help`, and `version`), every scenario in
//! `docs/use-cases/show-help.md`, two-line usage diagnostics without a multi-line synopsis,
//! inline option defaults and trailing `Examples:` blocks, filesystem and unresolvable-cwd
//! independence, broken stdout handling without panicking, and domain subcommand non-regression.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

/// Serialises every `fork` performed by this test binary.
///
/// `std::io::pipe()` creates its descriptors with a non-atomic `pipe()` + `fcntl(FD_CLOEXEC)` on
/// macOS, so a child spawned by another test thread that is between `fork` and `exec` while the
/// read end of a pipe exists can inherit that read end. For the broken-stdout test this turns the
/// "broken" pipe into a live one (the child then exits 0). Holding this lock from pipe creation
/// until the spawn has forked makes the leak impossible: no other thread can be inside `fork` while
/// a pipe read end is being created or dropped (#175). Every `Command` spawn in this file must go
/// through `spawn_guarded` so that all `fork` calls happen under this lock.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

fn lock_spawn() -> std::sync::MutexGuard<'static, ()> {
    SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `spawn` while holding `SPAWN_LOCK` and returns whatever `spawn` returns.
///
/// The lock is released as soon as `spawn` has forked; waiting for the child happens outside the
/// lock so that tests still overlap while their `okfq` processes run.
fn spawn_under_lock<T>(spawn: impl FnOnce() -> T) -> T {
    let _guard = lock_spawn();
    spawn()
}

fn spawn_guarded(mut command: Command) -> Child {
    spawn_under_lock(|| {
        // `Command::output()` pipes both streams implicitly; `spawn()` does not.
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().expect("okfq process must start")
    })
}

fn wait_for_cli_output(child: Child) -> CliOutput {
    let output = child
        .wait_with_output()
        .expect("okfq process must be waited for");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

const SUPPORTED_SUBCOMMANDS: [&str; 10] = [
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
];

#[derive(Debug, PartialEq, Eq)]
struct CliOutput {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_okfq<I, S>(args: I, cwd: Option<&Path>) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(OKFQ_BIN);
    command.args(args);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    wait_for_cli_output(spawn_guarded(command))
}

fn assert_help_success(output: &CliOutput) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on help success, got {:?}",
        output.stderr
    );
    assert!(
        !output.stdout.is_empty(),
        "expected non-empty help text on stdout"
    );
    assert!(
        output.stdout.ends_with('\n'),
        "help stdout must be terminated by LF: {:?}",
        output.stdout
    );
    assert!(
        !output.stdout.contains('\r'),
        "help stdout must use LF line endings only: {:?}",
        output.stdout
    );
}

const USAGE_HINT_LINE: &str =
    "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.";

fn assert_invalid_help_invocation(output: &CliOutput, expected_needles: &[&str]) {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "invalid invocation must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(
        output.stderr.ends_with('\n'),
        "stderr diagnostic must be terminated by LF: {:?}",
        output.stderr
    );
    assert!(
        !output.stderr.contains('\r'),
        "stderr diagnostic must use LF line endings only: {:?}",
        output.stderr
    );
    let lines: Vec<&str> = output.stderr.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "usage diagnostic must write exactly two lines to stderr, got {:?}",
        output.stderr
    );
    assert!(
        lines[0].starts_with("error: "),
        "first line of usage diagnostic must start with `error: `: {:?}",
        output.stderr
    );
    assert_eq!(
        lines[1], USAGE_HINT_LINE,
        "second line of usage diagnostic must guide to `okfq help` and `okfq help <subcommand>`: {:?}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("usage: okfq"),
        "usage diagnostic must not print the multi-line synopsis: {:?}",
        output.stderr
    );
    for needle in expected_needles {
        assert!(
            lines[0].contains(needle),
            "expected first stderr line {:?} to contain {:?}",
            lines[0],
            needle
        );
    }
}

// -----------------------------------------------------------------------------
// Global help (`REQ-HLP-01`, `REQ-HLP-05`)
// -----------------------------------------------------------------------------

#[test]
fn global_help_forms_emit_identical_stdout_exit_0_and_empty_stderr() {
    let temp = TempDir::new("help-global");
    let help_out = run_okfq(["help"], Some(temp.path()));
    let long_out = run_okfq(["--help"], Some(temp.path()));
    let short_out = run_okfq(["-h"], Some(temp.path()));

    assert_help_success(&help_out);
    assert_help_success(&long_out);
    assert_help_success(&short_out);

    assert_eq!(help_out.stdout, long_out.stdout);
    assert_eq!(help_out.stdout, short_out.stdout);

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
            help_out.stdout.contains(needle),
            "global help stdout must contain {needle:?}:\n{}",
            help_out.stdout
        );
    }
}

// -----------------------------------------------------------------------------
// Subcommand help (`REQ-HLP-02`, `REQ-HLP-05`)
// -----------------------------------------------------------------------------

#[test]
fn subcommand_help_forms_emit_identical_stdout_for_all_ten_subcommands() {
    let temp = TempDir::new("help-subcommands");
    let global = run_okfq(["help"], Some(temp.path()));
    assert_help_success(&global);

    let cases: [(&str, &[&str], bool); 10] = [
        (
            "deadlinks",
            &[
                "okfq deadlinks [--bundle <path> | <bundle>] [--quiet] [--format <fmt>]",
                "<bundle>",
                "--bundle <path>",
                "default: .",
                "--quiet",
                "default: disabled",
                "--format <fmt>",
                "Output format: text or json (default: text)",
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
            "validate",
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
            "format",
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
                "YAML 1.2",
                "UAX #11",
                "<path>:<line>: <reason>",
                "<path>:<line>: <cause>",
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
            "find",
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
                "note: no concept has type '<value>'; see 'okfq find --list-types'.",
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
            "links",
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
            "toc",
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
            "index",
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
            "search",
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
            "help",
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
            "version",
            &[
                "okfq version",
                "okfq --version",
                "okfq -V",
                "okfq version <--help|-h>",
                "semantic version",
                "no options or positional arguments",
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

    let mut rendered_pages: Vec<(&str, String)> = Vec::new();
    for (subcommand, expected_needles, has_exit_1) in cases {
        let help_cmd = run_okfq(["help", subcommand], Some(temp.path()));
        let long_flag = run_okfq([subcommand, "--help"], Some(temp.path()));
        let short_flag = run_okfq([subcommand, "-h"], Some(temp.path()));

        assert_help_success(&help_cmd);
        assert_help_success(&long_flag);
        assert_help_success(&short_flag);

        assert_eq!(
            help_cmd.stdout, long_flag.stdout,
            "`okfq help {subcommand}` and `okfq {subcommand} --help` must match byte-for-byte"
        );
        assert_eq!(
            help_cmd.stdout, short_flag.stdout,
            "`okfq help {subcommand}` and `okfq {subcommand} -h` must match byte-for-byte"
        );
        assert_ne!(
            help_cmd.stdout, global.stdout,
            "subcommand help for {subcommand} must differ from global help"
        );

        for needle in expected_needles {
            assert!(
                help_cmd.stdout.contains(needle),
                "help for {subcommand} must contain {needle:?}:\n{}",
                help_cmd.stdout
            );
        }
        assert_eq!(
            help_cmd.stdout.contains("  1  "),
            has_exit_1,
            "exit status 1 presence mismatch for {subcommand}:\n{}",
            help_cmd.stdout
        );

        let (_, examples) = help_cmd
            .stdout
            .split_once("\nExamples:\n")
            .unwrap_or_else(|| {
                panic!(
                    "help for {subcommand} must end with an Examples: block:\n{}",
                    help_cmd.stdout
                )
            });
        let example_lines: Vec<&str> = examples.lines().collect();
        let mut command_count = 0usize;
        for (idx, line) in example_lines.iter().enumerate() {
            if line.starts_with("  okfq") {
                command_count += 1;
                let comment_line = idx
                    .checked_sub(1)
                    .and_then(|i| example_lines.get(i))
                    .copied()
                    .unwrap_or("");
                assert!(
                    comment_line.starts_with("  # ") && comment_line.len() > 4,
                    "example in {subcommand} must have a one-line comment above {line:?}:\n{}",
                    help_cmd.stdout
                );
            }
        }
        assert!(
            command_count >= 2,
            "help for {subcommand} must contain at least 2 concrete examples, found {command_count}:\n{}",
            help_cmd.stdout
        );

        rendered_pages.push((subcommand, help_cmd.stdout));
    }

    for (i, (name_a, page_a)) in rendered_pages.iter().enumerate() {
        for (name_b, page_b) in rendered_pages.iter().skip(i + 1) {
            assert_ne!(
                page_a, page_b,
                "help pages for {name_a} and {name_b} must be distinct"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// Unknown topics, invalid arguments, and bare `okfq` (`REQ-HLP-03`,
// `REQ-HLP-04`, `REQ-HLP-05`)
// -----------------------------------------------------------------------------

#[test]
fn unknown_help_topics_exit_2_with_diagnostic_and_empty_stdout() {
    let temp = TempDir::new("help-unknown-topics");

    for topic in [
        "unknown",
        "",
        "DEADLINKS",
        "Validate",
        "INDEX",
        "Search",
        "Help",
        "VERSION",
        "Version",
    ] {
        let quoted = format!("'{topic}'");
        assert_invalid_help_invocation(
            &run_okfq(["help", topic], Some(temp.path())),
            &["unknown help topic", &quoted],
        );
        assert_invalid_help_invocation(
            &run_okfq([topic, "--help"], Some(temp.path())),
            &["unknown subcommand", &quoted],
        );
        assert_invalid_help_invocation(
            &run_okfq([topic, "-h"], Some(temp.path())),
            &["unknown subcommand", &quoted],
        );
    }
}

#[test]
fn invalid_help_arguments_exit_2_with_diagnostic_and_empty_stdout() {
    let temp = TempDir::new("help-invalid-args");

    let cases: &[(&[&str], &str)] = &[
        (&["help", "deadlinks", "extra"], "extra"),
        (&["help", "help", "extra"], "extra"),
        (&["help", "version", "extra"], "extra"),
        (&["help", "--bundle", "./docs"], "--bundle"),
        (&["help", "--quiet"], "--quiet"),
        (&["help", "deadlinks", "--quiet"], "--quiet"),
        (&["--help", "--quiet"], "--quiet"),
        (&["-h", "--quiet"], "--quiet"),
        (&["help", "--unknown"], "--unknown"),
        (&["help", "--version"], "--version"),
        (&["help", "-V"], "-V"),
        (&["help", "-"], "-"),
        (&["help", "--"], "--"),
        (&["help", "--help=foo"], "--help=foo"),
        (&["help", "deadlinks", "--help"], "--help"),
        (&["help", "deadlinks", "-h"], "-h"),
        (&["help", "help", "--help"], "--help"),
        (&["help", "help", "-h"], "-h"),
        (&["help", "version", "--help"], "--help"),
        (&["help", "version", "-h"], "-h"),
        (&["help", "--help", "extra"], "extra"),
        (&["help", "-h", "extra"], "extra"),
        (&["--help", "extra"], "extra"),
        (&["-h", "extra"], "extra"),
        (&["--help", "deadlinks"], "deadlinks"),
        (&["--help", "--help"], "--help"),
        (&["-h", "-h"], "-h"),
        (&["--help", "-h"], "-h"),
        (&["--help", "--version"], "--version"),
        (&["-h", "-V"], "-V"),
        (&["--help=foo"], "--help=foo"),
        (&["deadlinks", "--help", "extra"], "extra"),
        (&["deadlinks", "-h", "--bundle", "./docs"], "--bundle"),
        (&["deadlinks", "--bundle", "./docs", "--help"], "--help"),
        (&["deadlinks", "--bundle", "./docs", "-h"], "-h"),
        (&["deadlinks", "--help=foo"], "--help=foo"),
        (&["validate", "--help", "extra"], "extra"),
        (&["validate", "-h", "--bundle", "./docs"], "--bundle"),
        (&["format", "--help", "--check"], "--check"),
        (&["format", "--check", "--help"], "--help"),
        (&["format", "-h", "extra"], "extra"),
        (&["find", "--help", "--tag", "okfq"], "--tag"),
        (&["find", "--tag", "okfq", "--help"], "--help"),
        (&["find", "-h", "--stale"], "--stale"),
        (&["links", "--help", "actors/developer"], "actors/developer"),
        (&["links", "actors/developer", "--help"], "--help"),
        (&["links", "-h", "--depth", "2"], "--depth"),
        (&["toc", "--help", "constraints"], "constraints"),
        (&["toc", "constraints", "--help"], "--help"),
        (&["toc", "-h", "--depth", "0"], "--depth"),
        (&["index", "--help", "--force"], "--force"),
        (&["index", "--force", "--help"], "--help"),
        (&["index", "--help", "--list"], "--list"),
        (&["index", "--list", "--help"], "--help"),
        (&["index", "--help", "--prune"], "--prune"),
        (&["index", "--prune", "--help"], "--help"),
        (&["index", "-h", "--bundle", "./docs"], "--bundle"),
        (&["search", "--help", "term"], "term"),
        (&["search", "term", "--help"], "--help"),
        (&["search", "--no-index", "--help"], "--help"),
        (&["search", "-h", "--limit", "5"], "--limit"),
        (&["version", "--help", "extra"], "extra"),
        (&["version", "-h", "extra"], "extra"),
        (&["version", "--help", "--bundle", "./docs"], "--bundle"),
        (&["version", "-h", "--bundle", "./docs"], "--bundle"),
        (&["version", "--help=foo"], "--help=foo"),
    ];

    for (args, expected_token) in cases {
        assert_invalid_help_invocation(&run_okfq(*args, Some(temp.path())), &[expected_token]);
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_help_arguments_exit_2_without_panicking() {
    use std::os::unix::ffi::OsStrExt;

    let temp = TempDir::new("help-non-utf8");
    let raw_topic = OsStr::from_bytes(b"topic-\xff");
    let raw_flag = OsStr::from_bytes(b"--flag-\xff");

    let cases: [Vec<&OsStr>; 7] = [
        vec![OsStr::new("help"), raw_topic],
        vec![raw_topic, OsStr::new("--help")],
        vec![raw_topic, OsStr::new("-h")],
        vec![OsStr::new("help"), raw_flag],
        vec![OsStr::new("--help"), raw_topic],
        vec![OsStr::new("-h"), raw_topic],
        vec![OsStr::new("deadlinks"), OsStr::new("--help"), raw_topic],
    ];

    for args in cases {
        let output = run_okfq(args, Some(temp.path()));
        assert_invalid_help_invocation(&output, &["error:"]);
        assert!(!output.stderr.contains("panicked"));
    }
}

#[test]
fn bare_okfq_exits_2_with_exact_two_line_usage_diagnostic() {
    let temp = TempDir::new("help-bare");
    let output = run_okfq::<[&str; 0], &str>([], Some(temp.path()));

    assert_invalid_help_invocation(&output, &["missing subcommand"]);
    assert_eq!(
        output.stderr,
        format!("error: missing subcommand\n{USAGE_HINT_LINE}\n")
    );
}

#[test]
fn two_line_usage_diagnostics_and_search_limit_default_match_issue_143_contract() {
    let temp = TempDir::new("help-issue-143");

    // `okfq validate --bundle docs docs` and `okfq validate docs extra`: conflicting / extra
    // positional argument -> exact two lines, no synopsis.
    let validate_conflict = run_okfq(["validate", "--bundle", "docs", "docs"], Some(temp.path()));
    assert_invalid_help_invocation(
        &validate_conflict,
        &["cannot specify both --bundle and positional <bundle> 'docs'"],
    );
    assert_eq!(
        validate_conflict.stderr,
        format!(
            "error: cannot specify both --bundle and positional <bundle> 'docs'\n{USAGE_HINT_LINE}\n"
        )
    );

    let validate_extra = run_okfq(["validate", "docs", "extra"], Some(temp.path()));
    assert_invalid_help_invocation(
        &validate_extra,
        &["unexpected extra positional argument 'extra' (expected at most one <bundle>)"],
    );
    assert_eq!(
        validate_extra.stderr,
        format!(
            "error: unexpected extra positional argument 'extra' (expected at most one <bundle>)\n{USAGE_HINT_LINE}\n"
        )
    );

    // `okfq help frobnicate`: unknown help topic naming valid topics -> exact two lines, no synopsis.
    let help_frobnicate = run_okfq(["help", "frobnicate"], Some(temp.path()));
    assert_invalid_help_invocation(
        &help_frobnicate,
        &[
            "unknown help topic 'frobnicate'",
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
        ],
    );

    // `okfq deadlinks --unknown`: unknown flag -> exact two lines, no synopsis.
    let deadlinks_unknown = run_okfq(["deadlinks", "--unknown"], Some(temp.path()));
    assert_invalid_help_invocation(&deadlinks_unknown, &["unexpected argument '--unknown'"]);
    assert_eq!(
        deadlinks_unknown.stderr,
        format!("error: unexpected argument '--unknown'\n{USAGE_HINT_LINE}\n")
    );

    // `okfq help search` states `--limit <n>` default `20` inline.
    let search_help = run_okfq(["help", "search"], Some(temp.path()));
    assert_help_success(&search_help);
    assert!(
        search_help
            .stdout
            .lines()
            .any(|line| line.contains("--limit <n>") && line.contains("(default: 20)")),
        "okfq help search must state `--limit <n>` default `20` inline:\n{}",
        search_help.stdout
    );

    // Every subcommand help includes an `Examples:` block.
    for subcommand in SUPPORTED_SUBCOMMANDS {
        let help_out = run_okfq(["help", subcommand], Some(temp.path()));
        assert_help_success(&help_out);
        assert!(
            help_out.stdout.contains("\nExamples:\n"),
            "okfq help {subcommand} must include an Examples: block:\n{}",
            help_out.stdout
        );
    }
}

// -----------------------------------------------------------------------------
// Filesystem and working-directory independence (`REQ-HLP-06`)
// -----------------------------------------------------------------------------

#[test]
fn help_is_filesystem_independent_and_leaves_working_directory_unchanged() {
    let empty_temp = TempDir::new("help-fs-empty");
    let cluttered_temp = TempDir::new("help-fs-cluttered");
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");

    write_file(&cluttered_temp.child("README.txt"), "not an OKF bundle\n");
    write_file(
        &cluttered_temp.child("broken.md"),
        "---\ntype: [unclosed\n---\n",
    );
    let locked_md = cluttered_temp.child("locked.md");
    write_file(&locked_md, "---\ntype: Concept\n---\n");
    #[cfg(unix)]
    symlink(
        "/nonexistent-okfq-help-target",
        &cluttered_temp.child("dangling.md"),
    );

    #[cfg(unix)]
    let _locked_guard = if permission_bits_are_enforced() {
        Some(UnreadableGuard::new(locked_md, 0o600))
    } else {
        None
    };

    let empty_before = fingerprint_tree(empty_temp.path());
    let docs_before = fingerprint_tree(&docs_dir);

    let mut invocations: Vec<Vec<&str>> = vec![
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec![],
        vec!["help", "unknown"],
        vec!["help", "deadlinks", "extra"],
    ];
    for subcommand in SUPPORTED_SUBCOMMANDS {
        invocations.push(vec!["help", subcommand]);
        invocations.push(vec![subcommand, "--help"]);
        invocations.push(vec![subcommand, "-h"]);
    }

    for args in &invocations {
        let in_empty = run_okfq(args, Some(empty_temp.path()));
        let in_cluttered = run_okfq(args, Some(cluttered_temp.path()));
        let in_docs = run_okfq(args, Some(&docs_dir));

        assert_eq!(in_empty, in_cluttered, "output differed for {args:?}");
        assert_eq!(in_empty, in_docs, "output differed in docs/ for {args:?}");
    }

    assert_eq!(fingerprint_tree(empty_temp.path()), empty_before);
    assert_eq!(fingerprint_tree(&docs_dir), docs_before);

    #[cfg(unix)]
    drop(_locked_guard);

    let cluttered_after = fingerprint_tree(cluttered_temp.path());
    #[cfg(unix)]
    assert_eq!(cluttered_after.len(), 4);
    #[cfg(not(unix))]
    assert_eq!(cluttered_after.len(), 3);
    assert_eq!(
        std::fs::read_to_string(cluttered_temp.child("README.txt")).expect("README readable"),
        "not an OKF bundle\n"
    );
    assert_eq!(
        std::fs::read_to_string(cluttered_temp.child("broken.md")).expect("broken.md readable"),
        "---\ntype: [unclosed\n---\n"
    );
    assert_eq!(
        std::fs::read_to_string(cluttered_temp.child("locked.md")).expect("locked.md readable"),
        "---\ntype: Concept\n---\n"
    );
}

#[cfg(unix)]
fn run_okfq_in_removed_cwd(args: &[&str]) -> CliOutput {
    let temp = TempDir::new("help-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && rmdir "$dir" && exec "$bin" "$@""#)
        .arg("sh")
        .arg(&doomed_dir)
        .arg(OKFQ_BIN);
    command.args(args);

    wait_for_cli_output(spawn_guarded(command))
}

#[cfg(unix)]
fn run_okfq_in_inaccessible_cwd(args: &[&str]) -> CliOutput {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("help-inaccessible-cwd");
    let locked_dir = temp.child("locked");
    create_dir(&locked_dir);
    let _restore = UnreadableGuard::new(locked_dir.clone(), 0o700);
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o700))
        .expect("permissions must be settable");

    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && chmod 000 "$dir" && exec "$bin" "$@""#)
        .arg("sh")
        .arg(&locked_dir)
        .arg(OKFQ_BIN);
    command.args(args);

    wait_for_cli_output(spawn_guarded(command))
}

#[cfg(unix)]
#[test]
fn subcommand_usage_error_under_unresolvable_cwd() {
    // Nearest run: help_succeeds_and_matches_existing_directory_under_unresolvable_cwd.
    let args = &["deadlinks", "--unknown"];
    let existing = TempDir::new("help-usage-error");
    let expected = run_okfq(args, Some(existing.path()));
    assert_invalid_help_invocation(&expected, &["unexpected argument '--unknown'"]);
    assert_eq!(run_okfq_in_removed_cwd(args), expected);
    if permission_bits_are_enforced() {
        assert_eq!(run_okfq_in_inaccessible_cwd(args), expected);
    }
}

#[cfg(unix)]
#[test]
fn help_succeeds_and_matches_existing_directory_under_unresolvable_cwd() {
    let existing = TempDir::new("help-existing-ref");

    let mut all_cases: Vec<Vec<&str>> = vec![
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec!["help", "deadlinks"],
        vec!["validate", "--help"],
        vec!["find", "-h"],
        vec!["help", "unknown"],
        vec!["unknown", "--help"],
        vec!["unknown", "-h"],
        vec!["help", "deadlinks", "extra"],
        vec!["help", "--bundle", "./docs"],
        vec!["--help", "extra"],
        vec!["deadlinks", "--help", "extra"],
        vec![],
    ];
    for subcommand in [
        "format", "links", "toc", "index", "search", "help", "version",
    ] {
        all_cases.push(vec!["help", subcommand]);
        all_cases.push(vec![subcommand, "--help"]);
        all_cases.push(vec![subcommand, "-h"]);
    }

    for args in &all_cases {
        let expected = run_okfq(args, Some(existing.path()));
        let in_removed = run_okfq_in_removed_cwd(args);
        assert_eq!(
            in_removed, expected,
            "removed cwd output must match existing directory for {args:?}"
        );
    }

    if permission_bits_are_enforced() {
        for args in [
            &["help"][..],
            &["--help"][..],
            &["-h"][..],
            &["help", "deadlinks"][..],
            &["validate", "--help"][..],
            &["find", "-h"][..],
            &["help", "unknown"][..],
            &["help", "deadlinks", "extra"][..],
            &[][..],
        ] {
            let expected = run_okfq(args, Some(existing.path()));
            let in_inaccessible = run_okfq_in_inaccessible_cwd(args);
            assert_eq!(
                in_inaccessible, expected,
                "inaccessible cwd output must match existing directory for {args:?}"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// Deterministic and repeatable execution (`REQ-HLP-07`)
// -----------------------------------------------------------------------------

#[test]
fn repeated_invocations_produce_byte_for_byte_identical_output() {
    let temp = TempDir::new("help-repeat");

    let mut cases: Vec<Vec<&str>> = vec![
        vec!["help"],
        vec!["--help"],
        vec!["-h"],
        vec!["help", "unknown"],
        vec!["help", "deadlinks", "extra"],
        vec![],
    ];
    for subcommand in SUPPORTED_SUBCOMMANDS {
        cases.push(vec!["help", subcommand]);
        cases.push(vec![subcommand, "--help"]);
        cases.push(vec![subcommand, "-h"]);
    }

    for args in &cases {
        let first = run_okfq(args, Some(temp.path()));
        let second = run_okfq(args, Some(temp.path()));
        assert_eq!(
            first, second,
            "repeated invocation must be byte-for-byte identical for {args:?}"
        );
    }
}

// -----------------------------------------------------------------------------
// Broken stdout error handling without panicking
// -----------------------------------------------------------------------------

#[test]
fn broken_stdout_reports_operational_error_on_stderr_without_panicking() {
    for args in [
        &["help"][..],
        &["--help"][..],
        &["-h"][..],
        &["help", "deadlinks"][..],
        &["toc", "--help"][..],
        &["help", "index"][..],
        &["index", "--help"][..],
        &["help", "search"][..],
        &["search", "-h"][..],
        &["help", "-h"][..],
        &["help", "version"][..],
        &["version", "--help"][..],
        &["version", "-h"][..],
    ] {
        // Create the pipe, drop its read end and fork the child while holding `SPAWN_LOCK` so that
        // no other test's child can inherit the read end while it briefly lacks `FD_CLOEXEC` (#175).
        let child = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe must be creatable");
            drop(reader);

            let mut command = Command::new(OKFQ_BIN);
            command
                .args(args)
                .stdout(Stdio::from(writer))
                .stderr(Stdio::piped());
            command.spawn().expect("okfq binary must execute")
        });
        let output = wait_for_cli_output(child);

        assert_eq!(
            output.code,
            Some(2),
            "broken stdout for {args:?} must exit 2; stderr={:?}",
            output.stderr
        );
        assert!(output.stdout.is_empty());
        assert!(
            output.stderr.contains("error: failed to write help text"),
            "stderr for broken stdout ({args:?}) must explain write failure: {:?}",
            output.stderr
        );
        assert!(
            !output.stderr.contains("panicked"),
            "broken stdout must never panic: {:?}",
            output.stderr
        );
    }
}

// -----------------------------------------------------------------------------
// Domain subcommand non-regression
// -----------------------------------------------------------------------------

#[test]
fn domain_subcommands_do_not_regress_after_adding_help() {
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    let docs_arg = docs_dir.as_os_str();

    for (args, expected_stderr) in [
        (
            vec![OsStr::new("deadlinks"), OsStr::new("--bundle"), docs_arg],
            format!("okfq deadlinks: {} concepts, 0 dead links\n", DOCS.concepts),
        ),
        (
            vec![OsStr::new("validate"), OsStr::new("--bundle"), docs_arg],
            format!(
                "okfq validate: {} concepts, 0 errors, 0 warnings\n",
                DOCS.concepts
            ),
        ),
        (
            vec![
                OsStr::new("format"),
                OsStr::new("--check"),
                OsStr::new("--bundle"),
                docs_arg,
            ],
            format!(
                "okfq format: {} already formatted, 0 need formatting, 0 invalid\n",
                DOCS.markdown
            ),
        ),
    ] {
        let out = run_okfq(&args, None);
        assert_eq!(out.code, Some(0), "command {args:?} failed: {out:?}");
        assert!(out.stdout.is_empty(), "expected empty stdout for {args:?}");
        assert_eq!(
            out.stderr, expected_stderr,
            "expected exact stderr summary for {args:?}"
        );
    }

    let find_out = run_okfq(
        [
            OsStr::new("find"),
            OsStr::new("--bundle"),
            docs_arg,
            OsStr::new("--type"),
            OsStr::new("Actor"),
        ],
        None,
    );
    assert_eq!(find_out.code, Some(0));
    assert_eq!(find_out.stdout, "actors/developer.md\n");
    assert_eq!(find_out.stderr, "okfq find: 1 result\n");

    let links_out = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--bundle"),
            docs_arg,
            OsStr::new("use-cases/show-help"),
        ],
        None,
    );
    assert_eq!(links_out.code, Some(0));
    assert!(links_out.stdout.contains("actors/developer.md\n"));
    assert!(links_out.stdout.contains("behaviors/help.md\n"));
    assert_eq!(links_out.stderr, "okfq links: 3 results\n");

    let toc_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            docs_arg,
            OsStr::new("--depth"),
            OsStr::new("0"),
        ],
        None,
    );
    assert_eq!(toc_out.code, Some(0));
    assert!(toc_out.stdout.contains("- behaviors/\n"));
    assert_eq!(
        toc_out.stderr,
        format!(
            "okfq toc: 0 concepts shown, {} hidden by --depth\n",
            DOCS.concepts
        )
    );

    // Passing `--help` / `-h` as a value to `find --match` / `--tag` must match concepts rather
    // than printing help.
    let temp = TempDir::new("help-find-value");
    write_file(
        &temp.child("cli.md"),
        "---\ntype: Concept\ntitle: Help Flag\ntags:\n  - \"-h\"\n---\n\nSupports --help output.\n",
    );
    let match_out = run_okfq(
        [
            OsStr::new("find"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            OsStr::new("--match"),
            OsStr::new("--help"),
            OsStr::new("--tag"),
            OsStr::new("-h"),
        ],
        None,
    );
    assert_eq!(match_out.code, Some(0));
    assert_eq!(match_out.stdout, "cli.md\n");
    assert_eq!(match_out.stderr, "okfq find: 1 result\n");
}

#[test]
fn help_lists_format_on_domain_commands_and_rejects_format_on_help() {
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
        let out = run_okfq(["help", subcommand], None);
        assert_help_success(&out);
        assert!(
            out.stdout.contains("--format <fmt>")
                && out
                    .stdout
                    .contains("Output format: text or json (default: text)"),
            "help for {subcommand} must document --format <fmt> (default: text):\n{}",
            out.stdout
        );
    }

    for argv in [
        vec!["help", "--format", "json"],
        vec!["help", "--format=json"],
        vec!["help", "--format", "text"],
        vec!["help", "validate", "--format", "json"],
        vec!["--help", "--format", "json"],
        vec!["-h", "--format", "json"],
        vec!["validate", "--help", "--format", "json"],
    ] {
        let out = run_okfq(argv.clone(), None);
        assert_eq!(out.code, Some(2), "{argv:?} must exit 2");
        assert!(out.stdout.is_empty(), "{argv:?} must leave stdout empty");
        assert_eq!(
            out.stderr.lines().count(),
            2,
            "{argv:?} must emit two-line diagnostic on stderr: {:?}",
            out.stderr
        );
        assert!(out.stderr.contains("error: unexpected argument '--format"));
        assert!(out.stderr.contains(
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details."
        ));
    }
}
