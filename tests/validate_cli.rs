//! End-to-end CLI tests invoking the compiled `okfq` binary for `okfq validate [--bundle <path>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/validate.md`, every flow and requirement
//! (`REQ-VAL-01` through `REQ-VAL-10`) in `docs/use-cases/validate-bundle.md`, optional per-`type`
//! Draft 2020-12 JSON Schema validation via bundle-root `.schema/`, operational errors and invalid
//! CLI usage, read-only repeatability, byte-identical non-regression across `deadlinks`,
//! `format --check`, `find`, `links`, and `toc`, and this repository's `docs/` bundle.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::OsStr;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

use crate::common::{
    TempDir, counted, create_dir, expected_ancestor_note, fingerprint_tree,
    write_ancestor_bundle_fixture, write_file,
};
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
    let output = output_under_lock(&mut command).expect("okfq binary must execute");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

fn run_okfq_raw<I, S>(args: I, cwd: Option<&Path>) -> (Option<i32>, Vec<u8>, Vec<u8>)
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
    (output.status.code(), output.stdout, output.stderr)
}

fn run_validate_bundle(bundle: &Path) -> CliOutput {
    run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
        ],
        None,
    )
}

fn run_validate_omitted(cwd: &Path) -> CliOutput {
    run_okfq(["validate"], Some(cwd))
}

fn parse_validate_summary_concepts(
    stderr: &str,
    expected_errors: usize,
    expected_warnings: usize,
    strict: bool,
) -> usize {
    let suffix = format!(
        ", {}, {}{}\n",
        counted(expected_errors, "error", "errors"),
        counted(expected_warnings, "warning", "warnings"),
        if strict {
            " (--strict: warnings fail)"
        } else {
            ""
        }
    );
    let rest = stderr
        .strip_prefix("okfq validate: ")
        .and_then(|s| s.strip_suffix(&suffix))
        .and_then(|s| {
            s.strip_suffix(" concepts")
                .or_else(|| s.strip_suffix(" concept"))
        })
        .unwrap_or_else(|| {
            panic!("expected validate summary ending with {suffix:?}, got {stderr:?}")
        });
    rest.parse::<usize>()
        .unwrap_or_else(|err| panic!("expected decimal concept count in {stderr:?}: {err}"))
}

fn assert_no_findings(output: &CliOutput) -> usize {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "expected empty stdout, got {:?}",
        output.stdout
    );
    parse_validate_summary_concepts(&output.stderr, 0, 0, false)
}

fn assert_finding_prefixes(output: &CliOutput, expected_code: i32, expected_prefixes: &[&str]) {
    assert_eq!(
        output.code,
        Some(expected_code),
        "expected exit {expected_code}; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    let actual_lines: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(
        actual_lines.len(),
        expected_prefixes.len(),
        "unexpected finding count; actual={actual_lines:#?}, expected_prefixes={expected_prefixes:#?}"
    );
    for (line, prefix) in actual_lines.iter().zip(expected_prefixes.iter()) {
        assert!(
            line.starts_with(prefix),
            "expected finding line {line:?} to start with {prefix:?}"
        );
    }
    let expected_errors = actual_lines
        .iter()
        .filter(|line| line.contains(": error:"))
        .count();
    let expected_warnings = actual_lines
        .iter()
        .filter(|line| line.contains(": warning:"))
        .count();
    parse_validate_summary_concepts(&output.stderr, expected_errors, expected_warnings, false);
}

fn assert_warnings_only(output: &CliOutput, expected_prefixes: &[&str]) {
    assert_finding_prefixes(output, 0, expected_prefixes);
    assert!(
        output
            .stdout
            .lines()
            .all(|line| line.contains(": warning:") && !line.contains(": error:")),
        "expected warnings only, got {:?}",
        output.stdout
    );
}

fn assert_conformance_errors(output: &CliOutput, expected_prefixes: &[&str]) {
    assert_finding_prefixes(output, 1, expected_prefixes);
    assert!(
        output
            .stdout
            .lines()
            .all(|line| line.contains(": error:") && !line.contains(": warning:")),
        "expected conformance errors only, got {:?}",
        output.stdout
    );
}

fn assert_errors_and_warnings(output: &CliOutput, expected_prefixes: &[&str]) {
    assert_finding_prefixes(output, 1, expected_prefixes);
    assert!(
        output.stdout.lines().any(|line| line.contains(": error:")),
        "expected at least one conformance error, got {:?}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .lines()
            .any(|line| line.contains(": warning:")),
        "expected at least one warning, got {:?}",
        output.stdout
    );
}

fn assert_operational_error(output: &CliOutput, expected_substrings: &[&str]) {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "operational error must report no bundle findings on stdout, got {:?}",
        output.stdout
    );
    for needle in expected_substrings {
        assert!(
            output.stderr.contains(needle),
            "expected stderr {:?} to contain {:?}",
            output.stderr,
            needle
        );
    }
}

fn assert_explicit_matches_omitted(bundle: &Path) -> CliOutput {
    let explicit = run_validate_bundle(bundle);
    let omitted = run_validate_omitted(bundle);
    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);
    explicit
}

// -----------------------------------------------------------------------------
// Operational errors & CLI usage (Exit status 2, REQ-VAL-01, REQ-VAL-04)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("validate-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    let output = run_validate_bundle(&missing);
    assert_operational_error(&output, &["--bundle path", &missing_str]);

    let mut eq_arg = std::ffi::OsString::from("--bundle=");
    eq_arg.push(&missing);
    let eq_output = run_okfq([OsStr::new("validate"), eq_arg.as_os_str()], None);
    assert_operational_error(&eq_output, &["--bundle path", &missing_str]);
}

#[test]
fn non_directory_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("validate-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    let output = run_validate_bundle(&readme);
    assert_operational_error(&output, &["--bundle path", &readme_str]);
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2() {
    let temp = TempDir::new("validate-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" validate"#)
        .arg("sh")
        .arg(&doomed_dir)
        .arg(OKFQ_BIN);
    let raw_output = output_under_lock(&mut command).expect("shell helper must execute okfq");

    let output = CliOutput {
        code: raw_output.status.code(),
        stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
    };
    assert_operational_error(&output, &["current working directory", "--bundle path"]);
}

#[cfg(unix)]
#[test]
fn unreadable_bundle_root_file_and_inaccessible_cwd_exit_2() {
    if !permission_bits_are_enforced() {
        return;
    }

    // Unreadable explicit `--bundle <path>`.
    {
        let temp = TempDir::new("validate-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        let output = run_validate_bundle(&bundle_dir);
        assert_operational_error(&output, &["--bundle path", &bundle_str]);
    }

    // Unreadable in-bundle `.md` file.
    {
        let temp = TempDir::new("validate-unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let locked_str = locked_md.display().to_string();

        let output = run_validate_bundle(&bundle_dir);
        assert_operational_error(&output, &[&locked_str]);
    }

    // Inaccessible current working directory when `--bundle` is omitted.
    {
        let temp = TempDir::new("validate-inaccessible-cwd");
        let locked_cwd = temp.child("locked-cwd");
        create_dir(&locked_cwd);
        let _restore = UnreadableGuard::new(locked_cwd.clone(), 0o700);
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&locked_cwd, std::fs::Permissions::from_mode(0o700))
                .expect("permissions must be settable");
        }

        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" validate"#)
            .arg("sh")
            .arg(&locked_cwd)
            .arg(OKFQ_BIN);
        let raw_output = output_under_lock(&mut command).expect("shell helper must execute okfq");

        let output = CliOutput {
            code: raw_output.status.code(),
            stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
        };
        assert_operational_error(&output, &["current working directory", "--bundle path"]);
    }
}

#[test]
fn non_utf8_markdown_file_exits_2_naming_failing_path() {
    let temp = TempDir::new("validate-non-utf8");
    let bundle_dir = temp.child("bundle");
    let bad_md = bundle_dir.join("bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bad_str = bad_md.display().to_string();

    let output = run_validate_bundle(&bundle_dir);
    assert_operational_error(&output, &[&bad_str, "UTF-8"]);
}

#[test]
fn invalid_cli_usage_exits_2_without_panicking() {
    let cases: &[(&[&str], &[&str])] = &[
        (
            &[],
            &[
                "missing subcommand",
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        ),
        (&["unknown"], &["unknown subcommand", "unknown"]),
        (&["--bundle", "docs", "validate"], &["unknown subcommand"]),
        (&["validate", "--bundle"], &["missing value", "--bundle"]),
        (
            &["validate", "--bundle", "a", "--bundle", "b"],
            &["duplicate", "--bundle"],
        ),
        (
            &["validate", "--strict", "--strict"],
            &["duplicate", "--strict"],
        ),
        (
            &["validate", "--strict=true"],
            &["unexpected argument", "--strict=true"],
        ),
        (
            &["validate", "--quiet", "--quiet"],
            &["duplicate", "--quiet"],
        ),
        (
            &["validate", "--quiet=true"],
            &["unexpected argument", "--quiet=true"],
        ),
        (&["validate", "-q"], &["unexpected argument", "-q"]),
        (&["validate", "--json"], &["unexpected argument", "--json"]),
        (
            &["validate", "--now", "2026-12-12"],
            &["unexpected argument", "--now"],
        ),
        (
            &["validate", "--bundle", "docs", "extra-positional"],
            &["cannot specify both --bundle", "extra-positional"],
        ),
        (
            &["validate", "docs", "--bundle", "other"],
            &["cannot specify both --bundle", "docs"],
        ),
        (
            &["validate", "docs", "extra-positional"],
            &["extra-positional", "at most one <bundle>"],
        ),
        (&["validate", "--bundle", ""], &["--bundle path"]),
    ];

    for (args, expected_needles) in cases {
        let output = run_okfq(*args, None);
        assert_operational_error(&output, expected_needles);
    }
}

// -----------------------------------------------------------------------------
// Conformant bundles without warnings (Exit status 0, no findings, REQ-VAL-01,
// REQ-VAL-02, REQ-VAL-05)
// -----------------------------------------------------------------------------

// Extends conformant_empty_missing_index_and_full_bundle_exit_0_with_no_findings.
#[test]
fn unknown_well_formed_okf_version_still_validates_the_concept() {
    let temp = TempDir::new("validate-unknown-version");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"9.9\"\n---\n",
    );
    write_file(&bundle_dir.join("item.md"), "---\ntype: Concept\n---\n");

    assert_eq!(
        assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir)),
        1
    );
}

#[test]
fn conformant_empty_missing_index_and_full_bundle_exit_0_with_no_findings() {
    // Empty directory.
    let empty_temp = TempDir::new("validate-conformant-empty");
    assert_no_findings(&assert_explicit_matches_omitted(empty_temp.path()));

    // Missing root `index.md`.
    let no_index_temp = TempDir::new("validate-conformant-no-index");
    let no_index_dir = no_index_temp.child("docs");
    write_file(
        &no_index_dir.join("concepts/item.md"),
        "---\ntype: Concept\ntitle: Item\n---\n\n# Item\n",
    );
    assert_no_findings(&assert_explicit_matches_omitted(&no_index_dir));

    // Full conformant bundle covering root index.md, subdirectory index.md, log.md with code
    // blocks, all optional families, single-item list values, scalar tags, null/empty
    // normalization, and reserved root index.md never classified as a concept.
    let temp = TempDir::new("validate-conformant-full");
    let bundle_dir = temp.child("docs");
    create_dir(&bundle_dir.join("empty-dir"));
    write_file(&bundle_dir.join("assets/diagram.png"), b"PNG");
    write_file(
        &bundle_dir.join("index.md"),
        "\
---
okf_version: \"0.3\"
title: Example Bundle
description: Conformant OKF v0.3 bundle
license: MIT
type: Attested Computation
---

# Example Bundle
",
    );
    write_file(
        &bundle_dir.join("concepts/index.md"),
        "# Concepts\n\nSubdirectory index without frontmatter.\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "\
# Log

## 2026-12-12

- Initial bundle release.

```markdown
## Not a date heading inside a fenced code block
```

    ## Not a date heading inside an indented code block
",
    );
    write_file(
        &bundle_dir.join("concepts/metric.md"),
        "\
---
type: Metric
title: Revenue
description: Daily gross revenue
resource: /assets/diagram.png
tags: [finance, kpi]
sources:
  - resource: https://example.com/warehouse
    id: rev-src
    title: Revenue Table
    author: human:alice
    usage_count: 42
    last_modified: 2026-06-30T14:00:00Z
    usage_window:
      from: 2026-01-01
      to: \"2026-06-30T23:59:59+09:00\"
usage_count: 10
usage_window:
  from: 2026-01-01T00:00:00Z
  to: 2026-06-30 12:30:00-05:00
generated:
  by: okfq/0.1
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: human:alice
    at: 2026-06-30
status: stable
stale_after: 2026-12-31
---

# Revenue
",
    );
    write_file(
        &bundle_dir.join("concepts/tolerant.md"),
        "\
---
type: Attested Computation
runtime: duckdb/1.2
title: null
description: \"\"
resource: []
tags: \"alpha, beta\"
sources:
  resource: ./metric.md
verified:
  by: team:data
  at: 2026-06-30
parameters:
  name: start_date
  type: date
  required: true
stale_after: \"\"
status: deprecated
superseded_by: ./metric.md
executor:
  resource: ./metric.md
  receipt: output_hash
attester:
  resource: ./metric.md
---

# Tolerant Concept
",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));

    // Confirm `--bundle=<path>` and `--bundle .` produce identical results.
    let mut eq_arg = std::ffi::OsString::from("--bundle=");
    eq_arg.push(&bundle_dir);
    assert_no_findings(&run_okfq(
        [OsStr::new("validate"), eq_arg.as_os_str()],
        None,
    ));
    assert_no_findings(&run_okfq(["validate", "--bundle", "."], Some(&bundle_dir)));
}

#[test]
fn conformant_with_unknown_type_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-unknown-type");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/custom.md"),
        "---\ntype: Unregistered Custom Type\ntitle: Custom\n---\n\n# Custom\n",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[test]
fn conformant_with_extension_keys_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-extension-keys");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "\
---
okf_version: \"0.3\"
title: Extended Bundle
x-vendor-bundle: 42
custom_root_meta:
  enabled: true
---

# Extended Bundle
",
    );
    write_file(
        &bundle_dir.join("concepts/extended.md"),
        "\
---
type: Concept
x-custom-flag: true
extra_top_level: [1, 2, 3]
sources:
  - resource: https://example.com/src
    x-source-extra: 123
generated:
  by: okfq/0.1
  x-gen-model: local
verified:
  - by: human:alice
    at: 2026-06-30
    x-confidence: 0.99
executor:
  resource: https://example.com/runner
  x-env: prod
attester:
  resource: https://example.com/attester
  x-key: ed25519
---

# Extended Concept
",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[test]
fn conformant_with_broken_links_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-broken-links");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/links.md"),
        "\
---
type: Attested Computation
runtime: duckdb/1.2
resource: /does/not/exist.sql
sources:
  - resource: ./missing-source.md
