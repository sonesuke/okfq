//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq version`, `okfq --version`, `okfq -V`, `okfq version --help`,
//! `okfq version -h`, and `okfq help version`.
//!
//! Verifies every expected-value row in `docs/behaviors/version.md`, every flow and requirement
//! (`REQ-VER-01` through `REQ-VER-06`) in `docs/use-cases/show-version.md`, `Cargo.toml` package
//! metadata single-source-of-truth parity, filesystem and unresolvable-cwd independence,
//! non-UTF-8 argument handling, broken stdout handling without panicking, and non-regression of
//! all other subcommands.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

/// Serialises every `fork` performed by this test binary.
///
/// `std::io::pipe()` creates its descriptors with a non-atomic `pipe()` + `fcntl(FD_CLOEXEC)` on
/// macOS, so a child spawned by another test thread that is between `fork` and `exec` while the
/// read end of a pipe exists can inherit that read end. For the broken-stdout tests this turns the
/// "broken" pipe into a live one (the child then exits 0). Holding this lock from pipe creation
/// until the spawn has forked makes the leak impossible: no other thread can be inside `fork` while
/// a pipe read end is being created or dropped (#175). Every `Command` spawn in this file must go
/// through `output_under_lock` or `spawn_under_lock` so that all `fork` calls happen under this
/// lock.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

fn lock_spawn() -> std::sync::MutexGuard<'static, ()> {
    SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `spawn` while holding `SPAWN_LOCK` and returns whatever `spawn` returns.
///
/// The lock is released as soon as the child has forked; waiting for the child happens outside the
/// lock so that tests still overlap while their processes run.
fn spawn_under_lock<T>(spawn: impl FnOnce() -> T) -> T {
    let _guard = lock_spawn();
    spawn()
}

/// Runs `Command::output()` while holding `SPAWN_LOCK` and returns its `io::Result`.
///
/// Unlike `spawn_under_lock`, this holds the lock for the child's whole run (fork, wait, pipe
/// drain): `Command::output()` only returns once the child has exited. That is intentional and
/// acceptable for these tests — every spawn here is a short-lived `okfq`/`sh` run — and it keeps
/// the serialisation simple: no `fork` can interleave with a broken-stdout critical section.
fn output_under_lock(command: &mut Command) -> io::Result<Output> {
    spawn_under_lock(|| command.output())
}

#[derive(Debug, PartialEq, Eq)]
struct CliOutput {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn expected_version_line() -> String {
    format!("{} {}\n", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
}

fn read_cargo_toml_package_field(key: &str) -> String {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path).expect("Cargo.toml must be readable");
    let mut in_package = false;
    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            let trimmed = v.trim();
            if let Some(unquoted) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                return unquoted.to_owned();
            }
        }
    }
    panic!("key {key:?} not found under [package] in Cargo.toml");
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
    let output = output_under_lock(&mut command).expect("okfq binary must execute");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

fn assert_version_success(output: &CliOutput, expected: &str) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on version success, got {:?}",
        output.stderr
    );
    assert_eq!(output.stdout, expected);
    assert!(
        output.stdout.ends_with('\n'),
        "version stdout must end with LF: {:?}",
        output.stdout
    );
    assert!(
        !output.stdout.contains('\r'),
        "version stdout must use LF line endings only: {:?}",
        output.stdout
    );
    assert_eq!(
        output.stdout.lines().count(),
        1,
        "version stdout must be exactly one line: {:?}",
        output.stdout
    );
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

fn assert_invalid_invocation(output: &CliOutput, expected_needles: &[&str]) {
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
    assert!(
        output.stderr.contains("okfq help"),
        "stderr diagnostic must guide developer to `okfq help`: {:?}",
        output.stderr
    );
    for needle in expected_needles {
        assert!(
            output.stderr.contains(needle),
            "expected stderr {:?} to contain {:?}",
            output.stderr,
            needle
        );
    }
}

// -----------------------------------------------------------------------------
// Version display forms and Cargo.toml SSoT (`REQ-VER-01`, `REQ-VER-04`)
// -----------------------------------------------------------------------------

