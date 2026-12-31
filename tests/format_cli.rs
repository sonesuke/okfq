//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq format [--bundle <path> | <bundle>] [--check] [--quiet] [--format <fmt>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/format.md`, every scenario and requirement
//! (`REQ-FMT-01` through `REQ-FMT-11`) in `docs/use-cases/format-bundle.md`, all-or-nothing write
//! semantics, separated text and JSON reports, operational errors (including write failures after
//! the first file) and invalid CLI usage, strictly read-only `--check` execution, write-mode
//! idempotency and minimal writes, and bundle-root read/write isolation.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{
    TempDir, create_dir, expected_ancestor_note, fingerprint_tree, write_ancestor_bundle_fixture,
    write_file,
};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

/// RAII guard that sets a file to read-only (`0o444`) and restores permissions on drop.
#[cfg(unix)]
struct ReadOnlyGuard {
    path: PathBuf,
    restore_mode: u32,
}

#[cfg(unix)]
impl ReadOnlyGuard {
    fn new(path: PathBuf, restore_mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444))
            .expect("read-only permissions must be settable");
        Self { path, restore_mode }
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            fs::set_permissions(&self.path, fs::Permissions::from_mode(self.restore_mode))
        {
            eprintln!(
                "failed to restore permissions on {}: {error}",
                self.path.display()
            );
        }
    }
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
    let output = command.output().expect("okfq binary must execute");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

fn run_format_write_bundle(bundle: &Path) -> CliOutput {
    run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
        ],
        None,
    )
}

fn run_format_write_omitted(cwd: &Path) -> CliOutput {
    run_okfq(["format"], Some(cwd))
}

fn run_format_check_bundle(bundle: &Path) -> CliOutput {
    run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
            OsStr::new("--check"),
        ],
        None,
    )
}

fn run_format_check_omitted(cwd: &Path) -> CliOutput {
    run_okfq(["format", "--check"], Some(cwd))
}

fn assert_no_findings(output: &CliOutput, expected_stderr: &str) {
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
    assert_eq!(
        output.stderr, expected_stderr,
        "expected exact stderr summary, got {:?}",
        output.stderr
    );
}

fn assert_formatted_files(output: &CliOutput, expected_lines: &[&str], expected_stderr: &str) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr, expected_stderr,
        "expected exact stderr summary, got {:?}",
        output.stderr
    );
    assert!(
        output.stdout.ends_with('\n') && !output.stdout.contains('\r'),
        "expected LF-terminated stdout, got {:?}",
        output.stdout
    );
    let actual_lines: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(actual_lines, expected_lines);
}

fn assert_finding_prefixes(output: &CliOutput, expected_prefixes: &[&str], expected_stderr: &str) {
    assert_eq!(
        output.code,
        Some(1),
        "expected exit 1; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr, expected_stderr,
        "expected exact stderr summary on format findings, got {:?}",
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
}

fn assert_exact_findings(output: &CliOutput, expected_lines: &[&str], expected_stderr: &str) {
    assert_eq!(
        output.code,
        Some(1),
        "expected exit 1; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr, expected_stderr,
        "expected exact stderr summary on format findings, got {:?}",
        output.stderr
    );
    let actual_lines: Vec<&str> = output.stdout.lines().collect();
    assert_eq!(actual_lines, expected_lines);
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

fn assert_check_explicit_matches_omitted(bundle: &Path) -> CliOutput {
    let before = fingerprint_tree(bundle);
    let explicit = run_format_check_bundle(bundle);
    let omitted = run_format_check_omitted(bundle);
    let after = fingerprint_tree(bundle);

    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);
    assert_eq!(
        after, before,
        "okfq format --check must never modify any file under the bundle root"
    );
    explicit
}

// -----------------------------------------------------------------------------
// Operational errors & CLI usage (Exit status 2, REQ-FMT-01, REQ-FMT-06)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_in_write_and_check_modes_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("format-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    assert_operational_error(
        &run_format_write_bundle(&missing),
        &["--bundle path", &missing_str],
    );
    assert_operational_error(
        &run_format_check_bundle(&missing),
        &["--bundle path", &missing_str],
    );

    // Also verify `--bundle=<path>` and `--check` before `--bundle`.
    let mut eq_arg = OsString::from("--bundle=");
    eq_arg.push(&missing);
    assert_operational_error(
        &run_okfq([OsStr::new("format"), eq_arg.as_os_str()], None),
        &["--bundle path", &missing_str],
    );
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--check"),
                OsStr::new("--bundle"),
                missing.as_os_str(),
            ],
            None,
        ),
        &["--bundle path", &missing_str],
    );
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--check"),
                eq_arg.as_os_str(),
            ],
            None,
        ),
        &["--bundle path", &missing_str],
    );
}

#[test]
fn non_directory_path_exits_2_in_write_and_check_modes_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("format-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    assert_operational_error(
        &run_format_write_bundle(&readme),
        &["--bundle path", &readme_str],
    );
    assert_operational_error(
        &run_format_check_bundle(&readme),
        &["--bundle path", &readme_str],
    );
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2_in_write_and_check_modes() {
    for shell_cmd in [
        r#"cd "$1" && rmdir "$1" && exec "$2" format"#,
        r#"cd "$1" && rmdir "$1" && exec "$2" format --check"#,
    ] {
        let temp = TempDir::new("format-removed-cwd");
        let doomed_dir = temp.child("doomed");
        create_dir(&doomed_dir);

        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(shell_cmd)
            .arg("sh")
            .arg(&doomed_dir)
            .arg(OKFQ_BIN)
            .output()
            .expect("shell helper must execute okfq");

        let output = CliOutput {
            code: raw_output.status.code(),
            stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
        };
        assert_operational_error(&output, &["current working directory", "--bundle path"]);
    }
}

#[cfg(unix)]
#[test]
fn unreadable_bundle_root_file_and_inaccessible_cwd_exit_2_in_write_and_check_modes() {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Unreadable explicit `--bundle <path>`.
    {
        let temp = TempDir::new("format-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_format_write_bundle(&bundle_dir),
            &["--bundle path", &bundle_str],
        );
        assert_operational_error(
            &run_format_check_bundle(&bundle_dir),
            &["--bundle path", &bundle_str],
        );
    }

    // 2. Unreadable in-bundle `.md` file names both `--bundle path` and failing bundle-relative
    //    file path in both write and check modes.
    {
        let temp = TempDir::new("format-unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("concepts/locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_format_write_bundle(&bundle_dir),
            &[&bundle_str, "concepts/locked.md"],
        );
        assert_operational_error(
            &run_format_check_bundle(&bundle_dir),
            &[&bundle_str, "concepts/locked.md"],
        );
        assert_operational_error(
            &run_format_write_omitted(&bundle_dir),
            &["concepts/locked.md"],
        );
        assert_operational_error(
            &run_format_check_omitted(&bundle_dir),
            &["concepts/locked.md"],
        );
    }

    // 3. Inaccessible current working directory when `--bundle` is omitted.
    for shell_cmd in [
        r#"cd "$1" && chmod 000 "$1" && exec "$2" format"#,
        r#"cd "$1" && chmod 000 "$1" && exec "$2" format --check"#,
    ] {
        let temp = TempDir::new("format-inaccessible-cwd");
        let locked_cwd = temp.child("locked-cwd");
        create_dir(&locked_cwd);
        let _restore = UnreadableGuard::new(locked_cwd.clone(), 0o700);
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&locked_cwd, fs::Permissions::from_mode(0o700))
                .expect("permissions must be settable");
        }

        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(shell_cmd)
            .arg("sh")
            .arg(&locked_cwd)
            .arg(OKFQ_BIN)
            .output()
            .expect("shell helper must execute okfq");

        let output = CliOutput {
            code: raw_output.status.code(),
            stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
        };
        assert_operational_error(&output, &["current working directory", "--bundle path"]);
    }
}

#[cfg(unix)]
#[test]
fn unwritable_file_needing_formatting_exits_2_in_write_mode_and_1_in_check_mode() {
    if !permission_bits_are_enforced() {
        return;
    }

    let temp = TempDir::new("format-unwritable-file");
    let bundle_dir = temp.child("bundle");
    let clean_md = bundle_dir.join("clean.md");
    let ro_dirty = bundle_dir.join("concepts/readonly.md");

    write_file(&clean_md, "---\ntype: Concept\n---\n\n# Clean\n");
    write_file(&ro_dirty, "---\ntype:   Concept\n---\n#   Readonly  \n");
    let _guard = ReadOnlyGuard::new(ro_dirty.clone(), 0o600);
    let bundle_str = bundle_dir.display().to_string();

    let before = fingerprint_tree(&bundle_dir);

    // Check mode (`--check`) is strictly read-only and reports `unformatted files` (exit 1).
    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &check_out,
        &["concepts/readonly.md:2: frontmatter spacing"],
        "okfq format: 1 already formatted, 1 need formatting, 0 invalid\n",
    );

    // Write mode fails with operational error (exit 2) naming `--bundle path` and failing
    // bundle-relative path on stderr with empty stdout, leaving files untouched.
    let write_out = run_format_write_bundle(&bundle_dir);
    assert_operational_error(&write_out, &[&bundle_str, "concepts/readonly.md"]);
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "unwritable file failure must leave bundle files untouched"
    );

    // Omitted `--bundle` also exits 2 naming the failing relative path.
    let omitted_write_out = run_format_write_omitted(&bundle_dir);
    assert_operational_error(&omitted_write_out, &["concepts/readonly.md"]);
    assert_eq!(fingerprint_tree(&bundle_dir), before);

    // A read-only file that is ALREADY formatted succeeds with exit 0 in both write and check mode.
    let ro_clean_dir = temp.child("ro-clean");
    let ro_clean = ro_clean_dir.join("clean.md");
    write_file(&ro_clean, "---\ntype: Concept\n---\n\n# Clean\n");
    let _ro_clean_guard = ReadOnlyGuard::new(ro_clean, 0o600);
    let ro_clean_before = fingerprint_tree(&ro_clean_dir);
    assert_no_findings(
        &run_format_write_bundle(&ro_clean_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_check_bundle(&ro_clean_dir),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_eq!(fingerprint_tree(&ro_clean_dir), ro_clean_before);
}

#[test]
fn non_utf8_markdown_file_exits_2_naming_failing_path_in_write_and_check_modes() {
    let temp = TempDir::new("format-non-utf8");
    let bundle_dir = temp.child("bundle");
    let bad_md = bundle_dir.join("bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bad_str = bad_md.display().to_string();

    assert_operational_error(&run_format_write_bundle(&bundle_dir), &[&bad_str, "UTF-8"]);
    assert_operational_error(&run_format_check_bundle(&bundle_dir), &[&bad_str, "UTF-8"]);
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
        (&["--bundle", "docs", "format"], &["unknown subcommand"]),
        (&["--check", "format"], &["unknown subcommand"]),
        (&["format", "--bundle"], &["missing value", "--bundle"]),
        (
            &["format", "--check", "--bundle"],
            &["missing value", "--bundle"],
        ),
        (
            &["format", "--bundle", "a", "--bundle", "b"],
            &["duplicate", "--bundle"],
        ),
        (&["format", "--check", "--check"], &["duplicate", "--check"]),
        (
            &["deadlinks", "--check"],
            &["unexpected argument", "--check"],
        ),
        (
            &["validate", "--check"],
            &["unexpected argument", "--check"],
        ),
        (&["format", "--write"], &["unexpected argument", "--write"]),
        (
            &["format", "--bundle", "docs", "extra-positional"],
            &["cannot specify both --bundle", "extra-positional"],
        ),
        (
            &["format", "docs", "--check", "--bundle", "other"],
            &["cannot specify both --bundle", "docs"],
        ),
        (
            &["format", "docs", "extra-positional"],
            &["extra-positional", "at most one <bundle>"],
        ),
        (&["format", "--bundle", ""], &["--bundle path"]),
    ];

    for (args, expected_needles) in cases {
        let output = run_okfq(*args, None);
        assert_operational_error(&output, expected_needles);
    }
}

// -----------------------------------------------------------------------------
// Already formatted bundles (Exit status 0, no findings, REQ-FMT-01, REQ-FMT-04,
// REQ-FMT-05)
// -----------------------------------------------------------------------------

#[test]
fn already_formatted_empty_and_clean_bundles_exit_0_without_writing_in_both_modes() {
    // Empty directory.
    let empty_temp = TempDir::new("format-empty");
    assert_no_findings(
        &run_format_check_bundle(empty_temp.path()),
        "okfq format: 0 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_check_omitted(empty_temp.path()),
        "okfq format: 0 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_bundle(empty_temp.path()),
        "okfq format: 0 formatted, 0 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_omitted(empty_temp.path()),
        "okfq format: 0 formatted, 0 unchanged, 0 invalid\n",
    );

    // Populated already-formatted bundle.
    let temp = TempDir::new("format-already-clean");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntitle: Example\n---\n\n# Example\n",
    );
    write_file(
        &bundle_dir.join("concepts/index.md"),
        "# Concepts\n\n- [Metric](metric.md)\n",
    );
    write_file(
        &bundle_dir.join("concepts/metric.md"),
        "\
---
type: Metric
title: Revenue
okf_version: \"0.3\"
tags:
  - finance
  - kpi
---

# Revenue

| \u{9805}\u{76ee} | \u{5024}  | \u{00a7}   |
| ---- | --- | --- |
| \u{58f2}\u{4e0a} | 100 | \u{2014}   |
",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\n\n## 2026-12-12\n\n- Initial entry.\n",
    );
    write_file(&bundle_dir.join("README.md"), "# Readme\n\nPlain prose.\n");

    let before = fingerprint_tree(&bundle_dir);

    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 5 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 5 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_omitted(&bundle_dir),
        "okfq format: 0 formatted, 5 unchanged, 0 invalid\n",
    );

    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "already-formatted bundle must not have any file rewritten or metadata touched"
    );
}

