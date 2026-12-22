//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq toc [--bundle <path>] [<subdir>] [--depth <n>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/toc.md`, every flow and requirement
//! (`REQ-TOC-01` through `REQ-TOC-08`) in `docs/use-cases/show-toc.md`, operational and
//! usage/query errors, strictly read-only repeatable execution, and this repository's `docs/`
//! bundle.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{
    TempDir, create_dir, expected_ancestor_note, fingerprint_tree, write_ancestor_bundle_fixture,
    write_file,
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

fn run_toc_bundle(bundle: &Path, extra_args: &[&str]) -> CliOutput {
    let mut args: Vec<OsString> = vec![
        OsString::from("toc"),
        OsString::from("--bundle"),
        bundle.as_os_str().to_os_string(),
    ];
    args.extend(extra_args.iter().map(OsString::from));
    run_okfq(args, None)
}

fn run_toc_omitted(cwd: &Path, extra_args: &[&str]) -> CliOutput {
    let mut args: Vec<&str> = vec!["toc"];
    args.extend_from_slice(extra_args);
    run_okfq(args, Some(cwd))
}

/// Parses the toc summary line into `(shown, hidden)` concept counts:
/// `okfq toc: <S> concept(s)` (nothing hidden) or
/// `okfq toc: <S> concept(s) shown, <H> hidden by --depth`.
fn parse_toc_summary_counts(stderr: &str) -> (usize, usize) {
    let body = stderr
        .strip_prefix("okfq toc: ")
        .and_then(|s| s.strip_suffix('\n'))
        .unwrap_or_else(|| panic!("expected exact toc stderr summary line, got {stderr:?}"));
    let parse = |text: &str| {
        text.parse::<usize>()
            .unwrap_or_else(|err| panic!("expected decimal concept count in {stderr:?}: {err}"))
    };
    if let Some((shown, hidden)) = body.split_once(" shown, ") {
        let shown = shown
            .strip_suffix(" concepts")
            .or_else(|| shown.strip_suffix(" concept"))
            .unwrap_or_else(|| panic!("expected `<S> concept(s) shown` in {stderr:?}"));
        let hidden = hidden
            .strip_suffix(" hidden by --depth")
            .unwrap_or_else(|| panic!("expected `<H> hidden by --depth` in {stderr:?}"));
        (parse(shown), parse(hidden))
    } else {
        let shown = body
            .strip_suffix(" concepts")
            .or_else(|| body.strip_suffix(" concept"))
            .unwrap_or_else(|| panic!("expected `okfq toc: <N> concept(s)` in {stderr:?}"));
        (parse(shown), 0)
    }
}

/// Total number of concepts under the target directory (shown plus hidden by `--depth`).
fn parse_toc_summary_concepts(stderr: &str) -> usize {
    let (shown, hidden) = parse_toc_summary_counts(stderr);
    shown + hidden
}

fn assert_empty_toc(output: &CliOutput) {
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
        output.stderr, "okfq toc: 0 concepts\n",
        "expected exact zero-concept stderr summary, got {:?}",
        output.stderr
    );
}

fn assert_nested_toc(output: &CliOutput, expected_stdout: &str) -> usize {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    let count = parse_toc_summary_concepts(&output.stderr);
    assert!(
        count >= 1,
        "non-empty TOC must report at least 1 concept, got {:?}",
        output.stderr
    );
    assert_eq!(
        output.stdout, expected_stdout,
        "unexpected nested Markdown TOC output"
    );
    count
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
        "operational error must emit nothing on stdout, got {:?}",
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

fn assert_explicit_matches_omitted(bundle: &Path, extra_args: &[&str]) -> CliOutput {
    let before = fingerprint_tree(bundle);
    let explicit = run_toc_bundle(bundle, extra_args);
    let omitted = run_toc_omitted(bundle, extra_args);
    let after = fingerprint_tree(bundle);

    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);
    assert_eq!(
        after, before,
        "okfq toc must be strictly read-only and never mutate the bundle"
    );
    explicit
}

fn concept_doc(title: Option<&str>, description: Option<&str>) -> String {
    let mut yaml = String::from("---\ntype: Concept\n");
    if let Some(title) = title {
        yaml.push_str("title: ");
        yaml.push_str(title);
        yaml.push('\n');
    }
    if let Some(description) = description {
        yaml.push_str("description: ");
        yaml.push_str(description);
        yaml.push('\n');
    }
    yaml.push_str("---\n\n# Body\n");
    yaml
}

fn populate_nested_hierarchy(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("root.md"),
        concept_doc(Some("\"Root Concept\""), Some("\"Top-level entry.\"")),
    );
    write_file(
        &bundle_dir.join("a/alpha.md"),
        concept_doc(Some("\"Alpha\""), None),
    );
    write_file(
        &bundle_dir.join("a/b/beta.md"),
        concept_doc(Some("\"Beta\""), Some("\"Second-level entry.\"")),
    );
    write_file(
        &bundle_dir.join("a/b/c/gamma.md"),
        concept_doc(Some("\"Gamma\""), Some("\"Third-level entry.\"")),
    );
    // Child directory `deep/` has no direct concepts and concepts only in a 3-level descendant,
    // verifying `--depth 0` still lists `deep/` as concept-bearing.
    write_file(
        &bundle_dir.join("deep/x/y/leaf.md"),
        concept_doc(Some("\"Deep Leaf\""), None),
    );
    write_file(
        &bundle_dir.join("constraints/local/rust-toolset.md"),
        concept_doc(
            Some("\"Rust Toolset\""),
            Some("\"Fixed repository-local Rust toolset.\""),
        ),
    );
    write_file(
        &bundle_dir.join("constraints/specifications/okf-v0-3-conformance.md"),
        concept_doc(Some("\"OKF v0.3 Conformance\""), None),
    );
    // Sibling prefix directory verifies `<subdir>` scoping never leaks `constraints-extra/`.
    write_file(
        &bundle_dir.join("constraints-extra/other.md"),
        concept_doc(Some("\"Other\""), None),
    );
}

// -----------------------------------------------------------------------------
// Operational errors: bundle path & filesystem I/O (Exit status 2, REQ-TOC-01,
// REQ-TOC-07)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("toc-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    assert_operational_error(
        &run_toc_bundle(&missing, &[]),
        &["--bundle path", &missing_str],
    );

    let mut eq_arg = OsString::from("--bundle=");
    eq_arg.push(&missing);
    assert_operational_error(
        &run_okfq([OsStr::new("toc"), eq_arg.as_os_str()], None),
        &["--bundle path", &missing_str],
    );

    assert_operational_error(&run_okfq(["toc", "--bundle", ""], None), &["--bundle path"]);
    assert_operational_error(&run_okfq(["toc", "--bundle="], None), &["--bundle path"]);
}

#[test]
fn non_directory_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("toc-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    assert_operational_error(
        &run_toc_bundle(&readme, &[]),
        &["--bundle path", &readme_str],
    );
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2() {
    let temp = TempDir::new("toc-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" toc"#)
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
fn unreadable_bundle_root_files_and_inaccessible_cwd_exit_2_while_dot_and_external_are_unread() {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Unreadable explicit `--bundle <path>`.
    {
        let temp = TempDir::new("toc-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_toc_bundle(&bundle_dir, &[]),
            &["--bundle path", &bundle_str],
        );
    }

    // 2. Unreadable in-bundle `.md` file under target directory fails with exit 2 for default,
    //    `existing subdirectory`, `--depth 0` (even when nested below depth 0), and omitted
    //    `--bundle`, naming both `--bundle path` and the failing bundle-relative file path.
    {
        let temp = TempDir::new("toc-unreadable-md");
        let bundle_dir = temp.child("bundle");
        write_file(
            &bundle_dir.join("root.md"),
            concept_doc(Some("\"Root\""), None),
        );
        let locked_md = bundle_dir.join("constraints/deep/locked.md");
        write_file(&locked_md, concept_doc(Some("\"Locked\""), None));
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let bundle_str = bundle_dir.display().to_string();
        let canonical_bundle_str = bundle_dir
            .canonicalize()
            .expect("bundle dir canonicalizable")
            .display()
            .to_string();

        assert_operational_error(
            &run_toc_bundle(&bundle_dir, &[]),
            &[&bundle_str, "constraints/deep/locked.md"],
        );
        assert_operational_error(
            &run_toc_bundle(&bundle_dir, &["constraints"]),
            &[&bundle_str, "constraints/deep/locked.md"],
        );
        assert_operational_error(
            &run_toc_bundle(&bundle_dir, &["--depth", "0"]),
            &[&bundle_str, "constraints/deep/locked.md"],
        );
        assert_operational_error(
            &run_toc_omitted(&bundle_dir, &[]),
            &[&canonical_bundle_str, "constraints/deep/locked.md"],
        );
        assert_operational_error(
            &run_toc_omitted(&bundle_dir, &["constraints", "--depth", "0"]),
            &[&canonical_bundle_str, "constraints/deep/locked.md"],
        );
    }

    // 3. Unreadable `.md` inside a dot-path or behind an external-target symbolic link is never
    //    read, so `okfq toc` still exits 0.
    {
        let temp = TempDir::new("toc-unreadable-excluded");
        let bundle_dir = temp.child("bundle");
        let outside_dir = temp.child("outside");
        write_file(&bundle_dir.join("ok.md"), concept_doc(Some("\"Ok\""), None));
        let hidden_locked = bundle_dir.join(".hidden/locked.md");
        write_file(&hidden_locked, concept_doc(Some("\"Hidden\""), None));
        let ext_locked = outside_dir.join("locked.md");
        write_file(&ext_locked, concept_doc(Some("\"External\""), None));
        symlink(&ext_locked, &bundle_dir.join("ext-link.md"));

        let _hidden_guard = UnreadableGuard::new(hidden_locked, 0o600);
        let _ext_guard = UnreadableGuard::new(ext_locked, 0o600);

        assert_nested_toc(&run_toc_bundle(&bundle_dir, &[]), "- [Ok](ok.md)\n");
    }

    // 4. Inaccessible current working directory when `--bundle` is omitted.
    {
        let temp = TempDir::new("toc-inaccessible-cwd");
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
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" toc"#)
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
    let temp = TempDir::new("toc-non-utf8");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("ok.md"), concept_doc(Some("\"Ok\""), None));
    let bad_md = bundle_dir.join("concepts/bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bundle_str = bundle_dir.display().to_string();

    assert_operational_error(
        &run_toc_bundle(&bundle_dir, &[]),
        &[&bundle_str, "concepts/bad.md", "UTF-8"],
    );
    assert_operational_error(
        &run_toc_omitted(&bundle_dir, &[]),
        &["concepts/bad.md", "UTF-8"],
    );
}

// -----------------------------------------------------------------------------
// Operational errors: invalid TOC options & CLI usage (Exit status 2,
// REQ-TOC-03, REQ-TOC-07)
// -----------------------------------------------------------------------------

#[test]
fn invalid_depth_and_usage_exit_2_for_explicit_and_omitted_bundle() {
    let temp = TempDir::new("toc-invalid-options");
    let bundle_dir = temp.child("docs");
    populate_nested_hierarchy(&bundle_dir);

    let cases: &[(&[&str], &[&str])] = &[
        // invalid --depth
        (&["--depth", "-1"], &["--depth", "'-1'"]),
        (&["--depth=-2"], &["--depth", "'-2'"]),
        (&["--depth", "-0"], &["--depth", "'-0'"]),
        (&["--depth", "abc"], &["--depth", "'abc'"]),
        (&["--depth", ""], &["--depth", "''"]),
        (&["--depth="], &["--depth", "''"]),
        (&["--depth", "+1"], &["--depth", "'+1'"]),
        (&["--depth", "1.5"], &["--depth", "'1.5'"]),
        (&["--depth", "-abc"], &["--depth", "'-abc'"]),
        (
            &["--depth", "999999999999999999999999999999"],
            &["--depth", "999999999999999999999999999999"],
        ),
        // invalid --depth with an invalid <subdir> still fails from CLI alone
        (&["no-such-dir", "--depth", "-1"], &["--depth", "'-1'"]),
        // invalid usage: extra positional, missing flag values, duplicates, unknown flags
        (
            &["constraints", "behaviors"],
            &["behaviors", "positional", "<subdir>"],
        ),
        (&["--depth"], &["--depth"]),
        (&["--depth", "0", "--depth", "1"], &["--depth"]),
        (&["--depth=0", "--depth=1"], &["--depth"]),
        (&["--unknown"], &["--unknown"]),
        (&["-d"], &["-d"]),
        (&["--"], &["--"]),
        (&["--check"], &["--check"]),
        (&["--direction", "out"], &["--direction"]),
        (&["--edge", "link"], &["--edge"]),
        (&["--tag", "okfq"], &["--tag"]),
        (&["--json"], &["--json"]),
        (&["--write"], &["--write"]),
    ];

    let before = fingerprint_tree(&bundle_dir);
    for (extra_args, expected_needles) in cases {
        let explicit = run_toc_bundle(&bundle_dir, extra_args);
        assert_operational_error(&explicit, expected_needles);

        let omitted = run_toc_omitted(&bundle_dir, extra_args);
        assert_operational_error(&omitted, expected_needles);
    }

    // Missing `--bundle` value, duplicate `--bundle`, and pre-subcommand flag.
    assert_operational_error(
        &run_okfq(["toc", "--bundle"], None),
        &["missing value", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["toc", "--bundle", "a", "--bundle=b"], None),
        &["duplicate", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["--depth", "1", "toc"], None),
        &["unknown subcommand", "--depth"],
    );

    // Cross-subcommand non-regression: `links` still rejects `--depth 0` (`>= 1`), while
    // `deadlinks`, `validate`, `format`, and `find` still reject `--depth`.
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("root"),
                OsStr::new("--depth"),
                OsStr::new("0"),
            ],
            None,
        ),
        &["--depth", "'0'"],
    );
    for subcommand in ["deadlinks", "validate", "format", "find"] {
        assert_operational_error(
            &run_okfq([subcommand, "--depth", "0"], None),
            &["unexpected argument", "--depth"],
        );
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[cfg(unix)]
#[test]
fn non_utf8_toc_arguments_exit_2_without_panicking_and_bundle_preserves_raw_bytes() {
    use std::os::unix::ffi::OsStrExt;

    let temp = TempDir::new("toc-non-utf8-args");
    let raw_value = OsStr::from_bytes(b"bad-\xff-value");

    // Non-UTF-8 `<subdir>`.
    let subdir_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            raw_value,
        ],
        None,
    );
    assert_operational_error(&subdir_out, &["<subdir>", "non-UTF-8"]);

    // Non-UTF-8 `--depth` (both separate and `=` forms).
    let depth_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            OsStr::new("--depth"),
            raw_value,
        ],
        None,
    );
    assert_operational_error(&depth_out, &["--depth", "non-UTF-8"]);

    let raw_depth_eq = OsStr::from_bytes(b"--depth=bad-\xff");
    let depth_eq_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            raw_depth_eq,
        ],
        None,
    );
    assert_operational_error(&depth_eq_out, &["--depth", "non-UTF-8"]);

    // Non-UTF-8 extra positional.
    let extra_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            OsStr::new("constraints"),
            raw_value,
        ],
        None,
    );
    assert_operational_error(&extra_out, &["positional", "<subdir>"]);

    // Non-UTF-8 unknown flag.
    let raw_flag = OsStr::from_bytes(b"--bad-\xff");
    let flag_out = run_okfq([OsStr::new("toc"), raw_flag], None);
    assert_operational_error(&flag_out, &["unexpected argument"]);

    // Non-UTF-8 missing `--bundle` path does not panic and reports operational error.
    let missing_raw = temp.path().join(OsStr::from_bytes(b"missing-\xff"));
    let missing_out = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            missing_raw.as_os_str(),
        ],
        None,
    );
    assert_operational_error(&missing_out, &["--bundle path"]);
}

