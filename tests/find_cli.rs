//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq find [--bundle <path> | <bundle>] [--tag <tag>]... [--type <type>]... [--where <field=value>]... [--match <pattern> [--regex]] [--status <status>]... [--trust <tier>] [--stale] [--list-types]`.
//!
//! Verifies every expected-value row in `docs/behaviors/find.md`, every scenario in
//! `docs/use-cases/find-concepts.md`, every requirement (`REQ-FIND-01` through `REQ-FIND-09`),
//! operational and usage/query errors, strictly read-only repeatable execution, and this
//! repository's `docs/` bundle.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::{OsStr, OsString};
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

fn run_find_bundle(bundle: &Path, filter_args: &[&str]) -> CliOutput {
    let mut args: Vec<OsString> = vec![
        OsString::from("find"),
        OsString::from("--bundle"),
        bundle.as_os_str().to_os_string(),
    ];
    args.extend(filter_args.iter().map(OsString::from));
    run_okfq(args, None)
}

fn run_find_omitted(cwd: &Path, filter_args: &[&str]) -> CliOutput {
    let mut args: Vec<&str> = vec!["find"];
    args.extend_from_slice(filter_args);
    run_okfq(args, Some(cwd))
}

fn assert_no_concept_paths(output: &CliOutput) {
    assert_no_output_with_summary(output, "okfq find: 0 results\n");
}

fn assert_no_types(output: &CliOutput) {
    assert_no_output_with_summary(output, "okfq find: 0 types (0 concepts)\n");
}

fn assert_no_output_with_summary(output: &CliOutput, expected_summary: &str) {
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
        output.stderr, expected_summary,
        "expected exact zero-result stderr summary, got {:?}",
        output.stderr
    );
}

fn assert_sorted_concept_paths(output: &CliOutput, expected_paths: &[&str]) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr,
        format!(
            "okfq find: {}\n",
            counted(expected_paths.len(), "result", "results")
        ),
        "expected exact stderr summary on matching concepts, got {:?}",
        output.stderr
    );
    let expected_stdout = if expected_paths.is_empty() {
        String::new()
    } else {
        format!("{}\n", expected_paths.join("\n"))
    };
    assert_eq!(
        output.stdout, expected_stdout,
        "expected LF-terminated sorted concept paths"
    );
}

fn assert_empty_with_notes(output: &CliOutput, expected_notes: &[&str]) {
    assert_empty_with_notes_and_summary(output, expected_notes, "okfq find: 0 results");
}

fn assert_empty_with_notes_and_summary(
    output: &CliOutput,
    expected_notes: &[&str],
    expected_summary: &str,
) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "expected empty stdout on absent filter value note, got {:?}",
        output.stdout
    );
    let expected_stderr = format!("{}\n{expected_summary}\n", expected_notes.join("\n"));
    assert_eq!(
        output.stderr, expected_stderr,
        "expected exact LF-terminated stderr note(s) followed by summary"
    );
}

fn type_lines(counts: &std::collections::BTreeMap<String, usize>) -> Vec<String> {
    counts
        .iter()
        .map(|(kind, count)| format!("{kind}\t{count}"))
        .collect()
}

/// Builds the `--list-types` summary from `<type>\t<count>` lines.
fn list_types_summary_from_lines(lines: &[impl std::borrow::Borrow<str>]) -> String {
    let concepts: usize = lines
        .iter()
        .map(|line| {
            let (_, count) = line
                .borrow()
                .rsplit_once('\t')
                .expect("type line has a tab");
            count.parse::<usize>().expect("type count is decimal")
        })
        .sum();
    format!(
        "okfq find: {} ({})\n",
        counted(lines.len(), "type", "types"),
        counted(concepts, "concept", "concepts")
    )
}

fn assert_sorted_lines(output: &CliOutput, expected_lines: &[impl std::borrow::Borrow<str>]) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr,
        list_types_summary_from_lines(expected_lines),
        "expected exact stderr summary, got {:?}",
        output.stderr
    );
    let expected_stdout = if expected_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", expected_lines.join("\n"))
    };
    assert_eq!(
        output.stdout, expected_stdout,
        "expected exact LF-terminated stdout lines"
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
        "operational error must emit no concept paths on stdout, got {:?}",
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

fn assert_explicit_matches_omitted(bundle: &Path, filter_args: &[&str]) -> CliOutput {
    let before = fingerprint_tree(bundle);
    let explicit = run_find_bundle(bundle, filter_args);
    let omitted = run_find_omitted(bundle, filter_args);
    let after = fingerprint_tree(bundle);

    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);
    assert_eq!(
        after, before,
        "okfq find must be strictly read-only and never mutate the bundle"
    );
    explicit
}

// -----------------------------------------------------------------------------
// Operational errors: bundle path & filesystem I/O (Exit status 2, REQ-FIND-01,
// REQ-FIND-06)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("find-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    assert_operational_error(
        &run_find_bundle(&missing, &[]),
        &["--bundle path", &missing_str],
    );

    let mut eq_arg = OsString::from("--bundle=");
    eq_arg.push(&missing);
    assert_operational_error(
        &run_okfq([OsStr::new("find"), eq_arg.as_os_str()], None),
        &["--bundle path", &missing_str],
    );
}