// -----------------------------------------------------------------------------
// Needs formatting: frontmatter, Markdown body, GFM tables, and combined
// (REQ-FMT-02, REQ-FMT-03, REQ-FMT-04, REQ-FMT-05, REQ-FMT-06)
// -----------------------------------------------------------------------------

#[test]
fn needs_frontmatter_formatting_preserves_key_order_quotes_and_extension_keys() {
    let temp = TempDir::new("format-frontmatter");
    let bundle_dir = temp.child("docs");

    let raw_index = "\
---\r\nokf_version: '0.3'\r\ntitle:   'Spec Bundle'\r\nx-vendor-id: '007'\r\ncustom_flag: 'true'\r\n---\r\n# Spec Bundle\n";
    let raw_concept = "\
---\r\ntype:    Metric\r\nverified:\r\n  - by: human:alice\r\n    at: '2026-06-30T14:00:00Z'\r\nstale_after: '2026-12-31'\r\ntags: [finance, kpi]\r\nx-custom-meta:\r\n  ratio: '1.50'\r\n  enabled: 'false'\r\nunknown_key: kept\r\n---\r\n# Revenue\n";

    let expected_index = "\
---
okf_version: \"0.3\"
title: Spec Bundle
x-vendor-id: \"007\"
custom_flag: \"true\"
---

# Spec Bundle
";
    let expected_concept = "\
---
type: Metric
verified:
  - by: human:alice
    at: \"2026-06-30T14:00:00Z\"
stale_after: \"2026-12-31\"
tags:
  - finance
  - kpi
x-custom-meta:
  ratio: \"1.50\"
  enabled: \"false\"
unknown_key: kept
---

# Revenue
";

    write_file(&bundle_dir.join("index.md"), raw_index);
    write_file(&bundle_dir.join("concepts/revenue.md"), raw_concept);

    // Check mode reports unformatted files without modifying disk.
    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &check_out,
        &[
            "concepts/revenue.md:1: line ending",
            "index.md:1: line ending",
        ],
        "okfq format: 0 already formatted, 2 need formatting, 0 invalid\n",
    );

    // Write mode formats both files, prints `formatted: <path>` for each written file, and exits 0.
    assert_formatted_files(
        &run_format_write_bundle(&bundle_dir),
        &["formatted: concepts/revenue.md", "formatted: index.md"],
        "okfq format: 2 formatted, 0 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("index.md")).expect("index readable"),
        expected_index
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("concepts/revenue.md")).expect("concept readable"),
        expected_concept
    );

    // Idempotency: second write touches nothing, and check mode passes with exit 0.
    let after_first = fingerprint_tree(&bundle_dir);
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 2 unchanged, 0 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), after_first);
    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 2 already formatted, 0 need formatting, 0 invalid\n",
    );
}

#[test]
fn needs_markdown_body_formatting_preserves_syntax_and_never_invents_frontmatter() {
    let temp = TempDir::new("format-markdown-body");
    let bundle_dir = temp.child("docs");

    let raw_concept = "\
---
type: Attested Computation
runtime: duckdb/1.2
---

#   Revenue Query  ##\r\n\r\n\r\n\r\nSee [spec](https://example.com/spec?a=1&b=2)[^note].   \r\n\r\n* first star\r\n- second dash\r\n1. ordered one\r\n\r\n## Computation\r\n\r\n```sql\r\nSELECT  1  AS  x;   \r\n-- trailing spaces preserved inside fenced code block\r\n```\r\n\r\n    indented  code  |  not  a  table   \r\n\r\n[^note]: Footnote body preserved.\r\n\r\n";

    let expected_concept = "\
---
type: Attested Computation
runtime: duckdb/1.2
---

# Revenue Query

See [spec](https://example.com/spec?a=1&b=2)[^note].

* first star
- second dash
1. ordered one

## Computation

```sql
SELECT  1  AS  x;   
-- trailing spaces preserved inside fenced code block
```

    indented  code  |  not  a  table   

[^note]: Footnote body preserved.
";

    write_file(&bundle_dir.join("concepts/query.md"), raw_concept);
    write_file(
        &bundle_dir.join("concepts/index.md"),
        "#   Concepts   ##\r\n\r\n\r\n* [Query](query.md)  \r\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\r\n\r\n## 2026-12-12\r\n- Added query.  \r\n\r\n\r\n",
    );
    write_file(
        &bundle_dir.join("README.md"),
        "#   Readme\r\n\r\n\r\nBody without trailing newline",
    );

    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &check_out,
        &[
            "README.md:1: trailing whitespace",
            "concepts/index.md:1: trailing whitespace",
            "concepts/query.md:6: trailing whitespace",
            "log.md:1: line ending",
        ],
        "okfq format: 0 already formatted, 4 need formatting, 0 invalid\n",
    );

    assert_formatted_files(
        &run_format_write_bundle(&bundle_dir),
        &[
            "formatted: README.md",
            "formatted: concepts/index.md",
            "formatted: concepts/query.md",
            "formatted: log.md",
        ],
        "okfq format: 4 formatted, 0 unchanged, 0 invalid\n",
    );

    assert_eq!(
        fs::read_to_string(bundle_dir.join("concepts/query.md")).expect("query readable"),
        expected_concept
    );
    let sub_index =
        fs::read_to_string(bundle_dir.join("concepts/index.md")).expect("sub index readable");
    assert_eq!(sub_index, "# Concepts\n\n* [Query](query.md)\n");
    assert!(!sub_index.starts_with("---"));

    let log_text = fs::read_to_string(bundle_dir.join("log.md")).expect("log readable");
    assert_eq!(log_text, "# Log\n\n## 2026-12-12\n\n- Added query.\n");
    assert!(!log_text.starts_with("---"));

    let readme = fs::read_to_string(bundle_dir.join("README.md")).expect("readme readable");
    assert_eq!(readme, "# Readme\n\nBody without trailing newline\n");
    assert!(!readme.starts_with("---"));

    let after = fingerprint_tree(&bundle_dir);
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 4 unchanged, 0 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), after);
    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 4 already formatted, 0 need formatting, 0 invalid\n",
    );
}

#[test]
fn inline_content_and_definitions_match_the_bodies_generated_by_the_reference() {
    // One case per rule of `docs/behaviors/format.md` (see `tests/fixtures/README.md`).
    let cases = [
        "autolinks-and-references",
        "code-spans",
        "containers",
        "definitions",
        "emphasis",
        "escapes",
        "hard-breaks",
        "kept-constructs",
        "links-and-images",
        "strong-and-strikethrough",
        "table-cells",
        "whitespace",
    ];
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format/inline");
    let read_fixture = |name: String| {
        let path = fixtures.join(name);
        fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{} must be readable: {error}", path.display()))
    };
    let fixture_count = fs::read_dir(&fixtures)
        .expect("fixture directory must be readable")
        .count();
    assert_eq!(
        fixture_count,
        cases.len() * 2,
        "each case has an input and an expected body, and no fixture is unused"
    );

    let temp = TempDir::new("format-reference-inline");
    let bundle_dir = temp.child("docs");
    for case in cases {
        write_file(
            &bundle_dir.join(format!("{case}.md")),
            read_fixture(format!("{case}.input.md")),
        );
    }

    let write_out = run_format_write_bundle(&bundle_dir);
    let formatted_lines = cases.map(|case| format!("formatted: {case}.md"));
    assert_formatted_files(
        &write_out,
        &formatted_lines.each_ref().map(String::as_str),
        "okfq format: 12 formatted, 0 unchanged, 0 invalid\n",
    );
    for case in cases {
        let formatted = fs::read_to_string(bundle_dir.join(format!("{case}.md")))
            .expect("formatted file must be readable");
        assert_eq!(
            formatted,
            read_fixture(format!("{case}.expected.md")),
            "{case}"
        );
    }

    // The bodies of the reference are already formatted.
    assert_no_findings(
        &run_format_check_bundle(&bundle_dir),
        "okfq format: 12 already formatted, 0 need formatting, 0 invalid\n",
    );
}

#[test]
fn needs_gfm_table_alignment_handles_east_asian_width_markers_escapes_code_links_footnotes_and_short_rows()
 {
    let temp = TempDir::new("format-gfm-table");
    let bundle_dir = temp.child("docs");

    let raw_table = "\
---
type: Concept
---

# Table

| \u{540d}\u{524d} | \u{8aac}\u{660e} | \u{00a7} | \u{5099}\u{8003} |
| :--- | ---: | :---: | --- |
| \u{65e5}\u{672c}\u{8a9e} | a\\|b | \u{2014} | [doc](index.md)[^1] |
| en | `x|y` | ok |
";

    // Exact column widths under UAX #11 East Asian Width:
    // Col 1 (:---): max(2 CJK=4, 3 CJK=6, "en"=2) => width 6 => ":-----"
    // Col 2 (---:): max(2 CJK=4, "a\|b"=4, "`x|y`"=5) => width 5 => "----:"
    // Col 3 (:---:): min width 5 (":---:"), max(U+00A7=1, U+2014=1, "ok"=2) => width 5 => ":---:"
    // Col 4 (---): max(2 CJK=4, "[doc](index.md)[^1]"=19, ""=0) => width 19 => 19 dashes
    let expected_table = "\
---
type: Concept
---

# Table

| \u{540d}\u{524d}   |  \u{8aac}\u{660e} |   \u{00a7}   | \u{5099}\u{8003}                |
| :----- | ----: | :---: | ------------------- |
| \u{65e5}\u{672c}\u{8a9e} |  a\\|b |   \u{2014}   | [doc](index.md)[^1] |
| en     | `x|y` |  ok   |                     |
";

    write_file(&bundle_dir.join("concepts/table.md"), raw_table);

    // Repeated check mode flow (`check -> check`) leaves bundle completely unchanged.
    let before = fingerprint_tree(&bundle_dir);
    let first_check = assert_check_explicit_matches_omitted(&bundle_dir);
    let second_check = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &first_check,
        &["concepts/table.md:7: table alignment"],
        "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
    );
    assert_eq!(first_check.stdout, second_check.stdout);
    assert_eq!(first_check.stderr, second_check.stderr);
    assert_eq!(fingerprint_tree(&bundle_dir), before);

    // Write mode formats the table with exact UAX #11 East Asian Width alignment.
    assert_formatted_files(
        &run_format_write_bundle(&bundle_dir),
        &["formatted: concepts/table.md"],
        "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("concepts/table.md")).expect("table readable"),
        expected_table
    );
    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );
}

