//! End-to-end CLI tests invoking the compiled `okfq` binary for `okfq validate [--bundle <path>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/validate.md`, every flow and requirement
//! (`REQ-VAL-01` through `REQ-VAL-06`) in `docs/use-cases/validate-bundle.md`, operational errors
//! and invalid CLI usage, read-only repeatability, and this repository's `docs/` bundle.

mod common;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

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

fn assert_no_findings(output: &CliOutput) {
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
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr, got {:?}",
        output.stderr
    );
}

fn assert_finding_prefixes(output: &CliOutput, expected_code: i32, expected_prefixes: &[&str]) {
    assert_eq!(
        output.code,
        Some(expected_code),
        "expected exit {expected_code}; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on bundle findings, got {:?}",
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

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" validate"#)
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

        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" validate"#)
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
        (&[], &["missing subcommand", "--bundle <path>"]),
        (&["unknown"], &["unknown subcommand", "unknown"]),
        (&["--bundle", "docs", "validate"], &["unknown subcommand"]),
        (&["validate", "--bundle"], &["missing value", "--bundle"]),
        (
            &["validate", "--bundle", "a", "--bundle", "b"],
            &["duplicate", "--bundle"],
        ),
        (
            &["validate", "--strict"],
            &["unexpected argument", "--strict"],
        ),
        (&["validate", "--json"], &["unexpected argument", "--json"]),
        (
            &["validate", "--now", "2026-12-12"],
            &["unexpected argument", "--now"],
        ),
        (
            &["validate", "extra-positional"],
            &["unexpected argument", "extra-positional"],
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
            "README.md: warning: non-concept .md file: frontmatter:",
            "concepts/empty-type.md: warning: non-concept .md file: type:",
            "concepts/missing-type.md: warning: non-concept .md file: type:",
            "concepts/null-type.md: warning: non-concept .md file: type:",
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
            "concepts/incomplete.md: warning: missing required entry key: sources[0].resource:",
            "concepts/incomplete.md: warning: missing required entry key: generated.by:",
            "concepts/incomplete.md: warning: missing required entry key: verified[0].by:",
            "concepts/incomplete.md: warning: missing required entry key: verified[1].at:",
            "concepts/incomplete.md: warning: missing required entry key: runtime:",
            "concepts/incomplete.md: warning: missing required entry key: parameters[0].name:",
            "concepts/incomplete.md: warning: missing required entry key: parameters[1].type:",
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
            "concepts/bad-shapes.md: warning: malformed field shape: usage_count:",
            "concepts/bad-shapes.md: warning: malformed field shape: usage_window:",
            "concepts/bad-shapes.md: warning: malformed field shape: generated:",
            "concepts/bad-shapes.md: warning: malformed field shape: parameters[0].required:",
            "concepts/bad-shapes.md: warning: malformed field shape: executor:",
            "concepts/bad-shapes.md: warning: malformed field shape: attester:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: sources[0].last_modified:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: sources[0].usage_window.from:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: sources[0].usage_window.to:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: usage_window.from:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: generated.at:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: verified[0].at:",
            "concepts/bad-timestamps.md: warning: malformed timestamp: stale_after:",
            "index.md: warning: malformed field shape: okf_version:",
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
        &["concepts/archived.md: warning: unknown vocabulary value: status:"],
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
            "concepts/bad-syntax.md: error: invalid YAML frontmatter: frontmatter:",
            "concepts/scalar-root.md: error: invalid YAML frontmatter: frontmatter:",
            "concepts/unclosed.md: error: invalid YAML frontmatter: frontmatter:",
            "index.md: error: invalid YAML frontmatter: frontmatter:",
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
            "concepts/dup-nested.md: error: duplicate frontmatter keys: frontmatter:",
            "concepts/dup-top.md: error: duplicate frontmatter keys: frontmatter:",
            "index.md: error: duplicate frontmatter keys: frontmatter:",
        ],
    );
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
            "a/b/index.md: error: invalid subdirectory index.md: frontmatter:",
            "actors/index.md: error: invalid subdirectory index.md: frontmatter:",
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
            "log.md: error: invalid log.md: frontmatter:",
            "log.md: error: invalid log.md: ## 2026-02-29:",
            "sub/log.md: error: invalid log.md: ## December 12, 2026:",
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
            "README.md: warning: non-concept .md file: frontmatter:",
            "concepts/bad-meta.md: warning: unknown vocabulary value: status:",
            "concepts/bad-meta.md: warning: malformed timestamp: stale_after:",
            "concepts/dup.md: error: duplicate frontmatter keys: frontmatter:",
            "log.md: error: invalid log.md: ## 2026-04-31:",
            "sub/index.md: error: invalid subdirectory index.md: frontmatter:",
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
        &["README.md: warning: non-concept .md file: frontmatter:"],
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
            "README.md: warning: non-concept .md file: frontmatter:",
            "dup.md: error: duplicate frontmatter keys: frontmatter:",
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
    assert_no_findings(&explicit);

    let omitted = run_validate_omitted(&docs_dir);
    assert_no_findings(&omitted);

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(after, before, "validating docs/ must not mutate docs/");
}