#[test]
fn non_directory_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("find-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    assert_operational_error(
        &run_find_bundle(&readme, &[]),
        &["--bundle path", &readme_str],
    );
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2() {
    let temp = TempDir::new("find-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" find"#)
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

    // 1. Unreadable explicit `--bundle <path>`.
    {
        let temp = TempDir::new("find-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_find_bundle(&bundle_dir, &[]),
            &["--bundle path", &bundle_str],
        );
    }

    // 2. Unreadable in-bundle `.md` file names both `--bundle path` and failing bundle-relative
    //    file path for explicit and omitted `--bundle` invocations.
    {
        let temp = TempDir::new("find-unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("concepts/locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_find_bundle(&bundle_dir, &[]),
            &[&bundle_str, "concepts/locked.md"],
        );
        assert_operational_error(&run_find_omitted(&bundle_dir, &[]), &["concepts/locked.md"]);
    }

    // 3. Inaccessible current working directory when `--bundle` is omitted.
    {
        let temp = TempDir::new("find-inaccessible-cwd");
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
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" find"#)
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
fn non_utf8_markdown_file_exits_2_naming_bundle_and_relative_path() {
    let temp = TempDir::new("find-non-utf8");
    let bundle_dir = temp.child("bundle");
    let bad_md = bundle_dir.join("concepts/bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bundle_str = bundle_dir.display().to_string();

    assert_operational_error(
        &run_find_bundle(&bundle_dir, &[]),
        &[&bundle_str, "concepts/bad.md", "UTF-8"],
    );
    assert_operational_error(
        &run_find_omitted(&bundle_dir, &[]),
        &["concepts/bad.md", "UTF-8"],
    );
}

// -----------------------------------------------------------------------------
// Operational errors: invalid filter arguments & CLI usage (Exit status 2,
// REQ-FIND-04, REQ-FIND-06)
// -----------------------------------------------------------------------------

#[test]
fn invalid_filter_arguments_exit_2_from_cli_alone_for_explicit_and_omitted_bundle() {
    let temp = TempDir::new("find-invalid-filters");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("concepts/item.md"),
        "---\ntype: Concept\ntags: [okfq]\n---\n\n# Item\n",
    );

    let cases: &[(&[&str], &[&str])] = &[
        // invalid --where (no '=', empty field, empty dot segment)
        (&["--where", "x-owner"], &["--where", "x-owner"]),
        (&["--where=x-owner"], &["--where", "x-owner"]),
        (&["--where", ""], &["--where"]),
        (&["--where="], &["--where"]),
        (&["--where", "=value"], &["--where", "=value"]),
        (&["--where", ".owner=team-a"], &["--where", ".owner=team-a"]),
        (
            &["--where", "generated.=agent/1"],
            &["--where", "generated.=agent/1"],
        ),
        (&["--where", "a..b=1"], &["--where", "a..b=1"]),
        // --regex without --match
        (&["--regex"], &["--regex", "--match"]),
        // invalid regex
        (
            &["--match", "(unclosed", "--regex"],
            &["--match", "--regex", "(unclosed"],
        ),
        (
            &["--regex", "--match=[bad"],
            &["--match", "--regex", "[bad"],
        ),
        // invalid --trust
        (&["--trust", "verified"], &["--trust", "verified"]),
        (&["--trust=Human-Reviewed"], &["--trust", "Human-Reviewed"]),
        (&["--trust", ""], &["--trust"]),
        // invalid usage (unknown flags including --now, missing values, duplicates, positional)
        (&["--now", "2026-01-01T00:00:00Z"], &["--now"]),
        (&["--check"], &["--check"]),
        (&["--json"], &["--json"]),
        (&["--regex=true"], &["--regex=true"]),
        (&["--stale=true"], &["--stale=true"]),
        (&["--list-types=true"], &["--list-types=true"]),
        (&["--tag"], &["--tag"]),
        (&["--type"], &["--type"]),
        (&["--where"], &["--where"]),
        (&["--match"], &["--match"]),
        (&["--status"], &["--status"]),
        (&["--trust"], &["--trust"]),
        (&["--match", "a", "--match", "b"], &["--match"]),
        (&["--regex", "--regex"], &["--regex"]),
        (
            &["--trust", "unverified", "--trust=human-reviewed"],
            &["--trust"],
        ),
        (&["--stale", "--stale"], &["--stale"]),
        (&["--list-types", "--list-types"], &["--list-types"]),
    ];

    let before = fingerprint_tree(&bundle_dir);
    for (filter_args, expected_needles) in cases {
        let explicit = run_find_bundle(&bundle_dir, filter_args);
        assert_operational_error(&explicit, expected_needles);

        let omitted = run_find_omitted(&bundle_dir, filter_args);
        assert_operational_error(&omitted, expected_needles);
    }

    // Extra positional argument (`docs extra-positional`) produces a two-line usage diagnostic.
    let extra_pos = run_find_omitted(&bundle_dir, &["docs", "extra-positional"]);
    assert_operational_error(
        &extra_pos,
        &[
            "extra-positional",
            "at most one <bundle>",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_eq!(extra_pos.stderr.lines().count(), 2);

    // Passing both `--bundle` and a positional `<bundle>` produces a two-line usage diagnostic.
    for args in [
        vec![
            OsStr::new("find"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("extra-positional"),
        ],
        vec![
            OsStr::new("find"),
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

    // Duplicate `--bundle` and missing `--bundle` value on `find`.
    assert_operational_error(
        &run_okfq(["find", "--bundle"], None),
        &["missing value", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["find", "--bundle", "a", "--bundle=b"], None),
        &["duplicate", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["find", "--bundle", ""], None),
        &["--bundle path"],
    );

    // Find-only flags are rejected by deadlinks, validate, and format without regressing them.
    for subcommand in ["deadlinks", "validate", "format"] {
        for flag in [
            "--tag",
            "--type",
            "--where",
            "--match",
            "--regex",
            "--status",
            "--trust",
            "--stale",
            "--list-types",
        ] {
            assert_operational_error(
                &run_okfq([subcommand, flag], None),
                &["unexpected argument", flag],
            );
        }
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[cfg(unix)]
#[test]
fn non_utf8_find_filter_values_exit_2_without_panicking() {
    use std::os::unix::ffi::OsStrExt;

    let temp = TempDir::new("find-non-utf8-args");
    let raw_value = OsStr::from_bytes(b"bad-\xff-value");

    for flag in [
        "--tag", "--type", "--where", "--match", "--status", "--trust",
    ] {
        let output = run_okfq(
            [
                OsStr::new("find"),
                OsStr::new("--bundle"),
                temp.path().as_os_str(),
                OsStr::new(flag),
                raw_value,
            ],
            None,
        );
        assert_operational_error(&output, &[flag, "non-UTF-8"]);
    }
}

// -----------------------------------------------------------------------------
// Unfiltered discovery, scope exclusions, traversal boundary, and malformed
// frontmatter skipping (Exit status 0, REQ-FIND-01, REQ-FIND-02, REQ-FIND-05)
// -----------------------------------------------------------------------------

#[test]
fn no_concepts_empty_and_non_concept_only_bundles_exit_0_with_empty_stdout() {
    // Empty directory (explicit and omitted).
    let empty_temp = TempDir::new("find-empty");
    assert_no_concept_paths(&assert_explicit_matches_omitted(empty_temp.path(), &[]));

    // Directory containing only excluded / non-concept / malformed files.
    let temp = TempDir::new("find-non-concepts-only");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    write_file(
        &outside_dir.join("ext-concept.md"),
        "---\ntype: Concept\ntitle: External\n---\n",
    );

    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Concept\n---\n# Root Index\n",
    );
    write_file(
        &bundle_dir.join("sub/index.md"),
        "---\ntype: Concept\n---\n# Sub Index\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "---\ntype: Concept\n---\n# Root Log\n",
    );
    write_file(
        &bundle_dir.join("sub/log.md"),
        "---\ntype: Concept\n---\n# Sub Log\n",
    );
    write_file(&bundle_dir.join("README.md"), "# Plain Readme\n");
    write_file(
        &bundle_dir.join("notes/no-type.md"),
        "---\ntitle: Notes\n---\nBody\n",
    );
    write_file(
        &bundle_dir.join("notes/null-type.md"),
        "---\ntype: null\n---\nBody\n",
    );
    write_file(
        &bundle_dir.join("notes/empty-type.md"),
        "---\ntype: \"\"\n---\nBody\n",
    );
    write_file(
        &bundle_dir.join("assets/diagram.png"),
        [0x89_u8, 0x50, 0x4e, 0x47],
    );
    write_file(
        &bundle_dir.join("assets/UPPER.MD"),
        "---\ntype: Concept\n---\n",
    );
    write_file(
        &bundle_dir.join(".hidden/concept.md"),
        "---\ntype: Concept\n---\n",
    );
    write_file(&bundle_dir.join(".dot.md"), "---\ntype: Concept\n---\n");
    write_file(
        &bundle_dir.join("broken/unclosed.md"),
        "---\ntype: Concept\n# Unclosed\n",
    );
    write_file(
        &bundle_dir.join("broken/invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &bundle_dir.join("broken/dup.md"),
        "---\ntype: A\ntype: B\n---\n",
    );
    write_file(&bundle_dir.join("broken/seq.md"), "---\n- item\n---\n");

    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("ext-concept.md"),
            &bundle_dir.join("ext-concept.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    }

    assert_no_concept_paths(&assert_explicit_matches_omitted(&bundle_dir, &[]));
}

#[test]
fn unfiltered_lists_sorted_concepts_excluding_reserved_non_concepts_dot_paths_symlinks_and_malformed()
 {
    let temp = TempDir::new("find-scope-and-sorting");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    // Matching concepts spanning ASCII case, `-` vs `/`, Unicode code points, and CRLF.
    write_file(
        &bundle_dir.join("z/last.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n\n# Last\n",
    );
    write_file(
        &bundle_dir.join("a/first.md"),
        "---\r\ntype: Concept\r\ntags: [marketing]\r\n---\r\n\r\n# First\r\n",
    );
    write_file(
        &bundle_dir.join("a-b/hyphen.md"),
        "---\ntype: Concept\n---\n",
    );
    write_file(&bundle_dir.join("B/upper.md"), "---\ntype: Concept\n---\n");
    write_file(
        &bundle_dir.join("\u{65e5}\u{672c}\u{8a9e}.md"),
        "---\ntype: Concept\n---\n",
    );

    // Excluded files whose content would otherwise match `--tag marketing`.
    write_file(
        &bundle_dir.join("index.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("sub/index.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("README.md"),
        "# Readme mentioning marketing\n",
    );
    write_file(
        &bundle_dir.join("notes/non-concept.md"),
        "---\ntitle: Note\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("assets/marketing.txt"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("assets/MARKETING.MD"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );

    // Excluded dot-paths (including invalid UTF-8 / malformed files never read).
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(&bundle_dir.join(".hidden/non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("a/.hidden.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );

    // Malformed frontmatter files whose raw text would otherwise match `--tag marketing`.
    write_file(
        &bundle_dir.join("broken/unclosed.md"),
        "---\ntype: Concept\ntags: [marketing]\n# unclosed\n",
    );
    write_file(
        &bundle_dir.join("broken/invalid-yaml.md"),
        "---\ntype: [unclosed\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("broken/dup-key.md"),
        "---\ntype: Concept\ntype: Duplicate\ntags: [marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("broken/non-mapping.md"),
        "---\n- marketing\n---\n",
    );

    // External-target symbolic links (including invalid UTF-8 never read).
    write_file(
        &outside_dir.join("external.md"),
        "---\ntype: Concept\ntags: [marketing]\n---\n",
    );
    write_file(&outside_dir.join("bad.md"), [0xff_u8, 0xfe]);
    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("external.md"),
            &bundle_dir.join("ext-file.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    }

    let expected_all = &[
        "B/upper.md",
        "a-b/hyphen.md",
        "a/first.md",
        "z/last.md",
        "\u{65e5}\u{672c}\u{8a9e}.md",
    ];
    let out_all = assert_explicit_matches_omitted(&bundle_dir, &[]);
    assert_sorted_concept_paths(&out_all, expected_all);

    // Also check `--bundle .` and `--bundle=<path>` equivalence.
    assert_sorted_concept_paths(
        &run_okfq(["find", "--bundle", "."], Some(&bundle_dir)),
        expected_all,
    );
    let mut eq_bundle = OsString::from("--bundle=");
    eq_bundle.push(&bundle_dir);
    assert_sorted_concept_paths(
        &run_okfq([OsStr::new("find"), eq_bundle.as_os_str()], None),
        expected_all,
    );

    // Matching concepts with malformed frontmatter + `--tag`.
    let out_tag_match = assert_explicit_matches_omitted(&bundle_dir, &["--tag", "marketing"]);
    assert_sorted_concept_paths(&out_tag_match, &["a/first.md", "z/last.md"]);

    // No matching concepts with malformed frontmatter + `--tag`.
    let out_tag_none = assert_explicit_matches_omitted(&bundle_dir, &["--tag", "retired"]);
    assert_no_concept_paths(&out_tag_none);
}

// -----------------------------------------------------------------------------
// Individual filter flags (REQ-FIND-03, REQ-FIND-04, REQ-FIND-05)
// -----------------------------------------------------------------------------

#[test]
fn tag_filter_applies_and_case_sensitivity_and_no_comma_splitting() {
    let temp = TempDir::new("find-tag");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("both.md"),
        "---\ntype: Concept\ntags:\n  - marketing\n  - growth\n---\n",
    );
    write_file(
        &bundle_dir.join("scalar.md"),
        "---\ntype: Concept\ntags: marketing\n---\n",
    );
    write_file(
        &bundle_dir.join("comma.md"),
        "---\ntype: Concept\ntags: \"marketing, growth\"\n---\n",
    );
    write_file(
        &bundle_dir.join("wrong-case.md"),
        "---\ntype: Concept\ntags: [Marketing]\n---\n",
    );
    write_file(
        &bundle_dir.join("absent.md"),
        "---\ntype: Concept\ntags: []\n---\n",
    );
    write_file(
        &bundle_dir.join("null-tags.md"),
        "---\ntype: Concept\ntags: null\n---\n",
    );
    write_file(
        &bundle_dir.join("empty-tags.md"),
        "---\ntype: Concept\ntags: \"\"\n---\n",
    );

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--tag", "marketing"]),
        &["both.md", "scalar.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--tag=marketing", "--tag", "growth"]),
        &["both.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--tag", "marketing, growth"]),
        &["comma.md"],
    );
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--tag", "marketing", "--tag", "retired"],
    ));
}

#[test]
fn type_filter_applies_or_and_accepts_unknown_types() {
    let temp = TempDir::new("find-type");
    let bundle_dir = temp.child("docs");

    write_file(&bundle_dir.join("a.md"), "---\ntype: Behavior\n---\n");
    write_file(&bundle_dir.join("b.md"), "---\ntype: Rule\n---\n");
    write_file(&bundle_dir.join("c.md"), "---\ntype: CustomMetric\n---\n");
    write_file(&bundle_dir.join("d.md"), "---\ntype: behavior\n---\n");

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--type", "Behavior", "--type=Rule"]),
        &["a.md", "b.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--type=CustomMetric"]),
        &["c.md"],
    );
    assert_empty_with_notes(
        &assert_explicit_matches_omitted(&bundle_dir, &["--type", "Actor"]),
        &["note: no concept has type 'Actor'; see 'okfq find --list-types'."],
    );
}

#[test]
fn where_filter_supports_nested_paths_extensions_equals_in_value_scalars_lists_and_raw_status() {
    let temp = TempDir::new("find-where");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("rich.md"),
        "\
---
type: Behavior
x-owner: team-a
x-query: \"a=1&b=2\"
x-enabled: True
x-count: 0x10
x-ratio: 0.5
x-date: 2026-06-30
x-list: [alpha, 42, false]
x-empty: \"\"
x-null: null
x-empty-list: []
generated:
  by: agent/1
  meta:
    env: prod
---
",
    );
    write_file(
        &bundle_dir.join("other.md"),
        "---\ntype: Behavior\nx-owner: team-b\ngenerated: agent/1\n---\n",
    );

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            &["--where", "x-owner=team-a", "--where=generated.by=agent/1"],
        ),
        &["rich.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--where", "x-query=a=1&b=2"]),
        &["rich.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--where", "generated.meta.env=prod"]),
        &["rich.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            &[
                "--where",
                "x-enabled=true",
                "--where",
                "x-count=16",
                "--where",
                "x-ratio=0.5",
                "--where",
                "x-date=2026-06-30",
                "--where",
                "x-list=42",
                "--where",
                "x-list=false",
            ],
        ),
        &["rich.md"],
    );
    // Mapping target does not match scalar predicate, whereas scalar `generated` does.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--where", "generated=agent/1"]),
        &["other.md"],
    );
    // Absent / null / empty values and raw `--where status=stable` (no default-to-stable) do not match.
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--where", "x-owner=nobody"],
    ));
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--where", "status=stable"],
    ));
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--where", "x-empty="],
    ));
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--where", "x-null=null"],
    ));
}

#[test]
fn match_and_regex_filters_search_title_description_and_body_independently() {
    let temp = TempDir::new("find-match");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("in-title.md"),
        "---\ntype: Behavior\ntitle: deadlinks check\ndescription: Inspects links\n---\nPlain body.\n",
    );
    write_file(
        &bundle_dir.join("in-desc.md"),
        "---\ntype: Behavior\ntitle: Other\ndescription: Finds Deadlink targets\n---\nPlain body.\n",
    );
    write_file(
        &bundle_dir.join("in-body.md"),
        "---\ntype: Behavior\ntitle: Alpha\ndescription: Beta\n---\nLiteral a[0-9]+ body text.\n",
    );
    write_file(
        &bundle_dir.join("only-other-fm.md"),
        "---\ntype: DeadlinkType\ntags: [deadlinks]\nx-note: deadlinks\n---\nUnrelated body.\n",
    );

    // Case-insensitive substring across title, description, body; other frontmatter keys excluded.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--match", "DEADLINK"]),
        &["in-desc.md", "in-title.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--match=A[0-9]+"]),
        &["in-body.md"],
    );
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--match", "zzz-not-present"],
    ));
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--match", "Alpha Beta"],
    ));

    // Regex matching: case-sensitive by default, supports inline `(?i)`, `--regex` in any order.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--match", "^dead[a-z]+", "--regex"]),
        &["in-title.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--regex", "--match=(?i)deadlink"]),
        &["in-desc.md", "in-title.md"],
    );
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--match", "^zzz", "--regex"],
    ));
}