#[test]
fn needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency()
 {
    let raw_doc = "\
---\r\ntype:   Concept\r\nokf_version: '0.3'\r\n---\r\n# Title\r\n\r\n| \u{9805}\u{76ee} | Value |\r\n| --- | --- |\r\n| \u{65e5}\u{672c}\u{8a9e} | 42 |\r\n";
    let expected_doc = "\
---
type: Concept
okf_version: \"0.3\"
---

# Title

| \u{9805}\u{76ee}   | Value |
| ------ | ----- |
| \u{65e5}\u{672c}\u{8a9e} | 42    |
";

    // 1. Explicit `--bundle <path>` with repeated `write -> write` idempotency flow.
    {
        let temp = TempDir::new("format-combined-explicit");
        let bundle_dir = temp.child("docs");
        write_file(&bundle_dir.join("doc.md"), raw_doc);

        let check_before = run_format_check_bundle(&bundle_dir);
        assert_exact_findings(
            &check_before,
            &["doc.md:1: line ending"],
            "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
        );

        assert_formatted_files(
            &run_format_write_bundle(&bundle_dir),
            &["formatted: doc.md"],
            "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
        );
        assert_eq!(
            fs::read_to_string(bundle_dir.join("doc.md")).expect("doc readable"),
            expected_doc
        );

        let after_first_write = fingerprint_tree(&bundle_dir);
        assert_no_findings(
            &run_format_write_bundle(&bundle_dir),
            "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
        );
        assert_eq!(
            fingerprint_tree(&bundle_dir),
            after_first_write,
            "second write invocation must write zero files"
        );
        assert_no_findings(
            &run_format_check_bundle(&bundle_dir),
            "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
        );
    }

    // 2. Omitted `--bundle` (defaults to `.`) plus `--bundle .` and `--bundle=<path>` equivalence.
    {
        let temp = TempDir::new("format-combined-omitted");
        let bundle_dir = temp.child("docs");
        write_file(&bundle_dir.join("doc.md"), raw_doc);

        assert_exact_findings(
            &run_format_check_omitted(&bundle_dir),
            &["doc.md:1: line ending"],
            "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
        );
        assert_formatted_files(
            &run_format_write_omitted(&bundle_dir),
            &["formatted: doc.md"],
            "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
        );
        assert_eq!(
            fs::read_to_string(bundle_dir.join("doc.md")).expect("doc readable"),
            expected_doc
        );

        let after_first = fingerprint_tree(&bundle_dir);
        assert_no_findings(
            &run_okfq(["format", "--bundle", "."], Some(&bundle_dir)),
            "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
        );
        let mut eq_arg = OsString::from("--bundle=");
        eq_arg.push(&bundle_dir);
        assert_no_findings(
            &run_okfq(
                [
                    OsStr::new("format"),
                    OsStr::new("--check"),
                    eq_arg.as_os_str(),
                ],
                None,
            ),
            "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
        );
        assert_eq!(fingerprint_tree(&bundle_dir), after_first);
    }
}

// -----------------------------------------------------------------------------
// Bundle-root read and write boundary: assets, dot-paths, external symlinks
// (REQ-FMT-07)
// -----------------------------------------------------------------------------

#[test]
fn non_markdown_assets_are_never_modified_in_write_or_check_modes() {
    let temp = TempDir::new("format-assets");
    let bundle_dir = temp.child("docs");

    write_file(&bundle_dir.join("index.md"), "# Clean\n");
    write_file(
        &bundle_dir.join("assets/diagram.svg"),
        "<svg>  unformatted   </svg>  \r\n",
    );
    write_file(&bundle_dir.join("assets/schema.json"), "{ \"k\":  1 }\r\n");
    write_file(
        &bundle_dir.join("assets/image.png"),
        [0x89_u8, 0x50, 0x4e, 0xff],
    );
    // Uppercase `.MD` is a non-Markdown asset per OKF v0.3 Section 3.2 (case-sensitive `.md`).
    write_file(
        &bundle_dir.join("assets/UPPER.MD"),
        "#   Not Markdown  \r\n",
    );

    let before = fingerprint_tree(&bundle_dir);
    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_omitted(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), before);

    // Even when a `.md` sibling IS formatted in write mode, all non-`.md` assets stay untouched
    // and only the overwritten `.md` file is printed (`index.md` is unchanged and omitted).
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty  \r\n");
    let before_dirty_write = fingerprint_tree(&bundle_dir);
    assert_formatted_files(
        &run_format_write_bundle(&bundle_dir),
        &["formatted: dirty.md"],
        "okfq format: 1 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("dirty.md")).expect("dirty readable"),
        "# Dirty\n"
    );
    let after_dirty_write = fingerprint_tree(&bundle_dir);
    for asset_rel in [
        "assets/diagram.svg",
        "assets/schema.json",
        "assets/image.png",
        "assets/UPPER.MD",
    ] {
        assert_eq!(
            after_dirty_write.get(&PathBuf::from(asset_rel)),
            before_dirty_write.get(&PathBuf::from(asset_rel)),
            "non-Markdown asset {asset_rel} must never be modified"
        );
    }
}

#[test]
fn dot_paths_are_excluded_and_never_read_or_written_in_both_modes() {
    let temp = TempDir::new("format-dot-paths");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("concepts/valid.md"),
        "---\ntype: Concept\n---\n\n# Valid\n",
    );
    write_file(
        &bundle_dir.join(".hidden/unformatted.md"),
        "---\ntype:   Concept\n---\n#   Hidden  \r\n",
    );
    write_file(
        &bundle_dir.join(".hidden/invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(&bundle_dir.join(".hidden/non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join(".dotfile.md"),
        "---\ntype: A\ntype: B\n---\n",
    );
    write_file(
        &bundle_dir.join("sub/.nested/bad.md"),
        "---\ntype: [unclosed\n---\n",
    );

    let before = fingerprint_tree(&bundle_dir);
    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_omitted(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "dot-paths must never be read or modified"
    );
}

