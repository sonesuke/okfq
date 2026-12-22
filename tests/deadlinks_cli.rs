//! End-to-end CLI tests invoking the compiled `okfq` binary for `okfq deadlinks [--bundle <path>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/deadlinks.md`, every flow and requirement
//! (`REQ-DL-01` through `REQ-DL-07`) in `docs/use-cases/check-deadlinks.md`, operational errors
//! and invalid CLI usage, read-only repeatability, and this repository's `docs/` bundle.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{
    TempDir, counted, create_dir, expected_ancestor_note, fingerprint_tree,
    write_ancestor_bundle_fixture, write_file,
};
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

fn run_deadlinks_bundle(bundle: &Path) -> CliOutput {
    run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--bundle"),
            bundle.as_os_str(),
        ],
        None,
    )
}

fn run_deadlinks_omitted(cwd: &Path) -> CliOutput {
    run_okfq(["deadlinks"], Some(cwd))
}

fn assert_no_findings(output: &CliOutput, expected_concepts: usize) {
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
        output.stderr,
        format!(
            "okfq deadlinks: {}, 0 dead links\n",
            counted(expected_concepts, "concept", "concepts")
        ),
        "expected exact stderr summary, got {:?}",
        output.stderr
    );
}

fn assert_dead_link_findings(
    output: &CliOutput,
    expected_concepts: usize,
    expected_lines: &[&str],
) {
    assert_eq!(
        output.code,
        Some(1),
        "expected exit 1; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr,
        format!(
            "okfq deadlinks: {}, {}\n",
            counted(expected_concepts, "concept", "concepts"),
            counted(expected_lines.len(), "dead link", "dead links")
        ),
        "expected exact stderr summary on dead-link findings, got {:?}",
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

// -----------------------------------------------------------------------------
// Operational errors & CLI usage (Exit status 2, REQ-DL-01, REQ-DL-05)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("cli-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    let output = run_deadlinks_bundle(&missing);
    assert_operational_error(&output, &["--bundle path", &missing_str]);

    // Also verify `--bundle=<path>` equals form.
    let mut eq_arg = std::ffi::OsString::from("--bundle=");
    eq_arg.push(&missing);
    let eq_output = run_okfq([OsStr::new("deadlinks"), eq_arg.as_os_str()], None);
    assert_operational_error(&eq_output, &["--bundle path", &missing_str]);
}

#[test]
fn non_directory_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("cli-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    let output = run_deadlinks_bundle(&readme);
    assert_operational_error(&output, &["--bundle path", &readme_str]);
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2() {
    let temp = TempDir::new("cli-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" deadlinks"#)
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
        let temp = TempDir::new("cli-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        let output = run_deadlinks_bundle(&bundle_dir);
        assert_operational_error(&output, &["--bundle path", &bundle_str]);
    }

    // Unreadable in-bundle `.md` file.
    {
        let temp = TempDir::new("cli-unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("locked.md");
        write_file(&locked_md, "# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let locked_str = locked_md.display().to_string();

        let output = run_deadlinks_bundle(&bundle_dir);
        assert_operational_error(&output, &[&locked_str]);
    }

    // Inaccessible current working directory when `--bundle` is omitted.
    {
        let temp = TempDir::new("cli-inaccessible-cwd");
        let locked_cwd = temp.child("locked-cwd");
        create_dir(&locked_cwd);
        let _restore = UnreadableGuard::new(locked_cwd.clone(), 0o700);
        // Restore temporarily so the subshell can `cd` into it before removing permissions.
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&locked_cwd, std::fs::Permissions::from_mode(0o700))
                .expect("permissions must be settable");
        }

        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" deadlinks"#)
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
    let temp = TempDir::new("cli-non-utf8");
    let bundle_dir = temp.child("bundle");
    let bad_md = bundle_dir.join("bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bad_str = bad_md.display().to_string();

    let output = run_deadlinks_bundle(&bundle_dir);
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
        (&["--bundle", "docs", "deadlinks"], &["unknown subcommand"]),
        (&["deadlinks", "--bundle"], &["missing value", "--bundle"]),
        (
            &["deadlinks", "--bundle", "a", "--bundle", "b"],
            &["duplicate", "--bundle"],
        ),
        (
            &["deadlinks", "--unknown"],
            &["unexpected argument", "--unknown"],
        ),
        (
            &["deadlinks", "--bundle", "docs", "extra-positional"],
            &["cannot specify both --bundle", "extra-positional"],
        ),
        (
            &["deadlinks", "docs", "--bundle", "other"],
            &["cannot specify both --bundle", "docs"],
        ),
        (
            &["deadlinks", "docs", "extra-positional"],
            &["extra-positional", "at most one <bundle>"],
        ),
        (&["deadlinks", "--bundle", ""], &["--bundle path"]),
    ];

    for (args, expected_needles) in cases {
        let output = run_okfq(*args, None);
        assert_operational_error(&output, expected_needles);
    }
}

// -----------------------------------------------------------------------------
// Clean bundles (Exit status 0, no findings, REQ-DL-01..REQ-DL-06)
// -----------------------------------------------------------------------------

#[test]
fn no_references_empty_and_plain_markdown_exit_0_with_no_findings() {
    let empty_temp = TempDir::new("cli-no-refs-empty");
    assert_no_findings(&run_deadlinks_bundle(empty_temp.path()), 0);
    assert_no_findings(&run_deadlinks_omitted(empty_temp.path()), 0);

    let temp = TempDir::new("cli-no-refs-plain");
    let plain_dir = temp.child("plain");
    write_file(&plain_dir.join("index.md"), "# Bundle\n\nPlain prose.\n");
    write_file(
        &plain_dir.join("concepts/metric.md"),
        "---\ntype: Metric\ntitle: Revenue\n---\n\n# Revenue\n",
    );
    write_file(&plain_dir.join("notes.md"), "Non-concept without links.\n");

    assert_no_findings(&run_deadlinks_bundle(&plain_dir), 1);
    assert_no_findings(&run_deadlinks_omitted(&plain_dir), 1);
}

#[test]
fn valid_root_relative_targets_exit_0_both_explicit_and_omitted() {
    let temp = TempDir::new("cli-valid-root-rel");
    let bundle_dir = temp.child("docs");
    create_dir(&bundle_dir.join("empty-dir"));
    write_file(&bundle_dir.join("assets/diagram.png"), b"PNG");
    write_file(&bundle_dir.join("README.md"), "# Non-concept\n");
    write_file(
        &bundle_dir.join("actors/developer.md"),
        "---\ntype: Actor\ntitle: Developer\n---\n\n# Developer\n",
    );
    write_file(
        &bundle_dir.join("use-cases/check.md"),
        "\
---
type: Use Case
resource: /assets/diagram.png
sources:
  - resource: /actors/developer.md
  - resource: /README.md
computation: /assets/diagram.png
executor:
  resource: /actors/developer.md
attester:
  resource: /actors/
superseded_by: /use-cases/check.md#section
---

See [root](/), [dev](/actors/developer.md#actor), [readme](/README.md),
[asset](/assets/diagram.png), [dir](/actors/), and [empty](/empty-dir).
",
    );

    assert_no_findings(&run_deadlinks_bundle(&bundle_dir), 2);
    assert_no_findings(&run_deadlinks_omitted(&bundle_dir), 2);

    // Confirm `--bundle=<path>` and `--bundle .` produce identical results.
    let mut eq_arg = std::ffi::OsString::from("--bundle=");
    eq_arg.push(&bundle_dir);
    assert_no_findings(
        &run_okfq([OsStr::new("deadlinks"), eq_arg.as_os_str()], None),
        2,
    );
    assert_no_findings(
        &run_okfq(["deadlinks", "--bundle", "."], Some(&bundle_dir)),
        2,
    );
}

#[test]
fn valid_file_relative_targets_exit_0_both_explicit_and_omitted() {
    let temp = TempDir::new("cli-valid-file-rel");
    let bundle_dir = temp.child("docs");
    create_dir(&bundle_dir.join("tables/archive"));
    write_file(&bundle_dir.join("tables/schema.sql"), "SELECT 1;\n");
    write_file(
        &bundle_dir.join("tables/orders.md"),
        "---\ntype: Table\n---\n\n# Orders\n\nSee [self](#orders) and [sub](archive/).\n",
    );
    write_file(
        &bundle_dir.join("metrics/gmv.md"),
        "\
---
type: Metric
resource: ../tables/schema.sql
sources:
  - resource: ../tables/orders.md
  - resource: ./gmv.md#definition
computation: ../tables/schema.sql
executor:
  resource: ../tables/
attester:
  resource: ../tables/orders.md
superseded_by: ./gmv.md
---

See [orders](../tables/orders.md), [self](#top), [here](./), [up](../),
[sub](../tables/archive/), and [ref][sql].

[sql]: ../tables/schema.sql
",
    );

    assert_no_findings(&run_deadlinks_bundle(&bundle_dir), 2);
    assert_no_findings(&run_deadlinks_omitted(&bundle_dir), 2);
}

#[test]
fn valid_percent_encoded_targets_exit_0() {
    let temp = TempDir::new("cli-valid-percent");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("my concept.md"),
        "---\ntype: Concept\n---\n\n# My Concept\n",
    );
    write_file(&bundle_dir.join("assets/report 2026.txt"), "ok\n");
    write_file(
        &bundle_dir.join("guides/intro.md"),
        "\
---
type: Guide
resource: /assets/report%202026.txt
sources:
  - resource: ../my%20concept.md
---

See [concept](../my%20concept.md#top) and [report](/assets/report%202026.txt).
",
    );

    assert_no_findings(&run_deadlinks_bundle(&bundle_dir), 2);
    assert_no_findings(&run_deadlinks_omitted(&bundle_dir), 2);
}

#[test]
fn external_urls_and_scope_descriptors_exit_0() {
    let temp = TempDir::new("cli-external-and-scope");
    let urls_dir = temp.child("urls");
    write_file(
        &urls_dir.join("spec.md"),
        "\
---
type: Constraint
resource: https://example.com/resource
sources:
  - resource: https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md
  - resource: mailto:maintainer@example.com
computation: s3://bucket/query.sql
executor:
  resource: urn:okf:executor:duckdb
attester:
  resource: http://localhost:8080/attester
superseded_by: https://example.com/v2
---

Read [spec](https://example.com/spec#links) or email [us](mailto:alice@example.com).
",
    );
    assert_no_findings(&run_deadlinks_bundle(&urls_dir), 1);

    let scope_dir = temp.child("scope");
    write_file(
        &scope_dir.join("metrics/queries.md"),
        "\
---
type: Metric
sources:
  - resource: all queries in BigQuery project X
  - resource: production Postgres <orders> table (Q1 2026)
---

# Queries
",
    );
    write_file(
        &scope_dir.join("metrics/single.md"),
        "\
---
type: Metric
sources:
  resource: all queries in BigQuery project X
---

# Single
",
    );
    assert_no_findings(&run_deadlinks_bundle(&scope_dir), 2);
}

#[test]
fn paths_resolving_outside_bundle_root_via_dotdot_and_external_symlinks_exit_0() {
    let temp = TempDir::new("cli-outside-root");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    write_file(
        &outside_dir.join("external.md"),
        "[broken-outside](never-read.md)\n",
    );
    write_file(
        &outside_dir.join("nested/query.sql"),
        "SELECT 'never read';\n",
    );

    write_file(
        &bundle_dir.join("index.md"),
        "See [dotdot](../README.md) and [root-dotdot](/../Cargo.toml).\n",
    );
    write_file(
        &bundle_dir.join("a/b/concept.md"),
        "\
---
type: Concept
resource: ../../../outside/schema.sql
sources:
  - resource: ../../../outside/source.md
computation: /../outside/query.sql
executor:
  resource: ../../../../runner
attester:
  resource: ../../../attester.md
superseded_by: ../../../v2.md
---

See [dotdot-link](../../../Cargo.toml#package).
",
    );

    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("external.md"),
            &bundle_dir.join("ext-file.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("sub/ext dir"));
        write_file(
            &bundle_dir.join("symlink-refs.md"),
            "\
---
type: Attested Computation
resource: /ext-file.md
sources:
  - resource: sub/ext%20dir/external.md
computation: /sub/ext%20dir/nested/query.sql
executor:
  resource: sub/ext%20dir/
attester:
  resource: ext-file.md
superseded_by: /sub/ext%20dir/v2.md
---

See [ext-file](ext-file.md), [ext-dir](sub/ext%20dir/),
[ext-nested](/sub/ext%20dir/nested/query.sql#line), and [ext-missing-inside](sub/ext%20dir/not-checked.md).
",
        );
    }

    let expected_concepts = if cfg!(unix) { 2 } else { 1 };
    assert_no_findings(&run_deadlinks_bundle(&bundle_dir), expected_concepts);
    assert_no_findings(&run_deadlinks_omitted(&bundle_dir), expected_concepts);
}

#[test]
fn excluded_dot_path_and_excluded_external_symlink_with_broken_references_exit_0() {
    let temp = TempDir::new("cli-excluded-boundaries");

    // 1. Excluded dot-path with broken reference.
    let dot_bundle = temp.child("dot-bundle");
    write_file(&dot_bundle.join("index.md"), "See [ok](ok.md).\n");
    write_file(&dot_bundle.join("ok.md"), "---\ntype: Concept\n---\n# OK\n");
    write_file(
        &dot_bundle.join(".hidden/broken.md"),
        "---\ntype: Concept\nresource: /missing.md\n---\n\n[broken](missing.md)\n",
    );
    assert_no_findings(&run_deadlinks_bundle(&dot_bundle), 1);

    // 2. Excluded external-target symbolic link with broken reference (Unix).
    #[cfg(unix)]
    {
        let ext_bundle = temp.child("ext-bundle");
        let outside_dir = temp.child("outside");
        write_file(&ext_bundle.join("index.md"), "See [ok](ok.md).\n");
        write_file(&ext_bundle.join("ok.md"), "---\ntype: Concept\n---\n# OK\n");
        write_file(
            &outside_dir.join("broken.md"),
            "---\ntype: Concept\nresource: /missing.md\n---\n\n[broken](missing.md)\n",
        );
        symlink(
            outside_dir.join("broken.md"),
            &ext_bundle.join("ext-broken.md"),
        );
        symlink(&outside_dir, &ext_bundle.join("ext-dir"));
        assert_no_findings(&run_deadlinks_bundle(&ext_bundle), 1);
    }
}

// -----------------------------------------------------------------------------
// Broken in-bundle targets (Exit status 1, dead-link findings, REQ-DL-02..REQ-DL-05)
// -----------------------------------------------------------------------------

#[test]
fn broken_markdown_link_target_exits_1_both_explicit_and_omitted() {
    let temp = TempDir::new("cli-broken-md");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("index.md"),
        "\
See [rel](missing.md), [root](/sub/missing.md#sec), [ref][missing-ref],
`[code-span](ignored.md)`, and [[ignored-wikilink]].

[missing-ref]: ref-missing.md
",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\n\n## 2026-12-12\n\nSee [log-broken](missing-from-log.md).\n",
    );
    write_file(
        &bundle_dir.join("notes.md"),
        "Non-concept [broken](missing-note.md).\n",
    );

    let expected = &[
        "index.md:1: markdown link: missing.md",
        "index.md:1: markdown link: /sub/missing.md#sec",
        "index.md:1: markdown link: ref-missing.md",
        "log.md:5: markdown link: missing-from-log.md",
        "notes.md:1: markdown link: missing-note.md",
    ];
    assert_dead_link_findings(&run_deadlinks_bundle(&bundle_dir), 0, expected);
    assert_dead_link_findings(&run_deadlinks_omitted(&bundle_dir), 0, expected);
}

#[test]
fn broken_okf_path_field_targets_report_each_field_kind() {
    let temp = TempDir::new("cli-broken-okf-fields");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/calc.md"),
        "\
---
type: Attested Computation
resource: /missing/resource.sql
sources:
  - resource: ../missing/source.md
computation: ./missing.sql
executor:
  resource: /missing/executor.md
attester:
  resource: /missing/attester.md
superseded_by: ./missing-v2.md
---

# Calc
",
    );
    write_file(
        &bundle_dir.join("concepts/bare.md"),
        "\
---
type: Concept
sources:
  resource: ./missing-bare.md
---

# Bare
",
    );

    let expected = &[
        "concepts/bare.md:4: sources[].resource: ./missing-bare.md",
        "concepts/calc.md:3: resource: /missing/resource.sql",
        "concepts/calc.md:5: sources[].resource: ../missing/source.md",
        "concepts/calc.md:6: computation: ./missing.sql",
        "concepts/calc.md:8: executor.resource: /missing/executor.md",
        "concepts/calc.md:10: attester.resource: /missing/attester.md",
        "concepts/calc.md:11: superseded_by: ./missing-v2.md",
    ];
    assert_dead_link_findings(&run_deadlinks_bundle(&bundle_dir), 2, expected);
    assert_dead_link_findings(&run_deadlinks_omitted(&bundle_dir), 2, expected);
}

#[test]
fn case_mismatched_target_exits_1_case_sensitively() {
    let temp = TempDir::new("cli-case-mismatch");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("Actors/Developer.md"),
        "---\ntype: Actor\n---\n\n# Developer\n",
    );
    write_file(
        &bundle_dir.join("UseCases/Check.md"),
        "\
---
type: Use Case
resource: /actors/Developer.md
---

See [wrong-case](../Actors/developer.md).
",
    );

    #[cfg(unix)]
    {
        let outside_dir = temp.child("outside");
        write_file(&outside_dir.join("doc.md"), "# External\n");
        symlink(&outside_dir, &bundle_dir.join("ExtDir"));
        write_file(
            &bundle_dir.join("ExtRef.md"),
            "See [exact](ExtDir/doc.md) and [wrong-case-ext](extdir/doc.md).\n",
        );
    }

    // Each case-mismatched target names the existing entry it differs from only in letter case
    // (`REQ-DL-11`); the link through the external directory symbolic link has no in-bundle
    // entry and carries no hint.
    let expected: Vec<&str> = if cfg!(unix) {
        vec![
            "ExtRef.md:1: markdown link: extdir/doc.md",
            "UseCases/Check.md:3: resource: /actors/Developer.md (case mismatch: Actors/Developer.md)",
            "UseCases/Check.md:6: markdown link: ../Actors/developer.md (case mismatch: Actors/Developer.md)",
        ]
    } else {
        vec![
            "UseCases/Check.md:3: resource: /actors/Developer.md (case mismatch: Actors/Developer.md)",
            "UseCases/Check.md:6: markdown link: ../Actors/developer.md (case mismatch: Actors/Developer.md)",
        ]
    };
    assert_dead_link_findings(&run_deadlinks_bundle(&bundle_dir), 2, &expected);
}

#[test]
fn case_mismatch_hint_names_existing_entry_in_text_and_json_without_changing_exit_status() {
    let temp = TempDir::new("cli-case-mismatch-hint");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/cache.md"),
        "---\ntype: Concept\ntitle: Cache\n---\n\n# Cache\n",
    );
    write_file(&bundle_dir.join("Actors/index.md"), "# Actors\n");
    write_file(
        &bundle_dir.join("concepts/search-index.md"),
        "\
---
type: Concept
title: Search Index
resource: /concepts/Cache.md
superseded_by: ./Cache.md
---

See [Cache](Cache.md) and [Missing](missing.md).
",
    );
    write_file(
        &bundle_dir.join("guides/deploy.md"),
        "See [actors](../actors/), [cache](/concepts/cache.md) and [missing](../concepts/missing.md).\n",
    );

    // Text: every kind of reference carries the hint, a target with no such entry carries none,
    // and the verdict (exit 1, six findings) is that of the same bundle without hints.
    let expected = [
        "concepts/search-index.md:4: resource: /concepts/Cache.md (case mismatch: concepts/cache.md)",
        "concepts/search-index.md:5: superseded_by: ./Cache.md (case mismatch: concepts/cache.md)",
        "concepts/search-index.md:8: markdown link: Cache.md (case mismatch: concepts/cache.md)",
        "concepts/search-index.md:8: markdown link: missing.md",
        "guides/deploy.md:1: markdown link: ../actors/ (case mismatch: Actors)",
        "guides/deploy.md:1: markdown link: ../concepts/missing.md",
    ];
    let text = run_deadlinks_bundle(&bundle_dir);
    assert_dead_link_findings(&text, 2, &expected);
    let quiet = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--quiet"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(quiet.code, Some(1));
    assert_eq!(quiet.stdout, text.stdout);
    assert!(quiet.stderr.is_empty());

    // JSON: the hint ends `"message"` while `"detail"` keeps the target as written, and the
    // report has one finding per text line with the same exit status and summary.
    let json = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    assert_eq!(json.code, Some(1));
    assert_eq!(json.stderr, "okfq deadlinks: 2 concepts, 6 dead links\n");
    assert_eq!(json.stdout.lines().count(), 1);
    let report: serde_json::Value =
        serde_json::from_str(&json.stdout).expect("deadlinks stdout is valid JSON");
    assert_eq!(report["status"], "findings");
    let findings = report["findings"].as_array().expect("findings array");
    assert_eq!(findings.len(), expected.len());
    let messages: Vec<&str> = findings
        .iter()
        .map(|finding| finding["message"].as_str().expect("string message"))
        .collect();
    assert_eq!(
        messages,
        vec![
            "unresolved resource target '/concepts/Cache.md' (case mismatch: concepts/cache.md)",
            "unresolved superseded_by target './Cache.md' (case mismatch: concepts/cache.md)",
            "unresolved markdown link target 'Cache.md' (case mismatch: concepts/cache.md)",
            "unresolved markdown link target 'missing.md'",
            "unresolved markdown link target '../actors/' (case mismatch: Actors)",
            "unresolved markdown link target '../concepts/missing.md'",
        ]
    );
    for finding in findings {
        let obj = finding.as_object().expect("finding object");
        assert_eq!(obj.len(), 6);
    }
    assert_eq!(findings[0]["detail"], "/concepts/Cache.md");
    assert_eq!(findings[0]["kind"], "resource");
    assert_eq!(findings[0]["line"], 4);
    assert_eq!(findings[2]["detail"], "Cache.md");
    assert_eq!(findings[3]["detail"], "missing.md");
    assert_eq!(findings[3].get("case_mismatch"), None);
}

#[test]
fn percent_decoded_missing_target_and_target_inside_dot_path_exit_1() {
    let temp = TempDir::new("cli-percent-and-dot-target");

    // 1. Percent-decoded missing target.
    let percent_dir = temp.child("percent");
    write_file(
        &percent_dir.join("index.md"),
        "See [missing](my%20missing%20concept.md).\n",
    );
    write_file(
        &percent_dir.join("concept.md"),
        "---\ntype: Concept\nresource: /assets/no%20such%20file.csv\n---\n# Concept\n",
    );
    assert_dead_link_findings(
        &run_deadlinks_bundle(&percent_dir),
        1,
        &[
            "concept.md:3: resource: /assets/no%20such%20file.csv",
            "index.md:1: markdown link: my%20missing%20concept.md",
        ],
    );

    // 2. Target inside dot-path (even when the dot-path file exists on disk).
    let dot_target_dir = temp.child("dot-target");
    write_file(&dot_target_dir.join(".hidden/note.md"), "# Hidden\n");
    write_file(
        &dot_target_dir.join("doc.md"),
        "\
---
type: Concept
resource: /.hidden/note.md
---

See [rel](.hidden/note.md) and [encoded](/%2Ehidden/note.md).
",
    );
    assert_dead_link_findings(
        &run_deadlinks_bundle(&dot_target_dir),
        1,
        &[
            "doc.md:3: resource: /.hidden/note.md",
            "doc.md:6: markdown link: .hidden/note.md",
            "doc.md:6: markdown link: /%2Ehidden/note.md",
        ],
    );
}

#[test]
fn mixed_valid_external_and_broken_targets_reports_only_broken_targets() {
    let temp = TempDir::new("cli-mixed");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    write_file(
        &outside_dir.join("ext.md"),
        "[broken-outside](missing.md)\n",
    );

    write_file(
        &bundle_dir.join("actors/developer.md"),
        "---\ntype: Actor\n---\n\n# Developer\n",
    );
    write_file(
        &bundle_dir.join(".hidden/ignored.md"),
        "[bad](missing.md)\n",
    );

    #[cfg(unix)]
    symlink(&outside_dir, &bundle_dir.join("ext-link"));

    let ext_symlink_markdown = if cfg!(unix) {
        ", [ext-sym-root](/ext-link/ext.md), [ext-sym-rel](../ext-link/ext.md)"
    } else {
        ""
    };
    write_file(
        &bundle_dir.join("behaviors/deadlinks.md"),
        format!(
            "\
---
type: Behavior
resource: /actors/developer.md
sources:
  - resource: https://example.com/spec
  - resource: all queries in BigQuery project X
  - resource: ../missing-source.md
  - resource: ../../../outside.md
---

See [dev](../actors/developer.md), [url](https://example.com), [dotdot](../../outside.md),
[frag](#top){ext_symlink_markdown}, and [broken](missing-link.md).
"
        ),
    );
    write_file(
        &bundle_dir.join("index.md"),
        "See [behaviors](behaviors/) and [missing](/does-not-exist.md).\n",
    );

    let expected = &[
        "behaviors/deadlinks.md:7: sources[].resource: ../missing-source.md",
        "behaviors/deadlinks.md:12: markdown link: missing-link.md",
        "index.md:1: markdown link: /does-not-exist.md",
    ];
    assert_dead_link_findings(&run_deadlinks_bundle(&bundle_dir), 2, expected);
    assert_dead_link_findings(&run_deadlinks_omitted(&bundle_dir), 2, expected);
}

// -----------------------------------------------------------------------------
// Read-only and repeatable execution (REQ-DL-07) & Repository docs/ self-check
// -----------------------------------------------------------------------------

#[test]
fn read_only_and_repeatable_execution_leaves_bundle_unchanged() {
    let temp = TempDir::new("cli-repeatable");
    let clean_dir = temp.child("clean");
    write_file(&clean_dir.join("index.md"), "See [dev](actors/dev.md).\n");
    write_file(
        &clean_dir.join("actors/dev.md"),
        "---\ntype: Actor\n---\n\n# Dev\n",
    );

    let clean_before = fingerprint_tree(&clean_dir);
    let first_clean = run_deadlinks_bundle(&clean_dir);
    let second_clean = run_deadlinks_bundle(&clean_dir);
    let clean_after = fingerprint_tree(&clean_dir);

    assert_no_findings(&first_clean, 1);
    assert_no_findings(&second_clean, 1);
    assert_eq!(first_clean.code, second_clean.code);
    assert_eq!(first_clean.stdout, second_clean.stdout);
    assert_eq!(first_clean.stderr, second_clean.stderr);
    assert_eq!(
        clean_after, clean_before,
        "okfq deadlinks must leave all files and metadata unchanged"
    );

    let broken_dir = temp.child("broken");
    write_file(
        &broken_dir.join("index.md"),
        "See [broken](missing.md) and [also](/nope.md).\n",
    );
    let broken_before = fingerprint_tree(&broken_dir);
    let first_broken = run_deadlinks_omitted(&broken_dir);
    let second_broken = run_deadlinks_omitted(&broken_dir);
    let broken_after = fingerprint_tree(&broken_dir);

    let expected = &[
        "index.md:1: markdown link: missing.md",
        "index.md:1: markdown link: /nope.md",
    ];
    assert_dead_link_findings(&first_broken, 0, expected);
    assert_dead_link_findings(&second_broken, 0, expected);
    assert_eq!(first_broken.code, second_broken.code);
    assert_eq!(first_broken.stdout, second_broken.stdout);
    assert_eq!(first_broken.stderr, second_broken.stderr);
    assert_eq!(
        broken_after, broken_before,
        "okfq deadlinks must leave broken bundles unchanged across repeated invocations"
    );
}

#[test]
fn repository_docs_bundle_passes_with_explicit_bundle_and_omitted_cwd() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let explicit = run_okfq(["deadlinks", "--bundle", "docs"], Some(&repo_root));
    assert_no_findings(&explicit, DOCS.concepts);

    let omitted = run_deadlinks_omitted(&docs_dir);
    assert_no_findings(&omitted, DOCS.concepts);

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(after, before, "checking docs/ must not mutate docs/");
}

#[test]
fn reports_path_line_format_without_column_for_crlf_frontmatter_and_fullwidth_lines() {
    let temp = TempDir::new("cli-positions");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/search.md"),
        "---\r\ntype: Concept\r\ntitle: Search\r\nsources:\r\n  - resource: ../missing-src.md\r\n---\r\n\r\n\u{65e5}\u{672c}\u{8a9e} [first](nope-a.md) and [second](nope-b.md)\r\n",
    );

    assert_dead_link_findings(
        &run_deadlinks_bundle(&bundle_dir),
        1,
        &[
            "concepts/search.md:5: sources[].resource: ../missing-src.md",
            "concepts/search.md:8: markdown link: nope-a.md",
            "concepts/search.md:8: markdown link: nope-b.md",
        ],
    );
}

#[test]
fn positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert_no_findings(
        &run_okfq(["deadlinks", "docs"], Some(&repo_root)),
        DOCS.concepts,
    );

    let temp = TempDir::new("cli-positional-bundle");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("index.md"), "See [broken](missing.md).\n");

    let explicit = run_deadlinks_bundle(&bundle_dir);
    let positional = run_okfq([OsStr::new("deadlinks"), bundle_dir.as_os_str()], None);
    assert_eq!(positional.code, explicit.code);
    assert_eq!(positional.stdout, explicit.stdout);
    assert_eq!(positional.stderr, explicit.stderr);

    // Missing positional bundle exits 2 naming the path.
    let missing = temp.child("no-such");
    let missing_out = run_okfq([OsStr::new("deadlinks"), missing.as_os_str()], None);
    assert_operational_error(
        &missing_out,
        &["--bundle path", &missing.display().to_string()],
    );

    // Passing both `--bundle` and positional `<bundle>` produces a two-line usage diagnostic.
    let conflict = run_okfq(
        [
            OsStr::new("deadlinks"),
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
fn quiet_suppresses_stderr_summary_preserves_findings_and_errors_and_rejects_invalid_flags() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let clean_quiet = run_okfq(["deadlinks", "--quiet", "docs"], Some(&repo_root));
    assert_eq!(clean_quiet.code, Some(0));
    assert!(clean_quiet.stdout.is_empty());
    assert!(clean_quiet.stderr.is_empty());

    let temp = TempDir::new("cli-deadlinks-quiet");
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\n---\n\nSee [broken](missing.md).\n",
    );

    let broken_quiet = run_okfq(
        [
            OsStr::new("deadlinks"),
            bundle_dir.as_os_str(),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(broken_quiet.code, Some(1));
    assert_eq!(broken_quiet.stdout, "a.md:5: markdown link: missing.md\n");
    assert!(broken_quiet.stderr.is_empty());

    // Operational error is never suppressed by `--quiet`.
    let missing = temp.child("no-such");
    let missing_quiet = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--quiet"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_operational_error(
        &missing_quiet,
        &["error:", "--bundle path", &missing.display().to_string()],
    );
    assert!(!missing_quiet.stderr.contains("okfq deadlinks:"));

    // Duplicate `--quiet`, `--quiet=...`, `-q`, and `--strict` produce two-line usage diagnostics.
    for (args, expected) in [
        (vec!["deadlinks", "--quiet", "--quiet"], "duplicate --quiet"),
        (vec!["deadlinks", "--quiet=true"], "--quiet=true"),
        (vec!["deadlinks", "-q"], "-q"),
        (vec!["deadlinks", "--strict"], "--strict"),
    ] {
        let out = run_okfq(args, None);
        assert_operational_error(
            &out,
            &[
                expected,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }
}

// -----------------------------------------------------------------------------
// Public API surface of the diagnostic (`src/core/mod.rs`, `src/lib.rs`)
// -----------------------------------------------------------------------------

/// `DeadLinkDiagnostic` and `diagnose_deadlinks` are re-exported flat at `okfq::core` and at the
/// crate root like every other public item of `src/core/*`; the assignments compile only when both
/// spellings denote one type and one function.
#[test]
fn dead_link_diagnostic_and_diagnose_deadlinks_resolve_at_the_crate_root_and_core() {
    use okfq::{BundleSnapshot, DeadLinkDiagnostic, core};

    let diagnostic: fn(&core::DeadLinkDiagnostic) = |_: &DeadLinkDiagnostic| {};
    let diagnose_root: fn(&BundleSnapshot) -> Vec<core::DeadLinkDiagnostic> =
        okfq::diagnose_deadlinks;
    let diagnose_core: fn(&BundleSnapshot) -> Vec<DeadLinkDiagnostic> = core::diagnose_deadlinks;
    let _ = (diagnostic, diagnose_root, diagnose_core);
}

#[test]
fn format_json_fixture_round_trips_counts_and_emits_structured_errors() {
    let temp = TempDir::new("deadlinks-json-fixture");
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("valid.md"),
        "---\ntype: Concept\ntitle: Valid\n---\n\nClean body.\n",
    );
    let canonical = std::fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");

    // 1. Clean bundle: status = "ok", findings = [], stderr summary preserved, --quiet empties stderr.
    let clean_text = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--format"),
            OsStr::new("text"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    let clean_json = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--format"),
            OsStr::new("json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_eq!(clean_text.code, Some(0));
    assert!(clean_text.stdout.is_empty());
    assert_eq!(clean_json.code, Some(0));
    assert_eq!(
        clean_json.stderr,
        "okfq deadlinks: 1 concept, 0 dead links\n"
    );
    assert!(clean_json.stdout.ends_with('\n') && !clean_json.stdout.contains('\r'));
    assert_eq!(clean_json.stdout.lines().count(), 1);
    let clean_val: serde_json::Value =
        serde_json::from_str(&clean_json.stdout).expect("clean deadlinks stdout is valid JSON");
    let clean_obj = clean_val.as_object().expect("top-level JSON object");
    assert_eq!(clean_obj.len(), 5);
    assert_eq!(clean_obj["schema"], 1);
    assert_eq!(clean_obj["command"], "deadlinks");
    assert_eq!(clean_obj["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(clean_obj["status"], "ok");
    assert_eq!(
        clean_obj["findings"]
            .as_array()
            .expect("findings array")
            .len(),
        0
    );

    // 2. Broken Markdown link and broken OKF path field: text↔json count round-trip + line/column ints.
    write_file(
        &bundle_dir.join("broken.md"),
        "---\ntype: Concept\ntitle: Broken\nresource: /missing/asset.sql\n---\n\nSee [nope](missing.md).\n",
    );
    let broken_text = run_okfq([OsStr::new("deadlinks"), bundle_dir.as_os_str()], None);
    let broken_json = run_okfq(
        [
            OsStr::new("deadlinks"),
            bundle_dir.as_os_str(),
            OsStr::new("--format=json"),
        ],
        None,
    );
    assert_eq!(broken_text.code, Some(1));
    assert_eq!(broken_json.code, Some(1));
    assert_eq!(
        broken_json.stderr,
        "okfq deadlinks: 2 concepts, 2 dead links\n"
    );
    assert_eq!(broken_json.stdout.lines().count(), 1);
    let broken_val: serde_json::Value =
        serde_json::from_str(&broken_json.stdout).expect("broken deadlinks stdout is valid JSON");
    assert_eq!(broken_val["schema"], 1);
    assert_eq!(broken_val["command"], "deadlinks");
    assert_eq!(broken_val["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(broken_val["status"], "findings");
    let findings = broken_val["findings"].as_array().expect("findings array");
    assert_eq!(findings.len(), broken_text.stdout.lines().count());
    assert_eq!(findings.len(), 2);
    for finding in findings {
        let obj = finding.as_object().expect("finding object");
        assert_eq!(obj.len(), 6);
        assert_eq!(obj["path"], "broken.md");
        assert!(obj["line"].as_u64().expect("integer line") >= 1);
        assert!(obj["column"].as_u64().expect("integer column") >= 1);
        assert!(obj["kind"].is_string());
        assert!(obj["message"].is_string());
        assert!(obj["detail"].is_string());
    }
    assert_eq!(findings[0]["kind"], "resource");
    assert_eq!(findings[0]["line"], 4);
    assert_eq!(findings[0]["column"], 1);
    assert_eq!(findings[0]["detail"], "/missing/asset.sql");
    assert_eq!(findings[1]["kind"], "markdown link");
    assert_eq!(findings[1]["line"], 7);
    assert_eq!(findings[1]["column"], 5);
    assert_eq!(findings[1]["detail"], "missing.md");

    // 3. `--quiet` suppresses stderr summary in JSON mode while preserving stdout JSON.
    let quiet_json = run_okfq(
        [
            OsStr::new("deadlinks"),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(quiet_json.code, Some(1));
    assert_eq!(quiet_json.stdout, broken_json.stdout);
    assert!(quiet_json.stderr.is_empty());

    // 4. Operational error (missing path) in JSON mode emits structured JSON on stderr, empty stdout.
    let missing = temp.child("no-such-bundle");
    let missing_json = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    assert_eq!(missing_json.stderr.lines().count(), 1);
    let err_val: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid JSON error on stderr");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "deadlinks");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "bundle_not_found");
    assert!(err_val["error"]["message"].is_string());
    assert_eq!(err_val["error"]["path"], missing.to_string_lossy().as_ref());

    // 5. Usage error in JSON mode emits structured JSON on stderr; invalid `--format yaml` emits text.
    let usage_json = run_okfq(["deadlinks", "--format", "json", "--unknown"], None);
    assert_eq!(usage_json.code, Some(2));
    assert!(usage_json.stdout.is_empty());
    assert_eq!(usage_json.stderr.lines().count(), 1);
    let usage_val: serde_json::Value =
        serde_json::from_str(&usage_json.stderr).expect("valid JSON usage error");
    assert_eq!(usage_val["schema"], 1);
    assert_eq!(usage_val["command"], "deadlinks");
    assert_eq!(usage_val["status"], "error");
    assert_eq!(usage_val["error"]["kind"], "usage");
    assert!(usage_val["error"].get("path").is_none());

    let bad_fmt = run_okfq(
        [
            OsStr::new("deadlinks"),
            bundle_dir.as_os_str(),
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
    let temp = TempDir::new("deadlinks-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    let output = run_deadlinks_bundle(&fixture.guides);
    assert_eq!(output.code, Some(0));
    assert!(output.stdout.is_empty());
    assert_eq!(
        output.stderr,
        format!("{note}okfq deadlinks: 1 concept, 0 dead links\n")
    );

    let quiet = run_okfq(
        ["deadlinks", "--bundle", fixture.guides_str(), "--quiet"],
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

    let root = run_deadlinks_bundle(&fixture.bundle_root);
    assert_eq!(root.stderr, "okfq deadlinks: 1 concept, 0 dead links\n");
}

// -----------------------------------------------------------------------------
// Rows and combinations recorded under `## Uncovered` of `docs/quality-assurance/deadlinks.md`
// -----------------------------------------------------------------------------

/// The three spellings of `--bundle path` that select an existing directory.
#[derive(Clone, Copy, Debug)]
enum Spelling {
    /// `--bundle <path>` (`existing directory`).
    Flag,
    /// `<bundle>` (`positional existing directory`).
    Positional,
    /// No bundle argument, run from the directory (`omitted`).
    Omitted,
}

const SPELLINGS: [Spelling; 3] = [Spelling::Flag, Spelling::Positional, Spelling::Omitted];

fn run_spelled(spelling: Spelling, bundle: &Path, options: &[&str]) -> CliOutput {
    let mut args: Vec<&OsStr> = vec![OsStr::new("deadlinks")];
    let mut cwd = None;
    match spelling {
        Spelling::Flag => {
            args.push(OsStr::new("--bundle"));
            args.push(bundle.as_os_str());
        }
        Spelling::Positional => args.push(bundle.as_os_str()),
        Spelling::Omitted => cwd = Some(bundle),
    }
    args.extend(options.iter().map(OsStr::new));
    run_okfq(args, cwd)
}

/// `valid file-relative targets` (2 concepts), the fixture of
/// `valid_file_relative_targets_exit_0_both_explicit_and_omitted`.
fn write_valid_file_relative_bundle(bundle_dir: &Path) {
    create_dir(&bundle_dir.join("tables/archive"));
    write_file(&bundle_dir.join("tables/schema.sql"), "SELECT 1;\n");
    write_file(
        &bundle_dir.join("tables/orders.md"),
        "---\ntype: Table\n---\n\n# Orders\n\nSee [self](#orders) and [sub](archive/).\n",
    );
    write_file(
        &bundle_dir.join("metrics/gmv.md"),
        "---\ntype: Metric\nresource: ../tables/schema.sql\n---\n\nSee [orders](../tables/orders.md).\n",
    );
}

const VALID_CONCEPTS: usize = 2;

/// `broken Markdown link target` only (1 concept, no broken OKF path field).
fn write_broken_markdown_link_bundle(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\n---\n\nSee [broken](missing.md).\n",
    );
}

const BROKEN_FINDINGS: &[&str] = &["a.md:5: markdown link: missing.md"];

fn assert_stderr_empty_and_code(output: &CliOutput, code: i32) {
    assert_eq!(
        output.code,
        Some(code),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr, got {:?}",
        output.stderr
    );
}

/// Asserts a compact `JSON report` on `stdout` and returns the findings.
fn json_report(output: &CliOutput, bundle: &Path, status: &str) -> Vec<serde_json::Value> {
    assert!(output.stdout.ends_with('\n') && output.stdout.lines().count() == 1);
    let value: serde_json::Value =
        serde_json::from_str(&output.stdout).expect("stdout must be a JSON report");
    let canonical = std::fs::canonicalize(bundle).expect("bundle canonicalizes");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "deadlinks");
    assert_eq!(value["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(value["status"], status);
    value["findings"]
        .as_array()
        .expect("findings array")
        .clone()
}

fn assert_json_error(output: &CliOutput, kind: &str) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(2),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "expected empty stdout, got {:?}",
        output.stdout
    );
    assert!(output.stderr.ends_with('\n') && output.stderr.lines().count() == 1);
    let value: serde_json::Value =
        serde_json::from_str(&output.stderr).expect("stderr must be a JSON error object");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "deadlinks");
    assert_eq!(value["status"], "error");
    assert_eq!(value["error"]["kind"], kind);
    assert!(value["error"]["message"].is_string());
    value
}

/// Row 6 at `existing directory` (`--bundle <path> --format yaml`). Nearest existing run:
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors` (fifth block), which
/// passes the bundle positionally.
#[test]
fn invalid_format_with_explicit_bundle_exits_2_with_two_line_diagnostic() {
    let temp = TempDir::new("deadlinks-invalid-format-flag");
    let bundle_dir = temp.child("bundle");
    write_broken_markdown_link_bundle(&bundle_dir);

    let output = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("yaml"),
        ],
        None,
    );
    assert_operational_error(&output, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(output.stderr.lines().count(), 2);
    assert!(!output.stderr.contains("okfq deadlinks:"));
}

/// Rows 7 and 8 at `existing directory` (`--bundle <path> --strict`, `text` and `json`). Nearest
/// existing runs: `quiet_suppresses_stderr_summary_preserves_findings_and_errors_and_rejects_invalid_flags`
/// (`--strict` with `omitted`) and `format_json_fixture_round_trips_counts_and_emits_structured_errors`
/// (fifth block, `--format json --unknown` with `omitted`).
#[test]
fn invalid_usage_with_explicit_bundle_exits_2_in_text_and_json() {
    let temp = TempDir::new("deadlinks-invalid-usage-flag");
    let bundle_dir = temp.child("bundle");
    write_broken_markdown_link_bundle(&bundle_dir);

    let text = run_spelled(Spelling::Flag, &bundle_dir, &["--strict"]);
    assert_operational_error(
        &text,
        &[
            "--strict",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_eq!(text.stderr.lines().count(), 2);

    let json = run_spelled(
        Spelling::Flag,
        &bundle_dir,
        &["--format", "json", "--strict"],
    );
    let error = assert_json_error(&json, "usage");
    assert!(error["error"].get("path").is_none());
    assert!(
        error["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("--strict"))
    );
}

/// Rows 24 and 25 (`--bundle <path> --quiet`, `text`). Nearest existing run:
/// `quiet_suppresses_stderr_summary_preserves_findings_and_errors_and_rejects_invalid_flags`, which
/// passes `--quiet` with a positional bundle.
#[test]
fn quiet_with_explicit_bundle_suppresses_summary_and_keeps_findings() {
    let temp = TempDir::new("deadlinks-quiet-flag-bundle");
    let valid_dir = temp.child("valid");
    write_valid_file_relative_bundle(&valid_dir);
    let broken_dir = temp.child("broken");
    write_broken_markdown_link_bundle(&broken_dir);
    let before = (fingerprint_tree(&valid_dir), fingerprint_tree(&broken_dir));

    let clean = run_spelled(Spelling::Flag, &valid_dir, &["--quiet"]);
    assert_stderr_empty_and_code(&clean, 0);
    assert!(clean.stdout.is_empty());

    let broken = run_spelled(Spelling::Flag, &broken_dir, &["--quiet"]);
    assert_stderr_empty_and_code(&broken, 1);
    assert_eq!(broken.stdout, "a.md:5: markdown link: missing.md\n");

    // `--quiet` before `--bundle` gives the same outcome.
    let leading = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--quiet"),
            OsStr::new("--bundle"),
            broken_dir.as_os_str(),
        ],
        None,
    );
    assert_stderr_empty_and_code(&leading, 1);
    assert_eq!(leading.stdout, broken.stdout);
    assert_eq!(
        (fingerprint_tree(&valid_dir), fingerprint_tree(&broken_dir)),
        before,
        "okfq deadlinks must leave the bundles unchanged"
    );
}

/// Rows 26, 27 and 28 (`--bundle <path>`, `json`). Nearest existing run:
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors` (first to third blocks),
/// which passes the bundle positionally on a `no references` bundle and on a bundle that also
/// carries `broken OKF path field target`.
#[test]
fn format_json_with_explicit_bundle_reports_valid_and_broken_bundles() {
    let temp = TempDir::new("deadlinks-json-flag-bundle");
    let valid_dir = temp.child("valid");
    write_valid_file_relative_bundle(&valid_dir);
    let broken_dir = temp.child("broken");
    write_broken_markdown_link_bundle(&broken_dir);
    let before = (fingerprint_tree(&valid_dir), fingerprint_tree(&broken_dir));

    // Row 26.
    let clean = run_spelled(Spelling::Flag, &valid_dir, &["--format", "json"]);
    assert_eq!(clean.code, Some(0));
    assert_eq!(
        clean.stderr,
        format!(
            "okfq deadlinks: {}, 0 dead links\n",
            counted(VALID_CONCEPTS, "concept", "concepts")
        )
    );
    assert!(json_report(&clean, &valid_dir, "ok").is_empty());

    // Row 27.
    let broken = run_spelled(Spelling::Flag, &broken_dir, &["--format=json"]);
    assert_eq!(broken.code, Some(1));
    assert_eq!(broken.stderr, "okfq deadlinks: 1 concept, 1 dead link\n");
    let findings = json_report(&broken, &broken_dir, "findings");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["path"], "a.md");
    assert_eq!(findings[0]["line"], 5);
    assert_eq!(findings[0]["kind"], "markdown link");
    assert_eq!(findings[0]["detail"], "missing.md");

    // Row 28.
    let quiet = run_spelled(
        Spelling::Flag,
        &broken_dir,
        &["--format", "json", "--quiet"],
    );
    assert_stderr_empty_and_code(&quiet, 1);
    assert_eq!(quiet.stdout, broken.stdout);
    assert_eq!(
        (fingerprint_tree(&valid_dir), fingerprint_tree(&broken_dir)),
        before,
        "okfq deadlinks must leave the bundles unchanged"
    );
}

/// `--format text` and `--format=text` passed explicitly at every spelling of `--bundle path`
/// (`existing directory`, `positional existing directory`, `omitted`), alone and with `--quiet`.
/// Nearest existing run: `format_json_fixture_round_trips_counts_and_emits_structured_errors`
/// (first block), which passes `--format text` once, positionally, on a `no references` bundle.
#[test]
fn format_text_passed_explicitly_matches_the_default_at_every_spelling() {
    let temp = TempDir::new("deadlinks-explicit-text");
    let valid_dir = temp.child("valid");
    write_valid_file_relative_bundle(&valid_dir);
    let broken_dir = temp.child("broken");
    write_broken_markdown_link_bundle(&broken_dir);

    for spelling in SPELLINGS {
        for format in [&["--format", "text"][..], &["--format=text"][..]] {
            assert_no_findings(&run_spelled(spelling, &valid_dir, format), VALID_CONCEPTS);
            assert_dead_link_findings(
                &run_spelled(spelling, &broken_dir, format),
                1,
                BROKEN_FINDINGS,
            );

            let mut quiet: Vec<&str> = format.to_vec();
            quiet.push("--quiet");
            let clean = run_spelled(spelling, &valid_dir, &quiet);
            assert_stderr_empty_and_code(&clean, 0);
            assert!(clean.stdout.is_empty());
            let broken = run_spelled(spelling, &broken_dir, &quiet);
            assert_stderr_empty_and_code(&broken, 1);
            assert_eq!(broken.stdout, "a.md:5: markdown link: missing.md\n");
        }
    }
}

/// `--quiet` and `json` at the positional and `omitted` spellings of `--bundle path`, which the
/// notes define as equal to `existing directory`. Nearest existing run:
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors` (second and third blocks).
#[test]
fn quiet_and_json_hold_at_the_positional_and_omitted_spellings() {
    let temp = TempDir::new("deadlinks-spelling-quiet-json");
    let valid_dir = temp.child("valid");
    write_valid_file_relative_bundle(&valid_dir);
    let broken_dir = temp.child("broken");
    write_broken_markdown_link_bundle(&broken_dir);

    for spelling in [Spelling::Positional, Spelling::Omitted] {
        let clean_quiet = run_spelled(spelling, &valid_dir, &["--quiet"]);
        assert_stderr_empty_and_code(&clean_quiet, 0);
        assert!(clean_quiet.stdout.is_empty());
        let broken_quiet = run_spelled(spelling, &broken_dir, &["--quiet"]);
        assert_stderr_empty_and_code(&broken_quiet, 1);
        assert_eq!(broken_quiet.stdout, "a.md:5: markdown link: missing.md\n");

        let clean_json = run_spelled(spelling, &valid_dir, &["--format", "json"]);
        assert_eq!(clean_json.code, Some(0));
        assert_eq!(
            clean_json.stderr,
            "okfq deadlinks: 2 concepts, 0 dead links\n"
        );
        assert!(json_report(&clean_json, &valid_dir, "ok").is_empty());

        let broken_json = run_spelled(spelling, &broken_dir, &["--format=json"]);
        assert_eq!(broken_json.code, Some(1));
        assert_eq!(
            broken_json.stderr,
            "okfq deadlinks: 1 concept, 1 dead link\n"
        );
        assert_eq!(json_report(&broken_json, &broken_dir, "findings").len(), 1);

        let broken_json_quiet =
            run_spelled(spelling, &broken_dir, &["--format", "json", "--quiet"]);
        assert_stderr_empty_and_code(&broken_json_quiet, 1);
        assert_eq!(broken_json_quiet.stdout, broken_json.stdout);
    }
}

/// Rows 6, 7 and 8 at the positional and `omitted` spellings. Nearest existing run:
/// `invalid_usage_with_explicit_bundle_exits_2_in_text_and_json` and
/// `invalid_format_with_explicit_bundle_exits_2_with_two_line_diagnostic`.
#[test]
fn invalid_format_and_invalid_usage_hold_at_the_positional_and_omitted_spellings() {
    let temp = TempDir::new("deadlinks-spelling-invalid");
    let bundle_dir = temp.child("bundle");
    write_broken_markdown_link_bundle(&bundle_dir);

    for spelling in [Spelling::Positional, Spelling::Omitted] {
        let bad_format = run_spelled(spelling, &bundle_dir, &["--format", "yaml"]);
        assert_operational_error(&bad_format, &["invalid --format value 'yaml'", "okfq help"]);
        assert_eq!(bad_format.stderr.lines().count(), 2);

        let text = run_spelled(spelling, &bundle_dir, &["--strict"]);
        assert_operational_error(&text, &["--strict", "okfq help"]);
        assert_eq!(text.stderr.lines().count(), 2);

        let json = run_spelled(spelling, &bundle_dir, &["--format", "json", "--strict"]);
        assert_json_error(&json, "usage");
    }
}

/// `JSON error object` on `exit status` `2` for `non-directory path`, `conflicting --bundle and
/// positional <bundle>` and a repeated `--format` after `--format json`. Nearest existing runs:
/// `format_json_fixture_round_trips_counts_and_emits_structured_errors` (fourth block, `missing path`)
/// and the `text` runs of `non_directory_path_exits_2_naming_bundle_path_on_stderr` and
/// `positional_bundle_matches_explicit_bundle_and_rejects_conflict_with_two_line_diagnostic`.
#[test]
fn json_error_object_on_exit_2_for_non_directory_conflicting_and_repeated_format() {
    let temp = TempDir::new("deadlinks-json-error-levels");
    let bundle_dir = temp.child("bundle");
    write_broken_markdown_link_bundle(&bundle_dir);
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");

    // `non-directory path`, with and without `--quiet`.
    for options in [
        &["--format", "json"][..],
        &["--format", "json", "--quiet"][..],
    ] {
        let output = run_spelled(Spelling::Flag, &readme, options);
        let error = assert_json_error(&output, "bundle_not_directory");
        assert_eq!(error["error"]["path"], readme.to_string_lossy().as_ref());
    }
    let positional = run_spelled(Spelling::Positional, &readme, &["--format=json"]);
    assert_json_error(&positional, "bundle_not_directory");

    // `missing path` with `--bundle <path>` (the existing run is positional).
    let missing = temp.child("no-such-bundle");
    let missing_output = run_spelled(Spelling::Flag, &missing, &["--format", "json"]);
    let missing_error = assert_json_error(&missing_output, "bundle_not_found");
    assert_eq!(
        missing_error["error"]["path"],
        missing.to_string_lossy().as_ref()
    );

    // `conflicting --bundle and positional <bundle>`, with and without `--quiet`.
    for extra in [&[][..], &["--quiet"][..]] {
        let mut args: Vec<&OsStr> = vec![
            OsStr::new("deadlinks"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            bundle_dir.as_os_str(),
        ];
        args.extend(extra.iter().map(OsStr::new));
        let output = run_okfq(args, None);
        let error = assert_json_error(&output, "usage");
        assert!(
            error["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("cannot specify both --bundle"))
        );
    }

    // A repeated `--format` after `--format json` is an exit-`2` error written as `JSON error object`.
    let repeated = run_okfq(
        [
            OsStr::new("deadlinks"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--format"),
            OsStr::new("json"),
            bundle_dir.as_os_str(),
        ],
        None,
    );
    assert_json_error(&repeated, "usage");
}

/// `JSON error object` for `omitted (unresolvable current working directory)`. Nearest existing
/// run: `omitted_bundle_with_removed_current_working_directory_exits_2` (`text`).
#[cfg(unix)]
#[test]
fn removed_current_working_directory_emits_json_error_object_with_format_json() {
    let temp = TempDir::new("deadlinks-removed-cwd-json");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" deadlinks --format json"#)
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
    assert_json_error(&output, "current_dir_unresolvable");
}