// -----------------------------------------------------------------------------
// Operational errors: invalid Target subdirectory (Exit status 2, REQ-TOC-02,
// REQ-TOC-07)
// -----------------------------------------------------------------------------

#[test]
fn invalid_target_subdirectories_exit_2_naming_subdir_and_reason() {
    let temp = TempDir::new("toc-invalid-subdir");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    populate_nested_hierarchy(&bundle_dir);
    create_dir(&bundle_dir.join("dir with spaces"));
    write_file(&bundle_dir.join("index.md"), "# Bundle Index\n");
    write_file(
        &bundle_dir.join("constraints/index.md"),
        "# Constraints Index\n",
    );
    write_file(&bundle_dir.join("log.md"), "# Log\n");
    write_file(&bundle_dir.join("README.md"), "# Readme\n");
    write_file(
        &bundle_dir.join("malformed.md"),
        "---\ntype: [broken\n---\n",
    );
    write_file(&bundle_dir.join("assets/diagram.png"), b"\x89PNG\r\n");
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_doc(Some("\"Hidden\""), None),
    );
    write_file(&bundle_dir.join(".schema/concept.json"), "{}\n");
    write_file(
        &bundle_dir.join("constraints/.hidden/secret.md"),
        concept_doc(Some("\"Nested Hidden\""), None),
    );

    // External directory with invalid UTF-8 bytes to prove external targets are never read.
    write_file(&outside_dir.join("invalid.md"), [0xff_u8, 0xfe]);
    write_file(
        &outside_dir.join("nested/ext.md"),
        concept_doc(Some("\"External\""), None),
    );
    #[cfg(unix)]
    {
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
        symlink(
            outside_dir.join("invalid.md"),
            &bundle_dir.join("ext-file.md"),
        );
    }

    let cases: &[(&str, &str)] = &[
        // missing subdirectory (including empty, case mismatch, invalid syntax, through file)
        ("", "no in-bundle directory"),
        ("no-such-dir", "no in-bundle directory"),
        ("Constraints", "no in-bundle directory"),
        ("constraints/Local", "no in-bundle directory"),
        ("missing/local", "no in-bundle directory"),
        (
            "constraints/local/rust-toolset.md/child",
            "no in-bundle directory",
        ),
        ("//", "no in-bundle directory"),
        ("constraints//local", "no in-bundle directory"),
        ("constraints#frag", "no in-bundle directory"),
        ("dir%20with%20spaces", "no in-bundle directory"),
        // file path (concept, reserved, non-concept, malformed, non-.md asset)
        ("constraints/local/rust-toolset.md", "file"),
        ("/constraints/local/rust-toolset.md", "file"),
        ("./constraints/local/rust-toolset.md/", "file"),
        ("index.md", "file"),
        ("constraints/index.md", "file"),
        ("log.md", "file"),
        ("README.md", "file"),
        ("malformed.md", "file"),
        ("assets/diagram.png", "file"),
        // dot-path
        (".hidden", "dot-path"),
        ("/.hidden", "dot-path"),
        ("./.hidden/", "dot-path"),
        (".schema", "dot-path"),
        ("constraints/.hidden", "dot-path"),
        ("...", "dot-path"),
        // path outside bundle root (lexical escape)
        ("..", "outside the bundle root"),
        ("../", "outside the bundle root"),
        ("/..", "outside the bundle root"),
        ("./..", "outside the bundle root"),
        ("../outside", "outside the bundle root"),
        ("/../outside", "outside the bundle root"),
        ("constraints/../../outside", "outside the bundle root"),
    ];

    let before = fingerprint_tree(&bundle_dir);
    for (subdir, expected_reason) in cases {
        let explicit = run_toc_bundle(&bundle_dir, &[subdir]);
        assert_operational_error(&explicit, &[subdir, expected_reason]);

        let omitted = run_toc_omitted(&bundle_dir, &[subdir]);
        assert_operational_error(&omitted, &[subdir, expected_reason]);
    }

    #[cfg(unix)]
    for ext_subdir in ["ext-dir", "ext-dir/", "ext-dir/nested", "ext-file.md"] {
        let explicit = run_toc_bundle(&bundle_dir, &[ext_subdir]);
        assert_operational_error(&explicit, &[ext_subdir, "outside the bundle root"]);

        let omitted = run_toc_omitted(&bundle_dir, &[ext_subdir]);
        assert_operational_error(&omitted, &[ext_subdir, "outside the bundle root"]);
    }

    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

// -----------------------------------------------------------------------------
// Empty & concept-free target directories (Exit status 0, empty stdout,
// REQ-TOC-04, REQ-TOC-06)
// -----------------------------------------------------------------------------

#[test]
fn empty_and_concept_free_target_directories_exit_0_with_empty_stdout() {
    // 1. `no concepts` (empty bundle root, explicit & omitted, default & `--depth 0`).
    {
        let temp = TempDir::new("toc-empty-root");
        let empty_dir = temp.child("empty");
        create_dir(&empty_dir);

        assert_empty_toc(&assert_explicit_matches_omitted(&empty_dir, &[]));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &empty_dir,
            &["--depth", "0"],
        ));
    }

    // 2. `concept-free subdirectories only` (bundle root and `existing subdirectory`,
    //    `default` and `--depth 0`).
    {
        let temp = TempDir::new("toc-concept-free-subdirs");
        let bundle_dir = temp.child("docs");
        create_dir(&bundle_dir.join("empty-dir/nested-empty"));
        write_file(&bundle_dir.join("assets-only/diagram.png"), b"PNG");
        write_file(
            &bundle_dir.join("assets-only/sub/UPPER.MD"),
            "---\ntype: Concept\n---\n",
        );
        write_file(
            &bundle_dir.join("reserved-only/index.md"),
            "---\ntype: Concept\ntitle: Ignored\n---\n",
        );
        write_file(&bundle_dir.join("non-concept-only/README.md"), "# Plain\n");

        assert_empty_toc(&assert_explicit_matches_omitted(&bundle_dir, &[]));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["--depth", "0"],
        ));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["--depth", "1"],
        ));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["empty-dir"],
        ));
        // `existing subdirectory` + `no concepts` (truly empty, zero-entry leaf directory).
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["empty-dir/nested-empty"],
        ));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["empty-dir/nested-empty", "--depth", "0"],
        ));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["assets-only"],
        ));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["assets-only", "--depth", "0"],
        ));
    }

    // 3. `excluded entries only` (reserved files, non-concept `.md`, assets, dot-paths,
    //    external-target symlinks, malformed YAML frontmatter).
    {
        let temp = TempDir::new("toc-excluded-only");
        let bundle_dir = temp.child("docs");
        let outside_dir = temp.child("outside");

        write_file(
            &bundle_dir.join("index.md"),
            "---\nokf_version: \"0.3\"\ntype: Concept\ntitle: Root Index\n---\n",
        );
        write_file(
            &bundle_dir.join("log.md"),
            "---\ntype: Concept\ntitle: Root Log\n---\n",
        );
        write_file(&bundle_dir.join("README.md"), "# No frontmatter\n");
        write_file(&bundle_dir.join("null-type.md"), "---\ntype: null\n---\n");
        write_file(&bundle_dir.join("empty-type.md"), "---\ntype: \"\"\n---\n");
        write_file(&bundle_dir.join("ws-type.md"), "---\ntype: \"   \"\n---\n");
        write_file(&bundle_dir.join("int-type.md"), "---\ntype: 123\n---\n");
        write_file(
            &bundle_dir.join("list-type.md"),
            "---\ntype: [Concept]\n---\n",
        );
        write_file(&bundle_dir.join("asset.svg"), "<svg/>");
        write_file(
            &bundle_dir.join("UPPER.MD"),
            concept_doc(Some("\"Upper\""), None),
        );
        write_file(
            &bundle_dir.join(".dotfile.md"),
            concept_doc(Some("\"Dotfile\""), None),
        );
        write_file(
            &bundle_dir.join(".hidden/secret.md"),
            concept_doc(Some("\"Hidden\""), None),
        );
        write_file(
            &bundle_dir.join(".schema/schema.md"),
            concept_doc(Some("\"Schema\""), None),
        );
        write_file(&bundle_dir.join("unclosed.md"), "---\ntype: Concept\n");
        write_file(
            &bundle_dir.join("bad-yaml.md"),
            "---\ntype: [unclosed\n---\n",
        );
        write_file(
            &bundle_dir.join("dup-key.md"),
            "---\ntype: A\ntype: B\n---\n",
        );
        write_file(&bundle_dir.join("seq-root.md"), "---\n- item\n---\n");

        write_file(
            &outside_dir.join("ext-concept.md"),
            concept_doc(Some("\"External\""), None),
        );
        write_file(&outside_dir.join("ext-invalid-utf8.md"), [0xff_u8, 0xfe]);
        #[cfg(unix)]
        {
            symlink(
                outside_dir.join("ext-concept.md"),
                &bundle_dir.join("ext-concept.md"),
            );
            symlink(&outside_dir, &bundle_dir.join("ext-dir"));
        }

        assert_empty_toc(&assert_explicit_matches_omitted(&bundle_dir, &[]));
        assert_empty_toc(&assert_explicit_matches_omitted(
            &bundle_dir,
            &["--depth", "0"],
        ));
    }
}