#[cfg(unix)]
#[test]
fn external_target_symbolic_links_are_excluded_and_never_read_or_written_in_both_modes() {
    let temp = TempDir::new("format-external-symlinks");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    let sibling_dir = temp.child("docs-outside");

    write_file(
        &bundle_dir.join("concepts/valid.md"),
        "---\ntype: Concept\n---\n\n# Valid\n",
    );
    write_file(
        &outside_dir.join("unformatted.md"),
        "---\ntype:   Concept\n---\n#   Outside  \r\n",
    );
    write_file(
        &outside_dir.join("invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(&outside_dir.join("non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &sibling_dir.join("sibling.md"),
        "#   Sibling Unformatted  \r\n",
    );

    symlink(
        outside_dir.join("unformatted.md"),
        &bundle_dir.join("ext-unformatted.md"),
    );
    symlink(
        outside_dir.join("invalid.md"),
        &bundle_dir.join("ext-invalid.md"),
    );
    symlink(
        outside_dir.join("non-utf8.md"),
        &bundle_dir.join("ext-non-utf8.md"),
    );
    symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    symlink(
        sibling_dir.join("sibling.md"),
        &bundle_dir.join("ext-sibling.md"),
    );

    let bundle_before = fingerprint_tree(&bundle_dir);
    let outside_before = fingerprint_tree(&outside_dir);
    let sibling_before = fingerprint_tree(&sibling_dir);

    assert_no_findings(
        &assert_check_explicit_matches_omitted(&bundle_dir),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_bundle(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_no_findings(
        &run_format_write_omitted(&bundle_dir),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    assert_eq!(fingerprint_tree(&outside_dir), outside_before);
    assert_eq!(fingerprint_tree(&sibling_dir), sibling_before);
}

// -----------------------------------------------------------------------------
// Formatting errors (Exit status 1, REQ-FMT-02, REQ-FMT-06)
// -----------------------------------------------------------------------------

#[test]
fn invalid_yaml_frontmatter_exits_1_without_modifying_files_in_both_modes() {
    let temp = TempDir::new("format-invalid-yaml");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("concepts/clean.md"),
        "---\ntype: Concept\n---\n\n# Clean\n",
    );
    write_file(
        &bundle_dir.join("concepts/unclosed.md"),
        "---\ntype: Concept\n# Body\n",
    );
    write_file(
        &bundle_dir.join("concepts/bad-syntax.md"),
        "---\ntype: [unclosed\n---\n# Body\n",
    );
    write_file(
        &bundle_dir.join("index.md"),
        "---\n- not-a-mapping\n---\n# Root\n",
    );

    let expected_prefixes = &[
        "invalid: concepts/bad-syntax.md:3: invalid YAML 1.2 frontmatter:",
        "invalid: concepts/unclosed.md:1: unclosed frontmatter block:",
        "invalid: index.md:1: frontmatter root must be a YAML mapping",
    ];

    let before = fingerprint_tree(&bundle_dir);

    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_finding_prefixes(
        &check_out,
        expected_prefixes,
        "okfq format: 1 already formatted, 0 need formatting, 3 invalid\n",
    );

    let write_out = run_format_write_bundle(&bundle_dir);
    assert_finding_prefixes(
        &write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 1 unchanged, 3 invalid\n",
    );

    let omitted_write_out = run_format_write_omitted(&bundle_dir);
    assert_finding_prefixes(
        &omitted_write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 1 unchanged, 3 invalid\n",
    );

    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "invalid YAML files and already-formatted files must remain untouched"
    );
}

#[test]
fn duplicate_frontmatter_keys_exits_1_without_modifying_files_in_both_modes() {
    let temp = TempDir::new("format-duplicate-keys");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\nokf_version: \"0.3\"\n---\n\n# Root\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup-top.md"),
        "---\ntype: A\ntype: B\n---\n\n# Dup\n",
    );
    write_file(
        &bundle_dir.join("concepts/dup-nested.md"),
        "---\ntype: Concept\nsources:\n  - resource: ./a.md\n    resource: ./b.md\n---\n\n# Nested\n",
    );

    let expected_prefixes = &[
        "invalid: concepts/dup-nested.md:5: duplicate key in YAML frontmatter:",
        "invalid: concepts/dup-top.md:3: duplicate key in YAML frontmatter:",
        "invalid: index.md:3: duplicate key in YAML frontmatter:",
    ];

    let before = fingerprint_tree(&bundle_dir);

    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_finding_prefixes(
        &check_out,
        expected_prefixes,
        "okfq format: 0 already formatted, 0 need formatting, 3 invalid\n",
    );
    let check_lines: Vec<&str> = check_out.stdout.lines().collect();
    assert!(check_lines[0].contains("line 4"));
    assert!(check_lines[1].contains("line 2"));
    assert!(check_lines[2].contains("line 2"));

    let write_out = run_format_write_bundle(&bundle_dir);
    assert_finding_prefixes(
        &write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 0 unchanged, 3 invalid\n",
    );

    let omitted_write_out = run_format_write_omitted(&bundle_dir);
    assert_finding_prefixes(
        &omitted_write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 0 unchanged, 3 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn illegal_reserved_file_frontmatter_exits_1_without_modifying_files_in_both_modes() {
    let temp = TempDir::new("format-illegal-reserved");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n\n# Root\n",
    );
    write_file(
        &bundle_dir.join("actors/index.md"),
        "---\ntitle: Forbidden\n---\n\n# Actors\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "---\ntitle: Forbidden\n---\n\n# Log\n",
    );
    write_file(
        &bundle_dir.join("sub/log.md"),
        "---\ntitle: Forbidden\n# Unclosed\n",
    );

    let expected_prefixes = &[
        "invalid: actors/index.md:1: subdirectory index.md must not contain a frontmatter block",
        "invalid: log.md:1: log.md must not contain a frontmatter block",
        "invalid: sub/log.md:1: log.md must not contain a frontmatter block",
    ];

    let before = fingerprint_tree(&bundle_dir);

    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_finding_prefixes(
        &check_out,
        expected_prefixes,
        "okfq format: 1 already formatted, 0 need formatting, 3 invalid\n",
    );

    let write_out = run_format_write_bundle(&bundle_dir);
    assert_finding_prefixes(
        &write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 1 unchanged, 3 invalid\n",
    );

    let omitted_write_out = run_format_write_omitted(&bundle_dir);
    assert_finding_prefixes(
        &omitted_write_out,
        expected_prefixes,
        "okfq format: 0 formatted, 1 unchanged, 3 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn needs_formatting_alongside_formatting_errors_separates_check_and_writes_zero_files_in_write_mode()
 {
    // 1. Valid unformatted + already formatted + invalid YAML frontmatter (explicit table row).
    {
        let temp = TempDir::new("format-mixed-invalid-yaml");
        let bundle_dir = temp.child("docs");

        let clean_content = "---\ntype: Concept\n---\n\n# Clean\n";
        let dirty_content = "---\ntype:   Concept\n---\n#   Dirty  \r\n";
        let invalid_content = "---\ntype: [unclosed\n---\n#   Broken\n";

        write_file(&bundle_dir.join("concepts/clean.md"), clean_content);
        write_file(&bundle_dir.join("concepts/dirty.md"), dirty_content);
        write_file(&bundle_dir.join("concepts/invalid.md"), invalid_content);

        let before = fingerprint_tree(&bundle_dir);

        // Check mode separates unformatted files from `invalid:` lines, leaving all untouched.
        let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
        assert_finding_prefixes(
            &check_out,
            &[
                "concepts/dirty.md:2: frontmatter spacing",
                "invalid: concepts/invalid.md:3: invalid YAML 1.2 frontmatter:",
            ],
            "okfq format: 1 already formatted, 1 need formatting, 1 invalid\n",
        );
        assert_eq!(fingerprint_tree(&bundle_dir), before);

        // Write mode is all-or-nothing: exits 1, writes ZERO files (full-bundle byte and mtime
        // compare), prints ONLY `invalid:` lines (never listing `concepts/dirty.md`), and states
        // `0 formatted, 2 unchanged, 1 invalid` on stderr.
        let write_out = run_format_write_bundle(&bundle_dir);
        assert_finding_prefixes(
            &write_out,
            &["invalid: concepts/invalid.md:3: invalid YAML 1.2 frontmatter:"],
            "okfq format: 0 formatted, 2 unchanged, 1 invalid\n",
        );
        assert!(!write_out.stdout.contains("concepts/dirty.md"));
        assert_eq!(
            fingerprint_tree(&bundle_dir),
            before,
            "all-or-nothing write mode must modify zero files when any file is invalid"
        );

        let omitted_write_out = run_format_write_omitted(&bundle_dir);
        assert_finding_prefixes(
            &omitted_write_out,
            &["invalid: concepts/invalid.md:3: invalid YAML 1.2 frontmatter:"],
            "okfq format: 0 formatted, 2 unchanged, 1 invalid\n",
        );
        assert_eq!(fingerprint_tree(&bundle_dir), before);

        // Once the invalid file is removed, write mode formats ONLY `concepts/dirty.md`, leaves
        // `concepts/clean.md` untouched, prints `formatted: concepts/dirty.md`, and exits 0.
        fs::remove_file(bundle_dir.join("concepts/invalid.md")).expect("invalid file removable");
        let before_valid_write = fingerprint_tree(&bundle_dir);
        let valid_write_out = run_format_write_bundle(&bundle_dir);
        assert_formatted_files(
            &valid_write_out,
            &["formatted: concepts/dirty.md"],
            "okfq format: 1 formatted, 1 unchanged, 0 invalid\n",
        );
        assert!(!valid_write_out.stdout.contains("concepts/clean.md"));
        assert_eq!(
            fs::read_to_string(bundle_dir.join("concepts/dirty.md")).expect("dirty readable"),
            "---\ntype: Concept\n---\n\n# Dirty\n"
        );
        let after_valid_write = fingerprint_tree(&bundle_dir);
        assert_eq!(
            after_valid_write.get(&PathBuf::from("concepts/clean.md")),
            before_valid_write.get(&PathBuf::from("concepts/clean.md")),
            "unchanged valid file must remain untouched"
        );
        assert_no_findings(
            &assert_check_explicit_matches_omitted(&bundle_dir),
            "okfq format: 2 already formatted, 0 need formatting, 0 invalid\n",
        );
    }

    // 2. Valid unformatted alongside duplicate frontmatter keys and illegal reserved-file
    //    frontmatter (`docs/behaviors/format.md`).
    {
        let temp = TempDir::new("format-mixed-dup-and-reserved");
        let bundle_dir = temp.child("docs");

        write_file(&bundle_dir.join("README.md"), "#   Readme  \r\n");
        write_file(&bundle_dir.join("dup.md"), "---\ntype: A\ntype: B\n---\n");
        write_file(&bundle_dir.join("sub/index.md"), "---\ntitle: X\n---\n");

        let before = fingerprint_tree(&bundle_dir);

        let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
        assert_finding_prefixes(
            &check_out,
            &[
                "README.md:1: trailing whitespace",
                "invalid: dup.md:3: duplicate key in YAML frontmatter:",
                "invalid: sub/index.md:1: subdirectory index.md must not contain a frontmatter block",
            ],
            "okfq format: 0 already formatted, 1 need formatting, 2 invalid\n",
        );

        let write_out = run_format_write_bundle(&bundle_dir);
        assert_finding_prefixes(
            &write_out,
            &[
                "invalid: dup.md:3: duplicate key in YAML frontmatter:",
                "invalid: sub/index.md:1: subdirectory index.md must not contain a frontmatter block",
            ],
            "okfq format: 0 formatted, 1 unchanged, 2 invalid\n",
        );
        assert!(!write_out.stdout.contains("README.md"));
        assert_eq!(
            fingerprint_tree(&bundle_dir),
            before,
            "all-or-nothing write mode must leave README.md, dup.md, and sub/index.md untouched"
        );
    }
}

// -----------------------------------------------------------------------------
// Repository docs/ read-only check sanity verification
// -----------------------------------------------------------------------------

#[test]
fn repository_docs_bundle_check_mode_is_strictly_read_only_without_operational_error() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let explicit = run_okfq(["format", "--check", "--bundle", "docs"], Some(&repo_root));
    let omitted = run_format_check_omitted(&docs_dir);

    assert!(
        matches!(explicit.code, Some(0 | 1)),
        "format --check on docs/ must not fail operationally; code={:?}, stderr={:?}",
        explicit.code,
        explicit.stderr
    );
    assert_eq!(
        explicit.stderr,
        format!(
            "okfq format: {} already formatted, 0 need formatting, 0 invalid\n",
            DOCS.markdown
        )
    );
    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(
        after, before,
        "format --check on docs/ must not mutate docs/"
    );
}

#[test]
fn check_mode_reports_exact_path_line_and_first_difference_reason_for_every_reason() {
    let temp = TempDir::new("format-check-reasons");
    let bundle_dir = temp.child("docs");

    // Body reasons.
    write_file(
        &bundle_dir.join("01-table.md"),
        "---\ntype: Concept\n---\n\n# Table\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n",
    );
    write_file(
        &bundle_dir.join("02-trailing-ws.md"),
        "---\ntype: Concept\n---\n\n# Heading\n\nBody text.   \n",
    );
    write_file(
        &bundle_dir.join("03-line-ending.md"),
        "---\ntype: Concept\n---\n\n# Heading\r\n",
    );
    write_file(
        &bundle_dir.join("04-blank-lines.md"),
        "---\ntype: Concept\n---\n\n# Heading\n\n\nBody.\n",
    );
    // Frontmatter reasons, one file per kind of normalization.
    write_file(
        &bundle_dir.join("05-flow-sequence.md"),
        "---\ntype: Concept\ntags: [a, b]\n---\n\n# Flow Sequence\n",
    );
    write_file(
        &bundle_dir.join("06-flow-mapping.md"),
        "---\ntype: Concept\nexecutor: {resource: /runners/duckdb.md}\n---\n\n# Flow Mapping\n",
    );
    write_file(
        &bundle_dir.join("07-indentation.md"),
        "---\ntype: Concept\nsources:\n- resource: ./a.md\n---\n\n# Indentation\n",
    );
    write_file(
        &bundle_dir.join("08-spacing.md"),
        "---\ntype:   Concept\n---\n\n# Spacing\n",
    );
    write_file(
        &bundle_dir.join("09-comments.md"),
        "---\ntype: Concept # the type\n---\n\n# Comments\n",
    );
    write_file(
        &bundle_dir.join("10-quoting.md"),
        "---\ntype: Concept\nokf_version: '0.3'\n---\n\n# Quoting\n",
    );
    write_file(
        &bundle_dir.join("11-spelling.md"),
        "---\ntype: Concept\nx-hex: 0x10\n---\n\n# Spelling\n",
    );
    // A blank line inside the frontmatter is removed and named with the body reason.
    write_file(
        &bundle_dir.join("12-frontmatter-blank.md"),
        "---\ntype: Concept\n\ntitle: X\n---\n\n# Frontmatter Blank\n",
    );
    // Inline markup, in a paragraph and in a table whose layout is already formatted.
    write_file(
        &bundle_dir.join("13-inline-markup.md"),
        "---\ntype: Concept\n---\n\n# Inline Markup\n\nSome *emphasis*.\n",
    );
    write_file(
        &bundle_dir.join("14-inline-markup-in-table.md"),
        "| a   | b   |\n| --- | --- |\n| *c* | d   |\n",
    );

    let check_out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &check_out,
        &[
            "01-table.md:7: table alignment",
            "02-trailing-ws.md:7: trailing whitespace",
            "03-line-ending.md:5: line ending",
            "04-blank-lines.md:7: blank lines",
            "05-flow-sequence.md:3: flow sequence to block sequence",
            "06-flow-mapping.md:3: flow mapping to block mapping",
            "07-indentation.md:4: frontmatter indentation",
            "08-spacing.md:2: frontmatter spacing",
            "09-comments.md:2: frontmatter comments",
            "10-quoting.md:3: scalar quoting",
            "11-spelling.md:3: scalar spelling",
            "12-frontmatter-blank.md:3: blank lines",
            "13-inline-markup.md:7: inline markup",
            "14-inline-markup-in-table.md:3: inline markup",
        ],
        "okfq format: 0 already formatted, 14 need formatting, 0 invalid\n",
    );

    // `--format json` carries each reason as the `message` of its `unformatted` finding.
    let json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--format"),
            OsStr::new("json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(json.code, Some(1));
    let report: serde_json::Value =
        serde_json::from_str(&json.stdout).expect("valid format check JSON");
    let messages: Vec<&str> = report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .map(|finding| finding["message"].as_str().expect("string message"))
        .collect();
    assert_eq!(
        messages,
        vec![
            "table alignment",
            "trailing whitespace",
            "line ending",
            "blank lines",
            "flow sequence to block sequence",
            "flow mapping to block mapping",
            "frontmatter indentation",
            "frontmatter spacing",
            "frontmatter comments",
            "scalar quoting",
            "scalar spelling",
            "blank lines",
            "inline markup",
            "inline markup",
        ]
    );
}

#[test]
fn positional_bundle_works_in_write_and_check_modes_and_rejects_conflict() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert_no_findings(
        &run_okfq(["format", "--check", "docs"], Some(&repo_root)),
        &format!(
            "okfq format: {} already formatted, 0 need formatting, 0 invalid\n",
            DOCS.markdown
        ),
    );
    assert_no_findings(
        &run_okfq(["format", "docs", "--check"], Some(&repo_root)),
        &format!(
            "okfq format: {} already formatted, 0 need formatting, 0 invalid\n",
            DOCS.markdown
        ),
    );

    let temp = TempDir::new("format-positional-bundle");
    let bundle_dir = temp.child("bundle");
    let file_path = bundle_dir.join("note.md");
    write_file(&file_path, "#   Heading\n");

    // Check mode with `--check` before and after positional `<bundle>` is read-only.
    let check_before = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    let check_after = run_okfq(
        [
            OsStr::new("format"),
            bundle_dir.as_os_str(),
            OsStr::new("--check"),
        ],
        None,
    );
    assert_exact_findings(
        &check_before,
        &["note.md:1: trailing whitespace"],
        "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
    );
    assert_eq!(check_after.code, check_before.code);
    assert_eq!(check_after.stdout, check_before.stdout);
    assert_eq!(check_after.stderr, check_before.stderr);
    assert_eq!(
        fs::read_to_string(&file_path).expect("readable"),
        "#   Heading\n"
    );

    // Write mode with positional `<bundle>` formats in place and prints `formatted: note.md`.
    let write_out = run_okfq([OsStr::new("format"), bundle_dir.as_os_str()], None);
    assert_formatted_files(
        &write_out,
        &["formatted: note.md"],
        "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fs::read_to_string(&file_path).expect("readable"),
        "# Heading\n"
    );
    assert_no_findings(
        &run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--check"),
                bundle_dir.as_os_str(),
            ],
            None,
        ),
        "okfq format: 1 already formatted, 0 need formatting, 0 invalid\n",
    );

    // Passing both `--bundle` and positional `<bundle>` exits 2 with a two-line diagnostic.
    let conflict = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_operational_error(
        &conflict,
        &[
            "cannot specify both --bundle",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_eq!(conflict.stderr.lines().count(), 2);
}

#[test]
fn quiet_suppresses_stderr_summary_in_write_and_check_modes_while_preserving_findings_and_errors() {
    let temp = TempDir::new("format-quiet");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty\n");
    write_file(&bundle_dir.join("bad.md"), "---\ntype: [unclosed\n---\n");

    let check_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(check_quiet.code, Some(1));
    assert!(check_quiet.stderr.is_empty());
    assert!(
        check_quiet
            .stdout
            .contains("dirty.md:1: trailing whitespace")
    );
    assert!(
        check_quiet
            .stdout
            .contains("invalid: bad.md:3: invalid YAML 1.2 frontmatter:")
    );

    let before_invalid_write = fingerprint_tree(&bundle_dir);
    let write_quiet = run_okfq(
        [
            OsStr::new("format"),
            bundle_dir.as_os_str(),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(write_quiet.code, Some(1));
    assert!(write_quiet.stderr.is_empty());
    assert!(
        write_quiet
            .stdout
            .contains("invalid: bad.md:3: invalid YAML 1.2 frontmatter:")
    );
    assert!(!write_quiet.stdout.contains("dirty.md"));
    assert_eq!(fingerprint_tree(&bundle_dir), before_invalid_write);

    // Removing the invalid file lets `write --quiet` format `dirty.md`, emitting `formatted:` on
    // stdout while keeping stderr empty; subsequent clean runs emit empty stdout and empty stderr.
    fs::remove_file(bundle_dir.join("bad.md")).expect("bad file removable");
    let valid_write_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(valid_write_quiet.code, Some(0));
    assert_eq!(valid_write_quiet.stdout, "formatted: dirty.md\n");
    assert!(valid_write_quiet.stderr.is_empty());

    let clean_check_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--quiet"),
            OsStr::new("--check"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_check_quiet.code, Some(0));
    assert!(clean_check_quiet.stdout.is_empty());
    assert!(clean_check_quiet.stderr.is_empty());

    let clean_write_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_write_quiet.code, Some(0));
    assert!(clean_write_quiet.stdout.is_empty());
    assert!(clean_write_quiet.stderr.is_empty());

    // Operational and usage errors are never suppressed by `--quiet`.
    let missing = temp.child("no-such");
    let missing_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--quiet"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_operational_error(&missing_quiet, &["error:", "--bundle path"]);
    assert!(!missing_quiet.stderr.contains("okfq format:"));

    for (args, needle) in [
        (vec!["format", "--quiet", "--quiet"], "duplicate --quiet"),
        (vec!["format", "--quiet=true"], "--quiet=true"),
        (vec!["format", "-q"], "-q"),
        (vec!["format", "--strict"], "--strict"),
    ] {
        let out = run_okfq(args, None);
        assert_operational_error(
            &out,
            &[
                needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }
}

#[test]
fn format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors() {
    let temp = TempDir::new("format-json-fixture");
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("clean.md"),
        "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n",
    );
    write_file(
        &bundle_dir.join("dirty.md"),
        "---\ntype: Concept\ntitle: Dirty\n---\n\nTrailing spaces   \n",
    );
    write_file(&bundle_dir.join("invalid.md"), "---\ntype: Concept\n");
    let canonical = fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");

    // 1. Check mode: changed/unchanged/invalid path arrays + findings match text lines.
    let check_text = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    let check_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--format"),
            OsStr::new("json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(check_text.code, Some(1));
    assert_eq!(check_json.code, Some(1));
    assert_eq!(
        check_json.stderr,
        "okfq format: 1 already formatted, 1 need formatting, 1 invalid\n"
    );
    assert!(check_json.stdout.ends_with('\n') && !check_json.stdout.contains('\r'));
    assert_eq!(check_json.stdout.lines().count(), 1);
    let check_val: serde_json::Value =
        serde_json::from_str(&check_json.stdout).expect("valid format check JSON");
    assert_eq!(check_val.as_object().expect("object").len(), 8);
    assert_eq!(check_val["schema"], 1);
    assert_eq!(check_val["command"], "format");
    assert_eq!(check_val["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(check_val["status"], "findings");
    assert_eq!(check_val["changed"], serde_json::json!(["dirty.md"]));
    assert_eq!(check_val["unchanged"], serde_json::json!(["clean.md"]));
    assert_eq!(check_val["invalid"], serde_json::json!(["invalid.md"]));
    let check_findings = check_val["findings"].as_array().expect("findings array");
    assert_eq!(check_findings.len(), check_text.stdout.lines().count());
    assert_eq!(check_findings.len(), 2);
    assert_eq!(check_findings[0]["path"], "dirty.md");
    assert_eq!(check_findings[0]["kind"], "unformatted");
    assert_eq!(check_findings[0]["message"], "trailing whitespace");
    assert!(check_findings[0]["line"].as_u64().expect("line") >= 1);
    assert!(check_findings[0]["column"].as_u64().expect("column") >= 1);
    assert!(check_findings[0].get("detail").is_none());
    assert_eq!(check_findings[1]["path"], "invalid.md");
    assert_eq!(check_findings[1]["kind"], "invalid");
    assert_eq!(check_findings[1]["line"], 1);
    assert_eq!(check_findings[1]["column"], 1);
    assert!(check_findings[1]["detail"].is_string());

    // 2. Write mode with invalid file (all-or-nothing): modifies ZERO files, reports invalid.md
    //    finding, `changed: []`, `unchanged: ["clean.md", "dirty.md"]`, exit 1.
    let before_invalid_write = fingerprint_tree(&bundle_dir);
    let write_text_invalid = run_format_write_bundle(&bundle_dir);
    assert_eq!(write_text_invalid.code, Some(1));
    assert_eq!(write_text_invalid.stdout.lines().count(), 1);
    assert!(
        write_text_invalid
            .stdout
            .starts_with("invalid: invalid.md:1:")
    );
    assert_eq!(fingerprint_tree(&bundle_dir), before_invalid_write);

    let write_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--format=json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(write_json.code, Some(1));
    assert_eq!(
        write_json.stderr,
        "okfq format: 0 formatted, 2 unchanged, 1 invalid\n"
    );
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before_invalid_write,
        "write --format json must not modify any file when an invalid file is present"
    );
    let write_val: serde_json::Value =
        serde_json::from_str(&write_json.stdout).expect("valid format write JSON");
    assert_eq!(write_val["status"], "findings");
    assert_eq!(write_val["changed"], serde_json::json!([]));
    assert_eq!(
        write_val["unchanged"],
        serde_json::json!(["clean.md", "dirty.md"])
    );
    assert_eq!(write_val["invalid"], serde_json::json!(["invalid.md"]));
    assert_eq!(
        write_val["findings"].as_array().expect("findings").len(),
        write_text_invalid.stdout.lines().count()
    );
    assert_eq!(write_val["findings"][0]["path"], "invalid.md");
    assert_eq!(write_val["findings"][0]["kind"], "invalid");

    // 3. Remove invalid file -> valid write mode (`--format=json`) writes `dirty.md`, exits 0,
    //    sets `changed: ["dirty.md"]`, `unchanged: ["clean.md"]`, `invalid: []`, `findings: []`.
    fs::remove_file(bundle_dir.join("invalid.md")).expect("invalid file removable");
    let valid_write_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--format=json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(valid_write_json.code, Some(0));
    assert_eq!(
        valid_write_json.stderr,
        "okfq format: 1 formatted, 1 unchanged, 0 invalid\n"
    );
    let valid_write_val: serde_json::Value =
        serde_json::from_str(&valid_write_json.stdout).expect("valid format write JSON");
    assert_eq!(valid_write_val["status"], "ok");
    assert_eq!(valid_write_val["changed"], serde_json::json!(["dirty.md"]));
    assert_eq!(
        valid_write_val["unchanged"],
        serde_json::json!(["clean.md"])
    );
    assert_eq!(valid_write_val["invalid"], serde_json::json!([]));
    assert_eq!(valid_write_val["findings"], serde_json::json!([]));

    // Clean check after formatting -> exit 0 with status "ok" and --quiet empty stderr.
    let clean_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_json.code, Some(0));
    assert!(clean_json.stderr.is_empty());
    let clean_val: serde_json::Value =
        serde_json::from_str(&clean_json.stdout).expect("valid clean format JSON");
    assert_eq!(clean_val["status"], "ok");
    assert_eq!(clean_val["changed"], serde_json::json!([]));
    assert_eq!(
        clean_val["unchanged"],
        serde_json::json!(["clean.md", "dirty.md"])
    );
    assert_eq!(clean_val["invalid"], serde_json::json!([]));
    assert_eq!(clean_val["findings"], serde_json::json!([]));

    // 4. Structured JSON errors on missing path and usage error.
    let missing = temp.child("missing");
    let missing_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--format"),
            OsStr::new("json"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    let err_val: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid JSON error");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "format");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "bundle_not_found");
    assert_eq!(err_val["error"]["path"], missing.to_string_lossy().as_ref());

    let usage_json = run_okfq(["format", "--format", "json", "--check", "--check"], None);
    assert_eq!(usage_json.code, Some(2));
    assert!(usage_json.stdout.is_empty());
    let usage_val: serde_json::Value =
        serde_json::from_str(&usage_json.stderr).expect("valid JSON usage error");
    assert_eq!(usage_val["command"], "format");
    assert_eq!(usage_val["status"], "error");
    assert_eq!(usage_val["error"]["kind"], "usage");

    let bad_fmt = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("yaml"),
        ],
        None,
    );
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

#[cfg(unix)]
#[test]
fn write_failure_after_first_file_exits_2_naming_already_written_files_in_text_and_json_modes() {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Text mode: first file succeeds, second read-only file fails -> exit 2, empty stdout,
    //    stderr names bundle path, failing file, and `(already written: a_first.md)`, third file
    //    remains untouched; never suppressed by `--quiet`.
    {
        let temp = TempDir::new("format-partial-write-text");
        let bundle_dir = temp.child("bundle");
        let first_md = bundle_dir.join("a_first.md");
        let second_md = bundle_dir.join("b_readonly.md");
        let third_md = bundle_dir.join("c_later.md");

        write_file(&first_md, "#   First\n");
        write_file(&second_md, "#   Second\n");
        write_file(&third_md, "#   Third\n");
        let _guard = ReadOnlyGuard::new(second_md.clone(), 0o600);
        let bundle_str = bundle_dir.display().to_string();
        let before = fingerprint_tree(&bundle_dir);

        let out = run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--quiet"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
        );
        assert_operational_error(
            &out,
            &[
                "error:",
                &bundle_str,
                "b_readonly.md",
                "(already written: a_first.md)",
            ],
        );
        assert!(!out.stderr.contains("okfq format:"));
        assert_eq!(
            fs::read_to_string(&first_md).expect("first readable"),
            "# First\n"
        );
        let after = fingerprint_tree(&bundle_dir);
        assert_eq!(
            after.get(&PathBuf::from("b_readonly.md")),
            before.get(&PathBuf::from("b_readonly.md"))
        );
        assert_eq!(
            after.get(&PathBuf::from("c_later.md")),
            before.get(&PathBuf::from("c_later.md"))
        );
    }

    // 2. JSON mode: emits single-line structured JSON error object naming failing path and
    //    `already_written: ["a_first.md"]` on stderr with empty stdout and exit 2.
    {
        let temp = TempDir::new("format-partial-write-json");
        let bundle_dir = temp.child("bundle");
        let first_md = bundle_dir.join("a_first.md");
        let second_md = bundle_dir.join("b_readonly.md");
        let third_md = bundle_dir.join("c_later.md");

        write_file(&first_md, "#   First\n");
        write_file(&second_md, "#   Second\n");
        write_file(&third_md, "#   Third\n");
        let _guard = ReadOnlyGuard::new(second_md.clone(), 0o600);
        let before = fingerprint_tree(&bundle_dir);

        let out = run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--format"),
                OsStr::new("json"),
                OsStr::new("--quiet"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
        );
        assert_eq!(out.code, Some(2));
        assert!(out.stdout.is_empty());
        assert!(out.stderr.ends_with('\n') && !out.stderr.contains('\r'));
        assert_eq!(out.stderr.lines().count(), 1);
        let err_val: serde_json::Value =
            serde_json::from_str(&out.stderr).expect("valid JSON error object");
        assert_eq!(err_val["schema"], 1);
        assert_eq!(err_val["command"], "format");
        assert_eq!(err_val["status"], "error");
        assert_eq!(err_val["error"]["kind"], "file_unwritable");
        assert_eq!(
            err_val["error"]["path"],
            second_md.to_string_lossy().as_ref()
        );
        assert_eq!(
            err_val["error"]["already_written"],
            serde_json::json!(["a_first.md"])
        );
        assert!(
            err_val["error"]["message"]
                .as_str()
                .expect("message string")
                .contains("(already written: a_first.md)")
        );
        assert_eq!(
            fs::read_to_string(&first_md).expect("first readable"),
            "# First\n"
        );
        let after = fingerprint_tree(&bundle_dir);
        assert_eq!(
            after.get(&PathBuf::from("b_readonly.md")),
            before.get(&PathBuf::from("b_readonly.md"))
        );
        assert_eq!(
            after.get(&PathBuf::from("c_later.md")),
            before.get(&PathBuf::from("c_later.md"))
        );
    }

    // 3. Invalid file prevents entering the write phase at all: even when a valid file is
    //    read-only and needs formatting, write mode exits 1 (not 2) and modifies zero files.
    {
        let temp = TempDir::new("format-readonly-plus-invalid");
        let bundle_dir = temp.child("bundle");
        let ro_dirty = bundle_dir.join("a_readonly.md");
        let invalid_md = bundle_dir.join("z_invalid.md");

        write_file(&ro_dirty, "#   Readonly\n");
        write_file(&invalid_md, "---\ntype: [unclosed\n---\n");
        let _guard = ReadOnlyGuard::new(ro_dirty, 0o600);
        let before = fingerprint_tree(&bundle_dir);

        let out = run_format_write_bundle(&bundle_dir);
        assert_finding_prefixes(
            &out,
            &["invalid: z_invalid.md:3: invalid YAML 1.2 frontmatter:"],
            "okfq format: 0 formatted, 1 unchanged, 1 invalid\n",
        );
        assert_eq!(fingerprint_tree(&bundle_dir), before);
    }
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("format-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    // `--check` and `write` mode both keep their summary and gain the note.
    let check = run_format_check_bundle(&fixture.guides);
    assert_eq!(check.code, Some(0));
    assert!(check.stdout.is_empty());
    assert_eq!(
        check.stderr,
        format!("{note}okfq format: 1 already formatted, 0 need formatting, 0 invalid\n")
    );
    let write = run_format_write_bundle(&fixture.guides);
    assert_eq!(write.code, Some(0));
    assert_eq!(
        write.stderr,
        format!("{note}okfq format: 0 formatted, 1 unchanged, 0 invalid\n")
    );

    let quiet = run_okfq(
        [
            "format",
            "--bundle",
            fixture.guides_str(),
            "--check",
            "--quiet",
        ],
        None,
    );
    assert_eq!(quiet.code, Some(0));
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    let root = run_format_check_bundle(&fixture.bundle_root);
    assert_eq!(
        root.stderr,
        "okfq format: 2 already formatted, 0 need formatting, 0 invalid\n"
    );
}

// -----------------------------------------------------------------------------
// Coverage gaps closed for docs/quality-assurance/format.md `## Uncovered`
// (#287): explicit `--bundle <path>` runs of the `--quiet`, `--format json`, `invalid --format`
// and `invalid usage` levels, `bundle content` observed for the irreversible `write` rows, the
// explicit `--format text` spellings, and the `JSON error object` of every exit-`2` level.
// -----------------------------------------------------------------------------

const HELP_HINT: &str =
    "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.";
const COMBINED_RAW: &str = "---\r\ntype:   Concept\r\nokf_version: '0.3'\r\n---\r\n# Title\r\n\r\n| \u{9805}\u{76ee} | Value |\r\n| --- | --- |\r\n| \u{65e5}\u{672c}\u{8a9e} | 42 |\r\n";
const COMBINED_EXPECTED: &str = "---\ntype: Concept\nokf_version: \"0.3\"\n---\n\n# Title\n\n| \u{9805}\u{76ee}   | Value |\n| ------ | ----- |\n| \u{65e5}\u{672c}\u{8a9e} | 42    |\n";
const TABLE_RAW: &str = "| a | b |\n|-|-|\n| 1 | 22 |\n";
const TABLE_FINDING: &str = "table.md:1: table alignment";
const CLEAN_DOC: &str = "---\ntype: Concept\ntitle: Clean\n---\n\n# Clean\n";

/// Runs `okfq format --bundle <bundle> <flags...>`.
fn run_format_with(bundle: &Path, flags: &[&str]) -> CliOutput {
    let mut args: Vec<&OsStr> = vec![
        OsStr::new("format"),
        OsStr::new("--bundle"),
        bundle.as_os_str(),
    ];
    args.extend(flags.iter().map(OsStr::new));
    run_okfq(args, None)
}

/// Asserts the `JSON error object` of an exit-`2` run (empty `standard output`, one LF-terminated
/// compact line on `standard error`) and returns its `"error"` member.
fn json_error_object(output: &CliOutput) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "expected empty stdout, got {:?}",
        output.stdout
    );
    assert!(output.stderr.ends_with('\n') && !output.stderr.contains('\r'));
    assert_eq!(output.stderr.lines().count(), 1, "{:?}", output.stderr);
    let value: serde_json::Value =
        serde_json::from_str(&output.stderr).expect("stderr must be one JSON error object");
    assert_eq!(value.as_object().expect("object").len(), 4);
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "format");
    assert_eq!(value["status"], "error");
    let error = value["error"].clone();
    assert!(error["kind"].is_string(), "{error}");
    assert!(error["message"].is_string(), "{error}");
    error
}

/// Asserts the invariants of a `JSON report` and returns it.
fn json_report(output: &CliOutput, bundle: &Path, expected_code: i32) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(expected_code),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(output.stdout.ends_with('\n') && !output.stdout.contains('\r'));
    assert_eq!(output.stdout.lines().count(), 1);
    let report: serde_json::Value =
        serde_json::from_str(&output.stdout).expect("stdout must be one JSON report");
    assert_eq!(report.as_object().expect("object").len(), 8);
    assert_eq!(report["schema"], 1);
    assert_eq!(report["command"], "format");
    assert_eq!(
        report["bundle"],
        fs::canonicalize(bundle)
            .expect("bundle canonicalizes")
            .to_string_lossy()
            .as_ref()
    );
    report
}