computation: /missing/query.sql
executor:
  resource: /missing/executor.md
attester:
  resource: /missing/attester.md
superseded_by: ./missing-v2.md
---

See [broken link](/nowhere/missing.md) and [relative](../absent.md).
",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[test]
fn conformant_with_dot_path_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-dot-path");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/valid.md"),
        "---\ntype: Concept\ntitle: Valid\n---\n\n# Valid\n",
    );
    // Dot-path files and directories with invalid YAML, duplicate keys, invalid reserved files,
    // and invalid UTF-8 bytes must be excluded and never read.
    write_file(
        &bundle_dir.join(".hidden/invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &bundle_dir.join(".hidden/index.md"),
        "---\ntitle: Forbidden\n---\n",
    );
    write_file(
        &bundle_dir.join(".hidden/log.md"),
        "---\ntitle: Forbidden\n---\n\n## Not a date\n",
    );
    write_file(&bundle_dir.join(".hidden/non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join(".dotfile.md"),
        "---\ntype: A\ntype: B\n---\n",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[cfg(unix)]
#[test]
fn conformant_with_external_target_symlink_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-external-symlink");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    write_file(
        &bundle_dir.join("concepts/valid.md"),
        "---\ntype: Concept\ntitle: Valid\n---\n\n# Valid\n",
    );
    write_file(
        &outside_dir.join("invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &outside_dir.join("index.md"),
        "---\ntitle: Forbidden\n---\n",
    );
    write_file(
        &outside_dir.join("log.md"),
        "---\ntitle: Forbidden\n---\n\n## Not a date\n",
    );
    write_file(&outside_dir.join("non-utf8.md"), [0xff_u8, 0xfe]);

    symlink(
        outside_dir.join("invalid.md"),
        &bundle_dir.join("ext-invalid.md"),
    );
    symlink(&outside_dir, &bundle_dir.join("ext-dir"));

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

// -----------------------------------------------------------------------------
// Warning-only conformant bundles (Exit status 0, warnings only, REQ-VAL-02..04)
// -----------------------------------------------------------------------------

#[test]
fn non_concept_markdown_files_exit_0_with_warnings_only() {
    let temp = TempDir::new("validate-non-concept");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("README.md"), "# Plain Readme\n");
    write_file(
        &bundle_dir.join("concepts/missing-type.md"),
        "---\ntitle: Missing Type\n---\n\n# Body\n",
    );
    write_file(
        &bundle_dir.join("concepts/empty-type.md"),
        "---\ntype: \"\"\n---\n\n# Body\n",
    );
    write_file(
        &bundle_dir.join("concepts/null-type.md"),
        "---\ntype: null\n---\n\n# Body\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_warnings_only(
        &output,
        &[
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "concepts/empty-type.md:2: warning: non-concept .md file: type:",
            "concepts/missing-type.md:1: warning: non-concept .md file: type:",
            "concepts/null-type.md:2: warning: non-concept .md file: type:",
        ],
    );
}

#[test]
fn missing_required_entry_keys_exit_0_with_warnings_only() {
    let temp = TempDir::new("validate-missing-required-key");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/incomplete.md"),
        "\
---
type: Attested Computation
sources:
  - title: Missing resource
generated:
  at: 2026-06-30
verified:
  - at: 2026-06-30
  - by: human:alice
parameters:
  - type: string
  - name: limit
---

# Incomplete
",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_warnings_only(
        &output,
        &[
            "concepts/incomplete.md:4: warning: missing required entry key: sources[0].resource:",
            "concepts/incomplete.md:5: warning: missing required entry key: generated.by:",
            "concepts/incomplete.md:8: warning: missing required entry key: verified[0].by:",
            "concepts/incomplete.md:9: warning: missing required entry key: verified[1].at:",
            "concepts/incomplete.md:1: warning: missing required entry key: runtime:",
            "concepts/incomplete.md:11: warning: missing required entry key: parameters[0].name:",
            "concepts/incomplete.md:12: warning: missing required entry key: parameters[1].type:",
        ],
    );
}

#[test]
fn malformed_timestamp_and_field_shape_exit_0_with_warnings_only() {
    let temp = TempDir::new("validate-malformed-ts-shape");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: 0.3\n---\n\n# Root Index\n",
    );
    write_file(
        &bundle_dir.join("concepts/bad-timestamps.md"),
        "\
---
type: Concept
stale_after: \"2026-06-30T14:00:00\"
generated:
  by: okfq/0.1
  at: not-a-timestamp
verified:
  - by: human:alice
    at: 2026-02-29
sources:
  - resource: ./src.md
    last_modified: \"2026-06-30 14:00:00\"
    usage_window:
      from: 2026-13-01
      to: \"2026-04-31\"
usage_window:
  from: \"2026-06-30T14:00:00+0900\"
---

# Bad Timestamps
",
    );
    write_file(
        &bundle_dir.join("concepts/bad-shapes.md"),
        "\
---
type: Concept
usage_count: \"many\"
usage_window: \"2026-01-01/2026-06-30\"
generated: \"okfq/0.1\"
parameters:
  - name: p
    type: string
    required: \"yes\"
executor: \"not-a-mapping\"
attester: [not-a-mapping]
---

# Bad Shapes
",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_warnings_only(
        &output,
        &[
            "concepts/bad-shapes.md:3: warning: malformed field shape: usage_count:",
            "concepts/bad-shapes.md:4: warning: malformed field shape: usage_window:",
            "concepts/bad-shapes.md:5: warning: malformed field shape: generated:",
            "concepts/bad-shapes.md:9: warning: malformed field shape: parameters[0].required:",
            "concepts/bad-shapes.md:10: warning: malformed field shape: executor:",
            "concepts/bad-shapes.md:11: warning: malformed field shape: attester:",
            "concepts/bad-timestamps.md:12: warning: malformed timestamp: sources[0].last_modified:",
            "concepts/bad-timestamps.md:14: warning: malformed timestamp: sources[0].usage_window.from:",
            "concepts/bad-timestamps.md:15: warning: malformed timestamp: sources[0].usage_window.to:",
            "concepts/bad-timestamps.md:17: warning: malformed timestamp: usage_window.from:",
            "concepts/bad-timestamps.md:6: warning: malformed timestamp: generated.at:",
            "concepts/bad-timestamps.md:9: warning: malformed timestamp: verified[0].at:",
            "concepts/bad-timestamps.md:3: warning: malformed timestamp: stale_after:",
            "index.md:2: warning: malformed field shape: okf_version:",
        ],
    );

    let stale_line = output
        .stdout
        .lines()
        .find(|line| line.contains(": stale_after:"))
        .expect("stale_after warning must be present");
    assert!(
        stale_line.contains("malformed") && stale_line.contains("not be treated as fresh"),
        "stale_after diagnostic must report malformed and not fresh: {stale_line:?}"
    );
}

#[test]
fn unknown_vocabulary_value_exits_0_with_warnings_only() {
    let temp = TempDir::new("validate-unknown-vocab");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/archived.md"),
        "---\ntype: Metric\nstatus: archived\n---\n\n# Archived\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_warnings_only(
        &output,
        &["concepts/archived.md:3: warning: unknown vocabulary value: status:"],
    );
    assert!(output.stdout.contains("archived"));
}

// -----------------------------------------------------------------------------
// Non-conformant bundles (Exit status 1, conformance errors / errors + warnings,
// REQ-VAL-02..04)
// -----------------------------------------------------------------------------

#[test]
fn invalid_yaml_frontmatter_exits_1_with_conformance_errors() {
    let temp = TempDir::new("validate-invalid-yaml");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("index.md"), "---\n- not-a-mapping\n---\n");
    write_file(
        &bundle_dir.join("concepts/unclosed.md"),
        "---\ntype: Concept\n# Body\n",
    );
    write_file(
        &bundle_dir.join("concepts/bad-syntax.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/scalar-root.md"),
        "---\njust a scalar\n---\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "concepts/bad-syntax.md:3: error: invalid YAML frontmatter: frontmatter:",
            "concepts/scalar-root.md:1: error: invalid YAML frontmatter: frontmatter:",
            "concepts/unclosed.md:1: error: invalid YAML frontmatter: frontmatter:",
            "index.md:1: error: invalid YAML frontmatter: frontmatter:",
        ],
    );
}

#[test]
fn duplicate_frontmatter_keys_exits_1_with_conformance_errors() {
    let temp = TempDir::new("validate-dup-keys");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\nokf_version: \"0.3\"\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup-top.md"),
        "---\ntype: Concept\ntype: Duplicate\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup-nested.md"),
        "\
---
type: Concept
sources:
  - resource: ./a.md
    resource: ./b.md
---
",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "concepts/dup-nested.md:5: error: duplicate frontmatter keys: frontmatter:",
            "concepts/dup-top.md:3: error: duplicate frontmatter keys: frontmatter:",
            "index.md:3: error: duplicate frontmatter keys: frontmatter:",
        ],
    );
    let dup_lines: Vec<&str> = output.stdout.lines().collect();
    assert!(dup_lines[0].contains("line 4"));
    assert!(dup_lines[1].contains("line 2"));
    assert!(dup_lines[2].contains("line 2"));
}

#[test]
fn invalid_subdirectory_index_exits_1_with_conformance_errors() {
    let temp = TempDir::new("validate-invalid-subdir-index");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("actors/index.md"),
        "---\ntitle: Actors\n---\n\n# Actors\n",
    );
    write_file(
        &bundle_dir.join("a/b/index.md"),
        "---\ntitle: Unclosed\n# Nested\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "a/b/index.md:1: error: invalid subdirectory index.md: frontmatter:",
            "actors/index.md:1: error: invalid subdirectory index.md: frontmatter:",
        ],
    );
}

#[test]
fn invalid_log_md_exits_1_with_conformance_errors() {
    let temp = TempDir::new("validate-invalid-log");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("log.md"),
        "\
---
title: Forbidden Frontmatter
---

# Log

## 2026-12-12

- Valid entry.

## 2026-02-29

- Invalid non-leap calendar date.
",
    );
    write_file(
        &bundle_dir.join("sub/log.md"),
        "# Sub Log\n\n## December 12, 2026\n\n- Not ISO 8601.\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "log.md:1: error: invalid log.md: frontmatter:",
            "log.md:11: error: invalid log.md: ## 2026-02-29:",
            "sub/log.md:3: error: invalid log.md: ## December 12, 2026:",
        ],
    );
}

#[test]
fn conformance_error_and_warning_exits_1_reporting_both() {
    let temp = TempDir::new("validate-error-and-warning");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("README.md"), "# Non-concept readme\n");
    write_file(
        &bundle_dir.join("concepts/bad-meta.md"),
        "---\ntype: Metric\nstatus: retired\nstale_after: invalid\n---\n# Metric\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup.md"),
        "---\ntype: Concept\ntype: Duplicate\n---\n# Dup\n",
    );
    write_file(
        &bundle_dir.join("sub/index.md"),
        "---\ntitle: Forbidden\n---\n# Sub\n",
    );
    write_file(&bundle_dir.join("log.md"), "# Log\n\n## 2026-04-31\n");

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_errors_and_warnings(
        &output,
        &[
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "concepts/bad-meta.md:3: warning: unknown vocabulary value: status:",
            "concepts/bad-meta.md:4: warning: malformed timestamp: stale_after:",
            "concepts/dup.md:3: error: duplicate frontmatter keys: frontmatter:",
            "log.md:3: error: invalid log.md: ## 2026-04-31:",
            "sub/index.md:1: error: invalid subdirectory index.md: frontmatter:",
        ],
    );
}

// -----------------------------------------------------------------------------
// Read-only and repeatable execution (REQ-VAL-06) & Repository docs/ self-check
// -----------------------------------------------------------------------------

#[test]
fn read_only_and_repeatable_execution_leaves_bundle_unchanged() {
    let temp = TempDir::new("validate-repeatable");

    // 1. Conformant bundle (`validate -> validate`).
    let clean_dir = temp.child("clean");
    write_file(
        &clean_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntitle: Clean\n---\n# Clean\n",
    );
    write_file(
        &clean_dir.join("actors/dev.md"),
        "---\ntype: Actor\ntitle: Dev\n---\n# Dev\n",
    );

    let clean_before = fingerprint_tree(&clean_dir);
    let first_clean = run_validate_bundle(&clean_dir);
    let second_clean = run_validate_bundle(&clean_dir);
    let clean_after = fingerprint_tree(&clean_dir);

    assert_no_findings(&first_clean);
    assert_no_findings(&second_clean);
    assert_eq!(first_clean.code, second_clean.code);
    assert_eq!(first_clean.stdout, second_clean.stdout);
    assert_eq!(first_clean.stderr, second_clean.stderr);
    assert_eq!(
        clean_after, clean_before,
        "okfq validate must leave clean bundles unchanged"
    );

    // 2. Warnings-only bundle (`validate -> validate` with omitted `--bundle`).
    let warn_dir = temp.child("warnings");
    write_file(&warn_dir.join("README.md"), "# Plain readme\n");
    let warn_before = fingerprint_tree(&warn_dir);
    let first_warn = run_validate_omitted(&warn_dir);
    let second_warn = run_validate_omitted(&warn_dir);
    let warn_after = fingerprint_tree(&warn_dir);

    assert_warnings_only(
        &first_warn,
        &["README.md:1: warning: non-concept .md file: frontmatter:"],
    );
    assert_eq!(first_warn.code, second_warn.code);
    assert_eq!(first_warn.stdout, second_warn.stdout);
    assert_eq!(first_warn.stderr, second_warn.stderr);
    assert_eq!(
        warn_after, warn_before,
        "okfq validate must leave warning-only bundles unchanged"
    );

    // 3. Conformance error and warning bundle (`validate -> validate`).
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join("README.md"), "# Plain readme\n");
    write_file(
        &mixed_dir.join("dup.md"),
        "---\ntype: Concept\ntype: Duplicate\n---\n",
    );
    let mixed_before = fingerprint_tree(&mixed_dir);
    let first_mixed = run_validate_omitted(&mixed_dir);
    let second_mixed = run_validate_omitted(&mixed_dir);
    let mixed_after = fingerprint_tree(&mixed_dir);

    assert_errors_and_warnings(
        &first_mixed,
        &[
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "dup.md:3: error: duplicate frontmatter keys: frontmatter:",
        ],
    );
    assert_eq!(first_mixed.code, second_mixed.code);
    assert_eq!(first_mixed.stdout, second_mixed.stdout);
    assert_eq!(first_mixed.stderr, second_mixed.stderr);
    assert_eq!(
        mixed_after, mixed_before,
        "okfq validate must leave non-conformant bundles unchanged across repeated invocations"
    );
}