// -----------------------------------------------------------------------------
// Direct concepts, nested hierarchy, <subdir> scoping, and --depth levels
// (REQ-TOC-02, REQ-TOC-03, REQ-TOC-05, REQ-TOC-06)
// -----------------------------------------------------------------------------

#[test]
fn direct_concepts_only_at_root_and_subdir_emit_flat_sorted_markdown_list() {
    let temp = TempDir::new("toc-direct-concepts");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("zeta.md"),
        concept_doc(Some("\"Zeta\""), Some("\"Last alphabetically.\"")),
    );
    write_file(
        &bundle_dir.join("alpha.md"),
        concept_doc(Some("\"Alpha\""), None),
    );

    let expected = "\
- [Alpha](alpha.md)
- [Zeta](zeta.md) - Last alphabetically.
";
    assert_nested_toc(&assert_explicit_matches_omitted(&bundle_dir, &[]), expected);
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "0"]),
        expected,
    );
}

#[test]
fn nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order() {
    let temp = TempDir::new("toc-nested-hierarchy");
    let bundle_dir = temp.child("docs");
    populate_nested_hierarchy(&bundle_dir);
    write_file(
        &bundle_dir.join("-dash-dir/item.md"),
        concept_doc(Some("\"Dash Item\""), None),
    );
    write_file(
        &bundle_dir.join("dir with spaces/sub%20#1/note.md"),
        concept_doc(Some("\"Special Dir Note\""), None),
    );

    // 1. Full bundle, omitted `--depth` (default unlimited), including root aliases `/`, `.`, `./`.
    let expected_full = "\
- -dash-dir/
  - [Dash Item](-dash-dir/item.md)
- a/
  - [Alpha](a/alpha.md)
  - b/
    - [Beta](a/b/beta.md) - Second-level entry.
    - c/
      - [Gamma](a/b/c/gamma.md) - Third-level entry.
- constraints/
  - local/
    - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
  - specifications/
    - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md)
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
    - y/
      - [Deep Leaf](deep/x/y/leaf.md)
- dir with spaces/
  - sub%20#1/
    - [Special Dir Note](dir with spaces/sub%20#1/note.md)
- [Root Concept](root.md) - Top-level entry.
";
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &[]),
        expected_full,
    );
    for root_alias in ["/", ".", "./"] {
        assert_nested_toc(
            &assert_explicit_matches_omitted(&bundle_dir, &[root_alias]),
            expected_full,
        );
    }

    // 2. `--depth 0` (and `--depth=0`, `--depth 00`): direct concepts + unexpanded child dir
    //    names, including `deep/` whose only concept lives 3 levels down.
    let expected_depth_0 = "\
- -dash-dir/
- a/
- constraints/
- constraints-extra/
- deep/
- dir with spaces/
- [Root Concept](root.md) - Top-level entry.
";
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "0"]),
        expected_depth_0,
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth=0"]),
        expected_depth_0,
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "00"]),
        expected_depth_0,
    );

    // 3. `--depth 1`: expands child directories, lists grandchild directory names unexpanded.
    let expected_depth_1 = "\
- -dash-dir/
  - [Dash Item](-dash-dir/item.md)
- a/
  - [Alpha](a/alpha.md)
  - b/
- constraints/
  - local/
  - specifications/
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
- dir with spaces/
  - sub%20#1/
- [Root Concept](root.md) - Top-level entry.
";
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "1"]),
        expected_depth_1,
    );

    // 4. `--depth 2`: expands child & grandchild directories, lists great-grandchildren unexpanded.
    let expected_depth_2 = "\
- -dash-dir/
  - [Dash Item](-dash-dir/item.md)
- a/
  - [Alpha](a/alpha.md)
  - b/
    - [Beta](a/b/beta.md) - Second-level entry.
    - c/
- constraints/
  - local/
    - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
  - specifications/
    - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md)
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
    - y/
- dir with spaces/
  - sub%20#1/
    - [Special Dir Note](dir with spaces/sub%20#1/note.md)
- [Root Concept](root.md) - Top-level entry.
";
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "2"]),
        expected_depth_2,
    );

    // 5. `--depth 3` and large depth match unlimited output identically.
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "3"]),
        expected_full,
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "99"]),
        expected_full,
    );

    // 6. `<subdir>` scoping keeps full bundle-relative concept paths and accepts optional leading
    //    `/` or `./`, optional trailing `/`, dash-prefixed via `./-dash-dir` / `/-dash-dir`, and
    //    literal special characters.
    let expected_constraints = "\
- local/
  - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
- specifications/
  - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md)
";
    for variant in [
        "constraints",
        "/constraints",
        "./constraints",
        "constraints/",
        "/constraints/",
        "./constraints/",
        "/constraints/./local/../",
    ] {
        assert_nested_toc(
            &assert_explicit_matches_omitted(&bundle_dir, &[variant]),
            expected_constraints,
        );
    }

    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["./constraints/local/"]),
        "- [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["./-dash-dir"]),
        "- [Dash Item](-dash-dir/item.md)\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["/-dash-dir"]),
        "- [Dash Item](-dash-dir/item.md)\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["dir with spaces/sub%20#1"]),
        "- [Special Dir Note](dir with spaces/sub%20#1/note.md)\n",
    );

    // 7. Combined `<subdir>` + omitted `--depth` / `--depth 0` / `--depth 1` / `--depth 2` /
    //    `--depth 3` (adding a third nested directory level `a/b/c/d/delta.md` beneath `a/` so
    //    `a --depth 2` verifies an unexpanded level-2 directory `d/` while omitted `--depth` and
    //    `--depth 3` expand all three levels).
    write_file(
        &bundle_dir.join("a/b/c/d/delta.md"),
        concept_doc(Some("\"Delta\""), Some("\"Fourth-level entry.\"")),
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["constraints", "--depth", "0"]),
        "- local/\n- specifications/\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["constraints", "--depth", "1"]),
        expected_constraints,
    );
    let expected_a_full = "\
- [Alpha](a/alpha.md)
- b/
  - [Beta](a/b/beta.md) - Second-level entry.
  - c/
    - d/
      - [Delta](a/b/c/d/delta.md) - Fourth-level entry.
    - [Gamma](a/b/c/gamma.md) - Third-level entry.
";
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["a"]),
        expected_a_full,
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["a", "--depth", "0"]),
        "- [Alpha](a/alpha.md)\n- b/\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["a", "--depth", "1"]),
        "- [Alpha](a/alpha.md)\n- b/\n  - [Beta](a/b/beta.md) - Second-level entry.\n  - c/\n",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["a", "--depth", "2"]),
        "\
- [Alpha](a/alpha.md)
- b/
  - [Beta](a/b/beta.md) - Second-level entry.
  - c/
    - d/
    - [Gamma](a/b/c/gamma.md) - Third-level entry.
",
    );
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["a", "--depth", "3"]),
        expected_a_full,
    );

    // 8. Arbitrary CLI option/positional order, `--bundle=<path>`, and `--bundle .`.
    let mut bundle_eq = OsString::from("--bundle=");
    bundle_eq.push(&bundle_dir);
    assert_nested_toc(
        &run_okfq(
            [
                OsStr::new("toc"),
                OsStr::new("--depth=1"),
                OsStr::new("a"),
                bundle_eq.as_os_str(),
            ],
            None,
        ),
        "- [Alpha](a/alpha.md)\n- b/\n  - [Beta](a/b/beta.md) - Second-level entry.\n  - c/\n",
    );
    assert_nested_toc(
        &run_okfq(
            ["toc", "--bundle", ".", "constraints", "--depth", "0"],
            Some(&bundle_dir),
        ),
        "- local/\n- specifications/\n",
    );
}

// -----------------------------------------------------------------------------
// Nested hierarchy with concept-free subdirectories, excluded entries, and
// symlinks (REQ-TOC-04, REQ-TOC-05)
// -----------------------------------------------------------------------------