#[test]
fn status_filter_defaults_absent_to_stable_and_retains_unknown_raw_values() {
    let temp = TempDir::new("find-status");
    let bundle_dir = temp.child("docs");

    write_file(&bundle_dir.join("absent.md"), "---\ntype: Concept\n---\n");
    write_file(
        &bundle_dir.join("null.md"),
        "---\ntype: Concept\nstatus: null\n---\n",
    );
    write_file(
        &bundle_dir.join("empty.md"),
        "---\ntype: Concept\nstatus: \"\"\n---\n",
    );
    write_file(
        &bundle_dir.join("explicit-stable.md"),
        "---\ntype: Concept\nstatus: stable\n---\n",
    );
    write_file(
        &bundle_dir.join("draft.md"),
        "---\ntype: Concept\nstatus: draft\n---\n",
    );
    write_file(
        &bundle_dir.join("deprecated.md"),
        "---\ntype: Concept\nstatus: deprecated\n---\n",
    );
    write_file(
        &bundle_dir.join("custom.md"),
        "---\ntype: Concept\nstatus: retired\n---\n",
    );

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status", "stable"]),
        &["absent.md", "empty.md", "explicit-stable.md", "null.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status=draft"]),
        &["draft.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status", "deprecated"]),
        &["deprecated.md"],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status", "retired"]),
        &["custom.md"],
    );
    assert_empty_with_notes(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status", "archived"]),
        &[
            "note: no concept has status 'archived'; known values are 'draft', 'stable', 'deprecated'.",
        ],
    );

    // Repeated `--status` values combine with OR; each distinct absent value gets its own note.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--status", "stable", "--status=draft"]),
        &[
            "absent.md",
            "draft.md",
            "empty.md",
            "explicit-stable.md",
            "null.md",
        ],
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            &["--status", "draft", "--status", "retired"],
        ),
        &["custom.md", "draft.md"],
    );
    let mixed_status = assert_explicit_matches_omitted(
        &bundle_dir,
        &["--status", "draft", "--status", "archived"],
    );
    assert_eq!(mixed_status.code, Some(0));
    assert_eq!(mixed_status.stdout, "draft.md\n");
    assert_eq!(
        mixed_status.stderr,
        "note: no concept has status 'archived'; known values are 'draft', 'stable', 'deprecated'.\nokfq find: 1 result\n"
    );
    assert_empty_with_notes(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            &[
                "--status",
                "archived",
                "--status=unknownx",
                "--status",
                "archived",
            ],
        ),
        &[
            "note: no concept has status 'archived'; known values are 'draft', 'stable', 'deprecated'.",
            "note: no concept has status 'unknownx'; known values are 'draft', 'stable', 'deprecated'.",
        ],
    );

    // Omitted `--status` includes every status value.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &[]),
        &[
            "absent.md",
            "custom.md",
            "deprecated.md",
            "draft.md",
            "empty.md",
            "explicit-stable.md",
            "null.md",
        ],
    );
}

// Extends trust_filter_covers_all_three_tiers_and_stale_verification_only.
#[test]
fn trust_filter_treats_unknown_actor_scheme_as_non_human() {
    let temp = TempDir::new("find-trust-unknown-scheme");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("m-unknown-scheme.md"),
        "---\ntype: Concept\nverified:\n  by: bot:1\n  at: 2026-06-30\n---\n",
    );

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "machine-confirmed"]),
        &["m-unknown-scheme.md"],
    );
    assert_empty_with_notes(
        &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "human-reviewed"]),
        &[
            "note: no concept has trust 'human-reviewed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
        ],
    );
}

#[test]
fn trust_filter_covers_all_three_tiers_and_stale_verification_only() {
    // 1. Mixed bundle covering all three trust tiers (matching concepts).
    {
        let temp = TempDir::new("find-trust-mixed");
        let bundle_dir = temp.child("docs");

        write_file(&bundle_dir.join("u-none.md"), "---\ntype: Concept\n---\n");
        write_file(
            &bundle_dir.join("u-bad-gen.md"),
            "---\ntype: Concept\ngenerated:\n  by: agent/1\n  at: invalid\nverified:\n  - by: human:alice\n    at: 2026-06-30\n---\n",
        );
        write_file(
            &bundle_dir.join("m-team.md"),
            "---\ntype: Concept\nverified:\n  by: team:platform\n  at: 2026-06-30\n---\n",
        );
        write_file(
            &bundle_dir.join("m-process-after-stale-human.md"),
            "\
---
type: Concept
generated:
  by: agent/2.0
  at: \"2026-06-30T12:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-06-29T12:00:00Z\"
  - by: process:ci
    at: \"2026-06-30T21:00:00+09:00\"
---
",
        );
        write_file(
            &bundle_dir.join("h-bare.md"),
            "---\ntype: Concept\nverified:\n  by: human:alice\n  at: 2026-06-30\n---\n",
        );
        write_file(
            &bundle_dir.join("h-list.md"),
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: \"2026-06-30T00:00:00Z\"
verified:
  - by: agent/1.0
    at: 2026-06-30
  - by: human:bob
    at: \"2026-06-30T09:00:00+09:00\"
---
",
        );

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "unverified"]),
            &["u-bad-gen.md", "u-none.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust=machine-confirmed"]),
            &["m-process-after-stale-human.md", "m-team.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "human-reviewed"]),
            &["h-bare.md", "h-list.md"],
        );
    }

    // 2. No matching concepts for each trust tier (valid tier absent in bundle -> stderr note).
    {
        let temp = TempDir::new("find-trust-no-unverified-or-machine");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("h.md"),
            "---\ntype: Concept\nverified:\n  by: human:alice\n  at: 2026-06-30\n---\n",
        );
        assert_empty_with_notes(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "unverified"]),
            &[
                "note: no concept has trust 'unverified'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
            ],
        );
        assert_empty_with_notes(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "machine-confirmed"]),
            &[
                "note: no concept has trust 'machine-confirmed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
            ],
        );
    }
    {
        let temp = TempDir::new("find-trust-no-human");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("m.md"),
            "---\ntype: Concept\nverified:\n  by: team:qa\n  at: 2026-06-30\n---\n",
        );
        assert_empty_with_notes(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "human-reviewed"]),
            &[
                "note: no concept has trust 'human-reviewed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
            ],
        );
    }

    // 3. Stale verification only (`verified[].at < generated.at`, including `human:alice`):
    //    matches `--trust unverified` and yields zero matches with stderr notes for
    //    `machine-confirmed` and `human-reviewed`.
    {
        let temp = TempDir::new("find-trust-stale-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("stale-human.md"),
            "\
---
type: Concept
generated:
  by: agent/2.0
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-06-30T13:59:59Z\"
---
",
        );
        write_file(
            &bundle_dir.join("stale-machine.md"),
            "\
---
type: Concept
generated:
  by: agent/2.0
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: agent/1.0
    at: 2026-06-30
---
",
        );

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "unverified"]),
            &["stale-human.md", "stale-machine.md"],
        );
        assert_empty_with_notes(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "machine-confirmed"]),
            &[
                "note: no concept has trust 'machine-confirmed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
            ],
        );
        assert_empty_with_notes(
            &assert_explicit_matches_omitted(&bundle_dir, &["--trust", "human-reviewed"]),
            &[
                "note: no concept has trust 'human-reviewed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
            ],
        );
    }
}

#[test]
fn stale_filter_covers_matching_fresh_only_and_malformed_stale_after_only() {
    // 1. Matching concepts: past `stale_after` matches; far-future and absent/null/empty do not.
    {
        let temp = TempDir::new("find-stale-matching");
        let bundle_dir = temp.child("docs");

        write_file(
            &bundle_dir.join("past-date.md"),
            "---\ntype: Concept\nstale_after: 2000-01-01\n---\n",
        );
        write_file(
            &bundle_dir.join("past-tz.md"),
            "---\ntype: Concept\nstale_after: \"2000-01-01T09:00:00+09:00\"\n---\n",
        );
        write_file(
            &bundle_dir.join("future-date.md"),
            "---\ntype: Concept\nstale_after: 2999-12-31\n---\n",
        );
        write_file(&bundle_dir.join("absent.md"), "---\ntype: Concept\n---\n");
        write_file(
            &bundle_dir.join("null.md"),
            "---\ntype: Concept\nstale_after: null\n---\n",
        );
        write_file(
            &bundle_dir.join("empty.md"),
            "---\ntype: Concept\nstale_after: \"\"\n---\n",
        );
        write_file(
            &bundle_dir.join("empty-list.md"),
            "---\ntype: Concept\nstale_after: []\n---\n",
        );

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--stale"]),
            &["past-date.md", "past-tz.md"],
        );
    }

    // 2. No matching concepts: only future or absent `stale_after`.
    {
        let temp = TempDir::new("find-stale-none");
        let bundle_dir = temp.child("docs");

        write_file(
            &bundle_dir.join("future.md"),
            "---\ntype: Concept\nstale_after: \"2999-12-31T23:59:59Z\"\n---\n",
        );
        write_file(&bundle_dir.join("absent.md"), "---\ntype: Concept\n---\n");

        assert_no_concept_paths(&assert_explicit_matches_omitted(&bundle_dir, &["--stale"]));
    }

    // 3. Malformed `stale_after` only: never treated as fresh (explicit and omitted).
    {
        let temp = TempDir::new("find-stale-malformed-only");
        let bundle_dir = temp.child("docs");

        write_file(
            &bundle_dir.join("malformed-text.md"),
            "---\ntype: Concept\nstale_after: next-tuesday\n---\n",
        );
        write_file(
            &bundle_dir.join("malformed-no-tz.md"),
            "---\ntype: Concept\nstale_after: \"2999-06-30T14:00:00\"\n---\n",
        );
        write_file(
            &bundle_dir.join("malformed-calendar.md"),
            "---\ntype: Concept\nstale_after: \"2026-02-30\"\n---\n",
        );
        write_file(
            &bundle_dir.join("future.md"),
            "---\ntype: Concept\nstale_after: 2999-12-31\n---\n",
        );
        write_file(&bundle_dir.join("absent.md"), "---\ntype: Concept\n---\n");

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, &["--stale"]),
            &[
                "malformed-calendar.md",
                "malformed-no-tz.md",
                "malformed-text.md",
            ],
        );
    }
}

// -----------------------------------------------------------------------------
// Combined filters, read-only repeatability, and repository `docs/` bundle
// (REQ-FIND-03, REQ-FIND-04, REQ-FIND-05, REQ-FIND-07)
// -----------------------------------------------------------------------------