#[test]
fn repository_docs_bundle_passes_with_explicit_bundle_and_omitted_cwd() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let explicit = run_okfq(["validate", "--bundle", "docs"], Some(&repo_root));
    assert_eq!(assert_no_findings(&explicit), DOCS.concepts);
    assert_eq!(
        explicit.stderr,
        format!(
            "okfq validate: {} concepts, 0 errors, 0 warnings\n",
            DOCS.concepts
        )
    );

    let omitted = run_validate_omitted(&docs_dir);
    assert_eq!(assert_no_findings(&omitted), DOCS.concepts);

    let strict = run_okfq(
        ["validate", "--strict", "--bundle", "docs"],
        Some(&repo_root),
    );
    assert_eq!(strict.code, Some(0));
    assert!(strict.stdout.is_empty());
    assert_eq!(
        strict.stderr,
        format!(
            "okfq validate: {} concepts, 0 errors, 0 warnings (--strict: warnings fail)\n",
            DOCS.concepts
        )
    );

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(after, before, "validating docs/ must not mutate docs/");
}

// -----------------------------------------------------------------------------
// Optional per-type JSON Schema validation via bundle-root `.schema/`
// (`docs/behaviors/validate.md`, `REQ-VAL-07` through `REQ-VAL-10`)
// -----------------------------------------------------------------------------

#[test]
fn no_schema_baseline_and_empty_or_non_directory_schema_preserve_existing_behavior() {
    // 1. No `.schema/` directory with raw scalar tags, empty strings, null, and `.nan` extension
    //    value remains conformant (`Exit status` 0, no findings).
    let no_schema_ok = TempDir::new("validate-no-schema-ok");
    let ok_dir = no_schema_ok.child("docs");
    write_file(
        &ok_dir.join("concepts/metric.md"),
        "\
---
type: Metric
title: \"\"
description: null
tags: finance
x-ratio: .nan
---

# Metric
",
    );
    assert_no_findings(&assert_explicit_matches_omitted(&ok_dir));

    // 2. No `.schema/` directory with invalid YAML still exits 1 with conformance errors.
    let no_schema_err = TempDir::new("validate-no-schema-err");
    let err_dir = no_schema_err.child("docs");
    write_file(
        &err_dir.join("concepts/broken.md"),
        "---\ntype: [unclosed\n---\n",
    );
    let err_out = assert_explicit_matches_omitted(&err_dir);
    assert_conformance_errors(
        &err_out,
        &["concepts/broken.md:3: error: invalid YAML frontmatter: frontmatter:"],
    );

    // 3. Empty `.schema/` directory (0 direct `.json` files) performs no schema validation.
    let empty_schema = TempDir::new("validate-empty-schema-dir");
    let empty_dir = empty_schema.child("docs");
    create_dir(&empty_dir.join(".schema"));
    write_file(
        &empty_dir.join("concepts/metric.md"),
        "---\ntype: Metric\ntags: scalar-tag\nx-ratio: .nan\n---\n",
    );
    assert_no_findings(&assert_explicit_matches_omitted(&empty_dir));

    // 4. Regular file named `.schema` (even non-UTF-8) is skipped without reading.
    let file_schema = TempDir::new("validate-file-named-schema");
    let file_dir = file_schema.child("docs");
    write_file(&file_dir.join(".schema"), [0xff_u8, 0xfe]);
    write_file(
        &file_dir.join("concepts/metric.md"),
        "---\ntype: Metric\n---\n",
    );
    assert_no_findings(&assert_explicit_matches_omitted(&file_dir));
}

#[test]
fn conformant_with_matching_schema_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-matching-schema");
    let bundle_dir = temp.child("docs");

    // Shared sibling `.schema/common.json` referenced via relative `$ref`.
    write_file(
        &bundle_dir.join(".schema/common.json"),
        r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "_Common",
  "$defs": {
    "slug": {
      "type": "string",
      "pattern": "^[a-z0-9-]+$"
    }
  }
}"#,
    );
    // Schema with explicit Draft 2020-12 `$schema`, local `$defs`/`$ref`, sibling `$ref`,
    // RFC 3339 date/timestamp pattern checks, and `format` annotation-only keyword.
    write_file(
        &bundle_dir.join(".schema/metric.json"),
        r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["type", "title", "tags", "stale_after", "recorded_at"],
  "properties": {
    "type": { "const": "Metric" },
    "title": { "$ref": "#/$defs/nonEmpty" },
    "tags": {
      "type": "array",
      "items": { "$ref": "common.json#/$defs/slug" },
      "minItems": 1
    },
    "stale_after": {
      "type": "string",
      "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"
    },
    "recorded_at": {
      "type": "string",
      "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"
    },
    "contact": {
      "type": "string",
      "format": "email"
    }
  },
  "additionalProperties": false,
  "$defs": {
    "nonEmpty": { "type": "string", "minLength": 1 }
  }
}"##,
    );
    // Schema with omitted `$schema` (defaults to Draft 2020-12) allowing raw null/empty values.
    write_file(
        &bundle_dir.join(".schema/note.json"),
        r#"{
  "x-okf-type": "Note",
  "type": "object",
  "required": ["type", "title", "description", "tags"],
  "properties": {
    "type": { "const": "Note" },
    "title": { "const": "" },
    "description": { "type": "null" },
    "tags": { "type": "array", "maxItems": 0 }
  }
}"#,
    );
    // Case-sensitive distinct schema for `"metric"` (lowercase).
    write_file(
        &bundle_dir.join(".schema/lower-metric.json"),
        r#"{
  "x-okf-type": "metric",
  "type": "object",
  "required": ["type", "lower_only"],
  "properties": {
    "type": { "const": "metric" },
    "lower_only": { "type": "boolean" }
  }
}"#,
    );

    // Reserved root `index.md` with `type: Metric` is never matched as a concept.
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Metric\n---\n\n# Root Index\n",
    );
    write_file(&bundle_dir.join("log.md"), "# Log\n\n## 2026-12-12\n");
    write_file(
        &bundle_dir.join("concepts/revenue.md"),
        "\
---
type: Metric
title: \"Revenue (\u{65e5}\u{672c}\u{8a9e})\"
tags:
  - finance-kpi
  - daily-revenue
stale_after: 2026-12-31
recorded_at: !<tag:yaml.org,2002:timestamp> 2026-06-30 14:00:00Z
contact: not-an-email-still-passes-format-annotation
---

# Revenue

Arbitrary Markdown body is never validated by `.schema/`.
",
    );
    write_file(
        &bundle_dir.join("concepts/note.md"),
        "---\ntype: Note\ntitle: \"\"\ndescription: null\ntags: []\n---\n\n# Note\n",
    );
    write_file(
        &bundle_dir.join("concepts/lower.md"),
        "---\ntype: metric\nlower_only: true\n---\n\n# Lowercase Metric\n",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));

    // Confirm `--bundle=<path>` and `--bundle .` match identically.
    let mut eq_arg = std::ffi::OsString::from("--bundle=");
    eq_arg.push(&bundle_dir);
    assert_no_findings(&run_okfq(
        [OsStr::new("validate"), eq_arg.as_os_str()],
        None,
    ));
    assert_no_findings(&run_okfq(["validate", "--bundle", "."], Some(&bundle_dir)));
}

#[test]
fn conformant_with_unmatched_type_under_schema_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-unmatched-type-schema");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/metric.json"),
        r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["type", "title", "tags"]
}"#,
    );
    write_file(
        &bundle_dir.join("concepts/actor.md"),
        "---\ntype: Actor\n---\n\n# Actor\n",
    );
    // Exact case-sensitive matching: `metric` and `METRIC` do not match `"Metric"` and pass
    // through without schema validation even with `.nan` extension values.
    write_file(
        &bundle_dir.join("concepts/lower.md"),
        "---\ntype: metric\nx-val: .nan\n---\n\n# Lower\n",
    );
    write_file(
        &bundle_dir.join("concepts/upper.md"),
        "---\ntype: METRIC\n---\n\n# Upper\n",
    );
    write_file(
        &bundle_dir.join("concepts/custom.md"),
        "---\ntype: Unregistered Custom Type\n---\n\n# Custom\n",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[test]
fn conformant_with_subdirectory_schema_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-subdir-schema");
    let bundle_dir = temp.child("docs");

    // Subdirectory `.schema/` files (invalid JSON, missing x-okf-type, non-UTF-8) and
    // differently cased root `.SCHEMA/` must be ignored without reading.
    write_file(&bundle_dir.join("sub/.schema/broken.json"), "{not json");
    write_file(
        &bundle_dir.join("sub/.schema/no-type.json"),
        r#"{"type":"object"}"#,
    );
    write_file(
        &bundle_dir.join("a/b/.schema/non-utf8.json"),
        [0xff_u8, 0xfe],
    );
    write_file(&bundle_dir.join(".SCHEMA/broken.json"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("sub/concept.md"),
        "---\ntype: Concept\n---\n\n# Concept\n",
    );

    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));

    // Adding a valid bundle-root `.schema/concept.json` alongside subdirectory `.schema/` still
    // validates cleanly while ignoring subdirectory `.schema/`.
    write_file(
        &bundle_dir.join(".schema/concept.json"),
        r#"{"x-okf-type":"Concept","type":"object","required":["type"]}"#,
    );
    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[test]
fn conformant_with_non_json_file_in_schema_exits_0_with_no_findings() {
    let temp = TempDir::new("validate-non-json-in-schema");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("concepts/metric.md"),
        "---\ntype: Metric\ntitle: Revenue\n---\n\n# Revenue\n",
    );
    // Ignored entries inside `.schema/`: non-`.json` files, uppercase `.JSON`, dot-files, and
    // nested subdirectories (even when a nested directory name ends with `.json`). Invalid UTF-8
    // bytes prove ignored entries are never read.
    write_file(
        &bundle_dir.join(".schema/README.md"),
        "---\ntype: [unclosed\n---\n\n[broken](missing.md)\n",
    );
    write_file(&bundle_dir.join(".schema/notes.txt"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/UPPER.JSON"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/metric.json.bak"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/.hidden.json"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join(".schema/nested/broken.json"),
        [0xff_u8, 0xfe],
    );
    write_file(
        &bundle_dir.join(".schema/nested.json/broken.json"),
        [0xff_u8, 0xfe],
    );

    // 1. `.schema/` containing only ignored non-`.json` / nested entries exits 0.
    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));

    // 2. Valid `.schema/metric.json` alongside ignored non-`.json` / nested entries exits 0.
    write_file(
        &bundle_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["type","title"]}"#,
    );
    assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));
}

#[cfg(unix)]
#[test]
fn schema_symlinks_escaping_bundle_root_or_looping_are_skipped_while_in_bundle_symlink_validates() {
    let temp = TempDir::new("validate-schema-symlinks");
    let outside_dir = temp.child("outside");
    let prefix_sibling = temp.child("bundle-outside");
    write_file(&outside_dir.join("evil.json"), "{not valid json");
    write_file(&outside_dir.join("non-utf8.json"), [0xff_u8, 0xfe]);
    write_file(&prefix_sibling.join("sibling.json"), [0xff_u8, 0xfe]);

    // 1. Escaping, prefix-sibling, looping, dangling, and dot-escaping symlinks inside `.schema/`
    //    are skipped cleanly without reading.
    {
        let bundle_dir = temp.child("bundle");
        write_file(
            &bundle_dir.join("concepts/metric.md"),
            "---\ntype: Metric\ntitle: Revenue\n---\n",
        );
        write_file(
            &bundle_dir.join(".schema/metric.json"),
            r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
        );
        write_file(&bundle_dir.join(".hidden/secret.json"), [0xff_u8, 0xfe]);

        symlink(
            outside_dir.join("evil.json"),
            &bundle_dir.join(".schema/ext-json.json"),
        );
        symlink(
            outside_dir.join("non-utf8.json"),
            &bundle_dir.join(".schema/ext-utf8.json"),
        );
        symlink(
            prefix_sibling.join("sibling.json"),
            &bundle_dir.join(".schema/prefix-escape.json"),
        );
        symlink("loop.json", &bundle_dir.join(".schema/loop.json"));
        symlink("missing.json", &bundle_dir.join(".schema/dangling.json"));
        symlink(
            "../.hidden/secret.json",
            &bundle_dir.join(".schema/dot-escape.json"),
        );

        assert_no_findings(&assert_explicit_matches_omitted(&bundle_dir));

        // Adding a valid in-bundle symlink inside `.schema/` loads and validates matching concepts.
        write_file(
            &bundle_dir.join("shared/actor.json"),
            r#"{"x-okf-type":"Actor","type":"object","required":["title"]}"#,
        );
        symlink(
            "../shared/actor.json",
            &bundle_dir.join(".schema/actor-alias.json"),
        );
        write_file(
            &bundle_dir.join("concepts/actor.md"),
            "---\ntype: Actor\n---\n",
        );

        let output = assert_explicit_matches_omitted(&bundle_dir);
        assert_conformance_errors(
            &output,
            &["concepts/actor.md:1: error: frontmatter schema violation: required:"],
        );
        assert!(output.stdout.contains(".schema/actor-alias.json"));
    }

    // 2. `<bundle-root>/.schema` itself as a symlink pointing outside the bundle root is skipped.
    {
        let ext_root_dir = temp.child("ext-root-schema");
        write_file(
            &ext_root_dir.join("concepts/item.md"),
            "---\ntype: Item\n---\n",
        );
        symlink(&outside_dir, &ext_root_dir.join(".schema"));

        assert_no_findings(&assert_explicit_matches_omitted(&ext_root_dir));
    }
}