#[test]
fn nested_hierarchy_prunes_concept_free_subdirs_and_excludes_non_concepts_reserved_dots_and_ext_symlinks()
 {
    let temp = TempDir::new("toc-mixed-excluded");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    populate_nested_hierarchy(&bundle_dir);

    // Case-distinct `Index.md` and `LOG.md` (placed in `a/`, which has no lowercase reserved
    // `index.md` or `log.md` to avoid collisions on case-insensitive filesystems) are NOT reserved
    // and MUST be included.
    write_file(
        &bundle_dir.join("a/Index.md"),
        concept_doc(Some("\"Capital Index\""), None),
    );
    write_file(
        &bundle_dir.join("a/LOG.md"),
        concept_doc(Some("\"Capital Log\""), None),
    );

    // Concept-free subdirectories (single-level and nested).
    create_dir(&bundle_dir.join("empty-dir/nested-empty"));
    create_dir(&bundle_dir.join("constraints/empty-sub"));
    write_file(&bundle_dir.join("assets-only/diagram.png"), b"PNG");
    write_file(
        &bundle_dir.join("assets-only/UPPER.MD"),
        concept_doc(Some("\"Upper\""), None),
    );

    // Reserved files at root and subdirectories (even with concept-like frontmatter).
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Concept\ntitle: Ignored Root Index\n---\n",
    );
    write_file(
        &bundle_dir.join("constraints/index.md"),
        "---\ntype: Concept\ntitle: Ignored Subdir Index\n---\n",
    );
    write_file(
        &bundle_dir.join("constraints/log.md"),
        "---\ntype: Concept\ntitle: Ignored Subdir Log\n---\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "---\ntype: Concept\ntitle: Ignored Log\n---\n",
    );

    // Non-concept `.md` files and malformed frontmatter `.md` files.
    write_file(&bundle_dir.join("README.md"), "# Readme\n");
    write_file(
        &bundle_dir.join("constraints/notes.md"),
        "---\ntitle: No Type\n---\n",
    );
    write_file(
        &bundle_dir.join("malformed-only/unclosed.md"),
        "---\ntype: Concept\n",
    );
    write_file(
        &bundle_dir.join("malformed-only/bad-yaml.md"),
        "---\ntype: [broken\n---\n",
    );
    write_file(
        &bundle_dir.join("constraints/dup-key.md"),
        "---\ntype: A\ntype: B\n---\n",
    );
    write_file(
        &bundle_dir.join("constraints/non-map.md"),
        "---\n- item\n---\n",
    );

    // Dot-paths at root and nested.
    write_file(
        &bundle_dir.join(".dotfile.md"),
        concept_doc(Some("\"Dotfile\""), None),
    );
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_doc(Some("\"Hidden\""), None),
    );
    write_file(
        &bundle_dir.join(".schema/concept.json"),
        "{\"type\":\"object\"}\n",
    );
    write_file(
        &bundle_dir.join("constraints/.secret/item.md"),
        concept_doc(Some("\"Nested Secret\""), None),
    );

    // External-target symlinks (pointing to external concept and invalid UTF-8 file) + valid
    // cyclic in-bundle symlink that must terminate cleanly without hanging.
    write_file(
        &outside_dir.join("ext.md"),
        concept_doc(Some("\"External\""), None),
    );
    write_file(&outside_dir.join("bad-utf8.md"), [0xff_u8, 0xfe]);
    #[cfg(unix)]
    {
        symlink(outside_dir.join("ext.md"), &bundle_dir.join("ext-link.md"));
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
        symlink(
            bundle_dir.join("constraints"),
            &bundle_dir.join("constraints/cycle-self"),
        );
    }

    // At `default` (omitted `--depth`): full nested tree with all concept-free subdirs pruned
    // and all excluded entries omitted.
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &[]),
        "\
- a/
  - [Capital Index](a/Index.md)
  - [Capital Log](a/LOG.md)
  - [Alpha](a/alpha.md)
  - b/
    - [Beta](a/b/beta.md) - Second-level entry.
    - c/
      - [Gamma](a/b/c/gamma.md) - Third-level entry.
- constraints/
  - local/
    - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
  - specifications/
    - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md)
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
    - y/
      - [Deep Leaf](deep/x/y/leaf.md)
- [Root Concept](root.md) - Top-level entry.
",
    );

    // At `--depth 0`: zero concept-free subdirs, zero excluded entries, exact concept-bearing dirs.
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "0"]),
        "\
- a/
- constraints/
- constraints-extra/
- deep/
- [Root Concept](root.md) - Top-level entry.
",
    );

    // At `--depth 1`: expands only concept-bearing children (including case-distinct `a/Index.md`
    // and `a/LOG.md`), and excludes reserved `index.md`/`log.md`, `constraints/empty-sub`, and
    // `constraints/.secret/`.
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["--depth", "1"]),
        "\
- a/
  - [Capital Index](a/Index.md)
  - [Capital Log](a/LOG.md)
  - [Alpha](a/alpha.md)
  - b/
- constraints/
  - local/
  - specifications/
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
- [Root Concept](root.md) - Top-level entry.
",
    );

    // Scoped `<subdir>` (`/constraints`) with default unlimited depth.
    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &["/constraints"]),
        "\
- local/
  - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
- specifications/
  - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md)
",
    );
}

// -----------------------------------------------------------------------------
// Concepts without title/description, whitespace collapsing, and sorting
// (REQ-TOC-05)
// -----------------------------------------------------------------------------

#[test]
fn handles_title_fallbacks_description_omissions_whitespace_collapsing_and_unicode_sorting() {
    let temp = TempDir::new("toc-metadata-and-sorting");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("01-full.md"),
        "---\ntype: Concept\ntitle: Full Title\ndescription: Concise summary.\n---\n",
    );
    write_file(
        &bundle_dir.join("02-absent-title.md"),
        "---\ntype: Concept\ndescription: Has description only.\n---\n",
    );
    write_file(
        &bundle_dir.join("03-absent-desc.md"),
        "---\ntype: Concept\ntitle: Has Title Only\n---\n",
    );
    write_file(
        &bundle_dir.join("04-both-absent.md"),
        "---\ntype: Concept\n---\n",
    );
    write_file(
        &bundle_dir.join("05-nulls.md"),
        "---\ntype: Concept\ntitle: null\ndescription: ~\n---\n",
    );
    write_file(
        &bundle_dir.join("06-empty-and-ws.md"),
        "---\ntype: Concept\ntitle: \"   \\t\\n\\r\\n\u{3000} \"\ndescription: \"\"\n---\n",
    );
    write_file(
        &bundle_dir.join("07-empty-lists.md"),
        "---\ntype: Concept\ntitle: []\ndescription: []\n---\n",
    );
    write_file(
        &bundle_dir.join("08-non-strings.md"),
        "---\ntype: Concept\ntitle: 42\ndescription: true\n---\n",
    );
    write_file(
        &bundle_dir.join("09-yaml12-plain.md"),
        "---\ntype: Concept\ntitle: yes\ndescription: no\n---\n",
    );
    write_file(
        &bundle_dir.join("10-multiline.md"),
        "---\r\ntype: Concept\r\ntitle: \"  Title Line 1\\r\\n\\r\\n  Line 2  \"\r\ndescription: |\r\n  First line.\r\n\r\n  Second line.\r\n---\r\n",
    );
    write_file(
        &bundle_dir.join("11-unicode-breaks.md"),
        "---\ntype: Concept\ntitle: \" \u{65e5}\u{672c}\u{8a9e}\u{2028}\u{30bf}\u{30a4}\u{30c8}\u{30eb} \"\ndescription: \"Part A\u{0085}Part B\u{2029}Part C\"\n---\n",
    );
    write_file(
        &bundle_dir.join("12-v0.3.spec.md"),
        "---\ntype: Concept\ndescription: Multi-dot stem fallback.\n---\n",
    );
    // Mixed sibling sorting: Unicode code point of `<dir-name>` vs `<file-name>.md`.
    // '-' (0x2D) < '.' (0x2E), 'B' (0x42) < 'a' (0x61), and ASCII < U+65E5.
    write_file(
        &bundle_dir.join("B/upper.md"),
        concept_doc(Some("\"Upper Dir\""), None),
    );
    write_file(
        &bundle_dir.join("foo/inside.md"),
        concept_doc(Some("\"Inside Foo\""), None),
    );
    write_file(
        &bundle_dir.join("foo-bar.md"),
        concept_doc(Some("\"Foo Hyphen\""), None),
    );
    write_file(
        &bundle_dir.join("foo.md"),
        concept_doc(Some("\"Foo File\""), None),
    );
    write_file(
        &bundle_dir.join("\u{65e5}\u{672c}\u{8a9e}.md"),
        concept_doc(None, None),
    );

    assert_nested_toc(
        &assert_explicit_matches_omitted(&bundle_dir, &[]),
        "\
- [Full Title](01-full.md) - Concise summary.
- [02-absent-title](02-absent-title.md) - Has description only.
- [Has Title Only](03-absent-desc.md)
- [04-both-absent](04-both-absent.md)
- [05-nulls](05-nulls.md)
- [06-empty-and-ws](06-empty-and-ws.md)
- [07-empty-lists](07-empty-lists.md)
- [08-non-strings](08-non-strings.md)
- [yes](09-yaml12-plain.md) - no
- [Title Line 1 Line 2](10-multiline.md) - First line. Second line.
- [\u{65e5}\u{672c}\u{8a9e} \u{30bf}\u{30a4}\u{30c8}\u{30eb}](11-unicode-breaks.md) - Part A Part B Part C
- [12-v0.3.spec](12-v0.3.spec.md) - Multi-dot stem fallback.
- B/
  - [Upper Dir](B/upper.md)
- foo/
  - [Inside Foo](foo/inside.md)
- [Foo Hyphen](foo-bar.md)
- [Foo File](foo.md)
- [\u{65e5}\u{672c}\u{8a9e}](\u{65e5}\u{672c}\u{8a9e}.md)
",
    );
}

// -----------------------------------------------------------------------------
// Strictly read-only & repeated invocation determinism (REQ-TOC-08)
// -----------------------------------------------------------------------------

#[test]
fn repeated_invocations_are_deterministic_and_leave_bundle_and_outside_unchanged() {
    let temp = TempDir::new("toc-repeatable");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    populate_nested_hierarchy(&bundle_dir);
    write_file(&outside_dir.join("sentinel.txt"), "untouched\n");

    let before_all = fingerprint_tree(temp.path());

    // Repeated invocation flow from `docs/use-cases/show-toc.md`:
    // `toc --bundle ./docs constraints --depth 1 -> toc --bundle ./docs constraints --depth 1`
    let first = run_toc_bundle(&bundle_dir, &["constraints", "--depth", "1"]);
    let second = run_toc_bundle(&bundle_dir, &["constraints", "--depth", "1"]);
    assert_eq!(first.code, Some(0));
    assert_eq!(first.code, second.code);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
    assert!(parse_toc_summary_concepts(&first.stderr) >= 1);

    // Repeated full-bundle omitted `--bundle` invocations also produce identical output.
    let first_omitted = run_toc_omitted(&bundle_dir, &[]);
    let second_omitted = run_toc_omitted(&bundle_dir, &[]);
    assert_eq!(first_omitted.code, Some(0));
    assert_eq!(first_omitted.code, second_omitted.code);
    assert_eq!(first_omitted.stdout, second_omitted.stdout);
    assert_eq!(first_omitted.stderr, second_omitted.stderr);

    assert_eq!(
        fingerprint_tree(temp.path()),
        before_all,
        "repeated okfq toc invocations must never create, modify, or delete any file"
    );
}

// -----------------------------------------------------------------------------
// Repository `docs/` bundle verification
// -----------------------------------------------------------------------------