/// Nearest existing run: `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors`
/// (`--check <bundle> --format yaml`).
#[test]
fn invalid_format_value_with_bundle_path_exits_2_in_write_and_check_modes() {
    let temp = TempDir::new("format-invalid-format-value");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty\n");
    let before = fingerprint_tree(&bundle_dir);

    for value in ["yaml", "JSON", "Text", ""] {
        let expected_stderr = format!(
            "error: invalid --format value '{value}': expected 'text' or 'json'\n{HELP_HINT}\n"
        );
        let bundle = bundle_dir.as_os_str();
        let separate = [
            OsStr::new("format"),
            OsStr::new("--bundle"),
            bundle,
            OsStr::new("--format"),
            OsStr::new(value),
        ];
        let write_separate = run_okfq(separate, None);
        assert_operational_error(&write_separate, &[]);
        assert_eq!(write_separate.stderr, expected_stderr);

        let joined = format!("--format={value}");
        let check_joined = run_okfq(
            [
                OsStr::new("format"),
                OsStr::new("--check"),
                OsStr::new("--bundle"),
                bundle,
                OsStr::new(&joined),
            ],
            None,
        );
        assert_operational_error(&check_joined, &[]);
        assert_eq!(check_joined.stderr, expected_stderr);
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Nearest existing run: `invalid_cli_usage_exits_2_without_panicking` (the `invalid usage` cases
/// without an existing `--bundle` directory) and the `--format json --check --check` run of
/// `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors`.
#[test]
fn invalid_usage_with_existing_bundle_directory_exits_2_as_text_diagnostic_and_json_error_object() {
    let temp = TempDir::new("format-invalid-usage-existing");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty\n");
    let before = fingerprint_tree(&bundle_dir);

    let cases: &[(&[&str], &str)] = &[
        (&["--check", "--check"], "duplicate --check option"),
        (&["--quiet", "--quiet"], "duplicate --quiet option"),
        (&["--write"], "unexpected argument '--write'"),
        (&["--quiet=true"], "unexpected argument '--quiet=true'"),
    ];
    for (flags, message) in cases {
        let text = run_format_with(&bundle_dir, flags);
        assert_operational_error(&text, &[]);
        assert_eq!(text.stderr, format!("error: {message}\n{HELP_HINT}\n"));

        let mut json_flags = flags.to_vec();
        json_flags.extend(["--format", "json"]);
        let json = run_format_with(&bundle_dir, &json_flags);
        let error = json_error_object(&json);
        assert_eq!(error["kind"], "usage", "{flags:?}");
        assert_eq!(error["message"], *message, "{flags:?}");
        assert!(error.get("path").is_none());
    }

    let missing_value = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--format=json"),
            OsStr::new("--bundle"),
        ],
        None,
    );
    let error = json_error_object(&missing_value);
    assert_eq!(error["kind"], "usage");
    assert_eq!(error["message"], "missing value for --bundle path");

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Nearest existing run: second block of
/// `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2_in_write_and_check_modes` (rows 25 and
/// 40, `text`) and the `bundle_not_found` object of
/// `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors`.
#[cfg(unix)]
#[test]
fn unreadable_file_exits_2_without_changing_bundle_content_in_write_and_check_modes_text_and_json()
{
    if !permission_bits_are_enforced() {
        return;
    }

    let temp = TempDir::new("format-unreadable-fingerprint");
    let bundle_dir = temp.child("bundle");
    let locked_md = bundle_dir.join("concepts/locked.md");
    write_file(&bundle_dir.join("clean.md"), CLEAN_DOC);
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty\n");
    write_file(&locked_md, "---\ntype: Concept\n---\n\n# Locked\n");
    let bundle_str = bundle_dir.display().to_string();
    let before = fingerprint_tree(&bundle_dir);

    {
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);

        assert_operational_error(
            &run_format_with(&bundle_dir, &[]),
            &[&bundle_str, "concepts/locked.md"],
        );
        assert_operational_error(
            &run_format_with(&bundle_dir, &["--check"]),
            &[&bundle_str, "concepts/locked.md"],
        );
        for flags in [&["--format", "json"][..], &["--check", "--format=json"][..]] {
            let error = json_error_object(&run_format_with(&bundle_dir, flags));
            assert_eq!(error["kind"], "file_unreadable", "{flags:?}");
            assert_eq!(error["path"], locked_md.to_string_lossy().as_ref());
            assert!(error.get("already_written").is_none());
        }
    }

    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "an unreadable file must leave bundle content unchanged in both modes"
    );
}