#[test]
fn combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged() {
    let temp = TempDir::new("find-combined");
    let bundle_dir = temp.child("docs");

    // Matches every filter.
    write_file(
        &bundle_dir.join("b/match-behavior.md"),
        "\
---
type: Behavior
title: Find Command
tags: [marketing, growth]
x-owner: team-a
generated:
  by: agent/1
  at: \"2026-01-01T00:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-01-02T00:00:00Z\"
stale_after: 2000-01-01
---

# Find

Filters concepts by deadlinks or metadata.
",
    );
    write_file(
        &bundle_dir.join("a/match-rule.md"),
        "\
---
type: Rule
title: Rule
description: Covers DEADLINKS checks
tags: [marketing, growth, extra]
x-owner: team-a
status: stable
generated:
  by: agent/1
verified:
  by: human:bob
  at: 2026-01-01
stale_after: invalid-timestamp
---
",
    );

    // Partial matches failing exactly one predicate each.
    write_file(
        &bundle_dir.join("partial-missing-tag.md"),
        "\
---
type: Behavior
title: deadlinks
tags: [marketing]
x-owner: team-a
verified:
  by: human:alice
  at: 2026-01-01
stale_after: 2000-01-01
---
",
    );
    write_file(
        &bundle_dir.join("partial-wrong-status.md"),
        "\
---
type: Behavior
title: deadlinks
tags: [marketing, growth]
x-owner: team-a
status: draft
verified:
  by: human:alice
  at: 2026-01-01
stale_after: 2000-01-01
---
",
    );
    write_file(
        &bundle_dir.join("partial-wrong-trust.md"),
        "\
---
type: Behavior
title: deadlinks
tags: [marketing, growth]
x-owner: team-a
verified:
  by: team:qa
  at: 2026-01-01
stale_after: 2000-01-01
---
",
    );
    write_file(
        &bundle_dir.join("partial-fresh.md"),
        "\
---
type: Behavior
title: deadlinks
tags: [marketing, growth]
x-owner: team-a
verified:
  by: human:alice
  at: 2026-01-01
stale_after: 2999-12-31
---
",
    );
    write_file(
        &bundle_dir.join("none.md"),
        "---\ntype: Actor\ntitle: Developer\n---\n",
    );

    let combined_args = &[
        "--tag",
        "marketing",
        "--tag",
        "growth",
        "--type",
        "Behavior",
        "--type",
        "Rule",
        "--where",
        "x-owner=team-a",
        "--match",
        "deadlinks",
        "--status",
        "stable",
        "--trust",
        "human-reviewed",
        "--stale",
    ];

    let before = fingerprint_tree(&bundle_dir);
    let first = assert_explicit_matches_omitted(&bundle_dir, combined_args);
    let second = assert_explicit_matches_omitted(&bundle_dir, combined_args);
    let after = fingerprint_tree(&bundle_dir);

    assert_sorted_concept_paths(&first, &["a/match-rule.md", "b/match-behavior.md"]);
    assert_eq!(first.code, second.code);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
    assert_eq!(
        after, before,
        "repeated okfq find invocations must leave the bundle completely unchanged"
    );

    // Combined filters with no matching concepts (explicit and omitted).
    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--tag", "marketing", "--type", "Actor"],
    ));
}

#[test]
fn repository_docs_bundle_succeeds_for_unfiltered_and_filtered_explicit_and_omitted_invocations() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    // 1. Unfiltered `okfq find --bundle docs` matches omitted `--bundle` with cwd `docs`.
    let explicit_all = run_okfq(["find", "--bundle", "docs"], Some(&repo_root));
    let omitted_all = run_find_omitted(&docs_dir, &[]);
    assert_eq!(explicit_all.code, Some(0));
    let all_paths: Vec<&str> = explicit_all.stdout.lines().collect();
    assert_eq!(
        explicit_all.stderr,
        format!("okfq find: {} results\n", all_paths.len())
    );
    assert_eq!(explicit_all.code, omitted_all.code);
    assert_eq!(explicit_all.stdout, omitted_all.stdout);
    assert_eq!(explicit_all.stderr, omitted_all.stderr);
    assert!(!all_paths.is_empty(), "docs/ must contain concepts");
    let mut sorted_copy = all_paths.clone();
    sorted_copy.sort_unstable();
    assert_eq!(all_paths, sorted_copy, "paths must be sorted ascending");
    for path in &all_paths {
        assert!(
            path.ends_with(".md"),
            "concept path must end with .md: {path}"
        );
        assert!(!path.starts_with("./"), "must not have leading ./: {path}");
        assert!(
            !path.ends_with("/index.md") && *path != "index.md",
            "reserved index.md must be excluded: {path}"
        );
        assert!(
            !path.ends_with("/log.md") && *path != "log.md",
            "reserved log.md must be excluded: {path}"
        );
    }
    for required in [
        "actors/developer.md",
        "behaviors/deadlinks.md",
        "behaviors/find.md",
        "behaviors/format.md",
        "behaviors/validate.md",
        "constraints/specifications/okf-v0-3-conformance.md",
        "rules/bundle-root-path-isolation.md",
        "rules/explicit-error-handling.md",
        "rules/pure-core-and-io-separation.md",
        "rules/rust-formatting-and-linting.md",
        "use-cases/check-deadlinks.md",
        "use-cases/find-concepts.md",
        "use-cases/format-bundle.md",
        "use-cases/validate-bundle.md",
    ] {
        assert!(
            all_paths.contains(&required),
            "expected docs/ concept {required:?} in {all_paths:#?}"
        );
    }

    // 2. Filtered `--type Behavior` against `docs/`.
    let behaviors = run_okfq(
        ["find", "--bundle", "docs", "--type", "Behavior"],
        Some(&repo_root),
    );
    let behaviors_omitted = run_find_omitted(&docs_dir, &["--type", "Behavior"]);
    assert_eq!(behaviors.code, Some(0));
    let behavior_paths: Vec<&str> = behaviors.stdout.lines().collect();
    assert_eq!(
        behaviors.stderr,
        format!("okfq find: {} results\n", behavior_paths.len())
    );
    assert_eq!(behaviors.stdout, behaviors_omitted.stdout);
    assert_eq!(behaviors.stderr, behaviors_omitted.stderr);
    assert!(behavior_paths.contains(&"behaviors/deadlinks.md"));
    assert!(behavior_paths.contains(&"behaviors/find.md"));
    assert!(behavior_paths.contains(&"behaviors/format.md"));
    assert!(behavior_paths.contains(&"behaviors/validate.md"));
    assert!(!behavior_paths.contains(&"actors/developer.md"));
    assert!(!behavior_paths.contains(&"behaviors/index.md"));

    // 3. Filtered `--tag okfq` against `docs/`.
    let okfq_tagged = run_okfq(
        ["find", "--bundle", "docs", "--tag", "okfq"],
        Some(&repo_root),
    );
    assert_eq!(okfq_tagged.code, Some(0));
    let okfq_paths: Vec<&str> = okfq_tagged.stdout.lines().collect();
    assert_eq!(
        okfq_tagged.stderr,
        format!("okfq find: {} results\n", okfq_paths.len())
    );
    assert!(okfq_paths.contains(&"actors/developer.md"));
    assert!(okfq_paths.contains(&"behaviors/find.md"));
    assert!(okfq_paths.contains(&"rules/pure-core-and-io-separation.md"));
    assert!(okfq_paths.contains(&"use-cases/find-concepts.md"));
    assert!(!okfq_paths.contains(&"constraints/specifications/okf-v0-3-conformance.md"));

    // 4. Filtered `--match deadlinks` against `docs/`.
    let deadlinks_match = run_okfq(
        ["find", "--bundle", "docs", "--match", "deadlinks"],
        Some(&repo_root),
    );
    assert_eq!(deadlinks_match.code, Some(0));
    let deadlinks_paths: Vec<&str> = deadlinks_match.stdout.lines().collect();
    assert_eq!(
        deadlinks_match.stderr,
        format!("okfq find: {} results\n", deadlinks_paths.len())
    );
    assert!(deadlinks_paths.contains(&"behaviors/deadlinks.md"));
    assert!(deadlinks_paths.contains(&"use-cases/check-deadlinks.md"));

    // 5. Exact combined filter against `docs/`.
    assert_sorted_concept_paths(
        &run_okfq(
            [
                "find", "--bundle", "docs", "--type", "Behavior", "--tag", "find",
            ],
            Some(&repo_root),
        ),
        &["behaviors/find.md"],
    );
    assert_sorted_concept_paths(
        &run_okfq(
            ["find", "--bundle", "docs", "--type", "Actor"],
            Some(&repo_root),
        ),
        &["actors/developer.md"],
    );

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(after, before, "querying docs/ must never mutate docs/");
}

#[test]
fn positional_bundle_works_before_between_and_after_find_flags() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let expected = &["behaviors/find.md"];

    assert_sorted_concept_paths(
        &run_okfq(
            ["find", "docs", "--type", "Behavior", "--tag", "find"],
            Some(&repo_root),
        ),
        expected,
    );
    assert_sorted_concept_paths(
        &run_okfq(
            ["find", "--type", "Behavior", "docs", "--tag", "find"],
            Some(&repo_root),
        ),
        expected,
    );
    assert_sorted_concept_paths(
        &run_okfq(
            ["find", "--type", "Behavior", "--tag", "find", "docs"],
            Some(&repo_root),
        ),
        expected,
    );
}

// -----------------------------------------------------------------------------
// Type vocabulary discovery (`--list-types`) and absent filter value stderr
// notes (`REQ-FIND-08`, `REQ-FIND-09`)
// -----------------------------------------------------------------------------

#[test]
fn list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let expected_all = type_lines(&DOCS.types);

    // Positional `<bundle>`, `--bundle <path>`, and omitted `--bundle` produce byte-identical
    // sorted `<type>\t<count>` lines on stdout with empty stderr and exit 0.
    let positional = run_okfq(["find", "docs", "--list-types"], Some(&repo_root));
    let flag_before = run_okfq(["find", "--list-types", "docs"], Some(&repo_root));
    let explicit = run_okfq(
        ["find", "--bundle", "docs", "--list-types"],
        Some(&repo_root),
    );
    let omitted = run_find_omitted(&docs_dir, &["--list-types"]);

    assert_sorted_lines(&positional, &expected_all);
    assert_eq!(positional.stdout, flag_before.stdout);
    assert_eq!(positional.stdout, explicit.stdout);
    assert_eq!(positional.stdout, omitted.stdout);
    assert_eq!(
        flag_before.stderr,
        list_types_summary_from_lines(&expected_all)
    );
    assert_eq!(
        explicit.stderr,
        list_types_summary_from_lines(&expected_all)
    );
    assert_eq!(omitted.stderr, list_types_summary_from_lines(&expected_all));

    // Combined with `--tag okfq`, counts reflect only concepts tagged `okfq` (`Constraint` has no
    // `okfq` tag, so it is omitted).
    assert_sorted_lines(
        &run_okfq(
            ["find", "docs", "--list-types", "--tag", "okfq"],
            Some(&repo_root),
        ),
        &type_lines(&DOCS.tagged_types),
    );

    // Combined with `--type` and `--tag`.
    assert_sorted_lines(
        &run_okfq(
            [
                "find",
                "docs",
                "--list-types",
                "--type",
                "Behavior",
                "--tag",
                "find",
            ],
            Some(&repo_root),
        ),
        &["Behavior\t1"],
    );

    // Combined with a non-matching `--tag`: empty stdout, empty stderr, exit 0.
    assert_no_types(&run_okfq(
        ["find", "docs", "--list-types", "--tag", "no-such-tag"],
        Some(&repo_root),
    ));

    // Synthetic bundle verifying Unicode code-point ordering, excluded files, and empty bundle.
    let empty_temp = TempDir::new("find-list-types-empty");
    assert_no_types(&assert_explicit_matches_omitted(
        empty_temp.path(),
        &["--list-types"],
    ));

    let temp = TempDir::new("find-list-types-synthetic");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("1.md"), "---\ntype: behavior\n---\n");
    write_file(&bundle_dir.join("2.md"), "---\ntype: Behavior\n---\n");
    write_file(&bundle_dir.join("3.md"), "---\ntype: Behavior\n---\n");
    write_file(&bundle_dir.join("4.md"), "---\ntype: Use Case\n---\n");
    write_file(
        &bundle_dir.join("5.md"),
        "---\ntype: \u{65e5}\u{672c}\u{8a9e}\n---\n",
    );
    write_file(&bundle_dir.join("6.md"), "---\ntype: \u{03b1}\n---\n");
    // Excluded files must never appear in `--list-types`.
    write_file(&bundle_dir.join("index.md"), "---\ntype: Reserved\n---\n");
    write_file(&bundle_dir.join("log.md"), "---\ntype: Reserved\n---\n");
    write_file(&bundle_dir.join("README.md"), "# Plain\n");
    write_file(&bundle_dir.join(".hidden/x.md"), "---\ntype: Hidden\n---\n");
    write_file(
        &bundle_dir.join("broken.md"),
        "---\ntype: Broken\ntype: Dup\n---\n",
    );

    let first = assert_explicit_matches_omitted(&bundle_dir, &["--list-types"]);
    let second = assert_explicit_matches_omitted(&bundle_dir, &["--list-types"]);
    assert_sorted_lines(
        &first,
        &[
            "Behavior\t2",
            "Use Case\t1",
            "behavior\t1",
            "\u{03b1}\t1",
            "\u{65e5}\u{672c}\u{8a9e}\t1",
        ],
    );
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);

    assert_eq!(
        fingerprint_tree(&docs_dir),
        before,
        "list-types must never mutate docs/"
    );
}