#[test]
fn frontmatter_schema_violation_exits_1_with_concept_schema_and_keyword_paths() {
    let temp = TempDir::new("validate-schema-violation");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/common.json"),
        r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "_Common",
  "$defs": {
    "slug": { "type": "string", "pattern": "^[a-z0-9-]+$" }
  }
}"#,
    );
    write_file(
        &bundle_dir.join(".schema/metric.json"),
        r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["type", "title", "tags"],
  "properties": {
    "type": { "const": "Metric" },
    "title": { "type": "string", "minLength": 1 },
    "tags": {
      "type": "array",
      "items": { "$ref": "common.json#/$defs/slug" },
      "minItems": 1
    }
  },
  "additionalProperties": false
}"#,
    );

    // Raw YAML 1.2 without OKF Section 11.2 normalization:
    // - scalar `tags` stays string (not wrapped in a 1-item array), failing `properties/tags/type`
    // - missing `title` fails `required`
    write_file(
        &bundle_dir.join("concepts/bad-scalar.md"),
        "---\ntype: Metric\ntags: finance\n---\n\n# Bad Scalar\n",
    );
    // - empty string `title: ""` stays present, failing `properties/title/minLength`
    // - empty list `tags: []` stays present, failing `properties/tags/minItems`
    // - extra key fails `additionalProperties`
    write_file(
        &bundle_dir.join("concepts/bad-empty.md"),
        "---\ntype: Metric\ntitle: \"\"\ntags: []\nextra: 123\n---\n\n# Bad Empty\n",
    );
    // - `title: null` stays null (not treated as absent), failing `properties/title/type`
    // - invalid tag item fails sibling `$ref` pattern `properties/tags/items/$ref/pattern`
    write_file(
        &bundle_dir.join("concepts/bad-null.md"),
        "---\ntype: Metric\ntitle: null\ntags:\n  - BAD TAG!\n---\n\n# Bad Null\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "concepts/bad-empty.md:5: error: frontmatter schema violation: additionalProperties:",
            "concepts/bad-empty.md:4: error: frontmatter schema violation: properties/tags/minItems:",
            "concepts/bad-empty.md:3: error: frontmatter schema violation: properties/title/minLength:",
            "concepts/bad-null.md:5: error: frontmatter schema violation: properties/tags/items/$ref/pattern:",
            "concepts/bad-null.md:3: error: frontmatter schema violation: properties/title/type:",
            "concepts/bad-scalar.md:3: error: frontmatter schema violation: properties/tags/type:",
            "concepts/bad-scalar.md:1: error: frontmatter schema violation: required:",
        ],
    );
    assert!(
        output
            .stdout
            .lines()
            .all(|line| line.contains(".schema/metric.json")),
        "every violation line must report `.schema/metric.json`: {:?}",
        output.stdout
    );

    // Invalid YAML, duplicate frontmatter keys, and reserved `index.md` are never matched
    // against `.schema/*.json`.
    let non_matching_dir = temp.child("non-matching");
    write_file(
        &non_matching_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
    );
    write_file(
        &non_matching_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Metric\n---\n",
    );
    write_file(
        &non_matching_dir.join("concepts/bad-yaml.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &non_matching_dir.join("concepts/dup.md"),
        "---\ntype: Metric\ntype: Metric\n---\n",
    );
    let non_matching_out = assert_explicit_matches_omitted(&non_matching_dir);
    assert_conformance_errors(
        &non_matching_out,
        &[
            "concepts/bad-yaml.md:3: error: invalid YAML frontmatter: frontmatter:",
            "concepts/dup.md:3: error: duplicate frontmatter keys: frontmatter:",
        ],
    );
    assert!(
        !non_matching_out
            .stdout
            .contains("frontmatter schema violation")
    );
}

#[test]
fn unrepresentable_yaml_frontmatter_values_exit_1_without_panicking() {
    let temp = TempDir::new("validate-unrepresentable-yaml");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object"}"#,
    );
    write_file(
        &bundle_dir.join("concepts/unrepresentable.md"),
        "\
---
type: Metric
123: numeric-key
pos_inf: .inf
neg_inf: -.inf
ratio: .nan
nested:
  true: bool-key
  items:
    - 1
    - .nan
bad_ts: !<tag:yaml.org,2002:timestamp> 2023-02-29
custom_tag: !custom hello
---

# Unrepresentable
",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            "concepts/unrepresentable.md:3: error: unrepresentable YAML frontmatter value: frontmatter:",
            "concepts/unrepresentable.md:4: error: unrepresentable YAML frontmatter value: pos_inf:",
            "concepts/unrepresentable.md:5: error: unrepresentable YAML frontmatter value: neg_inf:",
            "concepts/unrepresentable.md:6: error: unrepresentable YAML frontmatter value: ratio:",
            "concepts/unrepresentable.md:8: error: unrepresentable YAML frontmatter value: nested:",
            "concepts/unrepresentable.md:11: error: unrepresentable YAML frontmatter value: nested.items[1]:",
            "concepts/unrepresentable.md:12: error: unrepresentable YAML frontmatter value: bad_ts:",
            "concepts/unrepresentable.md:13: error: unrepresentable YAML frontmatter value: custom_tag:",
        ],
    );
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert!(
        lines
            .iter()
            .all(|line| line.contains(".schema/metric.json")),
        "every unrepresentable-YAML finding must report `.schema/metric.json`: {:?}",
        output.stdout
    );
    assert!(lines[0].contains("non-string mapping key"));
    assert!(lines[1].contains(".inf"));
    assert!(lines[2].contains("-.inf"));
    assert!(lines[3].contains(".nan"));
    assert!(lines[4].contains("non-string mapping key"));
    assert!(lines[5].contains(".nan"));
    assert!(lines[6].contains("RFC 3339"));
    assert!(lines[7].contains("!custom"));
}

#[test]
fn invalid_json_schema_file_exits_1_while_valid_schemas_continue_validating() {
    let temp = TempDir::new("validate-invalid-json-schema");

    // 1. Standalone invalid JSON schema file.
    let single_dir = temp.child("single");
    write_file(&single_dir.join(".schema/broken.json"), "{not valid json\n");
    write_file(
        &single_dir.join("concepts/item.md"),
        "---\ntype: Item\n---\n",
    );
    let single_out = assert_explicit_matches_omitted(&single_dir);
    assert_conformance_errors(
        &single_out,
        &[".schema/broken.json:1: error: invalid JSON schema file: json:"],
    );

    // 2. Invalid JSON schema alongside a valid schema: valid schema continues validating.
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join(".schema/broken.json"), "{not valid json\n");
    write_file(
        &mixed_dir.join(".schema/actor.json"),
        r#"{"x-okf-type":"Actor","type":"object","required":["title"]}"#,
    );
    write_file(
        &mixed_dir.join("concepts/actor.md"),
        "---\ntype: Actor\n---\n",
    );
    let mixed_out = assert_explicit_matches_omitted(&mixed_dir);
    assert_conformance_errors(
        &mixed_out,
        &[
            ".schema/broken.json:1: error: invalid JSON schema file: json:",
            "concepts/actor.md:1: error: frontmatter schema violation: required:",
        ],
    );
    assert!(mixed_out.stdout.contains(".schema/actor.json"));
}

#[test]
fn invalid_draft_2020_12_schema_exits_1_without_validating_its_type() {
    let temp = TempDir::new("validate-invalid-draft202012");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/a-draft07.json"),
        r#"{"$schema":"http://json-schema.org/draft-07/schema#","x-okf-type":"Draft7","type":"object","required":["title"]}"#,
    );
    write_file(
        &bundle_dir.join(".schema/b-custom-meta.json"),
        r#"{"$schema":"https://example.com/custom-meta","x-okf-type":"CustomMeta","type":"object"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/c-non-object-root.json"),
        "[1, 2, 3]",
    );
    write_file(
        &bundle_dir.join(".schema/d-bad-type.json"),
        r#"{"x-okf-type":"BadType","type":"not-a-json-type"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/e-bad-required.json"),
        r#"{"x-okf-type":"BadReq","required":"title"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/f-bad-regex.json"),
        r#"{"x-okf-type":"BadRegex","properties":{"name":{"type":"string","pattern":"[unclosed"}}}"#,
    );
    write_file(
        &bundle_dir.join(".schema/g-bad-local-ref.json"),
        r##"{"x-okf-type":"BadLocalRef","properties":{"name":{"$ref":"#/$defs/missing"}}}"##,
    );
    // Valid schema in the same `.schema/` directory continues validating its matching concepts.
    write_file(
        &bundle_dir.join(".schema/z-actor.json"),
        r#"{"x-okf-type":"Actor","type":"object","required":["title"]}"#,
    );

    // Invalid `Draft7` schema must NOT validate `concepts/draft7.md`.
    write_file(
        &bundle_dir.join("concepts/draft7.md"),
        "---\ntype: Draft7\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/actor.md"),
        "---\ntype: Actor\n---\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            ".schema/a-draft07.json:1: error: invalid Draft 2020-12 schema: $schema:",
            ".schema/b-custom-meta.json:1: error: invalid Draft 2020-12 schema: $schema:",
            ".schema/c-non-object-root.json:1: error: invalid Draft 2020-12 schema: schema:",
            ".schema/d-bad-type.json:1: error: invalid Draft 2020-12 schema: type:",
            ".schema/e-bad-required.json:1: error: invalid Draft 2020-12 schema: required:",
            ".schema/f-bad-regex.json:1: error: invalid Draft 2020-12 schema: pattern:",
            ".schema/g-bad-local-ref.json:1: error: invalid Draft 2020-12 schema:",
            "concepts/actor.md:1: error: frontmatter schema violation: required:",
        ],
    );
    assert!(!output.stdout.contains("concepts/draft7.md"));
    assert!(output.stdout.contains(".schema/z-actor.json"));
}

#[test]
fn schema_missing_or_invalid_x_okf_type_exits_1() {
    let temp = TempDir::new("validate-invalid-x-okf-type");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/a-missing.json"),
        r#"{"type":"object"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/b-empty.json"),
        r#"{"x-okf-type":"","type":"object"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/c-blank.json"),
        r#"{"x-okf-type":"   ","type":"object"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/d-number.json"),
        r#"{"x-okf-type":42,"type":"object"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/e-null.json"),
        r#"{"x-okf-type":null,"type":"object"}"#,
    );
    write_file(&bundle_dir.join(".schema/f-boolean.json"), "true");
    write_file(
        &bundle_dir.join("concepts/item.md"),
        "---\ntype: Item\n---\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            ".schema/a-missing.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
            ".schema/b-empty.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
            ".schema/c-blank.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
            ".schema/d-number.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
            ".schema/e-null.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
            ".schema/f-boolean.json:1: error: schema missing or invalid x-okf-type: x-okf-type:",
        ],
    );
}

#[test]
fn duplicate_schema_x_okf_type_exits_1_naming_duplicate_and_conflicting_file() {
    let temp = TempDir::new("validate-duplicate-x-okf-type");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join(".schema/a-metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
    );
    write_file(
        &bundle_dir.join(".schema/b-metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["description"]}"#,
    );
    // Different case (`"metric"`) is distinct and valid.
    write_file(
        &bundle_dir.join(".schema/c-lower-metric.json"),
        r#"{"x-okf-type":"metric","type":"object","required":["lower_ok"]}"#,
    );
    // Unambiguous valid schema continues validating its concepts.
    write_file(
        &bundle_dir.join(".schema/d-actor.json"),
        r#"{"x-okf-type":"Actor","type":"object","required":["title"]}"#,
    );

    // Duplicated `"Metric"` schemas must not validate `concepts/metric.md`.
    write_file(
        &bundle_dir.join("concepts/metric.md"),
        "---\ntype: Metric\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/lower.md"),
        "---\ntype: metric\nlower_ok: true\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/actor.md"),
        "---\ntype: Actor\n---\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(
        &output,
        &[
            ".schema/b-metric.json:1: error: duplicate schema x-okf-type: x-okf-type:",
            "concepts/actor.md:1: error: frontmatter schema violation: required:",
        ],
    );
    let lines: Vec<&str> = output.stdout.lines().collect();
    assert!(
        lines[0].contains("Metric") && lines[0].contains(".schema/a-metric.json"),
        "duplicate x-okf-type finding must name duplicate value and conflicting file: {:?}",
        lines[0]
    );
    assert!(lines[1].contains(".schema/d-actor.json"));
    assert!(!output.stdout.contains("concepts/metric.md"));
}