#[test]
fn repository_docs_bundle_produces_expected_toc_across_depths_and_subdirs() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let assert_valid_toc_format = |output: &CliOutput| -> usize {
        assert_eq!(
            output.code,
            Some(0),
            "expected exit 0; stdout={:?}, stderr={:?}",
            output.stdout,
            output.stderr
        );
        let concepts = parse_toc_summary_concepts(&output.stderr);
        assert!(
            concepts >= 1,
            "non-empty TOC must report >= 1 concept, got {:?}",
            output.stderr
        );
        assert!(
            output.stdout.ends_with('\n'),
            "expected LF-terminated stdout, got {:?}",
            output.stdout
        );
        assert!(
            !output.stdout.contains('\r'),
            "TOC output must use LF line endings only"
        );
        for line in output.stdout.lines() {
            let leading_spaces = line.bytes().take_while(|byte| *byte == b' ').count();
            assert_eq!(
                leading_spaces % 2,
                0,
                "indentation must be a multiple of 2 spaces: {line:?}"
            );
            let trimmed = &line[leading_spaces..];
            assert!(
                trimmed.starts_with("- "),
                "every TOC line must be a Markdown bullet: {line:?}"
            );
            assert!(
                !line.contains("(index.md)")
                    && !line.contains("/index.md)")
                    && !line.contains("(log.md)")
                    && !line.contains("/log.md)"),
                "reserved files must never appear in TOC: {line:?}"
            );
        }
        concepts
    };

    // 1. `--depth 0` (explicit `--bundle docs` and omitted `--bundle` with cwd `docs`).
    let expected_depth_0 = "\
- actors/
- behaviors/
- constraints/
- quality-assurance/
- rules/
- use-cases/
";
    let depth_0 = run_okfq(
        ["toc", "--bundle", "docs", "--depth", "0"],
        Some(&repo_root),
    );
    let depth_0_omitted = run_toc_omitted(&docs_dir, &["--depth", "0"]);
    assert_nested_toc(&depth_0, expected_depth_0);
    assert_eq!(depth_0.stdout, depth_0_omitted.stdout);

    // 2. `--depth 1` (expands top-level directories; leaves the files under
    //    `constraints/specifications/` unexpanded).
    let depth_1 = run_okfq(
        ["toc", "--bundle", "docs", "--depth", "1"],
        Some(&repo_root),
    );
    let depth_1_omitted = run_toc_omitted(&docs_dir, &["--depth", "1"]);
    assert_valid_toc_format(&depth_1);
    assert_eq!(depth_1.stdout, depth_1_omitted.stdout);
    assert!(
        depth_1
            .stdout
            .contains("  - [Developer](actors/developer.md) - ")
    );
    assert!(depth_1.stdout.contains("  - [toc](behaviors/toc.md) - "));
    assert!(
        depth_1
            .stdout
            .contains("- constraints/\n  - specifications/\n"),
        "constraints/ must list only specifications/: {:?}",
        depth_1.stdout
    );
    // The link target is matched with its opening parenthesis so that the sibling
    // `quality-assurance/okf-v0-3-conformance.md` (same stem, listed at depth 1) is not
    // confused with it.
    assert!(
        !depth_1
            .stdout
            .contains("(constraints/specifications/okf-v0-3-conformance.md)"),
        "--depth 1 must not expand grandchild file constraints/specifications/okf-v0-3-conformance.md"
    );
    assert!(
        depth_1
            .stdout
            .contains("  - [Rust Toolset](rules/rust-toolset.md) - "),
        "rules/ must list the migrated rule documents at depth 1: {:?}",
        depth_1.stdout
    );
    assert!(
        depth_1
            .stdout
            .contains("  - [Show a Table of Contents for an OKF Bundle](use-cases/show-toc.md) - ")
    );

    // 3. Full bundle (omitted `--depth`) expands `constraints/specifications/` as well.
    let full = run_okfq(["toc", "--bundle", "docs"], Some(&repo_root));
    let full_omitted = run_toc_omitted(&docs_dir, &[]);
    assert_valid_toc_format(&full);
    assert_eq!(full.stdout, full_omitted.stdout);
    assert!(full.stdout.contains(
        "  - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md) - "
    ));
    assert!(
        full.stdout
            .contains("  - [Rust Toolset](rules/rust-toolset.md) - ")
    );
    assert!(full.stdout.contains("  - [toc](behaviors/toc.md) - "));
    assert!(
        full.stdout
            .contains("  - [Show a Table of Contents for an OKF Bundle](use-cases/show-toc.md) - ")
    );

    // 4. `<subdir>` `constraints` (explicit, omitted, leading `/`, trailing `/`, `--depth 0`,
    //    and `./rules/` for a directory holding concepts directly).
    let constraints = run_okfq(["toc", "--bundle", "docs", "constraints"], Some(&repo_root));
    let constraints_omitted = run_toc_omitted(&docs_dir, &["constraints"]);
    let constraints_slash = run_okfq(
        ["toc", "--bundle", "docs", "/constraints/"],
        Some(&repo_root),
    );
    assert_valid_toc_format(&constraints);
    assert_eq!(constraints.stdout, constraints_omitted.stdout);
    assert_eq!(constraints.stdout, constraints_slash.stdout);
    assert!(constraints.stdout.starts_with("- specifications/\n"));
    assert!(constraints.stdout.contains(
        "  - [OKF v0.3 Conformance](constraints/specifications/okf-v0-3-conformance.md) - "
    ));
    assert!(
        !constraints.stdout.contains("local/"),
        "constraints/ must not contain a local/ subdirectory anymore: {:?}",
        constraints.stdout
    );
    assert!(
        !constraints.stdout.contains("actors/developer.md"),
        "constraints <subdir> must not include concepts outside constraints/"
    );

    let constraints_depth_0 = run_okfq(
        ["toc", "--bundle", "docs", "constraints", "--depth", "0"],
        Some(&repo_root),
    );
    let constraints_depth_0_omitted = run_toc_omitted(&docs_dir, &["constraints", "--depth", "0"]);
    assert_nested_toc(&constraints_depth_0, "- specifications/\n");
    assert_eq!(
        constraints_depth_0.stdout,
        constraints_depth_0_omitted.stdout
    );

    let rules_local = run_okfq(["toc", "--bundle", "docs", "./rules/"], Some(&repo_root));
    assert_valid_toc_format(&rules_local);
    assert!(
        rules_local
            .stdout
            .contains("- [Rust Toolset](rules/rust-toolset.md) - ")
    );

    assert_eq!(
        fingerprint_tree(&docs_dir),
        before,
        "running okfq toc against docs/ must never mutate docs/"
    );
}

#[test]
fn host_path_resolution_inside_and_outside_bundle_preserves_containment_and_case_sensitivity() {
    let temp = TempDir::new("toc-host-paths");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    populate_nested_hierarchy(&bundle_dir);
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_doc(Some("\"Hidden\""), None),
    );
    write_file(
        &outside_dir.join("external.md"),
        concept_doc(Some("\"External\""), None),
    );
    write_file(&outside_dir.join("bad.md"), [0xff_u8, 0xfe]);

    #[cfg(unix)]
    {
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
        symlink(
            bundle_dir.join("constraints"),
            &bundle_dir.join("constraints-link"),
        );
        symlink(
            bundle_dir.join("constraints"),
            &bundle_dir.join(".hidden-dir-link"),
        );
        symlink(".", &bundle_dir.join(".dot-root-loop"));
    }

    let canonical_bundle = std::fs::canonicalize(&bundle_dir)
        .expect("bundle canonicalizes")
        .display()
        .to_string();
    let expected_constraints = run_toc_bundle(&bundle_dir, &["constraints"]);
    let expected_root = run_toc_bundle(&bundle_dir, &[]);
    let abs_constraints = bundle_dir.join("constraints");
    let canon_constraints =
        std::fs::canonicalize(&abs_constraints).expect("constraints canonicalizes");

    // 1. Host-relative and host-absolute paths to a subdirectory inside the bundle resolve.
    for out in [
        run_okfq(
            ["toc", "--bundle", "docs", "docs/constraints"],
            Some(temp.path()),
        ),
        run_okfq(
            ["toc", "--bundle", "docs", "./docs/constraints/"],
            Some(temp.path()),
        ),
        run_okfq(
            [
                OsStr::new("toc"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                abs_constraints.as_os_str(),
            ],
            None,
        ),
        run_okfq(
            [
                OsStr::new("toc"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                canon_constraints.as_os_str(),
            ],
            None,
        ),
    ] {
        assert_nested_toc(&out, &expected_constraints.stdout);
    }

    // 2. Host path resolving to the bundle root itself renders the full bundle TOC.
    for out in [
        run_okfq(["toc", "--bundle", "docs", "docs"], Some(temp.path())),
        run_okfq(["toc", "--bundle", "docs", "docs/"], Some(temp.path())),
        run_okfq(
            [
                OsStr::new("toc"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                bundle_dir.as_os_str(),
            ],
            None,
        ),
    ] {
        assert_nested_toc(&out, &expected_root.stdout);
    }

    // 3. Case-mismatched host path, host path to a file, and host path to a dot-path fail cleanly.
    assert_operational_error(
        &run_okfq(
            ["toc", "--bundle", "docs", "docs/Constraints"],
            Some(temp.path()),
        ),
        &["docs/Constraints", "no in-bundle directory"],
    );
    assert_operational_error(
        &run_okfq(
            [
                "toc",
                "--bundle",
                "docs",
                "docs/constraints/local/rust-toolset.md",
            ],
            Some(temp.path()),
        ),
        &["docs/constraints/local/rust-toolset.md", "file"],
    );
    assert_operational_error(
        &run_okfq(
            ["toc", "--bundle", "docs", "docs/.hidden"],
            Some(temp.path()),
        ),
        &["docs/.hidden", "dot-path"],
    );

    // 4. Host paths outside the canonical bundle root are rejected naming the bundle root.
    let abs_outside_missing = outside_dir.join("missing");
    for (args, expected_operand) in [
        (
            vec![
                OsString::from("toc"),
                OsString::from("--bundle"),
                OsString::from("docs"),
                OsString::from("outside"),
            ],
            "outside".to_owned(),
        ),
        (
            vec![
                OsString::from("toc"),
                OsString::from("--bundle"),
                bundle_dir.as_os_str().to_os_string(),
                outside_dir.as_os_str().to_os_string(),
            ],
            outside_dir.display().to_string(),
        ),
        (
            vec![
                OsString::from("toc"),
                OsString::from("--bundle"),
                bundle_dir.as_os_str().to_os_string(),
                abs_outside_missing.as_os_str().to_os_string(),
            ],
            abs_outside_missing.display().to_string(),
        ),
    ] {
        let out = run_okfq(args, Some(temp.path()));
        assert_operational_error(
            &out,
            &[
                &expected_operand,
                "outside the bundle root",
                &canonical_bundle,
            ],
        );
    }

    // 5. Symlink containment: in-bundle symlink (with and without trailing `/`) resolves;
    //    dot-prefixed, case-mismatched, and external symlinks are rejected.
    #[cfg(unix)]
    {
        for out in [
            run_okfq(
                ["toc", "--bundle", "docs", "docs/constraints-link"],
                Some(temp.path()),
            ),
            run_okfq(
                ["toc", "--bundle", "docs", "docs/constraints-link/"],
                Some(temp.path()),
            ),
        ] {
            assert_nested_toc(&out, &expected_constraints.stdout);
        }
        let expected_constraints_link = run_toc_bundle(&bundle_dir, &["constraints-link"]);
        assert_nested_toc(
            &run_okfq(
                ["toc", "--bundle", ".", "constraints-link/"],
                Some(&bundle_dir),
            ),
            &expected_constraints_link.stdout,
        );

        // Single-component dot-prefixed symlinks under explicit `--bundle .` are rejected.
        for dot_operand in [
            ".hidden-dir-link",
            ".hidden-dir-link/",
            ".dot-root-loop",
            ".dot-root-loop/",
            ".dot-root-loop/constraints",
        ] {
            let out = run_okfq(["toc", "--bundle", ".", dot_operand], Some(&bundle_dir));
            assert_operational_error(&out, &[dot_operand, "dot-path"]);
        }

        // In-bundle dot-prefixed symlink targeting `.` is also rejected under `--bundle docs`.
        for dot_host in [
            "docs/.dot-root-loop",
            "docs/.dot-root-loop/",
            "docs/.dot-root-loop/constraints",
        ] {
            let out = run_okfq(["toc", "--bundle", "docs", dot_host], Some(temp.path()));
            assert_operational_error(&out, &[dot_host, "dot-path"]);
        }

        // Case-mismatched single-component and trailing-slash directory symlinks fail
        // case-sensitively on both case-sensitive (Linux) and case-insensitive (macOS) FS.
        for mismatched in ["CONSTRAINTS-LINK", "CONSTRAINTS-LINK/"] {
            let out = run_okfq(["toc", "--bundle", ".", mismatched], Some(&bundle_dir));
            assert_operational_error(&out, &[mismatched, "no in-bundle directory"]);
        }
        let mismatched_host = run_okfq(
            ["toc", "--bundle", "docs", "docs/CONSTRAINTS-LINK/"],
            Some(temp.path()),
        );
        assert_operational_error(
            &mismatched_host,
            &["docs/CONSTRAINTS-LINK/", "no in-bundle directory"],
        );

        for ext_host in ["docs/ext-dir", "docs/ext-dir/nested"] {
            let ext_out = run_okfq(["toc", "--bundle", "docs", ext_host], Some(temp.path()));
            assert_operational_error(
                &ext_out,
                &[ext_host, "outside the bundle root", &canonical_bundle],
            );
        }
    }

    // 6. Bundle located beneath a dot-prefixed parent directory resolves host paths cleanly.
    let dot_parent_bundle = temp.child(".dot-parent/docs");
    populate_nested_hierarchy(&dot_parent_bundle);
    let dot_parent_abs = dot_parent_bundle.join("constraints");
    assert_nested_toc(
        &run_okfq(
            [
                OsStr::new("toc"),
                OsStr::new("--bundle"),
                dot_parent_bundle.as_os_str(),
                dot_parent_abs.as_os_str(),
            ],
            None,
        ),
        &expected_constraints.stdout,
    );
    assert_nested_toc(
        &run_okfq(
            [
                "toc",
                "--bundle",
                ".dot-parent/docs",
                ".dot-parent/docs/constraints",
            ],
            Some(temp.path()),
        ),
        &expected_constraints.stdout,
    );

    // 7. Dogfood host-relative and absolute paths against repository `docs/`.
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dogfood_rel = run_okfq(
        [
            "toc",
            "--bundle",
            "docs",
            "docs/constraints",
            "--depth",
            "0",
        ],
        Some(&repo_root),
    );
    assert_eq!(assert_nested_toc(&dogfood_rel, "- specifications/\n"), 1);

    let dogfood_abs = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            OsStr::new("docs"),
            repo_root.join("docs/constraints").as_os_str(),
            OsStr::new("--depth"),
            OsStr::new("0"),
        ],
        Some(&repo_root),
    );
    assert_eq!(assert_nested_toc(&dogfood_abs, "- specifications/\n"), 1);
}