#[test]
fn absent_filter_value_notes_for_type_status_trust_repeated_type_and_absence_when_present() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    // 1. Misspelled `--type` values (`behavior`, `Use_Case`) against `docs/` keep exit 0 and empty
    //    stdout and emit the exact single-line note on stderr (even with piped non-TTY stdout).
    let lower_behavior = run_okfq(["find", "docs", "--type", "behavior"], Some(&repo_root));
    let lower_behavior_repeat = run_okfq(["find", "docs", "--type", "behavior"], Some(&repo_root));
    assert_empty_with_notes(
        &lower_behavior,
        &["note: no concept has type 'behavior'; see 'okfq find --list-types'."],
    );
    assert_eq!(lower_behavior.stdout, lower_behavior_repeat.stdout);
    assert_eq!(lower_behavior.stderr, lower_behavior_repeat.stderr);

    assert_empty_with_notes(
        &run_okfq(["find", "docs", "--type", "Use_Case"], Some(&repo_root)),
        &["note: no concept has type 'Use_Case'; see 'okfq find --list-types'."],
    );

    // 2. Unknown and absent `--status` values against `docs/` keep exit 0, empty stdout, and emit
    //    the exact single-line note listing the fixed vocabulary on stderr.
    assert_empty_with_notes(
        &run_okfq(["find", "docs", "--status", "archived"], Some(&repo_root)),
        &[
            "note: no concept has status 'archived'; known values are 'draft', 'stable', 'deprecated'.",
        ],
    );
    assert_empty_with_notes(
        &run_okfq(["find", "docs", "--status", "draft"], Some(&repo_root)),
        &["note: no concept has status 'draft'; known values are 'draft', 'stable', 'deprecated'."],
    );

    // 3. Valid `--trust` tier absent in `docs/` (`human-reviewed`, `machine-confirmed`) keeps exit
    //    0, empty stdout, and writes the exact single-line note on stderr, while invalid `--trust`
    //    values keep exit 2 (`REQ-FIND-06`).
    assert_empty_with_notes(
        &run_okfq(
            ["find", "docs", "--trust", "human-reviewed"],
            Some(&repo_root),
        ),
        &[
            "note: no concept has trust 'human-reviewed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
        ],
    );
    assert_empty_with_notes(
        &run_okfq(
            ["find", "docs", "--trust", "machine-confirmed"],
            Some(&repo_root),
        ),
        &[
            "note: no concept has trust 'machine-confirmed'; known values are 'unverified', 'machine-confirmed', 'human-reviewed'.",
        ],
    );
    assert_operational_error(
        &run_okfq(["find", "docs", "--trust", "verified"], Some(&repo_root)),
        &["--trust", "verified"],
    );

    // 4. Repeated `--type` (OR):
    //    - one present (`Actor`) + one absent (`Use_Case`): matches `Actor` on stdout and emits
    //      only the note for `Use_Case` followed by the summary on stderr.
    let repeated_mixed = run_okfq(
        ["find", "docs", "--type", "Actor", "--type", "Use_Case"],
        Some(&repo_root),
    );
    assert_eq!(repeated_mixed.code, Some(0));
    assert_eq!(repeated_mixed.stdout, "actors/developer.md\n");
    assert_eq!(
        repeated_mixed.stderr,
        "note: no concept has type 'Use_Case'; see 'okfq find --list-types'.\nokfq find: 1 result\n"
    );

    //    - both absent (`Use_Case`, `behavior`, plus duplicate `Use_Case`): empty stdout, one line
    //      per distinct absent value in argument order on stderr.
    assert_empty_with_notes(
        &run_okfq(
            [
                "find", "docs", "--type", "Use_Case", "--type", "behavior", "--type", "Use_Case",
            ],
            Some(&repo_root),
        ),
        &[
            "note: no concept has type 'Use_Case'; see 'okfq find --list-types'.",
            "note: no concept has type 'behavior'; see 'okfq find --list-types'.",
        ],
    );

    //    - `--list-types` with absent `--type`: empty stdout, exact stderr note, exit 0.
    assert_empty_with_notes_and_summary(
        &run_okfq(
            ["find", "docs", "--list-types", "--type", "behavior"],
            Some(&repo_root),
        ),
        &["note: no concept has type 'behavior'; see 'okfq find --list-types'."],
        "okfq find: 0 types (0 concepts)",
    );

    // 5. Absence of any note for exact matches (`--type "Use Case"`, `--status stable`, `--trust
    //    unverified`), emitting only the exact stderr summary line.
    let exact_use_case = run_okfq(["find", "docs", "--type", "Use Case"], Some(&repo_root));
    assert_eq!(exact_use_case.code, Some(0));
    assert_eq!(
        exact_use_case.stdout.lines().count(),
        DOCS.types["Use Case"]
    );
    assert_eq!(
        exact_use_case.stderr,
        format!("okfq find: {} results\n", DOCS.types["Use Case"])
    );

    let exact_status = run_okfq(["find", "docs", "--status", "stable"], Some(&repo_root));
    assert_eq!(exact_status.code, Some(0));
    assert_eq!(exact_status.stdout.lines().count(), DOCS.concepts);
    assert_eq!(
        exact_status.stderr,
        format!("okfq find: {} results\n", DOCS.concepts)
    );

    let exact_trust = run_okfq(["find", "docs", "--trust", "unverified"], Some(&repo_root));
    assert_eq!(exact_trust.code, Some(0));
    assert_eq!(exact_trust.stdout.lines().count(), DOCS.concepts);
    assert_eq!(
        exact_trust.stderr,
        format!("okfq find: {} results\n", DOCS.concepts)
    );

    // 6. Absence of any note when a correctly spelled filter value DOES occur in the bundle but is
    //    excluded by another filter (`--tag no-such-tag`).
    assert_no_concept_paths(&run_okfq(
        ["find", "docs", "--type", "Behavior", "--tag", "no-such-tag"],
        Some(&repo_root),
    ));
    assert_no_concept_paths(&run_okfq(
        ["find", "docs", "--status", "stable", "--tag", "no-such-tag"],
        Some(&repo_root),
    ));
    assert_no_concept_paths(&run_okfq(
        [
            "find",
            "docs",
            "--trust",
            "unverified",
            "--tag",
            "no-such-tag",
        ],
        Some(&repo_root),
    ));
    assert_no_types(&run_okfq(
        [
            "find",
            "docs",
            "--list-types",
            "--type",
            "Behavior",
            "--tag",
            "no-such-tag",
        ],
        Some(&repo_root),
    ));

    // 7. Usage errors for `--list-types` emit the two-line diagnostic with exit 2 and empty stdout.
    for (args, expected_needle) in [
        (
            vec!["find", "docs", "--list-types", "--list-types"],
            "--list-types",
        ),
        (
            vec!["find", "docs", "--list-types=true"],
            "--list-types=true",
        ),
        (
            vec!["find", "docs", "--list-types", "extra-arg"],
            "extra-arg",
        ),
    ] {
        let out = run_okfq(args, Some(&repo_root));
        assert_operational_error(
            &out,
            &[
                expected_needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }

    assert_eq!(
        fingerprint_tree(&docs_dir),
        before,
        "absent-value note queries must never mutate docs/"
    );
}

#[test]
fn quiet_suppresses_summary_and_absent_filter_notes_while_preserving_results_and_errors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // 1. `--quiet` suppresses the summary on matched concept paths and `--list-types`.
    let matched_quiet = run_okfq(
        ["find", "--quiet", "docs", "--type", "Actor"],
        Some(&repo_root),
    );
    assert_eq!(matched_quiet.code, Some(0));
    assert_eq!(matched_quiet.stdout, "actors/developer.md\n");
    assert!(matched_quiet.stderr.is_empty());

    let list_types_quiet = run_okfq(
        ["find", "docs", "--list-types", "--quiet"],
        Some(&repo_root),
    );
    assert_eq!(list_types_quiet.code, Some(0));
    assert_eq!(
        list_types_quiet.stdout,
        format!("{}\n", type_lines(&DOCS.types).join("\n"))
    );
    assert!(list_types_quiet.stderr.is_empty());

    // 2. `--quiet` suppresses BOTH absent-value `note:` hints and the stderr summary while
    //    preserving matched stdout paths (repeated `--type` OR with one present and one absent).
    let absent_type_quiet = run_okfq(
        ["find", "docs", "--type", "behavior", "--quiet"],
        Some(&repo_root),
    );
    assert_eq!(absent_type_quiet.code, Some(0));
    assert!(absent_type_quiet.stdout.is_empty());
    assert!(absent_type_quiet.stderr.is_empty());

    let mixed_or_quiet = run_okfq(
        [
            "find", "docs", "--quiet", "--type", "Actor", "--type", "Use_Case",
        ],
        Some(&repo_root),
    );
    assert_eq!(mixed_or_quiet.code, Some(0));
    assert_eq!(mixed_or_quiet.stdout, "actors/developer.md\n");
    assert!(mixed_or_quiet.stderr.is_empty());

    let absent_status_quiet = run_okfq(
        ["find", "docs", "--status", "archived", "--quiet"],
        Some(&repo_root),
    );
    assert_eq!(absent_status_quiet.code, Some(0));
    assert!(absent_status_quiet.stdout.is_empty());
    assert!(absent_status_quiet.stderr.is_empty());

    let absent_trust_quiet = run_okfq(
        ["find", "docs", "--trust", "human-reviewed", "--quiet"],
        Some(&repo_root),
    );
    assert_eq!(absent_trust_quiet.code, Some(0));
    assert!(absent_trust_quiet.stdout.is_empty());
    assert!(absent_trust_quiet.stderr.is_empty());

    // 3. `--quiet` never suppresses `error:` query/operational/usage diagnostics (exit 2).
    let invalid_trust_quiet = run_okfq(
        ["find", "docs", "--quiet", "--trust", "verified"],
        Some(&repo_root),
    );
    assert_operational_error(&invalid_trust_quiet, &["error:", "--trust", "verified"]);
    assert!(!invalid_trust_quiet.stderr.contains("okfq find:"));

    for (args, needle) in [
        (
            vec!["find", "docs", "--quiet", "--quiet"],
            "duplicate --quiet",
        ),
        (vec!["find", "docs", "--quiet=true"], "--quiet=true"),
        (vec!["find", "docs", "-q"], "-q"),
        (vec!["find", "docs", "--strict"], "--strict"),
    ] {
        let out = run_okfq(args, Some(&repo_root));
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
fn format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_canonical = std::fs::canonicalize(repo_root.join("docs")).expect("docs canonicalizes");

    // 1. Path mode: text↔json count round-trip + exact keys.
    let text_out = run_okfq(["find", "docs", "--type", "Behavior"], Some(&repo_root));
    let json_out = run_okfq(
        ["find", "docs", "--type", "Behavior", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(text_out.code, Some(0));
    assert_eq!(json_out.code, Some(0));
    assert_eq!(json_out.stderr, text_out.stderr);
    assert!(json_out.stdout.ends_with('\n') && !json_out.stdout.contains('\r'));
    assert_eq!(json_out.stdout.lines().count(), 1);
    let val: serde_json::Value = serde_json::from_str(&json_out.stdout).expect("valid find JSON");
    assert_eq!(val.as_object().expect("object").len(), 5);
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "find");
    assert_eq!(val["bundle"], docs_canonical.to_string_lossy().as_ref());
    assert_eq!(val["status"], "ok");
    let results = val["results"].as_array().expect("results array");
    let text_lines: Vec<&str> = text_out.stdout.lines().collect();
    assert_eq!(results.len(), text_lines.len());
    for (item, expected_path) in results.iter().zip(text_lines.iter()) {
        let obj = item.as_object().expect("result object");
        assert_eq!(obj.len(), 1);
        assert_eq!(obj["path"], *expected_path);
    }

    // 2. `--list-types --format json`: {"type", "count"} items matching text lines.
    let types_text = run_okfq(["find", "docs", "--list-types"], Some(&repo_root));
    let types_json = run_okfq(
        ["find", "docs", "--list-types", "--format=json"],
        Some(&repo_root),
    );
    assert_eq!(types_text.code, Some(0));
    assert_eq!(types_json.code, Some(0));
    assert_eq!(types_json.stderr, types_text.stderr);
    let types_val: serde_json::Value =
        serde_json::from_str(&types_json.stdout).expect("valid find --list-types JSON");
    let type_results = types_val["results"].as_array().expect("type results");
    assert_eq!(type_results.len(), types_text.stdout.lines().count());
    for item in type_results {
        let obj = item.as_object().expect("type count object");
        assert_eq!(obj.len(), 2);
        assert!(obj["type"].is_string());
        assert!(obj["count"].as_u64().expect("integer count") >= 1);
    }

    // 3. Absent filter value emits note + summary on stderr in JSON mode, suppressed by `--quiet`.
    let absent_json = run_okfq(
        ["find", "docs", "--type", "NoSuchType", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(absent_json.code, Some(0));
    let absent_val: serde_json::Value =
        serde_json::from_str(&absent_json.stdout).expect("valid zero-match JSON");
    assert_eq!(absent_val["results"], serde_json::json!([]));
    assert!(
        absent_json
            .stderr
            .contains("note: no concept has type 'NoSuchType'")
    );
    assert!(absent_json.stderr.ends_with("okfq find: 0 results\n"));

    let absent_quiet = run_okfq(
        [
            "find",
            "docs",
            "--type",
            "NoSuchType",
            "--format",
            "json",
            "--quiet",
        ],
        Some(&repo_root),
    );
    assert_eq!(absent_quiet.code, Some(0));
    assert_eq!(absent_quiet.stdout, absent_json.stdout);
    assert!(absent_quiet.stderr.is_empty());

    // 4. Structured stderr JSON errors for query, usage, and missing path.
    let bad_trust = run_okfq(
        ["find", "docs", "--trust", "invalid", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(bad_trust.code, Some(2));
    assert!(bad_trust.stdout.is_empty());
    let err_val: serde_json::Value =
        serde_json::from_str(&bad_trust.stderr).expect("valid find query JSON error");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "find");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "invalid_query");

    let temp = TempDir::new("find-json-missing");
    let missing = temp.child("missing");
    let missing_json = run_okfq(
        [
            OsStr::new("find"),
            OsStr::new("--format"),
            OsStr::new("json"),
            missing.as_os_str(),
        ],
        None,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    let missing_val: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid missing bundle JSON error");
    assert_eq!(missing_val["error"]["kind"], "bundle_not_found");
    assert_eq!(
        missing_val["error"]["path"],
        missing.to_string_lossy().as_ref()
    );

    let bad_fmt = run_okfq(["find", "docs", "--format", "yaml"], Some(&repo_root));
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

#[test]
fn list_types_summary_labels_types_and_uses_singular_nouns_for_one() {
    let temp = TempDir::new("find-list-types-summary");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("a.md"), "---\ntype: Behavior\n---\n");

    // One type holding one concept: singular nouns for both counts.
    let single = assert_explicit_matches_omitted(&bundle_dir, &["--list-types"]);
    assert_eq!(single.code, Some(0));
    assert_eq!(single.stdout, "Behavior\t1\n");
    assert_eq!(single.stderr, "okfq find: 1 type (1 concept)\n");

    // Several types: the first count is types, the parenthesised count is concepts.
    write_file(&bundle_dir.join("b.md"), "---\ntype: Behavior\n---\n");
    write_file(&bundle_dir.join("c.md"), "---\ntype: Actor\n---\n");
    let several = assert_explicit_matches_omitted(&bundle_dir, &["--list-types"]);
    assert_eq!(several.stdout, "Actor\t1\nBehavior\t2\n");
    assert_eq!(several.stderr, "okfq find: 2 types (3 concepts)\n");

    // Without `--list-types` a single match reports `1 result`.
    let paths = assert_explicit_matches_omitted(&bundle_dir, &["--type", "Actor"]);
    assert_eq!(paths.stdout, "c.md\n");
    assert_eq!(paths.stderr, "okfq find: 1 result\n");
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("find-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    let output = run_find_bundle(&fixture.guides, &[]);
    assert_eq!(output.code, Some(0));
    assert_eq!(output.stdout, "validate-bundle.md\n");
    assert_eq!(output.stderr, format!("{note}okfq find: 1 result\n"));

    let quiet = run_find_bundle(&fixture.guides, &["--quiet"]);
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, output.stdout);
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    let root = run_find_bundle(&fixture.bundle_root, &[]);
    assert_eq!(root.stderr, "okfq find: 1 result\n");
}

// -----------------------------------------------------------------------------
// Levels first exercised at their own `--bundle path` spelling: `--format text` spellings,
// `--quiet` without another filter, `JSON report`, `JSON error object` for every exit-2 level,
// filtered `--list-types`, absent filter values with `--bundle <path>` (REQ-FIND-08,
// REQ-FIND-09, REQ-FIND-11)
// -----------------------------------------------------------------------------

/// Asserts `exit status`, `standard output` and `standard error` of two runs are identical.
fn assert_same_outputs(actual: &CliOutput, expected: &CliOutput) {
    assert_eq!(
        actual.code, expected.code,
        "exit status differs; stdout={:?} stderr={:?}",
        actual.stdout, actual.stderr
    );
    assert_eq!(actual.stdout, expected.stdout);
    assert_eq!(actual.stderr, expected.stderr);
}

/// Writes a bundle holding one concept per type, tag and status so that `alpha` and `beta`
/// occur as tags, `Actor`, `Behavior`, `Use Case` and `Rule` occur as types, and `stable`,
/// `draft` and `deprecated` occur as statuses, while `NoSuchType`, `archived` and
/// `human-reviewed` occur on no concept.
fn write_mixed_bundle(temp: &TempDir) -> PathBuf {
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("a/actor.md"),
        "---\ntype: Actor\ntags: [alpha, marketing]\nstatus: stable\n---\n\n# Actor\n",
    );
    write_file(
        &bundle_dir.join("b/behavior.md"),
        "---\ntype: Behavior\ntags: [beta]\nstatus: draft\n---\n\n# Behavior\n",
    );
    write_file(
        &bundle_dir.join("c/use-case.md"),
        "---\ntype: Use Case\ntags: [alpha]\nstatus: deprecated\n---\n\n# Use Case\n",
    );
    write_file(
        &bundle_dir.join("d/rule.md"),
        "---\ntype: Rule\ntags: [beta]\nstatus: stable\n---\n\n# Rule\n",
    );
    bundle_dir
}

const MIXED_PATHS: &[&str] = &["a/actor.md", "b/behavior.md", "c/use-case.md", "d/rule.md"];

const MIXED_TYPE_LINES: &[&str] = &["Actor\t1", "Behavior\t1", "Rule\t1", "Use Case\t1"];

const NO_SUCH_TYPE_NOTE: &str =
    "note: no concept has type 'NoSuchType'; see 'okfq find --list-types'.";

/// Parses `standard error` as exactly one LF-terminated `JSON error object` and asserts its
/// shape: `schema` `1`, `command` `find`, `status` `error`, `error.kind` `expected_kind`, an
/// `error.message` holding every needle, and no key other than `kind`, `message` and `path`.
fn assert_json_error_object(output: &CliOutput, expected_kind: &str, message_needles: &[&str]) {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "JSON error object must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(
        output.stderr.ends_with('\n') && !output.stderr.contains('\r'),
        "JSON error object must be LF-terminated, got {:?}",
        output.stderr
    );
    assert_eq!(
        output.stderr.lines().count(),
        1,
        "JSON error object must be one line, got {:?}",
        output.stderr
    );
    let value: serde_json::Value = serde_json::from_str(output.stderr.trim_end_matches('\n'))
        .unwrap_or_else(|error| {
            panic!("standard error must be JSON: {error}: {:?}", output.stderr)
        });
    let object = value.as_object().expect("JSON error object is an object");
    assert_eq!(object.len(), 4, "exactly four top-level keys: {object:?}");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "find");
    assert_eq!(value["status"], "error");
    let error = value["error"].as_object().expect("error is an object");
    assert_eq!(
        error["kind"], expected_kind,
        "standard error: {:?}",
        output.stderr
    );
    let message = error["message"]
        .as_str()
        .unwrap_or_else(|| panic!("error.message must be a string: {error:?}"));
    for needle in message_needles {
        assert!(
            message.contains(needle),
            "expected error.message {:?} to contain {:?}",
            message,
            needle
        );
    }
    for key in error.keys() {
        assert!(
            matches!(key.as_str(), "kind" | "message" | "path"),
            "unexpected error key {key:?}"
        );
    }
}

/// Parses `standard output` as exactly one LF-terminated `JSON report` whose `results` are the
/// `{"path"}` objects of `expected_paths` in order, and whose `bundle` is the canonical bundle
/// root; `expected_stderr` is the exact `standard error`.
fn assert_json_paths_report(
    output: &CliOutput,
    bundle: &Path,
    expected_paths: &[&str],
    expected_stderr: &str,
) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(output.stderr, expected_stderr);
    assert!(
        output.stdout.ends_with('\n') && !output.stdout.contains('\r'),
        "JSON report must be LF-terminated, got {:?}",
        output.stdout
    );
    assert_eq!(output.stdout.lines().count(), 1, "one JSON report line");
    let value: serde_json::Value = serde_json::from_str(output.stdout.trim_end_matches('\n'))
        .unwrap_or_else(|error| panic!("standard output must be JSON: {error}"));
    let object = value.as_object().expect("JSON report is an object");
    assert_eq!(object.len(), 5, "exactly five top-level keys: {object:?}");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "find");
    assert_eq!(value["status"], "ok");
    let canonical = std::fs::canonicalize(bundle).expect("bundle root canonicalizes");
    assert_eq!(value["bundle"], canonical.to_string_lossy().as_ref());
    let expected: Vec<serde_json::Value> = expected_paths
        .iter()
        .map(|path| serde_json::json!({ "path": path }))
        .collect();
    assert_eq!(value["results"], serde_json::Value::Array(expected));
}