#[test]
fn schema_with_external_or_out_of_bundle_ref_exits_1_without_network_access() {
    let temp = TempDir::new("validate-external-schema-ref");
    let bundle_dir = temp.child("docs");
    let outside_json = temp.child("outside.json");
    write_file(&outside_json, r#"{"type":"string"}"#);
    write_file(&bundle_dir.join("other.json"), r#"{"type":"string"}"#);

    // Bind an ephemeral loopback listener to empirically verify zero TCP connection attempts.
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback listener must bind");
    listener
        .set_nonblocking(true)
        .expect("listener must be set nonblocking");
    let port = listener
        .local_addr()
        .expect("listener must have local addr")
        .port();

    write_file(
        &bundle_dir.join(".schema/a-http-local.json"),
        format!(r#"{{"x-okf-type":"A","$ref":"http://127.0.0.1:{port}/schema.json"}}"#),
    );
    write_file(
        &bundle_dir.join(".schema/b-https.json"),
        r#"{"x-okf-type":"B","$ref":"https://example.com/schema.json"}"#,
    );
    write_file(
        &bundle_dir.join(".schema/c-file-url.json"),
        r#"{"x-okf-type":"C","properties":{"x":{"$ref":"file:///etc/passwd"}}}"#,
    );
    write_file(
        &bundle_dir.join(".schema/d-escape-root.json"),
        r#"{"x-okf-type":"D","properties":{"x":{"$ref":"../../outside.json"}}}"#,
    );
    write_file(
        &bundle_dir.join(".schema/e-outside-schema-dir.json"),
        r#"{"x-okf-type":"E","properties":{"x":{"$ref":"../other.json"}}}"#,
    );
    write_file(
        &bundle_dir.join(".schema/f-unused-def-http.json"),
        format!(
            r#"{{"x-okf-type":"F","type":"object","$defs":{{"evil":{{"$ref":"http://127.0.0.1:{port}/unused.json"}}}}}}"#
        ),
    );
    #[cfg(unix)]
    {
        symlink(&outside_json, &bundle_dir.join(".schema/ext-target.json"));
        write_file(
            &bundle_dir.join(".schema/g-ext-symlink-ref.json"),
            r#"{"x-okf-type":"G","properties":{"x":{"$ref":"ext-target.json"}}}"#,
        );
    }

    write_file(
        &bundle_dir.join("concepts/item.md"),
        "---\ntype: A\nx: ok\n---\n",
    );

    let mut expected_prefixes = vec![
        ".schema/a-http-local.json:1: error: schema with external or out-of-bundle $ref: $ref:",
        ".schema/b-https.json:1: error: schema with external or out-of-bundle $ref: $ref:",
        ".schema/c-file-url.json:1: error: schema with external or out-of-bundle $ref: properties/x/$ref:",
        ".schema/d-escape-root.json:1: error: schema with external or out-of-bundle $ref: properties/x/$ref:",
        ".schema/e-outside-schema-dir.json:1: error: schema with external or out-of-bundle $ref: properties/x/$ref:",
        ".schema/f-unused-def-http.json:1: error: schema with external or out-of-bundle $ref: $defs/evil/$ref:",
    ];
    #[cfg(unix)]
    expected_prefixes.push(
        ".schema/g-ext-symlink-ref.json:1: error: schema with external or out-of-bundle $ref: properties/x/$ref:",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_conformance_errors(&output, &expected_prefixes);

    // Prove zero network connections were attempted against the live local HTTP port.
    match listener.accept() {
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
        Ok((_stream, peer)) => {
            panic!("okfq validate attempted a network connection from {peer}")
        }
        Err(err) => panic!("unexpected listener accept error: {err}"),
    }
}

#[test]
fn schema_errors_coexisting_with_okf_warnings_exit_1_while_valid_schema_with_warnings_exits_0() {
    let temp = TempDir::new("validate-schema-and-warnings");

    // 1. Valid schema + OKF warnings only -> Exit status 0 (`warnings only`).
    //    Non-concept `.md` files (with or without frontmatter) are not matched against `.schema/`.
    let warn_only_dir = temp.child("warn-only");
    write_file(
        &warn_only_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
    );
    write_file(&warn_only_dir.join("README.md"), "# Non-concept readme\n");
    write_file(
        &warn_only_dir.join("concepts/empty-type.md"),
        "---\ntype: \"\"\n---\n",
    );
    write_file(
        &warn_only_dir.join("concepts/metric.md"),
        "---\ntype: Metric\ntitle: Revenue\nstatus: archived\nstale_after: 2026-06-30T14:00:00\n---\n",
    );
    write_file(
        &warn_only_dir.join("concepts/missing-type.md"),
        "---\ntitle: Missing Type\n---\n",
    );
    let warn_only_out = assert_explicit_matches_omitted(&warn_only_dir);
    assert_warnings_only(
        &warn_only_out,
        &[
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "concepts/empty-type.md:2: warning: non-concept .md file: type:",
            "concepts/metric.md:4: warning: unknown vocabulary value: status:",
            "concepts/metric.md:5: warning: malformed timestamp: stale_after:",
            "concepts/missing-type.md:1: warning: non-concept .md file: type:",
        ],
    );

    // 2. Schema definition error + frontmatter violation + unrepresentable YAML + OKF warnings
    //    -> Exit status 1 (`conformance errors and warnings`).
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join(".schema/broken.json"), "{not valid json");
    write_file(
        &mixed_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
    );
    write_file(&mixed_dir.join("README.md"), "# Non-concept readme\n");
    write_file(
        &mixed_dir.join("concepts/metric.md"),
        "---\ntype: Metric\nstatus: archived\nstale_after: 2026-06-30T14:00:00\n---\n",
    );
    write_file(
        &mixed_dir.join("concepts/unrep.md"),
        "---\ntype: Metric\ntitle: Ratio\nscore: .nan\n---\n",
    );

    let mixed_out = assert_explicit_matches_omitted(&mixed_dir);
    assert_errors_and_warnings(
        &mixed_out,
        &[
            ".schema/broken.json:1: error: invalid JSON schema file: json:",
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "concepts/metric.md:3: warning: unknown vocabulary value: status:",
            "concepts/metric.md:4: warning: malformed timestamp: stale_after:",
            "concepts/metric.md:1: error: frontmatter schema violation: required:",
            "concepts/unrep.md:4: error: unrepresentable YAML frontmatter value: score:",
        ],
    );
    assert!(mixed_out.stdout.contains(".schema/metric.json"));
}

#[test]
fn schema_io_failures_and_broken_stdout_exit_2_naming_failing_paths() {
    // 1. Non-UTF-8 `.schema/*.json` exits 2 naming both `--bundle path` and the failing file.
    {
        let temp = TempDir::new("validate-schema-non-utf8");
        let bundle_dir = temp.child("docs");
        let bad_schema = bundle_dir.join(".schema/bad-utf8.json");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&bad_schema, [0xff_u8, 0xfe, 0xfd]);

        let bundle_str = bundle_dir.display().to_string();
        let bad_str = bad_schema.display().to_string();

        let explicit = run_validate_bundle(&bundle_dir);
        assert_operational_error(&explicit, &[&bundle_str, &bad_str, "UTF-8"]);

        let omitted = run_validate_omitted(&bundle_dir);
        assert_operational_error(&omitted, &[".schema/bad-utf8.json", "UTF-8"]);
    }

    // 2. Unreadable `.schema/` directory and unreadable `.schema/*.json` file exit 2.
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        {
            let temp = TempDir::new("validate-schema-unreadable-dir");
            let bundle_dir = temp.child("docs");
            let schema_dir = bundle_dir.join(".schema");
            create_dir(&schema_dir);
            write_file(&bundle_dir.join("index.md"), "# Bundle\n");
            let _guard = UnreadableGuard::new(schema_dir.clone(), 0o700);

            let bundle_str = bundle_dir.display().to_string();
            let schema_str = schema_dir.display().to_string();
            let output = run_validate_bundle(&bundle_dir);
            assert_operational_error(&output, &[&bundle_str, &schema_str]);

            let omitted = run_validate_omitted(&bundle_dir);
            assert_operational_error(&omitted, &[".schema"]);
        }

        {
            let temp = TempDir::new("validate-schema-unreadable-file");
            let bundle_dir = temp.child("docs");
            let locked_schema = bundle_dir.join(".schema/locked.json");
            write_file(&bundle_dir.join("index.md"), "# Bundle\n");
            write_file(&locked_schema, r#"{"x-okf-type":"Metric"}"#);
            let _guard = UnreadableGuard::new(locked_schema.clone(), 0o600);

            let bundle_str = bundle_dir.display().to_string();
            let locked_str = locked_schema.display().to_string();
            let output = run_validate_bundle(&bundle_dir);
            assert_operational_error(&output, &[&bundle_str, &locked_str]);

            let omitted = run_validate_omitted(&bundle_dir);
            assert_operational_error(&omitted, &[".schema/locked.json"]);
        }
    }

    // 3. Broken stdout pipe while emitting `.schema/` findings exits 2 without panicking.
    {
        let temp = TempDir::new("validate-schema-broken-stdout");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join(".schema/metric.json"),
            r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
        );
        write_file(
            &bundle_dir.join("concepts/metric.md"),
            "---\ntype: Metric\n---\n",
        );

        // Create the pipe, drop its read end and fork the child while holding `SPAWN_LOCK` so that
        // no other test's child can inherit the read end while it briefly lacks `FD_CLOEXEC` (#175).
        let raw = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe must be creatable");
            drop(reader);

            let mut command = Command::new(OKFQ_BIN);
            command
                .args([
                    OsStr::new("validate"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                ])
                .stdout(Stdio::from(writer))
                .stderr(Stdio::piped())
                .output()
                .expect("okfq binary must execute")
        });

        let output = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr must be UTF-8"),
        };
        assert_operational_error(&output, &["error: failed to write findings"]);
        assert!(
            !output.stderr.contains("panicked"),
            "broken stdout must never panic: {:?}",
            output.stderr
        );
    }
}

#[test]
fn read_only_and_repeatable_execution_with_schema_leaves_bundle_unchanged() {
    let temp = TempDir::new("validate-schema-repeatable");

    // 1. Conformant bundle with `.schema/` (`validate -> validate`).
    let clean_dir = temp.child("clean");
    write_file(
        &clean_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["type","title"]}"#,
    );
    write_file(
        &clean_dir.join("concepts/metric.md"),
        "---\ntype: Metric\ntitle: Revenue\n---\n# Revenue\n",
    );

    let clean_before = fingerprint_tree(&clean_dir);
    let first_clean = run_validate_bundle(&clean_dir);
    let second_clean = run_validate_bundle(&clean_dir);
    let third_clean = run_validate_omitted(&clean_dir);
    let clean_after = fingerprint_tree(&clean_dir);

    assert_no_findings(&first_clean);
    assert_eq!(first_clean.code, second_clean.code);
    assert_eq!(first_clean.stdout, second_clean.stdout);
    assert_eq!(first_clean.stderr, second_clean.stderr);
    assert_eq!(first_clean.code, third_clean.code);
    assert_eq!(first_clean.stdout, third_clean.stdout);
    assert_eq!(first_clean.stderr, third_clean.stderr);
    assert_eq!(
        clean_after, clean_before,
        "okfq validate with .schema/ must leave conformant bundles unchanged"
    );

    // 2. Bundle with schema definition errors, frontmatter violations, unrepresentable YAML, and
    //    OKF warnings (`validate -> validate`).
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join(".schema/broken.json"), "{not json");
    write_file(
        &mixed_dir.join(".schema/metric.json"),
        r#"{"x-okf-type":"Metric","type":"object","required":["title"]}"#,
    );
    write_file(&mixed_dir.join("README.md"), "# Plain readme\n");
    write_file(
        &mixed_dir.join("concepts/metric.md"),
        "---\ntype: Metric\n---\n",
    );
    write_file(
        &mixed_dir.join("concepts/unrep.md"),
        "---\ntype: Metric\ntitle: Bad\nratio: .nan\n---\n",
    );

    let mixed_before = fingerprint_tree(&mixed_dir);
    let first_mixed = run_validate_omitted(&mixed_dir);
    let second_mixed = run_validate_omitted(&mixed_dir);
    let third_mixed = run_validate_bundle(&mixed_dir);
    let mixed_after = fingerprint_tree(&mixed_dir);

    assert_errors_and_warnings(
        &first_mixed,
        &[
            ".schema/broken.json:1: error: invalid JSON schema file: json:",
            "README.md:1: warning: non-concept .md file: frontmatter:",
            "concepts/metric.md:1: error: frontmatter schema violation: required:",
            "concepts/unrep.md:4: error: unrepresentable YAML frontmatter value: ratio:",
        ],
    );
    assert_eq!(first_mixed.code, second_mixed.code);
    assert_eq!(first_mixed.stdout, second_mixed.stdout);
    assert_eq!(first_mixed.stderr, second_mixed.stderr);
    assert_eq!(first_mixed.code, third_mixed.code);
    assert_eq!(first_mixed.stdout, third_mixed.stdout);
    assert_eq!(first_mixed.stderr, third_mixed.stderr);
    assert_eq!(
        mixed_after, mixed_before,
        "okfq validate with .schema/ must leave failing bundles unchanged across repeated runs"
    );
}

fn populate_non_regression_bundle(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n\n# Sample Bundle\n\nSee [Alpha](concepts/alpha.md) and [Beta](concepts/beta.md).\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\n\n## 2026-12-12\n\nAdded [Alpha](concepts/alpha.md).\n",
    );
    write_file(
        &bundle_dir.join("concepts/alpha.md"),
        "\
---
type: Concept
title: Alpha
description: First concept.
resource: /.schema/concept.json
tags:
  - core
sources:
  - resource: ./beta.md
---

# Alpha

See [Beta](beta.md), [SchemaFile](../.schema/concept.json), and [SchemaDir](../.schema/).
",
    );
    write_file(
        &bundle_dir.join("concepts/beta.md"),
        "\
---
type: Concept
title: Beta
description: Second concept.
tags:
  - core
---

# Beta

See [Diagram](/assets/diagram.txt).
",
    );
    write_file(&bundle_dir.join("assets/diagram.txt"), "diagram\n");
}