#[test]
fn quiet_suppresses_stderr_summary_and_counts_all_concepts_under_target_dir() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // The full docs/ bundle counts every concept; `--depth 0` reports the hidden ones separately.
    let full = run_okfq(["toc", "--bundle", "docs"], Some(&repo_root));
    assert_eq!(full.code, Some(0));
    assert_eq!(
        full.stderr,
        format!("okfq toc: {} concepts\n", DOCS.concepts)
    );

    let depth0 = run_okfq(
        ["toc", "--bundle", "docs", "--depth", "0"],
        Some(&repo_root),
    );
    assert_eq!(depth0.code, Some(0));
    // `docs/` has no root-level concepts, so `--depth 0` shows none and hides all of them.
    assert_eq!(
        depth0.stderr,
        format!(
            "okfq toc: 0 concepts shown, {} hidden by --depth\n",
            DOCS.concepts
        )
    );

    // Scoped subdirectory counts concepts under that subdirectory.
    let behaviors = run_okfq(["toc", "--bundle", "docs", "behaviors"], Some(&repo_root));
    assert_eq!(behaviors.code, Some(0));
    assert_eq!(
        behaviors.stderr,
        format!("okfq toc: {} concepts\n", DOCS.behaviors)
    );

    // `--quiet` suppresses stderr while keeping stdout unchanged.
    let quiet = run_okfq(
        ["toc", "--quiet", "--bundle", "docs", "behaviors"],
        Some(&repo_root),
    );
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, behaviors.stdout);
    assert!(quiet.stderr.is_empty());

    // Operational and usage errors are never suppressed by `--quiet`.
    let missing = run_okfq(
        ["toc", "--bundle", "docs", "no-such-subdir", "--quiet"],
        Some(&repo_root),
    );
    assert_operational_error(&missing, &["error:", "no-such-subdir"]);
    assert!(!missing.stderr.contains("okfq toc:"));

    for (args, needle) in [
        (vec!["toc", "--quiet", "--quiet"], "duplicate --quiet"),
        (vec!["toc", "--quiet=true"], "--quiet=true"),
        (vec!["toc", "-q"], "-q"),
        (vec!["toc", "--strict"], "--strict"),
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

fn count_json_toc_nodes(nodes: &[serde_json::Value]) -> usize {
    let mut total = 0usize;
    for node in nodes {
        let obj = node.as_object().expect("toc node must be object");
        assert!(obj["name"].is_string(), "toc node must have string name");
        let children = obj["children"]
            .as_array()
            .expect("toc node must have children array");
        if let Some(path) = obj.get("path") {
            assert!(path.is_string(), "concept path must be string");
            assert!(children.is_empty(), "concept node must have empty children");
            assert!(obj.len() == 3 || (obj.len() == 4 && obj["description"].is_string()));
        } else {
            assert!(
                obj.get("description").is_none(),
                "directory node must omit description"
            );
            assert_eq!(obj.len(), 2, "directory node has only name and children");
        }
        total += 1 + count_json_toc_nodes(children);
    }
    total
}

#[test]
fn format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_canonical = std::fs::canonicalize(repo_root.join("docs")).expect("docs canonicalizes");

    // 1. Full nested tree on `docs/`: recursive node count equals text line count.
    let full_text = run_okfq(["toc", "--bundle", "docs"], Some(&repo_root));
    let full_json = run_okfq(
        ["toc", "--bundle", "docs", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(full_text.code, Some(0));
    assert_eq!(full_json.code, Some(0));
    assert_eq!(
        full_json.stderr,
        format!("okfq toc: {} concepts\n", DOCS.concepts)
    );
    assert!(full_json.stdout.ends_with('\n') && !full_json.stdout.contains('\r'));
    assert_eq!(full_json.stdout.lines().count(), 1);
    let full_val: serde_json::Value =
        serde_json::from_str(&full_json.stdout).expect("valid toc JSON");
    assert_eq!(full_val.as_object().expect("object").len(), 5);
    assert_eq!(full_val["schema"], 1);
    assert_eq!(full_val["command"], "toc");
    assert_eq!(
        full_val["bundle"],
        docs_canonical.to_string_lossy().as_ref()
    );
    assert_eq!(full_val["status"], "ok");
    let tree = full_val["tree"].as_array().expect("tree array");
    assert_eq!(count_json_toc_nodes(tree), full_text.stdout.lines().count());
    // Confirm nested structure: top-level `actors` directory contains `Developer` concept child.
    let actors = tree
        .iter()
        .find(|node| node["name"] == "actors")
        .expect("actors directory node present");
    assert!(actors.get("path").is_none());
    let actors_children = actors["children"].as_array().expect("actors children");
    assert_eq!(actors_children.len(), 1);
    assert_eq!(actors_children[0]["name"], "Developer");
    assert_eq!(actors_children[0]["path"], "actors/developer.md");
    assert!(actors_children[0]["description"].is_string());
    assert_eq!(actors_children[0]["children"], serde_json::json!([]));

    // 2. `--depth 0 --format=json`: directory nodes have empty children, count equals text lines.
    let depth0_text = run_okfq(
        ["toc", "--bundle", "docs", "--depth", "0"],
        Some(&repo_root),
    );
    let depth0_json = run_okfq(
        ["toc", "--bundle", "docs", "--depth", "0", "--format=json"],
        Some(&repo_root),
    );
    assert_eq!(depth0_json.code, Some(0));
    assert_eq!(
        depth0_json.stderr,
        format!(
            "okfq toc: 0 concepts shown, {} hidden by --depth\n",
            DOCS.concepts
        )
    );
    let depth0_val: serde_json::Value =
        serde_json::from_str(&depth0_json.stdout).expect("valid depth 0 toc JSON");
    let depth0_tree = depth0_val["tree"].as_array().expect("tree array");
    assert_eq!(
        count_json_toc_nodes(depth0_tree),
        depth0_text.stdout.lines().count()
    );
    assert_eq!(depth0_tree.len(), 6);
    for dir in depth0_tree {
        assert_eq!(dir["children"], serde_json::json!([]));
    }

    // 3. Empty bundle + `--quiet`: `"tree": []`, empty stderr.
    let temp = TempDir::new("toc-json-empty");
    let empty_dir = temp.child("empty");
    create_dir(&empty_dir);
    let empty_json = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            empty_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
        ],
        None,
    );
    assert_eq!(empty_json.code, Some(0));
    assert!(empty_json.stderr.is_empty());
    let empty_val: serde_json::Value =
        serde_json::from_str(&empty_json.stdout).expect("valid empty toc JSON");
    assert_eq!(empty_val["tree"], serde_json::json!([]));

    // 4. Structured stderr JSON errors for invalid subdir, invalid depth, missing bundle.
    let bad_subdir = run_okfq(
        ["toc", "--bundle", "docs", "no-such-dir", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(bad_subdir.code, Some(2));
    assert!(bad_subdir.stdout.is_empty());
    let subdir_err: serde_json::Value =
        serde_json::from_str(&bad_subdir.stderr).expect("valid subdir JSON error");
    assert_eq!(subdir_err["schema"], 1);
    assert_eq!(subdir_err["command"], "toc");
    assert_eq!(subdir_err["status"], "error");
    assert_eq!(subdir_err["error"]["kind"], "invalid_subdir");
    assert_eq!(subdir_err["error"]["path"], "no-such-dir");

    let bad_depth = run_okfq(
        [
            "toc", "--bundle", "docs", "--depth", "-1", "--format", "json",
        ],
        Some(&repo_root),
    );
    assert_eq!(bad_depth.code, Some(2));
    assert!(bad_depth.stdout.is_empty());
    let depth_err: serde_json::Value =
        serde_json::from_str(&bad_depth.stderr).expect("valid depth JSON error");
    assert_eq!(depth_err["error"]["kind"], "invalid_query");

    let missing = temp.child("missing");
    let missing_json = run_okfq(
        [
            OsStr::new("toc"),
            OsStr::new("--bundle"),
            missing.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    let missing_err: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid missing bundle JSON error");
    assert_eq!(missing_err["error"]["kind"], "bundle_not_found");
    assert_eq!(
        missing_err["error"]["path"],
        missing.to_string_lossy().as_ref()
    );

    let bad_fmt = run_okfq(
        ["toc", "--bundle", "docs", "--format", "yaml"],
        Some(&repo_root),
    );
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

// -----------------------------------------------------------------------------
// Summary line names what it counts and uses the singular noun for one concept
// -----------------------------------------------------------------------------

#[test]
fn summary_line_counts_shown_concepts_and_names_those_hidden_by_depth() {
    let temp = TempDir::new("toc-summary-counts");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("root.md"), concept_doc(Some("Root"), None));
    write_file(
        &bundle_dir.join("cli/inner.md"),
        concept_doc(Some("Inner"), None),
    );
    write_file(
        &bundle_dir.join("cli/other.md"),
        concept_doc(Some("Other"), None),
    );

    // Nothing hidden: plain count with the plural noun.
    let full = run_toc_bundle(&bundle_dir, &[]);
    assert_eq!(full.code, Some(0));
    assert_eq!(full.stderr, "okfq toc: 3 concepts\n");

    // `--depth 0` leaves `cli/` unexpanded: the concepts inside it are reported as hidden, not
    // counted as shown.
    let depth0 = run_toc_bundle(&bundle_dir, &["--depth", "0"]);
    assert_eq!(depth0.code, Some(0));
    assert_eq!(depth0.stdout, "- cli/\n- [Root](root.md)\n");
    assert_eq!(
        depth0.stderr,
        "okfq toc: 1 concept shown, 2 hidden by --depth\n"
    );

    // Scoping to `cli` shows both of its concepts, so nothing is hidden.
    let scoped = run_toc_bundle(&bundle_dir, &["cli", "--depth", "0"]);
    assert_eq!(scoped.code, Some(0));
    assert_eq!(scoped.stderr, "okfq toc: 2 concepts\n");

    // Singular nouns for one shown concept and for one concept in total.
    let single = TempDir::new("toc-summary-singular");
    let single_dir = single.child("bundle");
    write_file(&single_dir.join("only.md"), concept_doc(Some("Only"), None));
    write_file(
        &single_dir.join("sub/deep.md"),
        concept_doc(Some("Deep"), None),
    );
    let single_depth0 = run_toc_bundle(&single_dir, &["--depth", "0"]);
    assert_eq!(single_depth0.code, Some(0));
    assert_eq!(
        single_depth0.stderr,
        "okfq toc: 1 concept shown, 1 hidden by --depth\n"
    );
    let single_scoped = run_toc_bundle(&single_dir, &["sub"]);
    assert_eq!(single_scoped.code, Some(0));
    assert_eq!(single_scoped.stderr, "okfq toc: 1 concept\n");
}

#[test]
fn toc_from_a_parent_directory_without_index_md_notes_the_ancestor_bundle_root() {
    let temp = TempDir::new("toc-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.handbook, &fixture.bundle_root);

    // From `bundle/handbook` (no `index.md` of its own) the current directory becomes the bundle
    // root and `guides` its `<subdir>`: the concept is listed, exit status stays `0`, and the
    // note naming `bundle` precedes the summary line on stderr.
    let from_parent = run_toc_omitted(&fixture.handbook, &["guides"]);
    assert_eq!(from_parent.code, Some(0));
    assert_eq!(
        from_parent.stdout,
        "- [Validate Bundle](guides/validate-bundle.md)\n"
    );
    assert_eq!(from_parent.stderr, format!("{note}okfq toc: 1 concept\n"));

    // `--quiet` suppresses the note together with the summary line.
    let quiet = run_toc_omitted(&fixture.handbook, &["guides", "--quiet"]);
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, from_parent.stdout);
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    // `--bundle <subdir>` and `--format json` behave the same.
    let explicit = run_toc_bundle(&fixture.guides, &[]);
    assert_eq!(explicit.code, Some(0));
    assert_eq!(
        explicit.stderr,
        format!(
            "{}okfq toc: 1 concept\n",
            expected_ancestor_note(&fixture.guides, &fixture.bundle_root)
        )
    );
    let json = run_toc_bundle(&fixture.guides, &["--format", "json"]);
    assert_eq!(json.code, Some(0));
    assert_eq!(json.stderr, explicit.stderr);

    // The real bundle root has its own `index.md`: no note.
    let root = run_toc_bundle(&fixture.bundle_root, &["handbook"]);
    assert_eq!(root.code, Some(0));
    assert_eq!(root.stderr, "okfq toc: 1 concept\n");
}

// -----------------------------------------------------------------------------
// Closing the `e2e (CI)` gaps of `docs/quality-assurance/toc.md` (`## Uncovered`): `JSON error
// object` on exit `2`, the explicit `text` spellings, and the `--quiet` and `--format json` runs
// on a synthetic `nested hierarchy` fixture
// -----------------------------------------------------------------------------

/// Asserts the `JSON error object` of `okfq toc`: exit `2`, `empty` `standard output`, and one
/// LF-terminated JSON line on `standard error` with the given `error.kind` (and `error.path`
/// when given).
fn assert_json_error(output: &CliOutput, kind: &str, path: Option<&str>) {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "JSON error must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(output.stderr.ends_with('\n') && !output.stderr.contains('\r'));
    assert_eq!(output.stderr.lines().count(), 1, "{:?}", output.stderr);
    let value: serde_json::Value =
        serde_json::from_str(&output.stderr).expect("stderr must be one JSON error object");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "toc");
    assert_eq!(value["status"], "error");
    assert_eq!(value["error"]["kind"], kind, "{:?}", output.stderr);
    assert!(value["error"]["message"].is_string());
    if let Some(path) = path {
        assert_eq!(value["error"]["path"], path, "{:?}", output.stderr);
    }
}

#[test]
fn invalid_usage_under_json_exits_2_with_usage_error_object_for_explicit_and_omitted_bundle() {
    // Nearest existing runs: `invalid_depth_and_usage_exit_2_for_explicit_and_omitted_bundle`
    // (every `invalid usage` situation in `text`) and
    // `format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors`
    // (`invalid --depth` under `json`).
    let temp = TempDir::new("toc-json-invalid-usage");
    let bundle_dir = temp.child("docs");
    populate_nested_hierarchy(&bundle_dir);

    let cases: &[&[&str]] = &[
        &["constraints", "behaviors"],
        &["--depth"],
        &["--depth", "0", "--depth", "1"],
        &["--depth=0", "--depth=1"],
        &["--unknown"],
        &["-d"],
        &["--"],
        &["--check"],
        &["--direction", "out"],
        &["--edge", "link"],
        &["--tag", "okfq"],
        &["--json"],
        &["--write"],
    ];

    let before = fingerprint_tree(&bundle_dir);
    for extra_args in cases {
        let mut args = vec!["--format", "json"];
        args.extend_from_slice(extra_args);
        assert_json_error(&run_toc_bundle(&bundle_dir, &args), "usage", None);
        assert_json_error(&run_toc_omitted(&bundle_dir, &args), "usage", None);

        let mut equals_args = vec!["--format=json"];
        equals_args.extend_from_slice(extra_args);
        assert_json_error(&run_toc_bundle(&bundle_dir, &equals_args), "usage", None);
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

#[test]
fn json_error_object_on_exit_2_for_every_toc_level_that_fails_before_a_report() {
    // Nearest existing runs: `non_directory_path_exits_2_naming_bundle_path_on_stderr`,
    // `omitted_bundle_with_removed_current_working_directory_exits_2` and
    // `invalid_target_subdirectories_exit_2_naming_subdir_and_reason` (all in `text`).
    let temp = TempDir::new("toc-json-error-levels");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    populate_nested_hierarchy(&bundle_dir);
    write_file(&bundle_dir.join("README.md"), "# Readme\n");
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_doc(Some("\"Hidden\""), None),
    );
    write_file(
        &outside_dir.join("external.md"),
        concept_doc(Some("\"External\""), None),
    );
    let readme = temp.child("NOT-A-BUNDLE.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    // `non-directory path`: `--bundle <path>` to a regular file.
    assert_json_error(
        &run_toc_bundle(&readme, &["--format", "json"]),
        "bundle_not_directory",
        Some(&readme_str),
    );
    assert_json_error(
        &run_toc_bundle(&readme, &["--format=json"]),
        "bundle_not_directory",
        Some(&readme_str),
    );

    // `<subdir>` levels, with `--bundle <path>` and with `--bundle` omitted: `missing
    // subdirectory`, `file path`, `dot-path` and `path outside bundle root`.
    let outside_str = outside_dir.display().to_string();
    let host_outside_str = outside_dir.join("external.md").display().to_string();
    let cases: &[(&str, &str)] = &[
        ("no-such-dir", "invalid_subdir"),
        ("README.md", "invalid_subdir"),
        ("constraints/local/rust-toolset.md", "invalid_subdir"),
        (".hidden", "invalid_subdir"),
        ("constraints/.hidden", "invalid_subdir"),
        ("..", "outside_bundle_root"),
        ("../outside", "outside_bundle_root"),
        (outside_str.as_str(), "outside_bundle_root"),
        (host_outside_str.as_str(), "outside_bundle_root"),
    ];
    let before = fingerprint_tree(&bundle_dir);
    for (subdir, kind) in cases {
        assert_json_error(
            &run_toc_bundle(&bundle_dir, &[subdir, "--format", "json"]),
            kind,
            Some(subdir),
        );
        assert_json_error(
            &run_toc_omitted(&bundle_dir, &["--format=json", subdir]),
            kind,
            Some(subdir),
        );
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);

    // `omitted (unresolvable current working directory)`.
    #[cfg(unix)]
    {
        let doomed_dir = temp.child("doomed");
        create_dir(&doomed_dir);
        let raw_output = Command::new("sh")
            .arg("-c")
            .arg(r#"cd "$1" && rmdir "$1" && exec "$2" toc --format json"#)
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
        assert_json_error(&output, "current_dir_unresolvable", None);
    }

    // `unreadable file`: an in-bundle `.md` file that cannot be read (gated on permission bits,
    // like the `text` run `unreadable_bundle_root_files_and_inaccessible_cwd_exit_2_while_dot_and_external_are_unread`).
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_md = bundle_dir.join("constraints/deep/locked.md");
        write_file(&locked_md, concept_doc(Some("\"Locked\""), None));
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        for output in [
            run_toc_bundle(&bundle_dir, &["--format", "json"]),
            run_toc_bundle(&bundle_dir, &["constraints", "--format", "json"]),
            run_toc_bundle(&bundle_dir, &["--depth", "0", "--format=json"]),
            run_toc_omitted(&bundle_dir, &["--format", "json"]),
        ] {
            assert_json_error(&output, "file_unreadable", None);
            assert!(output.stderr.contains("constraints/deep/locked.md"));
        }
    }
}

#[test]
fn explicit_text_format_flag_renders_the_default_output_for_explicit_and_omitted_bundle() {
    // Nearest existing runs: `nested_hierarchy_covers_unlimited_depth_0_1_2_and_subdir_scoping_and_arg_order`
    // and `empty_and_concept_free_target_directories_exit_0_with_empty_stdout` (`--format` never passed).
    let temp = TempDir::new("toc-explicit-text-format");
    let bundle_dir = temp.child("docs");
    let empty_dir = temp.child("empty");
    populate_nested_hierarchy(&bundle_dir);
    create_dir(&empty_dir);

    for extra_args in [
        &[][..],
        &["--depth", "0"][..],
        &["constraints"][..],
        &["--quiet"][..],
    ] {
        let default = assert_explicit_matches_omitted(&bundle_dir, extra_args);
        assert_eq!(default.code, Some(0));
        for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
            let mut args: Vec<&str> = extra_args.to_vec();
            args.extend_from_slice(spelling);
            let explicit = assert_explicit_matches_omitted(&bundle_dir, &args);
            assert_eq!(explicit.code, default.code);
            assert_eq!(explicit.stdout, default.stdout);
            assert_eq!(explicit.stderr, default.stderr);
        }
    }

    let default_empty = assert_explicit_matches_omitted(&empty_dir, &[]);
    assert_empty_toc(&default_empty);
    for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
        assert_empty_toc(&assert_explicit_matches_omitted(&empty_dir, spelling));
    }
}

#[test]
fn existing_subdirectory_target_with_three_level_hierarchy_prunes_and_excludes_entries() {
    // Nearest existing run:
    // `nested_hierarchy_prunes_concept_free_subdirs_and_excludes_non_concepts_reserved_dots_and_ext_symlinks`
    // (`<subdir>` `/constraints`, whose concept-bearing subdirectories are one level deep).
    let temp = TempDir::new("toc-subdir-mixed-excluded");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");
    let scope = bundle_dir.join("scope");

    write_file(
        &bundle_dir.join("top.md"),
        concept_doc(Some("\"Top\""), None),
    );
    write_file(
        &scope.join("direct.md"),
        concept_doc(Some("\"Direct\""), Some("\"Direct entry.\"")),
    );
    write_file(
        &scope.join("child/one.md"),
        concept_doc(Some("\"One\""), None),
    );
    write_file(
        &scope.join("child/grand/two.md"),
        concept_doc(Some("\"Two\""), None),
    );
    write_file(
        &scope.join("child/grand/great/three.md"),
        concept_doc(Some("\"Three\""), None),
    );
    // A concept-bearing child whose concepts live only in a descendant.
    write_file(
        &scope.join("deep/x/y/leaf.md"),
        concept_doc(Some("\"Deep Leaf\""), None),
    );
    // Concept-free subdirectories (single-level and nested).
    create_dir(&scope.join("empty-dir/nested-empty"));
    write_file(&scope.join("assets-only/diagram.png"), b"PNG");
    // Reserved files, non-concept `.md` files and malformed frontmatter.
    write_file(
        &scope.join("index.md"),
        "---\ntype: Concept\ntitle: Ignored Index\n---\n",
    );
    write_file(
        &scope.join("child/log.md"),
        "---\ntype: Concept\ntitle: Ignored Log\n---\n",
    );
    write_file(&scope.join("README.md"), "# Readme\n");
    write_file(&scope.join("notes.md"), "---\ntitle: No Type\n---\n");
    write_file(
        &scope.join("malformed-only/unclosed.md"),
        "---\ntype: Concept\n",
    );
    // Dot-paths.
    write_file(
        &scope.join(".hidden/secret.md"),
        concept_doc(Some("\"Hidden\""), None),
    );
    write_file(
        &scope.join("child/.secret/item.md"),
        concept_doc(Some("\"Nested Secret\""), None),
    );
    // External-target symbolic links.
    write_file(
        &outside_dir.join("ext.md"),
        concept_doc(Some("\"External\""), None),
    );
    write_file(&outside_dir.join("bad-utf8.md"), [0xff_u8, 0xfe]);
    #[cfg(unix)]
    {
        symlink(outside_dir.join("ext.md"), &scope.join("ext-link.md"));
        symlink(&outside_dir, &scope.join("ext-dir"));
    }

    let expected_full = "\
- child/
  - grand/
    - great/
      - [Three](scope/child/grand/great/three.md)
    - [Two](scope/child/grand/two.md)
  - [One](scope/child/one.md)
- deep/
  - x/
    - y/
      - [Deep Leaf](scope/deep/x/y/leaf.md)
- [Direct](scope/direct.md) - Direct entry.
";
    for subdir in ["scope", "/scope", "./scope/"] {
        assert_nested_toc(
            &assert_explicit_matches_omitted(&bundle_dir, &[subdir]),
            expected_full,
        );
    }
    let default = assert_explicit_matches_omitted(&bundle_dir, &["scope"]);
    assert_eq!(default.stderr, "okfq toc: 5 concepts\n");
}

#[test]
fn quiet_text_run_keeps_the_table_of_contents_and_empties_stderr_with_omitted_subdir() {
    // Nearest existing run: `quiet_suppresses_stderr_summary_and_counts_all_concepts_under_target_dir`
    // (`--quiet` with `<subdir>` `behaviors` on this repository's `docs/` bundle).
    let temp = TempDir::new("toc-quiet-text");
    let bundle_dir = temp.child("docs");
    let empty_dir = temp.child("empty");
    populate_nested_hierarchy(&bundle_dir);
    create_dir(&empty_dir);

    // `nested hierarchy`: `standard output` unchanged, `standard error` `empty`.
    let loud = assert_explicit_matches_omitted(&bundle_dir, &[]);
    assert_eq!(loud.stderr, "okfq toc: 8 concepts\n");
    for quiet_args in [&["--quiet"][..], &["--quiet", "--format", "text"][..]] {
        let quiet = assert_explicit_matches_omitted(&bundle_dir, quiet_args);
        assert_eq!(quiet.code, Some(0));
        assert_eq!(quiet.stdout, loud.stdout);
        assert!(quiet.stderr.is_empty(), "{:?}", quiet.stderr);
    }

    // `no concepts`: `empty` `standard output` and `empty` `standard error`.
    let loud_empty = assert_explicit_matches_omitted(&empty_dir, &[]);
    assert_empty_toc(&loud_empty);
    for quiet_args in [&["--quiet"][..], &["--format=text", "--quiet"][..]] {
        let quiet_empty = assert_explicit_matches_omitted(&empty_dir, quiet_args);
        assert_eq!(quiet_empty.code, Some(0));
        assert!(quiet_empty.stdout.is_empty(), "{:?}", quiet_empty.stdout);
        assert!(quiet_empty.stderr.is_empty(), "{:?}", quiet_empty.stderr);
    }
}

#[test]
fn json_report_on_synthetic_nested_hierarchy_and_empty_directory_round_trips_with_summary_line() {
    // Nearest existing run: `format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors`
    // (this repository's `docs/` bundle, which is not a `nested hierarchy`; `--quiet` on an empty directory).
    let temp = TempDir::new("toc-json-nested");
    let bundle_dir = temp.child("docs");
    let empty_dir = temp.child("empty");
    populate_nested_hierarchy(&bundle_dir);
    create_dir(&empty_dir);
    let canonical = std::fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");
    let canonical_empty = std::fs::canonicalize(&empty_dir).expect("empty canonicalizes");

    let parse = |output: &CliOutput, bundle: &Path| -> serde_json::Value {
        assert_eq!(output.code, Some(0), "stderr={:?}", output.stderr);
        assert!(output.stdout.ends_with('\n') && !output.stdout.contains('\r'));
        assert_eq!(output.stdout.lines().count(), 1);
        let value: serde_json::Value =
            serde_json::from_str(&output.stdout).expect("valid toc JSON");
        assert_eq!(value.as_object().expect("object").len(), 5);
        assert_eq!(value["schema"], 1);
        assert_eq!(value["command"], "toc");
        assert_eq!(value["bundle"], bundle.to_string_lossy().as_ref());
        assert_eq!(value["status"], "ok");
        value
    };

    // `default`: grandchild and great-grandchild directory nodes, `children` nested three deep,
    // and the node count equal to the `text` line count.
    let text = assert_explicit_matches_omitted(&bundle_dir, &[]);
    let json = assert_explicit_matches_omitted(&bundle_dir, &["--format", "json"]);
    assert_eq!(json.stderr, "okfq toc: 8 concepts\n");
    let value = parse(&json, &canonical);
    let tree = value["tree"].as_array().expect("tree array");
    assert_eq!(count_json_toc_nodes(tree), text.stdout.lines().count());
    let a = tree.iter().find(|n| n["name"] == "a").expect("a/ node");
    assert!(a.get("path").is_none());
    let b = a["children"]
        .as_array()
        .expect("a children")
        .iter()
        .find(|n| n["name"] == "b")
        .expect("a/b/ node");
    let c = b["children"]
        .as_array()
        .expect("b children")
        .iter()
        .find(|n| n["name"] == "c")
        .expect("a/b/c/ node");
    assert_eq!(
        c["children"],
        serde_json::json!([
            {"name": "Gamma", "path": "a/b/c/gamma.md", "description": "Third-level entry.", "children": []}
        ])
    );
    let eq_spelling = assert_explicit_matches_omitted(&bundle_dir, &["--format=json"]);
    assert_eq!(eq_spelling.stdout, json.stdout);
    assert_eq!(eq_spelling.stderr, json.stderr);

    // `--depth 0`: directory nodes with `children: []`, and the hidden concepts named on stderr.
    let depth0_text = assert_explicit_matches_omitted(&bundle_dir, &["--depth", "0"]);
    let depth0_json =
        assert_explicit_matches_omitted(&bundle_dir, &["--depth", "0", "--format", "json"]);
    assert_eq!(
        depth0_json.stderr,
        "okfq toc: 1 concept shown, 7 hidden by --depth\n"
    );
    let depth0 = parse(&depth0_json, &canonical);
    let depth0_tree = depth0["tree"].as_array().expect("tree array");
    assert_eq!(
        count_json_toc_nodes(depth0_tree),
        depth0_text.stdout.lines().count()
    );
    assert_eq!(depth0_tree.len(), 5);
    for node in depth0_tree {
        if node.get("path").is_none() {
            assert_eq!(node["children"], serde_json::json!([]));
        }
    }

    // `--quiet`: the same `standard output` as the non-quiet run, `empty` `standard error`.
    let quiet = assert_explicit_matches_omitted(&bundle_dir, &["--quiet", "--format", "json"]);
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, json.stdout);
    assert!(quiet.stderr.is_empty(), "{:?}", quiet.stderr);

    // `no concepts`: `"tree": []` with the `summary line` on `standard error`.
    let empty = assert_explicit_matches_omitted(&empty_dir, &["--format", "json"]);
    assert_eq!(empty.stderr, "okfq toc: 0 concepts\n");
    assert_eq!(
        parse(&empty, &canonical_empty)["tree"],
        serde_json::json!([])
    );
}

#[test]
fn rejected_format_forms_and_invalid_depth_exit_2_for_explicit_and_omitted_bundle() {
    // Nearest existing runs: `format_json_fixture_emits_nested_tree_round_trips_counts_and_structured_errors`
    // (`--format yaml` with `--bundle docs`; `--depth -1` under `json` with `--bundle docs`).
    let temp = TempDir::new("toc-rejected-format");
    let bundle_dir = temp.child("docs");
    populate_nested_hierarchy(&bundle_dir);
    let before = fingerprint_tree(&bundle_dir);

    let cases: &[(&[&str], &str)] = &[
        (&["--format", "yaml"], "invalid --format value 'yaml'"),
        (&["--format=yaml"], "invalid --format value 'yaml'"),
        (&["--format", "JSON"], "invalid --format value 'JSON'"),
        (&["--format", "Text"], "invalid --format value 'Text'"),
        (&["--format", ""], "invalid --format value ''"),
        (&["--format="], "invalid --format value ''"),
        (&["--format"], "missing value for --format"),
        (
            &["--format", "text", "--format", "text"],
            "duplicate --format",
        ),
    ];
    for (format_args, needle) in cases {
        for output in [
            run_toc_bundle(&bundle_dir, format_args),
            run_toc_omitted(&bundle_dir, format_args),
        ] {
            assert_operational_error(&output, &[needle, "okfq help"]);
            assert_eq!(output.stderr.lines().count(), 2, "{:?}", output.stderr);
        }
    }

    // `--format json --format text`: the exact invocation of the in-crate parse check, a JSON
    // `usage` error because `json` was parsed first.
    let repeated = ["--format", "json", "--format", "text"];
    for output in [
        run_toc_bundle(&bundle_dir, &repeated),
        run_toc_omitted(&bundle_dir, &repeated),
    ] {
        assert_json_error(&output, "usage", None);
        assert!(output.stderr.contains("duplicate --format"));
    }

    // `invalid --depth` under `json` with `--bundle <path>` and with `--bundle` omitted.
    for depth in [
        &["--depth", "-1"][..],
        &["--depth=abc"][..],
        &["--depth", ""][..],
    ] {
        let mut args = vec!["--format", "json"];
        args.extend_from_slice(depth);
        assert_json_error(&run_toc_bundle(&bundle_dir, &args), "invalid_query", None);
        assert_json_error(&run_toc_omitted(&bundle_dir, &args), "invalid_query", None);
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}