#[test]
fn version_forms_emit_identical_single_line_matching_cargo_toml_exit_0_and_empty_stderr() {
    let temp = TempDir::new("version-forms");
    let cargo_name = read_cargo_toml_package_field("name");
    let cargo_version = read_cargo_toml_package_field("version");
    let expected_from_manifest = format!("{cargo_name} {cargo_version}\n");
    let expected = expected_version_line();
    assert_eq!(expected, expected_from_manifest);

    // Confirm Cargo.toml version is strictly a semantic version with no extra text.
    assert_eq!(cargo_name, "okfq");
    let semver_parts: Vec<&str> = cargo_version.split('.').collect();
    assert_eq!(
        semver_parts.len(),
        3,
        "Cargo.toml version should be MAJOR.MINOR.PATCH: {cargo_version:?}"
    );
    assert!(
        semver_parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
        "Cargo.toml version parts should be numeric: {cargo_version:?}"
    );

    let subcmd_out = run_okfq(["version"], Some(temp.path()));
    let long_out = run_okfq(["--version"], Some(temp.path()));
    let short_out = run_okfq(["-V"], Some(temp.path()));

    assert_version_success(&subcmd_out, &expected);
    assert_version_success(&long_out, &expected);
    assert_version_success(&short_out, &expected);

    assert_eq!(subcmd_out.stdout, long_out.stdout);
    assert_eq!(subcmd_out.stdout, short_out.stdout);
    assert_eq!(subcmd_out.stdout.as_bytes(), expected.as_bytes());
}

// -----------------------------------------------------------------------------
// Subcommand help flags on `version` (`REQ-VER-02`, `REQ-VER-04`)
// -----------------------------------------------------------------------------

#[test]
fn version_help_flags_match_okfq_help_version_byte_for_byte() {
    let temp = TempDir::new("version-help");

    let long_help = run_okfq(["version", "--help"], Some(temp.path()));
    let short_help = run_okfq(["version", "-h"], Some(temp.path()));
    let topic_help = run_okfq(["help", "version"], Some(temp.path()));

    assert_help_success(&long_help);
    assert_help_success(&short_help);
    assert_help_success(&topic_help);

    assert_eq!(long_help.stdout, topic_help.stdout);
    assert_eq!(short_help.stdout, topic_help.stdout);

    for needle in [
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
    ] {
        assert!(
            topic_help.stdout.contains(needle),
            "version help must contain {needle:?}:\n{}",
            topic_help.stdout
        );
    }
    assert!(
        !topic_help.stdout.contains("  1  "),
        "version help must not document exit status 1:\n{}",
        topic_help.stdout
    );

    // Global help also registers `version`, `--version`, and `-V`.
    let global_help = run_okfq(["help"], Some(temp.path()));
    assert_help_success(&global_help);
    assert!(global_help.stdout.contains("version"));
    assert!(global_help.stdout.contains("--version"));
    assert!(global_help.stdout.contains("-V"));
}

// -----------------------------------------------------------------------------
// Case sensitivity and invalid arguments (`REQ-VER-01`, `REQ-VER-03`, `REQ-VER-04`)
// -----------------------------------------------------------------------------

#[test]
fn case_mismatched_version_invocations_exit_2_with_diagnostic_and_empty_stdout() {
    let temp = TempDir::new("version-case-sensitive");

    for bad_cmd in [
        "-v",
        "--VERSION",
        "VERSION",
        "Version",
        "--Version",
        "--version=0.1.0",
        "-V=0.1.0",
    ] {
        let quoted = format!("'{bad_cmd}'");
        assert_invalid_invocation(
            &run_okfq([bad_cmd], Some(temp.path())),
            &["unknown subcommand", &quoted],
        );
    }

    assert_invalid_invocation(
        &run_okfq(["VERSION", "--help"], Some(temp.path())),
        &["unknown subcommand", "'VERSION'"],
    );
    assert_invalid_invocation(
        &run_okfq(["VERSION", "-h"], Some(temp.path())),
        &["unknown subcommand", "'VERSION'"],
    );
    assert_invalid_invocation(
        &run_okfq(["help", "VERSION"], Some(temp.path())),
        &["unknown help topic", "'VERSION'"],
    );
}