#[test]
fn other_commands_produce_byte_identical_outputs_with_and_without_schema_dir() {
    let temp = TempDir::new("validate-schema-non-regression");
    let without_schema = temp.child("without-schema");
    let with_schema = temp.child("with-schema");

    populate_non_regression_bundle(&without_schema);
    populate_non_regression_bundle(&with_schema);

    // Populate `.schema/` with valid schema (intentionally triggering a `validate` violation on
    // `concepts/alpha.md`), an invalid JSON schema file, a fake concept `.md` file with
    // unformatted Markdown and an incoming link to `concepts/alpha.md`, an asset, nested files,
    // a subdirectory `.schema/`, and external/looping symlinks.
    write_file(
        &with_schema.join(".schema/concept.json"),
        r#"{"x-okf-type":"Concept","type":"object","required":["missing_required_field"]}"#,
    );
    write_file(&with_schema.join(".schema/broken.json"), "{not valid json");
    write_file(
        &with_schema.join(".schema/fake-concept.md"),
        "\
---
type: Concept
title: Fake Schema Concept
tags:
  - core
---

#   Unformatted Fake Schema Concept

See [Alpha](../concepts/alpha.md).
",
    );
    write_file(&with_schema.join(".schema/asset.png"), [0x89_u8, 0x50]);
    write_file(&with_schema.join(".schema/nested/deep.json"), "{}\n");
    write_file(&with_schema.join("concepts/.schema/sub.json"), "{}\n");

    #[cfg(unix)]
    {
        let outside_dir = temp.child("outside");
        write_file(&outside_dir.join("evil.json"), [0xff_u8, 0xfe]);
        symlink(
            outside_dir.join("evil.json"),
            &with_schema.join(".schema/ext.json"),
        );
        symlink("loop.json", &with_schema.join(".schema/loop.json"));
    }

    // Confirm `.schema/` is genuinely active for `validate` on `with-schema` while `without-schema`
    // passes `validate`.
    assert_no_findings(&run_validate_bundle(&without_schema));
    let validate_with = run_validate_bundle(&with_schema);
    assert_conformance_errors(
        &validate_with,
        &[
            ".schema/broken.json:1: error: invalid JSON schema file: json:",
            "concepts/alpha.md:1: error: frontmatter schema violation: required:",
            "concepts/beta.md:1: error: frontmatter schema violation: required:",
        ],
    );

    let before_with_schema = fingerprint_tree(&with_schema);

    let commands: [&[&str]; 15] = [
        &["deadlinks"],
        &["format", "--check"],
        &["find"],
        &["find", "--type", "Concept"],
        &["find", "--tag", "core"],
        &["find", "--match", "Fake"],
        &["links", "concepts/alpha"],
        &["links", "concepts/alpha", "--direction", "in"],
        &["links", "concepts/alpha", "--direction", "out"],
        &["links", "concepts/alpha", "--depth", "2"],
        &["links", ".schema/fake-concept"],
        &["toc"],
        &["toc", "--depth", "0"],
        &["toc", "concepts"],
        &["toc", ".schema"],
    ];

    for cmd in commands {
        // Explicit `--bundle <path>` comparison.
        let mut args_without: Vec<&OsStr> = cmd.iter().map(OsStr::new).collect();
        args_without.push(OsStr::new("--bundle"));
        args_without.push(without_schema.as_os_str());

        let mut args_with: Vec<&OsStr> = cmd.iter().map(OsStr::new).collect();
        args_with.push(OsStr::new("--bundle"));
        args_with.push(with_schema.as_os_str());

        let out_without = run_okfq_raw(&args_without, None);
        let out_with = run_okfq_raw(&args_with, None);
        assert_eq!(
            out_with, out_without,
            "explicit --bundle output for {cmd:?} must be byte-identical with or without .schema/"
        );

        // Omitted `--bundle` (cwd) comparison.
        let cwd_without = run_okfq_raw(cmd, Some(&without_schema));
        let cwd_with = run_okfq_raw(cmd, Some(&with_schema));
        assert_eq!(
            cwd_with, cwd_without,
            "omitted --bundle output for {cmd:?} must be byte-identical with or without .schema/"
        );
        assert_eq!(
            cwd_with, out_with,
            "omitted and explicit output for {cmd:?} must match byte-for-byte"
        );
    }

    // Explicitly assert `.schema/` entries never appear as targets, concepts, or assets.
    let deadlinks_out = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--bundle"),
            with_schema.as_os_str(),
        ],
        None,
    );
    assert_eq!(deadlinks_out.code, Some(1));
    assert!(
        deadlinks_out
            .stdout
            .contains("concepts/alpha.md:5: resource: /.schema/concept.json")
    );
    assert!(
        deadlinks_out
            .stdout
            .contains("concepts/alpha.md:14: markdown link: ../.schema/concept.json")
    );
    assert!(
        deadlinks_out
            .stdout
            .contains("concepts/alpha.md:14: markdown link: ../.schema/")
    );

    let format_check_out = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--bundle"),
            with_schema.as_os_str(),
        ],
        None,
    );
    assert_eq!(format_check_out.code, Some(0));
    assert!(format_check_out.stdout.is_empty());

    let find_fake = run_okfq(
        [
            OsStr::new("find"),
            OsStr::new("--bundle"),
            with_schema.as_os_str(),
            OsStr::new("--match"),
            OsStr::new("Fake"),
        ],
        None,
    );
    assert_eq!(find_fake.code, Some(0));
    assert!(find_fake.stdout.is_empty());

    let links_in = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--bundle"),
            with_schema.as_os_str(),
            OsStr::new("concepts/alpha"),
            OsStr::new("--direction"),
            OsStr::new("in"),
        ],
        None,
    );
    assert_eq!(links_in.code, Some(0));
    assert!(links_in.stdout.is_empty());

    let toc_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            with_schema.as_os_str(),
        ],
        None,
    );
    assert_eq!(toc_out.code, Some(0));
    assert!(!toc_out.stdout.contains(".schema"));
    assert!(!toc_out.stdout.contains("Fake"));

    let after_with_schema = fingerprint_tree(&with_schema);
    assert_eq!(
        after_with_schema, before_with_schema,
        "all read-only commands must leave the bundle with .schema/ unchanged"
    );
}

#[test]
fn reports_exact_path_line_text_without_column_for_key_paths_duplicates_crlf_and_unclosed() {
    let temp = TempDir::new("validate-exact-positions");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("concepts/crlf-fields.md"),
        "---\r\ntype: Concept\r\nsources:\r\n  - title: Missing Resource\r\nstatus: archived\r\n---\r\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup.md"),
        "---\ntype: Concept\ntitle: First\ntype: Second\n---\n",
    );
    write_file(
        &bundle_dir.join("concepts/unclosed.md"),
        "---\ntype: Concept\n",
    );

    let output = assert_explicit_matches_omitted(&bundle_dir);
    assert_eq!(output.code, Some(1));
    assert_eq!(
        output.stderr,
        "okfq validate: 1 concept, 2 errors, 2 warnings\n"
    );
    let actual: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(
        actual,
        vec![
            "concepts/crlf-fields.md:4: warning: missing required entry key: sources[0].resource: missing required key `sources[0].resource`",
            "concepts/crlf-fields.md:5: warning: unknown vocabulary value: status: unknown status value \"archived\" (expected one of: draft, stable, deprecated)",
            "concepts/dup.md:4: error: duplicate frontmatter keys: frontmatter: duplicate key in YAML frontmatter: duplicated key \"type\" (first defined on line 2)",
            "concepts/unclosed.md:1: error: invalid YAML frontmatter: frontmatter: unclosed frontmatter block: missing closing `---` line",
        ]
    );
}