/// Nearest existing run: first block of
/// `write_failure_after_first_file_exits_2_naming_already_written_files_in_text_and_json_modes`
/// (`--quiet`), and the second block of
/// `unwritable_file_needing_formatting_exits_2_in_write_mode_and_1_in_check_mode`.
#[cfg(unix)]
#[test]
fn write_failure_without_quiet_exits_2_naming_already_written_files_in_text_and_json_modes() {
    if !permission_bits_are_enforced() {
        return;
    }

    for (label, json) in [("text", false), ("json", true)] {
        let temp = TempDir::new(&format!("format-partial-write-noquiet-{label}"));
        let bundle_dir = temp.child("bundle");
        let first_md = bundle_dir.join("a_first.md");
        let second_md = bundle_dir.join("b_readonly.md");
        write_file(&first_md, "#   First\n");
        write_file(&second_md, "#   Second\n");
        write_file(&bundle_dir.join("c_later.md"), "#   Third\n");
        let _guard = ReadOnlyGuard::new(second_md.clone(), 0o600);
        let before = fingerprint_tree(&bundle_dir);
        let bundle_str = bundle_dir.display().to_string();

        let out = if json {
            run_format_with(&bundle_dir, &["--format", "json"])
        } else {
            run_format_with(&bundle_dir, &[])
        };
        if json {
            let error = json_error_object(&out);
            assert_eq!(error["kind"], "file_unwritable");
            assert_eq!(error["path"], second_md.to_string_lossy().as_ref());
            assert_eq!(error["already_written"], serde_json::json!(["a_first.md"]));
            assert!(
                error["message"]
                    .as_str()
                    .expect("message string")
                    .contains("(already written: a_first.md)")
            );
        } else {
            assert_operational_error(
                &out,
                &[
                    "error:",
                    &bundle_str,
                    "b_readonly.md",
                    "(already written: a_first.md)",
                ],
            );
            assert!(!out.stderr.contains("okfq format:"));
        }
        assert_eq!(
            fs::read(&first_md).expect("first readable"),
            b"# First\n",
            "{label}: the first file is overwritten before the failure"
        );
        let after = fingerprint_tree(&bundle_dir);
        for untouched in ["b_readonly.md", "c_later.md"] {
            assert_eq!(
                after.get(&PathBuf::from(untouched)),
                before.get(&PathBuf::from(untouched)),
                "{label}: {untouched} must keep its fingerprint"
            );
        }
        assert_ne!(
            after.get(&PathBuf::from("a_first.md")),
            before.get(&PathBuf::from("a_first.md"))
        );
    }

    // A first-file failure carries no `already_written` member.
    let temp = TempDir::new("format-first-file-unwritable-json");
    let bundle_dir = temp.child("bundle");
    let readonly_md = bundle_dir.join("a_readonly.md");
    write_file(&readonly_md, "#   Readonly\n");
    let _guard = ReadOnlyGuard::new(readonly_md.clone(), 0o600);
    let before = fingerprint_tree(&bundle_dir);
    let error = json_error_object(&run_format_with(&bundle_dir, &["--format=json"]));
    assert_eq!(error["kind"], "file_unwritable");
    assert_eq!(error["path"], readonly_md.to_string_lossy().as_ref());
    assert!(error.get("already_written").is_none());
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Nearest existing run: first block of
/// `needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency`
/// (`check` without a fingerprint).
#[test]
fn needs_frontmatter_and_gfm_table_check_leaves_bundle_content_unchanged_under_bundle_path() {
    let temp = TempDir::new("format-combined-check-fingerprint");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("doc.md"), COMBINED_RAW);

    let out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &out,
        &["doc.md:1: line ending"],
        "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
    );
    assert_eq!(
        fs::read(bundle_dir.join("doc.md")).expect("doc readable"),
        COMBINED_RAW.as_bytes()
    );
}