#[test]
fn invalid_version_arguments_and_flags_exit_2_with_diagnostic_and_empty_stdout() {
    let temp = TempDir::new("version-invalid-args");

    let cases: &[(&[&str], &str)] = &[
        (&["version", "extra"], "extra"),
        (&["--version", "extra"], "extra"),
        (&["-V", "extra"], "extra"),
        (&["version", "--help", "extra"], "extra"),
        (&["version", "-h", "extra"], "extra"),
        (&["version", "--bundle", "./docs"], "--bundle"),
        (&["version", "--quiet"], "--quiet"),
        (&["--version", "--quiet"], "--quiet"),
        (&["-V", "--quiet"], "--quiet"),
        (&["version", "--unknown"], "--unknown"),
        (&["version", "--version"], "--version"),
        (&["version", "-V"], "-V"),
        (&["version", "--help", "--bundle", "./docs"], "--bundle"),
        (&["version", "-h", "--bundle", "./docs"], "--bundle"),
        (&["version", "--help=foo"], "--help=foo"),
        (&["version", "-"], "-"),
        (&["version", "--"], "--"),
        (&["--version", "--help"], "--help"),
        (&["--version", "-h"], "-h"),
        (&["-V", "--help"], "--help"),
        (&["-V", "-h"], "-h"),
        (&["--version", "-V"], "-V"),
        (&["-V", "--version"], "--version"),
        (&["--version", "--version"], "--version"),
        (&["-V", "-V"], "-V"),
        (&["--version", "--bundle", "./docs"], "--bundle"),
        (&["-V", "--bundle", "./docs"], "--bundle"),
    ];

    for (args, expected_token) in cases {
        assert_invalid_invocation(&run_okfq(*args, Some(temp.path())), &[expected_token]);
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_version_arguments_exit_2_without_panicking() {
    use std::os::unix::ffi::OsStrExt;

    let temp = TempDir::new("version-non-utf8");
    let raw_extra = OsStr::from_bytes(b"extra-\xff");
    let raw_flag = OsStr::from_bytes(b"--flag-\xff");
    let raw_cmd = OsStr::from_bytes(b"version-\xff");

    let cases: [Vec<&OsStr>; 7] = [
        vec![OsStr::new("version"), raw_extra],
        vec![OsStr::new("version"), raw_flag],
        vec![OsStr::new("--version"), raw_extra],
        vec![OsStr::new("-V"), raw_extra],
        vec![OsStr::new("version"), OsStr::new("--help"), raw_extra],
        vec![OsStr::new("version"), OsStr::new("-h"), raw_extra],
        vec![raw_cmd],
    ];

    for args in cases {
        let output = run_okfq(args, Some(temp.path()));
        assert_invalid_invocation(&output, &["error:"]);
        assert!(!output.stderr.contains("panicked"));
    }
}

// -----------------------------------------------------------------------------
// Filesystem and working-directory independence (`REQ-VER-05`)
// -----------------------------------------------------------------------------

#[test]
fn version_is_filesystem_independent_never_reads_runtime_cargo_toml_and_leaves_files_unchanged() {
    let empty_temp = TempDir::new("version-fs-empty");
    let cluttered_temp = TempDir::new("version-fs-cluttered");
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");

    // Place a decoy Cargo.toml with a different version plus malformed, unreadable, and
    // dangling-symlink files in `cluttered_temp` to prove runtime filesystem independence.
    write_file(
        &cluttered_temp.child("Cargo.toml"),
        "[package]\nname = \"decoy\"\nversion = \"99.99.99\"\n",
    );
    write_file(&cluttered_temp.child("README.txt"), "not an OKF bundle\n");
    write_file(
        &cluttered_temp.child("broken.md"),
        "---\ntype: [unclosed\n---\n",
    );
    let locked_md = cluttered_temp.child("locked.md");
    write_file(&locked_md, "---\ntype: Concept\n---\n");
    #[cfg(unix)]
    symlink(
        "/nonexistent-okfq-version-target",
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

    let invocations: &[&[&str]] = &[
        &["version"],
        &["--version"],
        &["-V"],
        &["version", "--help"],
        &["version", "-h"],
        &["help", "version"],
        &["version", "extra"],
        &["--version", "extra"],
        &["-V", "extra"],
        &["version", "--bundle", "./docs"],
        &["--version", "--help"],
        &["version", "--help", "extra"],
    ];

    for args in invocations {
        let in_empty = run_okfq(*args, Some(empty_temp.path()));
        let in_cluttered = run_okfq(*args, Some(cluttered_temp.path()));
        let in_docs = run_okfq(*args, Some(&docs_dir));

        assert_eq!(in_empty, in_cluttered, "output differed for {args:?}");
        assert_eq!(in_empty, in_docs, "output differed in docs/ for {args:?}");
    }

    assert_eq!(fingerprint_tree(empty_temp.path()), empty_before);
    assert_eq!(fingerprint_tree(&docs_dir), docs_before);

    #[cfg(unix)]
    drop(_locked_guard);

    let cluttered_after = fingerprint_tree(cluttered_temp.path());
    #[cfg(unix)]
    assert_eq!(cluttered_after.len(), 5);
    #[cfg(not(unix))]
    assert_eq!(cluttered_after.len(), 4);
    assert_eq!(
        std::fs::read_to_string(cluttered_temp.child("Cargo.toml")).expect("decoy readable"),
        "[package]\nname = \"decoy\"\nversion = \"99.99.99\"\n"
    );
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
    let temp = TempDir::new("version-removed-cwd");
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

    let output = output_under_lock(&mut command).expect("shell helper must execute okfq");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

#[cfg(unix)]
fn run_okfq_in_inaccessible_cwd(args: &[&str]) -> CliOutput {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("version-inaccessible-cwd");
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

    let output = output_under_lock(&mut command).expect("shell helper must execute okfq");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

#[cfg(unix)]
#[test]
fn version_succeeds_and_matches_existing_directory_under_unresolvable_cwd() {
    let existing = TempDir::new("version-existing-ref");

    let cases: &[&[&str]] = &[
        &["version"],
        &["--version"],
        &["-V"],
        &["version", "--help"],
        &["version", "-h"],
        &["help", "version"],
        &["version", "extra"],
        &["--version", "extra"],
        &["-V", "extra"],
        &["version", "--bundle", "./docs"],
        &["--version", "--help"],
        &["version", "--help", "extra"],
    ];

    for args in cases {
        let expected = run_okfq(*args, Some(existing.path()));
        let in_removed = run_okfq_in_removed_cwd(args);
        assert_eq!(
            in_removed, expected,
            "removed cwd output must match existing directory for {args:?}"
        );
    }

    if permission_bits_are_enforced() {
        for args in cases {
            let expected = run_okfq(*args, Some(existing.path()));
            let in_inaccessible = run_okfq_in_inaccessible_cwd(args);
            assert_eq!(
                in_inaccessible, expected,
                "inaccessible cwd output must match existing directory for {args:?}"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// Deterministic and repeatable execution (`REQ-VER-06`)
// -----------------------------------------------------------------------------

#[test]
fn version_after_help_emits_only_the_version_line() {
    // Nearest run: repeated_invocations_produce_byte_for_byte_identical_output.
    let temp = TempDir::new("version-after-help");
    let cwd = Some(temp.path());
    let help = run_okfq(["help", "version"], cwd);
    assert_help_success(&help);
    assert!(help.stdout.contains("okfq version <--help|-h>"));
    assert_version_success(&run_okfq(["version"], cwd), &expected_version_line());
}

#[test]
fn repeated_invocations_produce_byte_for_byte_identical_output() {
    let temp = TempDir::new("version-repeat");

    let cases: &[&[&str]] = &[
        &["version"],
        &["--version"],
        &["-V"],
        &["version", "--help"],
        &["version", "-h"],
        &["help", "version"],
        &["version", "extra"],
        &["--version", "extra"],
        &["-V", "extra"],
    ];

    for args in cases {
        let first = run_okfq(*args, Some(temp.path()));
        let second = run_okfq(*args, Some(temp.path()));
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
    let cases: &[(&[&str], &str)] = &[
        (&["version"], "error: failed to write version output"),
        (&["--version"], "error: failed to write version output"),
        (&["-V"], "error: failed to write version output"),
        (&["version", "--help"], "error: failed to write help text"),
        (&["version", "-h"], "error: failed to write help text"),
    ];

    for (args, expected_prefix) in cases {
        // Create the pipe, drop its read end and fork the child while holding `SPAWN_LOCK` so that
        // no other test's child can inherit the read end while it briefly lacks `FD_CLOEXEC` (#175).
        let raw = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe must be creatable");
            drop(reader);

            let mut command = Command::new(OKFQ_BIN);
            command
                .args(*args)
                .stdout(Stdio::from(writer))
                .stderr(Stdio::piped());
            command.output().expect("okfq binary must execute")
        });
        let output = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr must be UTF-8"),
        };

        assert_eq!(
            output.code,
            Some(2),
            "broken stdout for {args:?} must exit 2; stderr={:?}",
            output.stderr
        );
        assert!(output.stdout.is_empty());
        assert!(
            output.stderr.contains(expected_prefix),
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
// Non-regression of other subcommands and flag-value preservation
// -----------------------------------------------------------------------------

#[test]
fn other_subcommands_do_not_regress_and_preserve_version_tokens_in_flag_values() {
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
            OsStr::new("use-cases/show-version"),
        ],
        None,
    );
    assert_eq!(links_out.code, Some(0));
    assert!(links_out.stdout.contains("actors/developer.md\n"));
    assert!(links_out.stdout.contains("behaviors/version.md\n"));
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

    // Passing `--version` and `-V` as values to `find --match` / `--tag` must match concepts
    // rather than printing the CLI version.
    let temp = TempDir::new("version-find-value");
    write_file(
        &temp.child("cli.md"),
        "---\ntype: Concept\ntitle: Version Flag\ntags:\n  - \"-V\"\n---\n\nSupports --version output.\n",
    );
    let match_out = run_okfq(
        [
            OsStr::new("find"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            OsStr::new("--match"),
            OsStr::new("--version"),
            OsStr::new("--tag"),
            OsStr::new("-V"),
        ],
        None,
    );
    assert_eq!(match_out.code, Some(0));
    assert_eq!(match_out.stdout, "cli.md\n");
    assert_eq!(match_out.stderr, "okfq find: 1 result\n");
}

#[test]
fn version_rejects_format_flag_with_two_line_diagnostic() {
    for argv in [
        vec!["version", "--format", "json"],
        vec!["version", "--format=json"],
        vec!["version", "--format", "text"],
        vec!["--version", "--format", "json"],
        vec!["-V", "--format", "json"],
        vec!["version", "--help", "--format", "json"],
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