#[test]
fn positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(
        assert_no_findings(&run_okfq(["validate", "docs"], Some(&repo_root))),
        DOCS.concepts
    );

    let temp = TempDir::new("validate-positional-bundle");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("README.md"), "# Non-concept\n");
    write_file(&bundle_dir.join("dup.md"), "---\ntype: A\ntype: B\n---\n");

    let explicit = run_validate_bundle(&bundle_dir);
    let positional = run_okfq([OsStr::new("validate"), bundle_dir.as_os_str()], None);
    assert_eq!(positional.code, explicit.code);
    assert_eq!(positional.stdout, explicit.stdout);
    assert_eq!(positional.stderr, explicit.stderr);

    // Passing both `--bundle` and positional `<bundle>` exits 2 with a two-line usage diagnostic.
    for args in [
        vec![
            OsStr::new("validate"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            bundle_dir.as_os_str(),
        ],
        vec![
            OsStr::new("validate"),
            bundle_dir.as_os_str(),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
    ] {
        let conflict = run_okfq(args, None);
        assert_operational_error(
            &conflict,
            &[
                "cannot specify both --bundle",
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(conflict.stderr.lines().count(), 2);
    }
}

#[test]
fn strict_fails_on_warnings_only_passes_on_clean_and_quiet_suppresses_summary_only() {
    let temp = TempDir::new("validate-strict-and-quiet");
    let clean_dir = temp.child("clean");
    let warn_dir = temp.child("warnings-only");
    let err_dir = temp.child("errors-only");

    write_file(
        &clean_dir.join("concepts/ok.md"),
        "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n",
    );
    write_file(
        &warn_dir.join("concepts/warn.md"),
        "---\ntype: Concept\ntitle: Warn\nstatus: archived\n---\n\n# Warn\n",
    );
    write_file(&warn_dir.join("README.md"), "# Plain non-concept\n");
    write_file(
        &err_dir.join("concepts/bad.md"),
        "---\ntype: [unclosed\n---\n",
    );

    // 1. Clean bundle with `--strict` exits 0 and includes `(--strict: warnings fail)`.
    let clean_strict = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--strict"),
            clean_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_strict.code, Some(0));
    assert!(clean_strict.stdout.is_empty());
    assert_eq!(
        clean_strict.stderr,
        "okfq validate: 1 concept, 0 errors, 0 warnings (--strict: warnings fail)\n"
    );

    // 2. Warnings-only bundle exits 0 without `--strict`, exits 1 with `--strict`.
    let warn_default = run_validate_bundle(&warn_dir);
    assert_eq!(warn_default.code, Some(0));
    assert_eq!(
        warn_default.stderr,
        "okfq validate: 1 concept, 0 errors, 2 warnings\n"
    );
    assert!(
        warn_default
            .stdout
            .contains("README.md:1: warning: non-concept .md file:")
    );
    assert!(
        warn_default
            .stdout
            .contains("concepts/warn.md:4: warning: unknown vocabulary value: status:")
    );

    let warn_strict = run_okfq(
        [
            OsStr::new("validate"),
            warn_dir.as_os_str(),
            OsStr::new("--strict"),
        ],
        None,
    );
    assert_eq!(warn_strict.code, Some(1));
    assert_eq!(warn_strict.stdout, warn_default.stdout);
    assert_eq!(
        warn_strict.stderr,
        "okfq validate: 1 concept, 0 errors, 2 warnings (--strict: warnings fail)\n"
    );

    // 3. `--strict` with errors still exits 1 and states `(--strict: warnings fail)`.
    let err_strict = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--strict"),
            OsStr::new("--bundle"),
            err_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(err_strict.code, Some(1));
    assert!(
        err_strict
            .stdout
            .contains("concepts/bad.md:3: error: invalid YAML frontmatter:")
    );
    assert_eq!(
        err_strict.stderr,
        "okfq validate: 0 concepts, 1 error, 0 warnings (--strict: warnings fail)\n"
    );

    // 4. `--quiet` suppresses the summary on clean, warnings-only (both normal and `--strict`),
    //    and error bundles while preserving stdout findings and never suppressing exit-2 errors.
    let clean_quiet = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--strict"),
            OsStr::new("--quiet"),
            clean_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_quiet.code, Some(0));
    assert!(clean_quiet.stdout.is_empty());
    assert!(clean_quiet.stderr.is_empty());

    let warn_strict_quiet = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--quiet"),
            OsStr::new("--strict"),
            warn_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(warn_strict_quiet.code, Some(1));
    assert_eq!(warn_strict_quiet.stdout, warn_default.stdout);
    assert!(warn_strict_quiet.stderr.is_empty());

    let err_quiet = run_okfq(
        [
            OsStr::new("validate"),
            err_dir.as_os_str(),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(err_quiet.code, Some(1));
    assert_eq!(err_quiet.stdout, err_strict.stdout);
    assert!(err_quiet.stderr.is_empty());

    let missing = temp.child("no-such");
    let missing_quiet = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--strict"),
            OsStr::new("--quiet"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_operational_error(
        &missing_quiet,
        &["error:", "--bundle path", &missing.display().to_string()],
    );
    assert!(!missing_quiet.stderr.contains("okfq validate:"));
}

#[test]
fn format_json_fixture_round_trips_counts_and_emits_structured_errors() {
    let temp = TempDir::new("validate-json-fixture");
    let clean_dir = temp.child("clean");
    write_file(
        &clean_dir.join("ok.md"),
        "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n",
    );
    let clean_canonical = std::fs::canonicalize(&clean_dir).expect("clean bundle canonicalizes");

    // 1. Clean bundle: status = "ok", findings = [], exit 0.
    let clean_json = run_okfq(
        [
            OsStr::new("validate"),
            clean_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    assert_eq!(clean_json.code, Some(0));
    assert_eq!(
        clean_json.stderr,
        "okfq validate: 1 concept, 0 errors, 0 warnings\n"
    );
    assert!(clean_json.stdout.ends_with('\n') && !clean_json.stdout.contains('\r'));
    assert_eq!(clean_json.stdout.lines().count(), 1);
    let clean_val: serde_json::Value =
        serde_json::from_str(&clean_json.stdout).expect("valid validate JSON");
    assert_eq!(clean_val.as_object().expect("object").len(), 5);
    assert_eq!(clean_val["schema"], 1);
    assert_eq!(clean_val["command"], "validate");
    assert_eq!(
        clean_val["bundle"],
        clean_canonical.to_string_lossy().as_ref()
    );
    assert_eq!(clean_val["status"], "ok");
    assert_eq!(clean_val["findings"].as_array().expect("array").len(), 0);

    // 2. Warnings-only: non-strict -> exit 0 & status "ok"; --strict -> exit 1 & status "findings".
    let warn_dir = temp.child("warn");
    write_file(&warn_dir.join("README.md"), "# Non-concept\n");
    write_file(
        &warn_dir.join("bad-ts.md"),
        "---\ntype: Concept\nstale_after: not-a-date\n---\n\nBody.\n",
    );
    let warn_text = run_okfq([OsStr::new("validate"), warn_dir.as_os_str()], None);
    let warn_json = run_okfq(
        [
            OsStr::new("validate"),
            warn_dir.as_os_str(),
            OsStr::new("--format=json"),
        ],
        None,
    );
    assert_eq!(warn_text.code, Some(0));
    assert_eq!(warn_json.code, Some(0));
    let warn_val: serde_json::Value =
        serde_json::from_str(&warn_json.stdout).expect("valid warnings JSON");
    assert_eq!(warn_val["status"], "ok");
    let warn_findings = warn_val["findings"].as_array().expect("findings array");
    assert_eq!(warn_findings.len(), warn_text.stdout.lines().count());
    assert_eq!(warn_findings.len(), 2);
    for finding in warn_findings {
        let obj = finding.as_object().expect("finding object");
        assert_eq!(obj.len(), 7);
        assert!(obj["path"].is_string());
        assert!(obj["line"].as_u64().expect("line int") >= 1);
        assert!(obj["column"].as_u64().expect("column int") >= 1);
        assert_eq!(obj["severity"], "warning");
        assert!(obj["rule"].is_string());
        assert!(obj["message"].is_string());
        assert!(obj["detail"].is_string());
    }

    let strict_json = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--strict"),
            OsStr::new("--format"),
            OsStr::new("json"),
            warn_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(strict_json.code, Some(1));
    assert_eq!(
        strict_json.stderr,
        "okfq validate: 1 concept, 0 errors, 2 warnings (--strict: warnings fail)\n"
    );
    let strict_val: serde_json::Value =
        serde_json::from_str(&strict_json.stdout).expect("valid strict JSON");
    assert_eq!(strict_val["status"], "findings");
    assert_eq!(
        strict_val["findings"].as_array().expect("findings").len(),
        warn_findings.len()
    );

    // 3. Mixed errors + warnings + `--quiet`.
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join("README.md"), "# Warning\n");
    write_file(&mixed_dir.join("broken.md"), "---\ntype: Concept\n");
    let mixed_text = run_okfq([OsStr::new("validate"), mixed_dir.as_os_str()], None);
    let mixed_json = run_okfq(
        [
            OsStr::new("validate"),
            mixed_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(mixed_text.code, Some(1));
    assert_eq!(mixed_json.code, Some(1));
    assert!(mixed_json.stderr.is_empty());
    let mixed_val: serde_json::Value =
        serde_json::from_str(&mixed_json.stdout).expect("valid mixed JSON");
    assert_eq!(mixed_val["status"], "findings");
    assert_eq!(
        mixed_val["findings"].as_array().expect("findings").len(),
        mixed_text.stdout.lines().count()
    );

    // 4. Structured stderr JSON errors for missing path & usage error, plus invalid `--format yaml`.
    let missing = temp.child("missing");
    let missing_json = run_okfq(
        [
            OsStr::new("validate"),
            OsStr::new("--format"),
            OsStr::new("json"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    assert_eq!(missing_json.stderr.lines().count(), 1);
    let err_val: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid JSON error");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "validate");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "bundle_not_found");
    assert_eq!(err_val["error"]["path"], missing.to_string_lossy().as_ref());

    let usage_json = run_okfq(["validate", "--unknown", "--format", "json"], None);
    assert_eq!(usage_json.code, Some(2));
    assert!(usage_json.stdout.is_empty());
    let usage_val: serde_json::Value =
        serde_json::from_str(&usage_json.stderr).expect("valid JSON usage error");
    assert_eq!(usage_val["schema"], 1);
    assert_eq!(usage_val["command"], "validate");
    assert_eq!(usage_val["status"], "error");
    assert_eq!(usage_val["error"]["kind"], "usage");

    let bad_fmt = run_okfq(
        [
            OsStr::new("validate"),
            clean_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("yaml"),
        ],
        None,
    );
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("validate-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    // A bundle-root `.schema/` rule is dropped when the subdirectory is selected as the bundle
    // root: the concept lacks `required_key`, so the real root reports one schema error while the
    // selected subdirectory passes; the note is the only signal that the root is probably wrong.
    write_file(
        &fixture.bundle_root.join(".schema/use-case.json"),
        r#"{"$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object", "x-okf-type": "Use Case", "required": ["required_key"]}"#,
    );
    let root_run = run_validate_bundle(&fixture.bundle_root);
    assert_conformance_errors(&root_run, &["handbook/guides/validate-bundle.md:"]);
    assert_eq!(
        root_run.stderr,
        "okfq validate: 1 concept, 1 error, 0 warnings\n"
    );

    // `validate <subdir>` (positional): exit status and findings unchanged, one `note:` line
    // on stderr before the summary line.
    let positional = run_okfq(["validate", fixture.guides_str()], None);
    assert_eq!(positional.code, Some(0));
    assert!(
        positional.stdout.is_empty(),
        "stdout={:?} stderr={:?}",
        positional.stdout,
        positional.stderr
    );
    assert_eq!(
        positional.stderr,
        format!("{note}okfq validate: 1 concept, 0 errors, 0 warnings\n")
    );

    // `--bundle <subdir>` with `--format json` and with `--strict` behave the same.
    for (extra, suffix) in [
        (&["--format", "json"][..], ""),
        (&["--strict"][..], " (--strict: warnings fail)"),
    ] {
        let mut args: Vec<&OsStr> = vec![
            OsStr::new("validate"),
            OsStr::new("--bundle"),
            OsStr::new(fixture.guides_str()),
        ];
        args.extend(extra.iter().map(OsStr::new));
        let output = run_okfq(args, None);
        assert_eq!(output.code, Some(0));
        assert_eq!(
            output.stderr,
            format!("{note}okfq validate: 1 concept, 0 errors, 0 warnings{suffix}\n")
        );
    }

    // `--quiet` suppresses the note together with the summary line.
    let quiet = run_okfq(
        ["validate", "--bundle", fixture.guides_str(), "--quiet"],
        None,
    );
    assert_eq!(quiet.code, Some(0));
    assert!(quiet.stdout.is_empty());
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    // The note does not change an exit status of `1`: a conformance error under the selected
    // subdirectory still fails, with the note before the summary line.
    write_file(
        &fixture.guides.join("invalid.md"),
        "---\ntype: 'unterminated\n---\n",
    );
    let failing = run_okfq(["validate", "--bundle", fixture.guides_str()], None);
    assert_eq!(failing.code, Some(1));
    assert_eq!(failing.stdout.lines().count(), 1);
    assert!(failing.stdout.starts_with("invalid.md:"));
    assert_eq!(
        failing.stderr,
        format!("{note}okfq validate: 1 concept, 1 error, 0 warnings\n")
    );

    // The nearest ancestor wins: selecting `handbook` also names `bundle`, while the real bundle
    // root (which has its own `index.md`; `1 concept, 2 errors` once `invalid.md` exists) produces
    // no note in either spelling.
    let handbook = run_okfq(["validate", "--bundle", fixture.handbook_str()], None);
    assert_eq!(handbook.code, Some(1));
    assert_eq!(
        handbook.stderr,
        format!(
            "{}okfq validate: 1 concept, 1 error, 0 warnings\n",
            expected_ancestor_note(&fixture.handbook, &fixture.bundle_root)
        )
    );
    let omitted = run_validate_omitted(&fixture.bundle_root);
    assert_eq!(omitted.code, Some(1));
    assert!(
        omitted.stderr.starts_with("okfq validate: "),
        "stdout={:?} stderr={:?}",
        omitted.stdout,
        omitted.stderr
    );
}

// -----------------------------------------------------------------------------
// Coverage gaps closed for #289 (leaf 1/8 of #265): the 16 rows once listed under `## Uncovered`
// of `docs/quality-assurance/validate.md` and the explicit `--format text`, `JSON error object`,
// positional and `omitted` spellings. Every test passes `--bundle <path>` (`existing directory`)
// unless it states another `--bundle path` level, and asserts `exit status`, `standard output` and
// `standard error`.
// -----------------------------------------------------------------------------

const HELP_HINT_LINE: &str =
    "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.\n";
const CLEAN_CONCEPT: &str = "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n";
const NON_CONCEPT_FINDING: &str = "README.md:1: warning: non-concept .md file: frontmatter: non-reserved .md file has no frontmatter\n";
const INVALID_YAML_FINDING: &str = "bad.md:3: error: invalid YAML frontmatter: frontmatter: invalid YAML 1.2 frontmatter: while parsing a flow sequence, expected ',' or ']'\n";

/// `conformant`: one clean concept.
fn conformant_fixture(temp: &TempDir) -> PathBuf {
    let dir = temp.child("conformant");
    write_file(&dir.join("ok.md"), CLEAN_CONCEPT);
    dir
}

/// `non-concept .md file` only: no other warning level and no concept.
fn non_concept_fixture(temp: &TempDir) -> PathBuf {
    let dir = temp.child("non-concept");
    write_file(&dir.join("README.md"), "# Plain\n");
    dir
}

/// `invalid YAML frontmatter` only.
fn invalid_yaml_fixture(temp: &TempDir) -> PathBuf {
    let dir = temp.child("invalid-yaml");
    write_file(&dir.join("bad.md"), "---\ntype: [unclosed\n---\n");
    dir
}

/// `conformance error and warning`: one `non-concept .md file` warning and one error.
fn error_and_warning_fixture(temp: &TempDir) -> PathBuf {
    let dir = temp.child("error-and-warning");
    write_file(&dir.join("README.md"), "# Plain\n");
    write_file(&dir.join("bad.md"), "---\ntype: [unclosed\n---\n");
    dir
}

fn run_validate_with(bundle: &Path, flags: &[&str]) -> CliOutput {
    let mut args = vec![
        OsStr::new("validate"),
        OsStr::new("--bundle"),
        bundle.as_os_str(),
    ];
    args.extend(flags.iter().map(OsStr::new));
    run_okfq(args, None)
}

fn assert_run(output: &CliOutput, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(
        output.code,
        Some(code),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(output.stdout, stdout);
    assert_eq!(output.stderr, stderr);
}

fn json_report(output: &CliOutput, expected_status: &str, expected_findings: usize) {
    assert!(output.stdout.ends_with('\n') && output.stdout.lines().count() == 1);
    let value: serde_json::Value =
        serde_json::from_str(&output.stdout).expect("stdout must be a JSON report");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "validate");
    assert_eq!(value["status"], expected_status);
    assert_eq!(
        value["findings"].as_array().expect("findings array").len(),
        expected_findings
    );
}

fn json_error(output: &CliOutput, kind: &str, path: Option<&str>) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(2),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "stdout must be empty, got {:?}",
        output.stdout
    );
    assert!(output.stderr.ends_with('\n') && output.stderr.lines().count() == 1);
    let value: serde_json::Value =
        serde_json::from_str(&output.stderr).expect("stderr must be a JSON error object");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "validate");
    assert_eq!(value["status"], "error");
    assert_eq!(value["error"]["kind"], kind);
    assert!(value["error"]["message"].is_string());
    if let Some(path) = path {
        assert_eq!(value["error"]["path"], path);
    }
    value
}

/// Rows 6, 7 and 8 (`existing directory` with `invalid --format` and `invalid usage`).
/// Nearest runs: `invalid_cli_usage_exits_2_without_panicking` (omitted) and
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors` (positional).
#[test]
fn argument_errors_with_existing_directory_exit_2_with_diagnostic_or_json_error_object() {
    let temp = TempDir::new("validate-argument-errors");
    let bundle = conformant_fixture(&temp);

    // Row 6: `invalid --format`.
    assert_run(
        &run_validate_with(&bundle, &["--format", "yaml"]),
        2,
        "",
        &format!(
            "error: invalid --format value 'yaml': expected 'text' or 'json'\n{HELP_HINT_LINE}"
        ),
    );
    assert_run(
        &run_validate_with(&bundle, &["--format=yaml"]),
        2,
        "",
        &format!(
            "error: invalid --format value 'yaml': expected 'text' or 'json'\n{HELP_HINT_LINE}"
        ),
    );

    // Row 7: `invalid usage` under `text`, with and without `--format text`, never suppressed by `--quiet`.
    for flags in [
        &["--unknown"][..],
        &["--unknown", "--format", "text"],
        &["--format=text", "--unknown"],
        &["--quiet", "--unknown"],
    ] {
        assert_run(
            &run_validate_with(&bundle, flags),
            2,
            "",
            &format!("error: unexpected argument '--unknown'\n{HELP_HINT_LINE}"),
        );
    }

    // Row 8: `invalid usage` under `json` (`JSON error object`), in either argument order and under `--quiet`.
    for flags in [
        &["--unknown", "--format", "json"][..],
        &["--format=json", "--unknown"],
        &["--format", "json", "--quiet", "--unknown"],
    ] {
        let output = run_validate_with(&bundle, flags);
        let value = json_error(&output, "usage", None);
        assert_eq!(value["error"]["message"], "unexpected argument '--unknown'");
        assert!(value["error"].get("path").is_none());
    }
}

/// Rows 35 and 36 (`--strict`), the `non-concept .md file` level carried alone.
/// Nearest run: `strict_fails_on_warnings_only_passes_on_clean_and_quiet_suppresses_summary_only`.
#[test]
fn strict_with_explicit_bundle_exits_0_on_conformant_and_1_on_non_concept_md_file() {
    let temp = TempDir::new("validate-strict-explicit");
    let clean = conformant_fixture(&temp);
    let warn = non_concept_fixture(&temp);
    let before = fingerprint_tree(&warn);

    assert_run(
        &run_validate_with(&clean, &["--strict"]),
        0,
        "",
        "okfq validate: 1 concept, 0 errors, 0 warnings (--strict: warnings fail)\n",
    );
    assert_run(
        &run_validate_with(&warn, &["--strict"]),
        1,
        NON_CONCEPT_FINDING,
        "okfq validate: 0 concepts, 0 errors, 1 warning (--strict: warnings fail)\n",
    );
    assert_eq!(
        fingerprint_tree(&warn),
        before,
        "validate must leave the bundle unchanged"
    );
}

/// Rows 38, 39, 40 and 41 (`--quiet`, `--strict --quiet`).
/// Nearest run: `strict_fails_on_warnings_only_passes_on_clean_and_quiet_suppresses_summary_only`.
#[test]
fn quiet_and_strict_quiet_with_explicit_bundle_suppress_only_the_summary_line() {
    let temp = TempDir::new("validate-quiet-explicit");
    let clean = conformant_fixture(&temp);
    let warn = non_concept_fixture(&temp);
    let err = invalid_yaml_fixture(&temp);
    let before = fingerprint_tree(&warn);

    assert_run(&run_validate_with(&clean, &["--quiet"]), 0, "", "");
    assert_run(
        &run_validate_with(&warn, &["--quiet"]),
        0,
        NON_CONCEPT_FINDING,
        "",
    );
    assert_run(
        &run_validate_with(&err, &["--quiet"]),
        1,
        INVALID_YAML_FINDING,
        "",
    );
    assert_run(
        &run_validate_with(&warn, &["--strict", "--quiet"]),
        1,
        NON_CONCEPT_FINDING,
        "",
    );
    assert_run(
        &run_validate_with(&warn, &["--quiet", "--strict"]),
        1,
        NON_CONCEPT_FINDING,
        "",
    );
    assert_run(
        &run_validate_with(&clean, &["--strict", "--quiet"]),
        0,
        "",
        "",
    );
    assert_eq!(
        fingerprint_tree(&warn),
        before,
        "validate must leave the bundle unchanged"
    );
}

/// Rows 42, 43, 44, 45 and 46 (`--format json` at `existing directory`).
/// Nearest run: `format_json_fixture_round_trips_counts_and_emits_structured_errors` (positional).
#[test]
fn format_json_with_explicit_bundle_reports_status_and_summary_line_per_level() {
    let temp = TempDir::new("validate-json-explicit");
    let clean = conformant_fixture(&temp);
    let warn = non_concept_fixture(&temp);
    let mixed = error_and_warning_fixture(&temp);
    let before = fingerprint_tree(&mixed);
    let canonical = |dir: &Path| {
        std::fs::canonicalize(dir)
            .expect("fixture canonicalizes")
            .to_string_lossy()
            .into_owned()
    };

    // Row 42.
    let row42 = run_validate_with(&clean, &["--format", "json"]);
    assert_eq!(row42.code, Some(0));
    assert_eq!(
        row42.stderr,
        "okfq validate: 1 concept, 0 errors, 0 warnings\n"
    );
    json_report(&row42, "ok", 0);
    assert_eq!(
        row42.stdout,
        format!(
            "{{\"schema\":1,\"command\":\"validate\",\"bundle\":{},\"status\":\"ok\",\"findings\":[]}}\n",
            serde_json::to_string(&canonical(&clean)).expect("path serializes")
        )
    );

    // Row 43.
    let row43 = run_validate_with(&warn, &["--format=json"]);
    assert_eq!(row43.code, Some(0));
    assert_eq!(
        row43.stderr,
        "okfq validate: 0 concepts, 0 errors, 1 warning\n"
    );
    json_report(&row43, "ok", 1);

    // Row 44.
    let row44 = run_validate_with(&warn, &["--strict", "--format", "json"]);
    assert_eq!(row44.code, Some(1));
    assert_eq!(
        row44.stderr,
        "okfq validate: 0 concepts, 0 errors, 1 warning (--strict: warnings fail)\n"
    );
    json_report(&row44, "findings", 1);

    // Row 45.
    let row45 = run_validate_with(&mixed, &["--format", "json"]);
    assert_eq!(row45.code, Some(1));
    assert_eq!(
        row45.stderr,
        "okfq validate: 0 concepts, 1 error, 1 warning\n"
    );
    json_report(&row45, "findings", 2);

    // Row 46: `--quiet` leaves the `JSON report` unchanged and `standard error` empty.
    let row46 = run_validate_with(&mixed, &["--format", "json", "--quiet"]);
    assert_eq!(row46.code, Some(1));
    assert_eq!(row46.stderr, "");
    assert_eq!(row46.stdout, row45.stdout);
    assert_eq!(
        fingerprint_tree(&mixed),
        before,
        "validate must leave the bundle unchanged"
    );
}

/// Rows 52 and 53 (`positional existing directory`, `default` + `text`).
/// Nearest runs: `positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic`
/// and the `err_quiet` run of `strict_fails_on_warnings_only_passes_on_clean_and_quiet_suppresses_summary_only`.
#[test]
fn positional_bundle_default_text_on_conformant_and_invalid_yaml_frontmatter() {
    let temp = TempDir::new("validate-positional-default");
    let clean = conformant_fixture(&temp);
    let err = invalid_yaml_fixture(&temp);

    assert_run(
        &run_okfq([OsStr::new("validate"), clean.as_os_str()], None),
        0,
        "",
        "okfq validate: 1 concept, 0 errors, 0 warnings\n",
    );
    assert_run(
        &run_okfq([OsStr::new("validate"), err.as_os_str()], None),
        1,
        INVALID_YAML_FINDING,
        "okfq validate: 0 concepts, 1 error, 0 warnings\n",
    );
}

/// `--format text` and `--format=text` passed explicitly are byte-identical to the omitted
/// `--format` at every `exit status`. Nearest run: each level's own `default` + `text` test.
#[test]
fn explicit_format_text_matches_omitted_format_at_every_exit_status() {
    let temp = TempDir::new("validate-explicit-text");
    let fixtures = [
        (conformant_fixture(&temp), 0),
        (non_concept_fixture(&temp), 0),
        (invalid_yaml_fixture(&temp), 1),
        (error_and_warning_fixture(&temp), 1),
    ];
    for (bundle, code) in &fixtures {
        for options in [
            &[][..],
            &["--strict"],
            &["--quiet"],
            &["--strict", "--quiet"],
        ] {
            let omitted = run_validate_with(bundle, options);
            for spelling in [&["--format", "text"][..], &["--format=text"]] {
                let mut flags: Vec<&str> = options.to_vec();
                flags.extend_from_slice(spelling);
                let explicit = run_validate_with(bundle, &flags);
                assert_eq!(explicit.code, omitted.code, "{bundle:?} {flags:?}");
                assert_eq!(explicit.stdout, omitted.stdout, "{bundle:?} {flags:?}");
                assert_eq!(explicit.stderr, omitted.stderr, "{bundle:?} {flags:?}");
            }
            if options.is_empty() {
                assert_eq!(omitted.code, Some(*code));
            }
        }
    }

    // `exit status` `2`: the diagnostic stays text and names `--bundle path`.
    let missing = temp.child("no-such");
    for spelling in [&["--format", "text"][..], &["--format=text"]] {
        let output = run_validate_with(&missing, spelling);
        assert_operational_error(
            &output,
            &["error:", "--bundle path", &missing.display().to_string()],
        );
        assert!(!output.stderr.starts_with('{'));
    }
}

/// `positional existing directory` and `omitted` give the `existing directory` result for every
/// `validate options` level and both `--format` levels. Nearest run: `assert_explicit_matches_omitted`.
#[test]
fn positional_and_omitted_spellings_match_explicit_bundle_for_every_option_and_format_level() {
    let temp = TempDir::new("validate-spellings");
    let fixtures = [
        conformant_fixture(&temp),
        non_concept_fixture(&temp),
        invalid_yaml_fixture(&temp),
        error_and_warning_fixture(&temp),
    ];
    let option_levels: [&[&str]; 8] = [
        &[],
        &["--strict"],
        &["--quiet"],
        &["--strict", "--quiet"],
        &["--format", "json"],
        &["--strict", "--format", "json"],
        &["--quiet", "--format", "json"],
        &["--strict", "--quiet", "--format=json"],
    ];
    for (index, bundle) in fixtures.iter().enumerate() {
        for flags in option_levels {
            let explicit = run_validate_with(bundle, flags);
            let mut positional_args = vec![OsStr::new("validate"), bundle.as_os_str()];
            positional_args.extend(flags.iter().map(OsStr::new));
            let positional = run_okfq(positional_args, None);
            let mut omitted_args = vec![OsStr::new("validate")];
            omitted_args.extend(flags.iter().map(OsStr::new));
            let omitted = run_okfq(omitted_args, Some(bundle));
            for (name, run) in [("positional", &positional), ("omitted", &omitted)] {
                assert_eq!(run.code, explicit.code, "{name} {bundle:?} {flags:?}");
                assert_eq!(run.stdout, explicit.stdout, "{name} {bundle:?} {flags:?}");
                assert_eq!(run.stderr, explicit.stderr, "{name} {bundle:?} {flags:?}");
            }
            let strict = flags.contains(&"--strict");
            let quiet = flags.contains(&"--quiet");
            // Fixture order: conformant, non-concept, invalid YAML, error and warning.
            let has_warning = index == 1 || index == 3;
            let has_error = index >= 2;
            let expected_code = i32::from(has_error || (strict && has_warning));
            assert_eq!(explicit.code, Some(expected_code), "{bundle:?} {flags:?}");
            assert_eq!(explicit.stderr.is_empty(), quiet, "{bundle:?} {flags:?}");
            assert_eq!(
                explicit.stderr.contains("(--strict: warnings fail)"),
                strict && !quiet,
                "{bundle:?} {flags:?}"
            );
        }
    }
}

/// `JSON error object` on `exit status` `2` for the exit-`2` levels not observed before:
/// `non-directory path`, `conflicting --bundle and positional <bundle>`, further `invalid usage`
/// cases, a non-UTF-8 `.md` (filesystem I/O failure), never suppressed by `--quiet`.
/// Nearest run: the `missing_json` and `usage_json` runs of
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors`.
#[test]
fn json_error_object_on_exit_2_for_non_directory_conflict_usage_and_io_failure() {
    let temp = TempDir::new("validate-json-error-object");
    let bundle = conformant_fixture(&temp);
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    // `non-directory path`.
    for flags in [&["--format", "json"][..], &["--format=json", "--quiet"]] {
        let output = run_validate_with(&readme, flags);
        let value = json_error(&output, "bundle_not_directory", Some(&readme_str));
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("--bundle path")
        );
    }
    let positional = run_okfq(
        [
            OsStr::new("validate"),
            readme.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    json_error(&positional, "bundle_not_directory", Some(&readme_str));

    // `conflicting --bundle and positional <bundle>`, in both argument orders.
    for args in [
        vec![
            OsStr::new("validate"),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
            bundle.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        vec![
            OsStr::new("validate"),
            OsStr::new("--format=json"),
            bundle.as_os_str(),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
        ],
    ] {
        let output = run_okfq(args, None);
        let value = json_error(&output, "usage", None);
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("cannot specify both --bundle")
        );
    }

    // Further `invalid usage` cases.
    for (flags, needle) in [
        (
            &["--format", "json", "--strict", "--strict"][..],
            "duplicate --strict",
        ),
        (
            &["--format", "json", "--quiet", "--quiet"],
            "duplicate --quiet",
        ),
        (
            &["--format", "json", "--format", "json"],
            "duplicate --format",
        ),
        (
            &["--format", "json", "--bundle", "other"],
            "duplicate --bundle",
        ),
        (
            &["--format", "json", "--strict=true"],
            "unexpected argument",
        ),
    ] {
        let output = run_validate_with(&bundle, flags);
        let value = json_error(&output, "usage", None);
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains(needle)
        );
    }
    let missing_value = run_okfq(["validate", "--format", "json", "--bundle"], None);
    json_error(&missing_value, "usage", None);

    // Filesystem I/O failure: non-UTF-8 `.md`, with `--bundle` and with `--bundle` omitted.
    let io_bundle = temp.child("non-utf8");
    let bad_md = io_bundle.join("bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bad_str = bad_md.display().to_string();
    let explicit = run_validate_with(&io_bundle, &["--format", "json", "--quiet"]);
    let value = json_error(&explicit, "file_not_utf8", Some(&bad_str));
    assert!(
        value["error"]["message"]
            .as_str()
            .expect("message")
            .contains("UTF-8")
    );
    let omitted = run_okfq(["validate", "--format", "json"], Some(&io_bundle));
    let value = json_error(&omitted, "file_not_utf8", None);
    assert!(
        value["error"]["message"]
            .as_str()
            .expect("message")
            .contains("bad.md")
    );
}

/// `JSON error object` for `omitted (unresolvable current working directory)` and for an
/// unreadable bundle root. Nearest runs: `omitted_bundle_with_removed_current_working_directory_exits_2`
/// and `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2`.
#[cfg(unix)]
#[test]
fn json_error_object_on_exit_2_for_unresolvable_cwd_and_unreadable_root() {
    let temp = TempDir::new("validate-json-error-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" validate --format json --quiet"#)
        .arg("sh")
        .arg(&doomed_dir)
        .arg(OKFQ_BIN);
    let raw_output = output_under_lock(&mut command).expect("shell helper must execute okfq");
    let output = CliOutput {
        code: raw_output.status.code(),
        stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
    };
    let value = json_error(&output, "current_dir_unresolvable", None);
    assert!(
        value["error"]["message"]
            .as_str()
            .expect("message")
            .contains("current working directory")
    );

    if !permission_bits_are_enforced() {
        return;
    }
    let locked = temp.child("locked-bundle");
    create_dir(&locked);
    let _guard = UnreadableGuard::new(locked.clone(), 0o700);
    let output = run_validate_with(&locked, &["--format", "json"]);
    let value = json_error(
        &output,
        "bundle_unreadable",
        Some(&locked.display().to_string()),
    );
    assert!(
        value["error"]["message"]
            .as_str()
            .expect("message")
            .contains("--bundle path")
    );
}

/// `JSON error object` for an unreadable `.md` file, an unreadable `.schema/` directory and an
/// unreadable `.schema/*.json` file (filesystem I/O failures, Unix, permission-gated), with `--bundle <path>` and `--bundle`
/// omitted, never suppressed by `--quiet`. Nearest runs:
/// `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2` (unreadable `.md`) and the second block
/// of `schema_io_failures_and_broken_stdout_exit_2_naming_failing_paths` (unreadable `.schema/` and
/// unreadable `.schema/*.json`).
#[cfg(unix)]
#[test]
fn json_error_object_on_exit_2_for_unreadable_markdown_schema_directory_and_schema_file() {
    if !permission_bits_are_enforced() {
        return;
    }

    // Unreadable in-bundle `.md` file.
    {
        let temp = TempDir::new("validate-json-unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let locked_str = locked_md.display().to_string();

        let explicit = run_validate_with(&bundle_dir, &["--format", "json", "--quiet"]);
        let value = json_error(&explicit, "file_unreadable", Some(&locked_str));
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("locked.md")
        );

        let omitted = run_okfq(["validate", "--format=json"], Some(&bundle_dir));
        let value = json_error(&omitted, "file_unreadable", None);
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("locked.md")
        );
    }

    // Unreadable `.schema/` directory.
    {
        let temp = TempDir::new("validate-json-unreadable-schema-dir");
        let bundle_dir = temp.child("docs");
        let schema_dir = bundle_dir.join(".schema");
        create_dir(&schema_dir);
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        let _guard = UnreadableGuard::new(schema_dir.clone(), 0o700);
        let schema_str = schema_dir.display().to_string();

        let explicit = run_validate_with(&bundle_dir, &["--format", "json", "--quiet"]);
        let value = json_error(&explicit, "directory_unreadable", Some(&schema_str));
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("cannot read directory")
        );

        let omitted = run_okfq(["validate", "--format=json"], Some(&bundle_dir));
        let value = json_error(&omitted, "directory_unreadable", None);
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains(".schema")
        );
    }

    // Unreadable `.schema/*.json` file.
    {
        let temp = TempDir::new("validate-json-unreadable-schema-file");
        let bundle_dir = temp.child("docs");
        let locked_schema = bundle_dir.join(".schema/locked.json");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&locked_schema, r#"{"x-okf-type":"Metric"}"#);
        let _guard = UnreadableGuard::new(locked_schema.clone(), 0o600);
        let locked_str = locked_schema.display().to_string();

        let explicit = run_validate_with(&bundle_dir, &["--format", "json", "--quiet"]);
        let value = json_error(&explicit, "file_unreadable", Some(&locked_str));
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("locked.json")
        );

        let omitted = run_okfq(["validate", "--format=json"], Some(&bundle_dir));
        let value = json_error(&omitted, "file_unreadable", None);
        assert!(
            value["error"]["message"]
                .as_str()
                .expect("message")
                .contains("locked.json")
        );
    }
}