/// Nearest existing run: first block of
/// `unwritable_file_needing_formatting_exits_2_in_write_mode_and_1_in_check_mode` (one unformatted
/// read-only file; `check` reads only, so no permission gate applies).
#[cfg(unix)]
#[test]
fn check_mode_lists_every_unformatted_file_around_a_read_only_one_without_writing() {
    let temp = TempDir::new("format-check-around-readonly");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("a_first.md"), "#   First\n");
    let second_md = bundle_dir.join("b_readonly.md");
    write_file(&second_md, "#   Second\n");
    write_file(&bundle_dir.join("c_later.md"), "#   Third\n");
    let _guard = ReadOnlyGuard::new(second_md, 0o600);

    let out = assert_check_explicit_matches_omitted(&bundle_dir);
    assert_exact_findings(
        &out,
        &[
            "a_first.md:1: trailing whitespace",
            "b_readonly.md:1: trailing whitespace",
            "c_later.md:1: trailing whitespace",
        ],
        "okfq format: 0 already formatted, 3 need formatting, 0 invalid\n",
    );
}

/// Nearest existing run: `quiet_suppresses_stderr_summary_in_write_and_check_modes_while_preserving_findings_and_errors`
/// (positional `<bundle>`, invalid YAML beside an unformatted file) and
/// `invalid_yaml_frontmatter_exits_1_without_modifying_files_in_both_modes` (no `--quiet`).
#[test]
fn write_quiet_with_bundle_path_suppresses_summary_and_keeps_bundle_content_rules() {
    // `already formatted`: nothing written, empty `standard output` and `standard error`.
    let temp = TempDir::new("format-write-quiet-clean");
    let clean_dir = temp.child("bundle");
    write_file(&clean_dir.join("clean.md"), CLEAN_DOC);
    let clean_before = fingerprint_tree(&clean_dir);
    let clean = run_format_with(&clean_dir, &["--quiet"]);
    assert_no_findings(&clean, "");
    assert_eq!(fingerprint_tree(&clean_dir), clean_before);

    // `needs frontmatter and GFM table formatting`: `formatted:` line, empty `standard error`.
    let combined_dir = temp.child("combined");
    write_file(&combined_dir.join("doc.md"), COMBINED_RAW);
    let combined = run_format_with(&combined_dir, &["--quiet"]);
    assert_formatted_files(&combined, &["formatted: doc.md"], "");
    assert_eq!(
        fs::read(combined_dir.join("doc.md")).expect("doc readable"),
        COMBINED_EXPECTED.as_bytes()
    );
    let combined_after = fingerprint_tree(&combined_dir);
    assert_no_findings(&run_format_with(&combined_dir, &["--quiet"]), "");
    assert_eq!(fingerprint_tree(&combined_dir), combined_after);

    // `invalid YAML frontmatter`: `invalid:` line, zero files written, empty `standard error`.
    let invalid_dir = temp.child("invalid");
    write_file(&invalid_dir.join("bad.md"), "---\ntype: [unclosed\n---\n");
    write_file(&invalid_dir.join("clean.md"), CLEAN_DOC);
    let invalid_before = fingerprint_tree(&invalid_dir);
    let invalid = run_format_with(&invalid_dir, &["--quiet"]);
    assert_finding_prefixes(
        &invalid,
        &["invalid: bad.md:3: invalid YAML 1.2 frontmatter:"],
        "",
    );
    assert_eq!(fingerprint_tree(&invalid_dir), invalid_before);
}

/// Nearest existing run: `quiet_suppresses_stderr_summary_in_write_and_check_modes_while_preserving_findings_and_errors`
/// (positional `<bundle>`).
#[test]
fn check_quiet_with_bundle_path_suppresses_summary_for_formatted_and_misaligned_table_bundles() {
    let temp = TempDir::new("format-check-quiet");
    let clean_dir = temp.child("clean");
    write_file(&clean_dir.join("clean.md"), CLEAN_DOC);
    let clean_before = fingerprint_tree(&clean_dir);
    assert_no_findings(&run_format_with(&clean_dir, &["--check", "--quiet"]), "");
    assert_no_findings(&run_format_with(&clean_dir, &["--quiet", "--check"]), "");
    assert_eq!(fingerprint_tree(&clean_dir), clean_before);

    let table_dir = temp.child("table");
    write_file(&table_dir.join("table.md"), TABLE_RAW);
    let table_before = fingerprint_tree(&table_dir);
    for flags in [["--check", "--quiet"], ["--quiet", "--check"]] {
        assert_exact_findings(&run_format_with(&table_dir, &flags), &[TABLE_FINDING], "");
    }
    assert_eq!(fingerprint_tree(&table_dir), table_before);
}

/// Nearest existing run: `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors`
/// (positional `<bundle>`).
#[test]
fn json_report_with_bundle_path_for_write_and_check_modes() {
    let temp = TempDir::new("format-json-bundle-path");

    // `already formatted`, `write` + `json`.
    let clean_dir = temp.child("clean");
    write_file(&clean_dir.join("clean.md"), CLEAN_DOC);
    let clean_before = fingerprint_tree(&clean_dir);
    let clean = run_format_with(&clean_dir, &["--format", "json"]);
    let report = json_report(&clean, &clean_dir, 0);
    assert_eq!(
        clean.stderr,
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n"
    );
    assert_eq!(report["status"], "ok");
    assert_eq!(report["changed"], serde_json::json!([]));
    assert_eq!(report["unchanged"], serde_json::json!(["clean.md"]));
    assert_eq!(report["invalid"], serde_json::json!([]));
    assert_eq!(report["findings"], serde_json::json!([]));
    assert_eq!(fingerprint_tree(&clean_dir), clean_before);

    // `needs frontmatter and GFM table formatting`, `write` + `json`.
    let combined_dir = temp.child("combined");
    write_file(&combined_dir.join("doc.md"), COMBINED_RAW);
    let combined = run_format_with(&combined_dir, &["--format=json"]);
    let report = json_report(&combined, &combined_dir, 0);
    assert_eq!(
        combined.stderr,
        "okfq format: 1 formatted, 0 unchanged, 0 invalid\n"
    );
    assert_eq!(report["status"], "ok");
    assert_eq!(report["changed"], serde_json::json!(["doc.md"]));
    assert_eq!(report["unchanged"], serde_json::json!([]));
    assert_eq!(report["invalid"], serde_json::json!([]));
    assert_eq!(report["findings"], serde_json::json!([]));
    assert_eq!(
        fs::read(combined_dir.join("doc.md")).expect("doc readable"),
        COMBINED_EXPECTED.as_bytes()
    );

    // `needs formatting and invalid YAML frontmatter`.
    let mixed_dir = temp.child("mixed");
    write_file(&mixed_dir.join("clean.md"), CLEAN_DOC);
    write_file(&mixed_dir.join("dirty.md"), "#   Dirty\n");
    write_file(&mixed_dir.join("invalid.md"), "---\ntype: Concept\n");
    let mixed_before = fingerprint_tree(&mixed_dir);

    let write_text = run_format_with(&mixed_dir, &[]);
    let write_json = run_format_with(&mixed_dir, &["--format", "json"]);
    let report = json_report(&write_json, &mixed_dir, 1);
    assert_eq!(
        write_json.stderr,
        "okfq format: 0 formatted, 2 unchanged, 1 invalid\n"
    );
    assert_eq!(report["status"], "findings");
    assert_eq!(report["changed"], serde_json::json!([]));
    assert_eq!(
        report["unchanged"],
        serde_json::json!(["clean.md", "dirty.md"])
    );
    assert_eq!(report["invalid"], serde_json::json!(["invalid.md"]));
    assert_eq!(
        report["findings"].as_array().expect("findings").len(),
        write_text.stdout.lines().count()
    );
    let invalid_finding = &report["findings"][0];
    assert_eq!(invalid_finding["path"], "invalid.md");
    assert_eq!(invalid_finding["kind"], "invalid");
    assert_eq!(invalid_finding["line"], 1);
    assert_eq!(invalid_finding["column"], 1);
    assert!(invalid_finding["message"].is_string());
    assert!(invalid_finding["detail"].is_string());
    assert_eq!(fingerprint_tree(&mixed_dir), mixed_before);

    let check_text = run_format_with(&mixed_dir, &["--check"]);
    let check_json = run_format_with(&mixed_dir, &["--check", "--format", "json"]);
    let report = json_report(&check_json, &mixed_dir, 1);
    assert_eq!(
        check_json.stderr,
        "okfq format: 1 already formatted, 1 need formatting, 1 invalid\n"
    );
    assert_eq!(report["status"], "findings");
    assert_eq!(report["changed"], serde_json::json!(["dirty.md"]));
    assert_eq!(report["unchanged"], serde_json::json!(["clean.md"]));
    assert_eq!(report["invalid"], serde_json::json!(["invalid.md"]));
    let findings = report["findings"].as_array().expect("findings");
    assert_eq!(findings.len(), check_text.stdout.lines().count());
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0]["path"], "dirty.md");
    assert_eq!(findings[0]["kind"], "unformatted");
    assert_eq!(findings[0]["line"], 1);
    assert_eq!(findings[0]["column"], 3);
    assert_eq!(findings[0]["message"], "trailing whitespace");
    assert!(findings[0].get("detail").is_none());
    assert_eq!(findings[1]["path"], "invalid.md");
    assert_eq!(findings[1]["kind"], "invalid");
    assert_eq!(findings[1]["line"], 1);
    assert_eq!(findings[1]["column"], 1);
    assert!(findings[1]["message"].is_string());
    assert!(findings[1]["detail"].is_string());

    let check_quiet = run_format_with(&mixed_dir, &["--check", "--quiet", "--format=json"]);
    assert!(check_quiet.stderr.is_empty(), "{:?}", check_quiet.stderr);
    assert_eq!(check_quiet.code, check_json.code);
    assert_eq!(check_quiet.stdout, check_json.stdout);
    assert_eq!(fingerprint_tree(&mixed_dir), mixed_before);
}