/// Runs `okfq find` with the bundle as the positional `<bundle>` placed after every filter flag.
fn run_find_positional(bundle: &Path, filter_args: &[&str]) -> CliOutput {
    let mut args: Vec<OsString> = vec![OsString::from("find")];
    args.extend(filter_args.iter().map(OsString::from));
    args.push(bundle.as_os_str().to_os_string());
    run_okfq(args, None)
}

#[test]
fn explicit_format_text_spellings_match_omitted_format_at_every_bundle_spelling() {
    // Nearest existing run: `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors`
    // (`--format json` on a positional `docs`; every `text` run passes `--format` omitted).
    let temp = TempDir::new("find-format-text");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);

    for spelling in [
        ["--format", "text"].as_slice(),
        ["--format=text"].as_slice(),
    ] {
        let mut with_types = spelling.to_vec();
        with_types.extend(["--list-types"]);
        let mut with_absent = spelling.to_vec();
        with_absent.extend(["--type", "NoSuchType"]);
        let mut with_quiet = spelling.to_vec();
        with_quiet.push("--quiet");

        // `--bundle <path>`: unfiltered, `--list-types`, absent filter value and `--quiet`.
        let paths = run_find_bundle(&bundle_dir, spelling);
        assert_sorted_concept_paths(&paths, MIXED_PATHS);
        assert_sorted_lines(&run_find_bundle(&bundle_dir, &with_types), MIXED_TYPE_LINES);
        let absent = run_find_bundle(&bundle_dir, &with_absent);
        assert_empty_with_notes(&absent, &[NO_SUCH_TYPE_NOTE]);
        let quiet = run_find_bundle(&bundle_dir, &with_quiet);
        assert_eq!(quiet.code, Some(0));
        assert_eq!(quiet.stdout, paths.stdout);
        assert!(quiet.stderr.is_empty(), "stderr={:?}", quiet.stderr);

        // `positional existing directory` and `omitted` yield byte-identical outputs.
        let positional = run_find_positional(&bundle_dir, spelling);
        assert_same_outputs(&positional, &paths);
        let omitted = run_find_omitted(&bundle_dir, spelling);
        assert_same_outputs(&omitted, &paths);
        let positional_types = run_find_positional(&bundle_dir, &with_types);
        assert_same_outputs(
            &positional_types,
            &run_find_bundle(&bundle_dir, &with_types),
        );
        let positional_absent = run_find_positional(&bundle_dir, &with_absent);
        assert_same_outputs(&positional_absent, &absent);
        let positional_quiet = run_find_positional(&bundle_dir, &with_quiet);
        assert_same_outputs(&positional_quiet, &quiet);
        let omitted_quiet = run_find_omitted(&bundle_dir, &with_quiet);
        assert_same_outputs(&omitted_quiet, &quiet);
    }

    // An empty bundle under both explicit spellings: empty stdout and the summary line.
    let empty = temp.child("empty");
    create_dir(&empty);
    assert_no_concept_paths(&run_find_bundle(&empty, &["--format", "text"]));
    assert_no_concept_paths(&run_find_bundle(&empty, &["--format=text"]));
    assert_no_concept_paths(&run_find_positional(&empty, &["--format=text"]));

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn quiet_at_existing_directory_without_filters_and_with_filters_keeps_results() {
    // Nearest existing run: `quiet_suppresses_summary_and_absent_filter_notes_while_preserving_results_and_errors`
    // (`docs --quiet --type Actor --type Use_Case`, on a positional bundle).
    let temp = TempDir::new("find-quiet-existing");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);

    // Row 56: `--quiet` alone keeps sorted concept paths and empties `standard error`.
    let quiet = assert_explicit_matches_omitted(&bundle_dir, &["--quiet"]);
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, format!("{}\n", MIXED_PATHS.join("\n")));
    assert!(quiet.stderr.is_empty(), "stderr={:?}", quiet.stderr);

    // Row 57: `--quiet` with a repeated `--type` of which one value is absent.
    let mixed = assert_explicit_matches_omitted(
        &bundle_dir,
        &["--quiet", "--type", "Actor", "--type", "NoSuchType"],
    );
    assert_eq!(mixed.code, Some(0));
    assert_eq!(mixed.stdout, "a/actor.md\n");
    assert!(mixed.stderr.is_empty(), "stderr={:?}", mixed.stderr);

    // Row 58: `--quiet` with an absent `--type`, `--status` or `--trust` value.
    for filter_args in [
        vec!["--quiet", "--type", "NoSuchType"],
        vec!["--quiet", "--status", "archived"],
        vec!["--quiet", "--trust", "human-reviewed"],
    ] {
        let absent = assert_explicit_matches_omitted(&bundle_dir, &filter_args);
        assert_eq!(absent.code, Some(0));
        assert!(absent.stdout.is_empty(), "stdout={:?}", absent.stdout);
        assert!(absent.stderr.is_empty(), "stderr={:?}", absent.stderr);
    }

    // Row 59: `--quiet` with `--list-types` keeps sorted type counts.
    let types = assert_explicit_matches_omitted(&bundle_dir, &["--quiet", "--list-types"]);
    assert_eq!(types.code, Some(0));
    assert_eq!(types.stdout, format!("{}\n", MIXED_TYPE_LINES.join("\n")));
    assert!(types.stderr.is_empty(), "stderr={:?}", types.stderr);

    // `positional existing directory` and `--format text` spellings agree with `--bundle <path>`.
    let positional = run_find_positional(&bundle_dir, &["--quiet"]);
    assert_same_outputs(&positional, &quiet);
    let explicit_text = run_find_bundle(&bundle_dir, &["--format=text", "--quiet"]);
    assert_same_outputs(&explicit_text, &quiet);

    // `--quiet` never suppresses an `unreadable file` diagnostic (Unix, permission-gated).
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_temp = TempDir::new("find-quiet-locked");
        let locked_bundle = write_mixed_bundle(&locked_temp);
        let locked_md = locked_bundle.join("concepts/locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let bundle_str = locked_bundle.display().to_string();
        assert_operational_error(
            &run_find_bundle(&locked_bundle, &["--quiet"]),
            &["error:", &bundle_str, "concepts/locked.md"],
        );
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn json_report_at_existing_directory_for_unfiltered_empty_list_types_absent_and_quiet() {
    // Nearest existing run: `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors`
    // (`docs --type Behavior --format json`, on a positional bundle and at the `--type` level).
    let temp = TempDir::new("find-json-existing");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);

    // Row 60: unfiltered `--format json` with `filter arguments` `none`.
    let json = run_find_bundle(&bundle_dir, &["--format", "json"]);
    assert_json_paths_report(&json, &bundle_dir, MIXED_PATHS, "okfq find: 4 results\n");
    let json_eq = run_find_bundle(&bundle_dir, &["--format=json"]);
    assert_same_outputs(&json_eq, &json);
    let positional = run_find_positional(&bundle_dir, &["--format", "json"]);
    assert_same_outputs(&positional, &json);
    let omitted = run_find_omitted(&bundle_dir, &["--format", "json"]);
    assert_same_outputs(&omitted, &json);

    // Row 61: `no concepts` under `--format json` reports `"results": []` and the summary line.
    let empty = temp.child("empty");
    create_dir(&empty);
    let empty_json = run_find_bundle(&empty, &["--format", "json"]);
    assert_json_paths_report(&empty_json, &empty, &[], "okfq find: 0 results\n");

    // Row 62: `--list-types --format json` keeps the summary line.
    let types_text = run_find_bundle(&bundle_dir, &["--list-types"]);
    let types_json = run_find_bundle(&bundle_dir, &["--list-types", "--format", "json"]);
    assert_eq!(types_json.code, Some(0));
    assert_eq!(types_json.stderr, types_text.stderr);
    assert_eq!(types_json.stderr, "okfq find: 4 types (4 concepts)\n");
    assert!(types_json.stdout.ends_with('\n') && types_json.stdout.lines().count() == 1);
    let types_value: serde_json::Value =
        serde_json::from_str(types_json.stdout.trim_end_matches('\n')).expect("valid JSON");
    assert_eq!(types_value["schema"], 1);
    assert_eq!(types_value["command"], "find");
    assert_eq!(types_value["status"], "ok");
    let mut expected_types: Vec<serde_json::Value> = MIXED_TYPE_LINES
        .iter()
        .map(|line| {
            let (kind, count) = line.split_once('\t').expect("type line has a tab");
            serde_json::json!({ "type": kind, "count": count.parse::<u64>().expect("decimal") })
        })
        .collect();
    expected_types.sort_by_key(|item| item["type"].as_str().expect("type string").to_owned());
    assert_eq!(
        types_value["results"],
        serde_json::Value::Array(expected_types)
    );

    // Row 63: `--type NoSuchType --format json` keeps the note and the summary line on stderr.
    let absent_json = run_find_bundle(&bundle_dir, &["--type", "NoSuchType", "--format", "json"]);
    assert_json_paths_report(
        &absent_json,
        &bundle_dir,
        &[],
        &format!("{NO_SUCH_TYPE_NOTE}\nokfq find: 0 results\n"),
    );

    // Row 64: `--quiet --format json` with a matching query keeps the report and empties stderr.
    let quiet_json = run_find_bundle(&bundle_dir, &["--quiet", "--format", "json"]);
    assert_json_paths_report(&quiet_json, &bundle_dir, MIXED_PATHS, "");
    assert_eq!(quiet_json.stdout, json.stdout);

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn json_error_object_covers_every_exit_2_level_and_is_never_suppressed_by_quiet() {
    // Nearest existing run: `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors`
    // (fourth block: `docs --trust invalid --format json` and a positional missing path).
    let temp = TempDir::new("find-json-errors");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);
    let json: &[&str] = &["--format", "json"];
    let json_quiet: &[&str] = &["--format", "json", "--quiet"];

    // Rows 8, 10, 11 and 13: `invalid --where`, `--regex without --match`, `invalid regex`,
    // `invalid --trust` and `invalid usage` with `--bundle <path>` are `JSON error object`.
    let query_cases: &[(&[&str], &str, &[&str])] = &[
        (
            &["--where", "x-owner"],
            "invalid_query",
            &["--where", "x-owner"],
        ),
        (&["--regex"], "invalid_query", &["--regex", "--match"]),
        (
            &["--match", "(unclosed", "--regex"],
            "invalid_query",
            &["--match", "(unclosed"],
        ),
        (
            &["--trust", "verified"],
            "invalid_query",
            &["--trust", "verified"],
        ),
        (&["--now", "2026-01-01T00:00:00Z"], "usage", &["--now"]),
        (&["--list-types=true"], "usage", &["--list-types=true"]),
        (&["--match", "a", "--match", "b"], "usage", &["--match"]),
        (&["--stale", "--stale"], "usage", &["--stale"]),
        (
            &["--list-types", "--list-types"],
            "usage",
            &["--list-types"],
        ),
        (&["--quiet", "--quiet"], "usage", &["--quiet"]),
    ];
    for (filter_args, kind, needles) in query_cases {
        for prefix in [json, json_quiet] {
            let mut args: Vec<&str> = prefix.to_vec();
            args.extend_from_slice(filter_args);
            let output = run_find_bundle(&bundle_dir, &args);
            assert_json_error_object(&output, kind, needles);
            assert!(!output.stderr.contains("okfq find:"));
            let omitted = run_find_omitted(&bundle_dir, &args);
            assert_same_outputs(&omitted, &output);
            let positional = run_find_positional(&bundle_dir, &args);
            assert_same_outputs(&positional, &output);
        }
    }

    // Row 5: `conflicting --bundle and positional <bundle>` and the extra positional argument.
    for prefix in [json, json_quiet] {
        let mut args: Vec<OsString> = vec![OsString::from("find")];
        args.extend(prefix.iter().map(OsString::from));
        args.push(OsString::from("--bundle"));
        args.push(bundle_dir.as_os_str().to_os_string());
        args.push(OsString::from("extra-positional"));
        let conflict = run_okfq(args, None);
        assert_json_error_object(
            &conflict,
            "usage",
            &["cannot specify both --bundle", "extra-positional"],
        );
        let extra = run_find_omitted(
            &bundle_dir,
            &[prefix[0], prefix[1], ".", "extra-positional"],
        );
        assert_json_error_object(
            &extra,
            "usage",
            &["at most one <bundle>", "extra-positional"],
        );
    }

    // Row 6: `invalid --format` is a `JSON error object` when a valid `--format json` precedes
    // the rejected form (a repeated flag); the other rejected forms carry no `json` format.
    assert_json_error_object(
        &run_find_bundle(&bundle_dir, &["--format", "json", "--format", "yaml"]),
        "usage",
        &["duplicate --format"],
    );
    assert_json_error_object(
        &run_find_bundle(
            &bundle_dir,
            &["--format", "json", "--format", "yaml", "--quiet"],
        ),
        "usage",
        &["duplicate --format"],
    );

    // Rows 1 to 4: `missing path`, `non-directory path` and `unreadable file` under `--format json`.
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();
    for prefix in [json, json_quiet] {
        let mut args: Vec<&str> = vec!["find"];
        args.extend_from_slice(prefix);
        args.extend(["--bundle", &missing_str]);
        let missing_output = run_okfq(args, None);
        assert_json_error_object(
            &missing_output,
            "bundle_not_found",
            &["--bundle path", &missing_str],
        );
        let missing_value: serde_json::Value =
            serde_json::from_str(missing_output.stderr.trim_end_matches('\n')).expect("valid JSON");
        assert_eq!(missing_value["error"]["path"], missing_str);
    }

    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();
    for prefix in [json, json_quiet] {
        let mut args: Vec<&str> = vec!["find"];
        args.extend_from_slice(prefix);
        args.extend(["--bundle", &readme_str]);
        let non_dir = run_okfq(args, None);
        assert_json_error_object(
            &non_dir,
            "bundle_not_directory",
            &["--bundle path", &readme_str],
        );
    }

    // Row 4: `omitted (unresolvable current working directory)` under `--format json`.
    #[cfg(unix)]
    {
        let doomed_dir = temp.child("doomed");
        create_dir(&doomed_dir);
        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(r#"cd "$1" && rmdir "$1" && exec "$2" find "$3" "$4" "$5""#)
            .arg("sh")
            .arg(&doomed_dir)
            .arg(OKFQ_BIN)
            .arg(json_quiet[0])
            .arg(json_quiet[1])
            .arg(json_quiet[2])
            .output()
            .expect("shell helper must execute okfq");
        let output = CliOutput {
            code: raw_output.status.code(),
            stdout: String::from_utf8(raw_output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(raw_output.stderr).expect("stderr must be UTF-8"),
        };
        assert_json_error_object(
            &output,
            "current_dir_unresolvable",
            &["current working directory", "--bundle path"],
        );
    }

    // Row 20: `unreadable file` under `--format json` and under `--quiet` (Unix, permission-gated).
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_temp = TempDir::new("find-locked-bundle");
        let locked_bundle = write_mixed_bundle(&locked_temp);
        let locked_md = locked_bundle.join("concepts/locked.md");
        write_file(&locked_md, "---\ntype: Concept\n---\n\n# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let locked_str = locked_md.display().to_string();
        for prefix in [json, json_quiet] {
            let output = run_find_bundle(&locked_bundle, prefix);
            assert_json_error_object(&output, "file_unreadable", &[&locked_str]);
        }
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn invalid_format_values_at_existing_directory_bundle_exit_2() {
    // Nearest existing run: `format_json_fixture_round_trips_paths_and_list_types_and_emits_structured_errors`
    // (fourth block: `find docs --format yaml`, on a positional bundle).
    let temp = TempDir::new("find-invalid-format");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);
    let hint = "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.";

    for (args, needles) in [
        (
            vec!["--format", "yaml"],
            vec!["invalid --format value 'yaml'", "okfq help", hint],
        ),
        (
            vec!["--format", "JSON"],
            vec!["invalid --format value 'JSON'", "okfq help", hint],
        ),
        (
            vec!["--format", "Text"],
            vec!["invalid --format value 'Text'", "okfq help", hint],
        ),
        (
            vec!["--format", ""],
            vec!["invalid --format value ''", "okfq help", hint],
        ),
        (
            vec!["--format=text", "--format", "json"],
            vec!["duplicate --format", hint],
        ),
    ] {
        for output in [
            run_find_bundle(&bundle_dir, &args),
            run_find_omitted(&bundle_dir, &args),
            run_find_positional(&bundle_dir, &args),
        ] {
            assert_operational_error(&output, &needles);
            assert_eq!(
                output.stderr.lines().count(),
                2,
                "stderr={:?}",
                output.stderr
            );
        }
    }

    // A missing `--format` value: `--format` must come last, before the bundle operand.
    for (args, cwd) in [
        (
            vec![
                "find",
                "--bundle",
                &bundle_dir.display().to_string(),
                "--format",
            ],
            None,
        ),
        (vec!["find", "--format"], Some(bundle_dir.as_path())),
    ] {
        let output = run_okfq(args, cwd);
        assert_operational_error(&output, &["missing value", "--format", hint]);
        assert_eq!(
            output.stderr.lines().count(),
            2,
            "stderr={:?}",
            output.stderr
        );
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn absent_filter_values_and_combined_filters_at_existing_directory_bundle() {
    // Nearest existing runs: `absent_filter_value_notes_for_type_status_trust_repeated_type_and_absence_when_present`
    // (fourth and sixth blocks) and `combined_filters_and_repeated_invocation_determinism_leave_bundle_unchanged`,
    // all on other bundle spellings or with values that occur in the bundle.
    let temp = TempDir::new("find-absent-existing");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);

    // Row 25: repeated `--type` with one present and one absent value.
    let mixed =
        assert_explicit_matches_omitted(&bundle_dir, &["--type", "Actor", "--type", "NoSuchType"]);
    assert_eq!(mixed.code, Some(0));
    assert_eq!(mixed.stdout, "a/actor.md\n");
    assert_eq!(
        mixed.stderr,
        format!("{NO_SUCH_TYPE_NOTE}\nokfq find: 1 result\n")
    );

    // Row 48: combined filters with an absent `--type` value and no matching concept.
    let combined_absent =
        assert_explicit_matches_omitted(&bundle_dir, &["--type", "NoSuchType", "--tag", "alpha"]);
    assert_empty_with_notes(&combined_absent, &[NO_SUCH_TYPE_NOTE]);

    // Row 49: combined filters with an absent `--type` value and one matching concept.
    let combined_mixed = assert_explicit_matches_omitted(
        &bundle_dir,
        &[
            "--type",
            "Rule",
            "--type",
            "NoSuchType",
            "--status",
            "stable",
        ],
    );
    assert_eq!(combined_mixed.code, Some(0));
    assert_eq!(combined_mixed.stdout, "d/rule.md\n");
    assert_eq!(
        combined_mixed.stderr,
        format!("{NO_SUCH_TYPE_NOTE}\nokfq find: 1 result\n")
    );

    // A present `--type` value excluded by another filter emits the summary line alone.
    assert_no_concept_paths(&run_find_bundle(
        &bundle_dir,
        &["--type", "Actor", "--tag", "beta"],
    ));

    // Row 79: the single-flag `--tag` level with the positional `<bundle>`.
    let positional = run_find_positional(&bundle_dir, &["--tag", "alpha"]);
    assert_sorted_concept_paths(&positional, &["a/actor.md", "c/use-case.md"]);
    assert_sorted_concept_paths(
        &run_find_bundle(&bundle_dir, &["--tag", "alpha"]),
        &["a/actor.md", "c/use-case.md"],
    );

    // Two successive `--tag` queries (`alpha` then `beta`) against the unchanged bundle repeat
    // byte-identically.
    let tagged: &[(&str, &[&str])] = &[
        ("alpha", &["a/actor.md", "c/use-case.md"]),
        ("beta", &["b/behavior.md", "d/rule.md"]),
    ];
    for (tag, expected_paths) in tagged {
        let first = run_find_bundle(&bundle_dir, &["--tag", tag]);
        let second = run_find_bundle(&bundle_dir, &["--tag", tag]);
        assert_same_outputs(&second, &first);
        assert_sorted_concept_paths(&first, expected_paths);
        let omitted = run_find_omitted(&bundle_dir, &["--tag", tag]);
        assert_same_outputs(&omitted, &first);
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn list_types_with_filters_at_existing_directory_bundle() {
    // Nearest existing run: `list_types_outputs_sorted_tab_separated_counts_for_docs_and_filtered_sets`
    // (`docs --list-types --tag okfq`, on a positional bundle).
    let temp = TempDir::new("find-list-types-existing");
    let bundle_dir = write_mixed_bundle(&temp);
    let before = fingerprint_tree(&bundle_dir);

    // Row 52: `--list-types --tag alpha` keeps only the tagged concepts' types.
    assert_sorted_lines(
        &assert_explicit_matches_omitted(&bundle_dir, &["--list-types", "--tag", "alpha"]),
        &["Actor\t1", "Use Case\t1"],
    );

    // Row 53: `--list-types --tag no-such-tag` with no matching concept.
    assert_no_types(&assert_explicit_matches_omitted(
        &bundle_dir,
        &["--list-types", "--tag", "no-such-tag"],
    ));

    // Row 54: `--list-types --type NoSuchType` with no matching concept and an absent value.
    assert_empty_with_notes_and_summary(
        &assert_explicit_matches_omitted(&bundle_dir, &["--list-types", "--type", "NoSuchType"]),
        &[NO_SUCH_TYPE_NOTE],
        "okfq find: 0 types (0 concepts)",
    );

    // Row 55: `--list-types --type Actor --type NoSuchType` matches one concept and notes one value.
    let mixed = assert_explicit_matches_omitted(
        &bundle_dir,
        &["--list-types", "--type", "Actor", "--type", "NoSuchType"],
    );
    assert_eq!(mixed.code, Some(0));
    assert_eq!(mixed.stdout, "Actor\t1\n");
    assert_eq!(
        mixed.stderr,
        format!("{NO_SUCH_TYPE_NOTE}\nokfq find: 1 type (1 concept)\n")
    );

    // `positional existing directory` agrees with `--bundle <path>` on the filtered `--list-types`.
    let positional = run_find_positional(&bundle_dir, &["--list-types", "--tag", "alpha"]);
    assert_sorted_lines(&positional, &["Actor\t1", "Use Case\t1"]);

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}