/// Nearest existing run: `positional_bundle_works_in_write_and_check_modes_and_rejects_conflict`
/// (positional `write` on a bundle needing Markdown body formatting).
#[test]
fn positional_write_of_frontmatter_and_gfm_table_bundle_writes_the_formatted_bytes() {
    let temp = TempDir::new("format-positional-combined-write");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("doc.md"), COMBINED_RAW);

    let out = run_okfq([OsStr::new("format"), bundle_dir.as_os_str()], None);
    assert_formatted_files(
        &out,
        &["formatted: doc.md"],
        "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
    );
    assert_eq!(
        fs::read(bundle_dir.join("doc.md")).expect("doc readable"),
        COMBINED_EXPECTED.as_bytes()
    );
    let after = fingerprint_tree(&bundle_dir);
    assert_no_findings(
        &run_okfq([OsStr::new("format"), bundle_dir.as_os_str()], None),
        "okfq format: 0 formatted, 1 unchanged, 0 invalid\n",
    );
    assert_eq!(fingerprint_tree(&bundle_dir), after);
}

/// Nearest existing run: `needs_gfm_table_alignment_handles_east_asian_width_markers_escapes_code_links_footnotes_and_short_rows`
/// (`--bundle <path>` and omitted `check`).
#[test]
fn positional_check_of_misaligned_table_bundle_exits_1_with_the_table_finding() {
    let temp = TempDir::new("format-positional-table-check");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("table.md"), TABLE_RAW);
    let before = fingerprint_tree(&bundle_dir);

    let explicit = run_format_check_bundle(&bundle_dir);
    let expected_stderr = "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n";
    assert_exact_findings(&explicit, &[TABLE_FINDING], expected_stderr);
    for args in [
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            bundle_dir.as_os_str(),
        ],
        [
            OsStr::new("format"),
            bundle_dir.as_os_str(),
            OsStr::new("--check"),
        ],
    ] {
        assert_exact_findings(&run_okfq(args, None), &[TABLE_FINDING], expected_stderr);
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);

    // The positional and omitted spellings of the `--quiet` and `json` levels match `--bundle`.
    let quiet = run_format_with(&bundle_dir, &["--check", "--quiet"]);
    let json = run_format_with(&bundle_dir, &["--check", "--format", "json"]);
    let positional_quiet = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    let omitted_quiet = run_okfq(["format", "--check", "--quiet"], Some(&bundle_dir));
    let positional_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            OsStr::new("--format=json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    let omitted_json = run_okfq(["format", "--check", "--format", "json"], Some(&bundle_dir));
    for other in [&positional_quiet, &omitted_quiet] {
        assert_eq!(other.code, quiet.code);
        assert_eq!(other.stdout, quiet.stdout);
        assert_eq!(other.stderr, quiet.stderr);
    }
    for other in [&positional_json, &omitted_json] {
        assert_eq!(other.code, json.code);
        assert_eq!(other.stdout, json.stdout);
        assert_eq!(other.stderr, json.stderr);
    }
    assert_eq!(
        json_report(&json, &bundle_dir, 1)["changed"],
        serde_json::json!(["table.md"])
    );
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Nearest existing run: the `--bundle <path>` and omitted runs of
/// `needs_frontmatter_and_gfm_table_formatting_supports_explicit_omitted_and_repeated_write_idempotency`,
/// `needs_gfm_table_alignment_handles_east_asian_width_markers_escapes_code_links_footnotes_and_short_rows`
/// and `invalid_yaml_frontmatter_exits_1_without_modifying_files_in_both_modes`, all of which pass
/// `--format` omitted.
#[test]
fn explicit_format_text_spellings_match_the_omitted_format_in_every_mode() {
    let temp = TempDir::new("format-explicit-text");
    let table_dir = temp.child("table");
    write_file(&table_dir.join("table.md"), TABLE_RAW);
    let invalid_dir = temp.child("invalid");
    write_file(&invalid_dir.join("bad.md"), "---\ntype: [unclosed\n---\n");
    let missing = temp.child("missing");
    let table_before = fingerprint_tree(&table_dir);
    let invalid_before = fingerprint_tree(&invalid_dir);

    for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
        // `check` findings and `--quiet`.
        let check = run_format_with(&table_dir, &[&["--check"][..], spelling].concat());
        assert_exact_findings(
            &check,
            &[TABLE_FINDING],
            "okfq format: 0 already formatted, 1 need formatting, 0 invalid\n",
        );
        let quiet = run_format_with(
            &table_dir,
            &[&["--check", "--quiet"][..], spelling].concat(),
        );
        assert_exact_findings(&quiet, &[TABLE_FINDING], "");
        assert_eq!(fingerprint_tree(&table_dir), table_before);

        // `write` with formatting errors writes zero files.
        let invalid = run_format_with(&invalid_dir, spelling);
        assert_finding_prefixes(
            &invalid,
            &["invalid: bad.md:3: invalid YAML 1.2 frontmatter:"],
            "okfq format: 0 formatted, 0 unchanged, 1 invalid\n",
        );
        assert_eq!(fingerprint_tree(&invalid_dir), invalid_before);

        // Exit `2` keeps the text diagnostic.
        let missing_str = missing.display().to_string();
        let error = run_format_with(&missing, spelling);
        assert_operational_error(&error, &["--bundle path", &missing_str]);
        assert!(error.stderr.starts_with("error:"), "{:?}", error.stderr);

        // `write` that formats a file.
        let write_dir = temp.child("write");
        write_file(&write_dir.join("table.md"), TABLE_RAW);
        let write = run_format_with(&write_dir, spelling);
        assert_formatted_files(
            &write,
            &["formatted: table.md"],
            "okfq format: 1 formatted, 0 unchanged, 0 invalid\n",
        );
        assert_eq!(
            fs::read_to_string(write_dir.join("table.md")).expect("table readable"),
            "| a   | b   |\n| --- | --- |\n| 1   | 22  |\n"
        );
        fs::remove_dir_all(&write_dir).expect("write fixture removable");
    }
}

/// Nearest existing run: the `bundle_not_found` and `usage` objects of
/// `format_json_fixture_round_trips_counts_for_check_and_write_modes_and_emits_structured_errors`.
#[test]
fn json_error_object_is_emitted_for_every_exit_2_level_of_format() {
    let temp = TempDir::new("format-json-errors");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty\n");
    let before = fingerprint_tree(&bundle_dir);
    let readme_str = readme.to_string_lossy().into_owned();
    let bundle_str = bundle_dir.to_string_lossy().into_owned();

    // `non-directory path` in both modes, `--bundle path` and positional spellings.
    for flags in [&["--format", "json"][..], &["--check", "--format=json"][..]] {
        let error = json_error_object(&run_format_with(&readme, flags));
        assert_eq!(error["kind"], "bundle_not_directory", "{flags:?}");
        assert_eq!(error["path"], readme_str.as_str());
        assert!(
            error["message"]
                .as_str()
                .expect("message string")
                .contains("--bundle path")
        );
    }
    let positional = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--format=json"),
            readme.as_os_str(),
        ],
        None,
    );
    assert_eq!(
        json_error_object(&positional)["kind"],
        "bundle_not_directory"
    );

    // `missing path` through `--bundle=<path>`.
    let missing = temp.child("missing");
    let mut eq_arg = OsString::from("--bundle=");
    eq_arg.push(&missing);
    let missing_json = run_okfq(
        [
            OsStr::new("format"),
            OsStr::new("--check"),
            eq_arg.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    let error = json_error_object(&missing_json);
    assert_eq!(error["kind"], "bundle_not_found");
    assert_eq!(error["path"], missing.to_string_lossy().as_ref());

    // `conflicting --bundle and positional <bundle>` in both modes.
    for extra in [
        &["--format", "json"][..],
        &["--check", "--format", "json"][..],
    ] {
        let mut flags = vec![bundle_str.as_str()];
        flags.extend_from_slice(extra);
        let error = json_error_object(&run_format_with(&bundle_dir, &flags));
        assert_eq!(error["kind"], "usage", "{extra:?}");
        assert!(
            error["message"]
                .as_str()
                .expect("message string")
                .starts_with("cannot specify both --bundle and positional <bundle>")
        );
    }

    // `invalid usage` without a bundle.
    for (args, message) in [
        (
            vec!["format", "--format=json", "--write"],
            "unexpected argument '--write'",
        ),
        (
            vec![
                "format", "--format", "json", "--bundle", "a", "--bundle", "b",
            ],
            "duplicate --bundle path option",
        ),
        (
            vec!["format", "--format", "json", "--format", "json"],
            "duplicate --format option",
        ),
    ] {
        let error = json_error_object(&run_okfq(args, None));
        assert_eq!(error["kind"], "usage");
        assert_eq!(error["message"], message);
    }

    // `omitted (unresolvable current working directory)` in both modes.
    #[cfg(unix)]
    for shell_cmd in [
        r#"cd "$1" && rmdir "$1" && exec "$2" format --format json"#,
        r#"cd "$1" && rmdir "$1" && exec "$2" format --check --format=json"#,
    ] {
        let doomed_dir = temp.child("doomed");
        create_dir(&doomed_dir);
        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(shell_cmd)
            .arg("sh")
            .arg(&doomed_dir)
            .arg(OKFQ_BIN)
            .output()
            .expect("shell helper must execute okfq");
        let output = CliOutput {
            code: raw_output.status.code(),
            stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
        };
        let error = json_error_object(&output);
        assert_eq!(error["kind"], "current_dir_unresolvable");
        assert!(
            error["message"]
                .as_str()
                .expect("message string")
                .contains("current working directory")
        );
        assert!(error.get("path").is_none());
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}
