//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq links [--bundle <path>] <concept> [--depth <n>] [--direction <dir>] [--edge <kind>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/links.md`, every flow and requirement
//! (`REQ-LNK-01` through `REQ-LNK-08`) in `docs/use-cases/traverse-links.md`, operational and
//! usage/query errors, strictly read-only repeatable execution, and this repository's `docs/`
//! bundle.

mod common;

use std::collections::BTreeSet;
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

fn run_links_bundle(bundle: &Path, concept: &str, option_args: &[&str]) -> CliOutput {
    let mut args: Vec<OsString> = vec![
        OsString::from("links"),
        OsString::from("--bundle"),
        bundle.as_os_str().to_os_string(),
        OsString::from(concept),
    ];
    args.extend(option_args.iter().map(OsString::from));
    run_okfq(args, None)
}

fn run_links_omitted(cwd: &Path, concept: &str, option_args: &[&str]) -> CliOutput {
    let mut args: Vec<&str> = vec!["links", concept];
    args.extend_from_slice(option_args);
    run_okfq(args, Some(cwd))
}

fn assert_no_concept_paths(output: &CliOutput) {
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
        output.stderr, "okfq links: 0 results\n",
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
            "okfq links: {}\n",
            counted(expected_paths.len(), "result", "results")
        ),
        "expected exact stderr summary on reached concepts, got {:?}",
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

fn assert_explicit_matches_omitted(
    bundle: &Path,
    concept: &str,
    option_args: &[&str],
) -> CliOutput {
    let before = fingerprint_tree(bundle);
    let explicit = run_links_bundle(bundle, concept, option_args);
    let omitted = run_links_omitted(bundle, concept, option_args);
    let after = fingerprint_tree(bundle);

    assert_eq!(explicit.code, omitted.code);
    assert_eq!(explicit.stdout, omitted.stdout);
    assert_eq!(explicit.stderr, omitted.stderr);
    assert_eq!(
        after, before,
        "okfq links must be strictly read-only and never mutate the bundle"
    );
    explicit
}

fn concept_doc(body: &str) -> String {
    format!("---\ntype: Concept\n---\n\n{body}\n")
}

fn concept_with_fm(extra_yaml: &str, body: &str) -> String {
    format!("---\ntype: Concept\n{extra_yaml}\n---\n\n{body}\n")
}

// -----------------------------------------------------------------------------
// Operational errors: bundle path & filesystem I/O (Exit status 2, REQ-LNK-01,
// REQ-LNK-07)
// -----------------------------------------------------------------------------

#[test]
fn missing_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("links-missing-path");
    let missing = temp.child("no-such-bundle");
    let missing_str = missing.display().to_string();

    assert_operational_error(
        &run_links_bundle(&missing, "use-cases/check-deadlinks", &[]),
        &["--bundle path", &missing_str],
    );

    let mut eq_arg = OsString::from("--bundle=");
    eq_arg.push(&missing);
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("links"),
                eq_arg.as_os_str(),
                OsStr::new("use-cases/check-deadlinks"),
            ],
            None,
        ),
        &["--bundle path", &missing_str],
    );
}

#[test]
fn non_directory_path_exits_2_naming_bundle_path_on_stderr() {
    let temp = TempDir::new("links-non-dir-path");
    let readme = temp.child("README.md");
    write_file(&readme, "# Not a bundle directory\n");
    let readme_str = readme.display().to_string();

    assert_operational_error(
        &run_links_bundle(&readme, "use-cases/check-deadlinks", &[]),
        &["--bundle path", &readme_str],
    );
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_removed_current_working_directory_exits_2() {
    let temp = TempDir::new("links-removed-cwd");
    let doomed_dir = temp.child("doomed");
    create_dir(&doomed_dir);

    let raw_output = Command::new("sh")
        .arg("-c")
        .arg(r#"cd "$1" && rmdir "$1" && exec "$2" links use-cases/check-deadlinks"#)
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
        let temp = TempDir::new("links-unreadable-root");
        let bundle_dir = temp.child("locked-bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);
        let bundle_str = bundle_dir.display().to_string();

        assert_operational_error(
            &run_links_bundle(&bundle_dir, "use-cases/check-deadlinks", &[]),
            &["--bundle path", &bundle_str],
        );
    }

    // 2. Unreadable in-bundle `.md` file names both `--bundle path` and failing bundle-relative
    //    file path for explicit and omitted `--bundle` invocations.
    {
        let temp = TempDir::new("links-unreadable-md");
        let bundle_dir = temp.child("bundle");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_doc("# Deadlinks"),
        );
        let locked_md = bundle_dir.join("concepts/locked.md");
        write_file(&locked_md, concept_doc("# Locked"));
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);
        let bundle_str = bundle_dir.display().to_string();

        let canonical_bundle_str = bundle_dir
            .canonicalize()
            .expect("bundle dir canonicalizable")
            .display()
            .to_string();

        assert_operational_error(
            &run_links_bundle(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &[&bundle_str, "concepts/locked.md"],
        );
        assert_operational_error(
            &run_links_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &[&canonical_bundle_str, "concepts/locked.md"],
        );
    }

    // 3. Inaccessible current working directory when `--bundle` is omitted.
    {
        let temp = TempDir::new("links-inaccessible-cwd");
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
            .arg(r#"cd "$1" && chmod 000 "$1" && exec "$2" links use-cases/check-deadlinks"#)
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
    let temp = TempDir::new("links-non-utf8");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("start.md"), concept_doc("# Start"));
    let bad_md = bundle_dir.join("concepts/bad.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);
    let bundle_str = bundle_dir.display().to_string();

    assert_operational_error(
        &run_links_bundle(&bundle_dir, "start.md", &[]),
        &[&bundle_str, "concepts/bad.md", "UTF-8"],
    );
    assert_operational_error(
        &run_links_omitted(&bundle_dir, "start.md", &[]),
        &["concepts/bad.md", "UTF-8"],
    );
}

// -----------------------------------------------------------------------------
// Operational errors: invalid traversal options & CLI usage (Exit status 2,
// REQ-LNK-05, REQ-LNK-07)
// -----------------------------------------------------------------------------

#[test]
fn invalid_traversal_options_and_usage_exit_2_for_explicit_and_omitted_bundle() {
    let temp = TempDir::new("links-invalid-options");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_doc("# Check"),
    );

    let option_cases: &[(&[&str], &[&str])] = &[
        // invalid --depth
        (&["--depth", "0"], &["--depth", "'0'"]),
        (&["--depth=0"], &["--depth", "'0'"]),
        (&["--depth", "00"], &["--depth", "'00'"]),
        (&["--depth", "-1"], &["--depth", "'-1'"]),
        (&["--depth=-2"], &["--depth", "'-2'"]),
        (&["--depth", "abc"], &["--depth", "'abc'"]),
        (&["--depth", ""], &["--depth", "''"]),
        (&["--depth="], &["--depth", "''"]),
        (&["--depth", "+1"], &["--depth", "'+1'"]),
        (&["--depth", "1.5"], &["--depth", "'1.5'"]),
        (
            &["--depth", "999999999999999999999999999999"],
            &["--depth", "999999999999999999999999999999"],
        ),
        // invalid --direction
        (&["--direction", "sideways"], &["--direction", "'sideways'"]),
        (&["--direction=OUT"], &["--direction", "'OUT'"]),
        (&["--direction", ""], &["--direction", "''"]),
        (&["--direction="], &["--direction", "''"]),
        // invalid --edge
        (&["--edge", "wikilink"], &["--edge", "'wikilink'"]),
        (&["--edge=ALL"], &["--edge", "'ALL'"]),
        (&["--edge", "path_field"], &["--edge", "'path_field'"]),
        (&["--edge", ""], &["--edge", "''"]),
        (&["--edge="], &["--edge", "''"]),
        // invalid usage: missing values, duplicates, extra positional, unknown flags
        (&["--depth"], &["--depth"]),
        (&["--direction"], &["--direction"]),
        (&["--edge"], &["--edge"]),
        (&["--depth", "1", "--depth", "2"], &["--depth"]),
        (&["--depth=1", "--depth=2"], &["--depth"]),
        (&["--direction", "out", "--direction=in"], &["--direction"]),
        (&["--edge", "link", "--edge=all"], &["--edge"]),
        (&["extra-concept"], &["extra-concept", "positional"]),
        (&["--unknown"], &["--unknown"]),
        (&["-d"], &["-d"]),
        (&["--"], &["--"]),
        (&["--check"], &["--check"]),
        (&["--tag", "okfq"], &["--tag"]),
        (&["--json"], &["--json"]),
        (&["--dot"], &["--dot"]),
        (&["--mermaid"], &["--mermaid"]),
    ];

    let before = fingerprint_tree(&bundle_dir);
    for (option_args, expected_needles) in option_cases {
        let explicit = run_links_bundle(&bundle_dir, "use-cases/check-deadlinks", option_args);
        assert_operational_error(&explicit, expected_needles);

        let omitted = run_links_omitted(&bundle_dir, "use-cases/check-deadlinks", option_args);
        assert_operational_error(&omitted, expected_needles);
    }

    // Missing required `<concept>` positional argument (explicit and omitted).
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
        ),
        &[
            "<concept>",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_operational_error(
        &run_okfq(["links"], Some(&bundle_dir)),
        &[
            "<concept>",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_operational_error(
        &run_okfq(["links", "--depth", "2"], Some(&bundle_dir)),
        &[
            "<concept>",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );

    // Duplicate `--bundle`, missing `--bundle` value, and empty `--bundle ""`.
    assert_operational_error(
        &run_okfq(["links", "--bundle"], None),
        &["missing value", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["links", "--bundle", "a", "--bundle=b", "c"], None),
        &["duplicate", "--bundle"],
    );
    assert_operational_error(
        &run_okfq(["links", "--bundle", "", "use-cases/check-deadlinks"], None),
        &["--bundle path"],
    );

    // Links-only flags are rejected by deadlinks, validate, format, and find without regressing them.
    for subcommand in ["deadlinks", "validate", "format", "find"] {
        for flag in ["--depth", "--direction", "--edge"] {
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
fn non_utf8_links_arguments_exit_2_without_panicking() {
    use std::os::unix::ffi::OsStrExt;

    let temp = TempDir::new("links-non-utf8-args");
    let raw_value = OsStr::from_bytes(b"bad-\xff-value");

    // Non-UTF-8 `<concept>`.
    let concept_out = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--bundle"),
            temp.path().as_os_str(),
            raw_value,
        ],
        None,
    );
    assert_operational_error(&concept_out, &["<concept>", "non-UTF-8"]);

    // Non-UTF-8 traversal option values.
    for flag in ["--depth", "--direction", "--edge"] {
        let output = run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                temp.path().as_os_str(),
                OsStr::new("a/b"),
                OsStr::new(flag),
                raw_value,
            ],
            None,
        );
        assert_operational_error(&output, &[flag, "non-UTF-8"]);
    }
}

// -----------------------------------------------------------------------------
// Operational errors: invalid / non-concept Starting concept (Exit status 2,
// REQ-LNK-02, REQ-LNK-07)
// -----------------------------------------------------------------------------

#[test]
fn invalid_and_non_concept_starting_concepts_exit_2_naming_concept_and_reason() {
    let temp = TempDir::new("links-invalid-start");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    // External files including invalid UTF-8 to prove external symlinks are never read.
    write_file(&outside_dir.join("outside.md"), concept_doc("# Outside"));
    write_file(&outside_dir.join("raw.md"), [0xff_u8, 0xfe]);

    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_doc("# Check"),
    );
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Ignored\n---\n# Root\n",
    );
    write_file(&bundle_dir.join("behaviors/index.md"), "# Behaviors\n");
    write_file(&bundle_dir.join("log.md"), "# Log\n");
    write_file(&bundle_dir.join("README.md"), "# Readme\n");
    write_file(
        &bundle_dir.join("notes/no-type.md"),
        "---\ntitle: Notes\n---\n# Notes\n",
    );
    write_file(
        &bundle_dir.join("notes/empty-type.md"),
        "---\ntype: \"\"\n---\n",
    );
    write_file(
        &bundle_dir.join("notes/null-type.md"),
        "---\ntype: null\n---\n",
    );
    write_file(&bundle_dir.join("diagram.svg"), "<svg/>\n");
    write_file(&bundle_dir.join("assets/UPPER.MD"), concept_doc("# Upper"));
    create_dir(&bundle_dir.join("behaviors/empty"));
    write_file(&bundle_dir.join(".hidden/note.md"), concept_doc("# Hidden"));
    write_file(&bundle_dir.join(".hidden/non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("broken-yaml.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(
        &bundle_dir.join("broken/unclosed.md"),
        "---\ntype: Concept\n",
    );
    write_file(
        &bundle_dir.join("broken/dup.md"),
        "---\ntype: A\ntype: B\n---\n",
    );
    write_file(&bundle_dir.join("broken/seq.md"), "---\n- a\n---\n");

    // Sibling concept and directory sharing the same bare name.
    write_file(&bundle_dir.join("shared.md"), concept_doc("# Shared"));
    create_dir(&bundle_dir.join("shared"));

    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("outside.md"),
            &bundle_dir.join("ext-file.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    }

    let cases: &[(&str, &str)] = &[
        // missing concept (including case mismatch, literal `%20`, `#fragment`)
        ("use-cases/no-such-concept", "no in-bundle concept"),
        ("use-cases/no-such-concept.md", "no in-bundle concept"),
        ("use-cases/Check-Deadlinks.md", "no in-bundle concept"),
        ("use-cases/Check-Deadlinks", "no in-bundle concept"),
        ("use-cases/check-deadlinks.md#top", "no in-bundle concept"),
        // reserved file
        ("index.md", "reserved file"),
        ("index", "reserved file"),
        ("behaviors/index.md", "reserved file"),
        ("behaviors/index", "reserved file"),
        ("log.md", "reserved file"),
        ("./log", "reserved file"),
        // non-concept .md file
        ("README.md", "not a concept"),
        ("README", "not a concept"),
        ("notes/no-type.md", "not a concept"),
        ("notes/no-type", "not a concept"),
        ("notes/empty-type.md", "not a concept"),
        ("notes/null-type", "not a concept"),
        // non-Markdown asset
        ("diagram.svg", "non-Markdown asset"),
        ("./diagram.svg", "non-Markdown asset"),
        ("assets/UPPER.MD", "non-Markdown asset"),
        // directory (including root forms and trailing `/` on shared name)
        ("behaviors", "directory"),
        ("behaviors/", "directory"),
        ("behaviors/empty", "directory"),
        ("shared/", "directory"),
        ("", "directory"),
        ("/", "directory"),
        (".", "directory"),
        ("./", "directory"),
        // dot-path
        (".hidden/note.md", "dot-path"),
        ("/.hidden/note.md", "dot-path"),
        ("./.hidden/note", "dot-path"),
        // malformed frontmatter .md file
        ("broken-yaml.md", "malformed frontmatter"),
        ("broken-yaml", "malformed frontmatter"),
        ("broken/unclosed.md", "malformed frontmatter"),
        ("broken/dup.md", "malformed frontmatter"),
        ("broken/seq", "malformed frontmatter"),
        // path outside bundle root (lexical escape)
        ("../outside.md", "outside the bundle root"),
        ("/../outside", "outside the bundle root"),
        ("use-cases/../../outside.md", "outside the bundle root"),
    ];

    for (concept, expected_reason) in cases {
        let output = assert_explicit_matches_omitted(&bundle_dir, concept, &[]);
        assert_operational_error(&output, &[concept, expected_reason]);
    }

    // Concept ID `shared` resolves to `shared.md` cleanly despite sibling directory `shared/`.
    assert_no_concept_paths(&assert_explicit_matches_omitted(&bundle_dir, "shared", &[]));

    // Unix: external-target symbolic links classify as `path outside bundle root`.
    #[cfg(unix)]
    {
        for ext in [
            "ext-file.md",
            "ext-file",
            "ext-dir",
            "ext-dir/outside.md",
            "ext-dir/outside",
            "ext-dir/raw.md",
        ] {
            let output = assert_explicit_matches_omitted(&bundle_dir, ext, &[]);
            assert_operational_error(&output, &[ext, "outside the bundle root"]);
        }
    }
}

// -----------------------------------------------------------------------------
// Valid graph topologies & traversal options (Exit status 0, REQ-LNK-01..06,
// REQ-LNK-08)
// -----------------------------------------------------------------------------

#[test]
fn isolated_concept_exits_0_with_empty_stdout_for_file_path_and_id_forms() {
    let temp = TempDir::new("links-isolated");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_doc("# Isolated concept with no concept-to-concept edges"),
    );
    write_file(
        &bundle_dir.join("other/unconnected.md"),
        concept_doc("# Another unconnected concept"),
    );

    for concept in [
        "use-cases/check-deadlinks.md",
        "use-cases/check-deadlinks",
        "./use-cases/check-deadlinks.md",
        "/use-cases/check-deadlinks",
    ] {
        assert_no_concept_paths(&assert_explicit_matches_omitted(&bundle_dir, concept, &[]));
    }
}

#[test]
fn adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering() {
    let temp = TempDir::new("links-adjacent");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_with_fm(
            "resource: /targets/out-path.md",
            "See [out link](../targets/out-link.md#sec).",
        ),
    );
    write_file(
        &bundle_dir.join("targets/out-link.md"),
        concept_doc("# Out Link"),
    );
    write_file(
        &bundle_dir.join("targets/out-path.md"),
        concept_doc("# Out Path"),
    );
    write_file(
        &bundle_dir.join("callers/in-link.md"),
        concept_doc("Calls [check](../use-cases/check-deadlinks.md)."),
    );
    write_file(
        &bundle_dir.join("callers/in-path.md"),
        concept_with_fm("superseded_by: /use-cases/check-deadlinks.md", "# In Path"),
    );

    let expected_all = &[
        "callers/in-link.md",
        "callers/in-path.md",
        "targets/out-link.md",
        "targets/out-path.md",
    ];

    // Default (`depth=1, direction=both, edge=all`) across path and ID forms (explicit + omitted).
    for concept in [
        "use-cases/check-deadlinks.md",
        "use-cases/check-deadlinks",
        "./use-cases/check-deadlinks.md",
        "/use-cases/check-deadlinks",
    ] {
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, concept, &[]),
            expected_all,
        );
    }

    // Explicit defaults behave identically to omitted defaults, as do `--bundle .`, `--bundle=`,
    // and flags placed before `<concept>`.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks",
            &["--depth", "1", "--direction", "both", "--edge", "all"],
        ),
        expected_all,
    );
    assert_sorted_concept_paths(
        &run_okfq(
            ["links", "--bundle", ".", "use-cases/check-deadlinks"],
            Some(&bundle_dir),
        ),
        expected_all,
    );
    let mut eq_bundle = OsString::from("--bundle=");
    eq_bundle.push(&bundle_dir);
    assert_sorted_concept_paths(
        &run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--edge=all"),
                OsStr::new("--direction=both"),
                OsStr::new("--depth=1"),
                eq_bundle.as_os_str(),
                OsStr::new("use-cases/check-deadlinks"),
            ],
            None,
        ),
        expected_all,
    );

    // `--direction out`
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--direction", "out"],
        ),
        &["targets/out-link.md", "targets/out-path.md"],
    );

    // `--direction in`
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--direction", "in"],
        ),
        &["callers/in-link.md", "callers/in-path.md"],
    );

    // `--edge link`
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--edge", "link"],
        ),
        &["callers/in-link.md", "targets/out-link.md"],
    );

    // `--edge path-field`
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--edge", "path-field"],
        ),
        &["callers/in-path.md", "targets/out-path.md"],
    );
}

#[test]
fn outgoing_edges_only_and_incoming_edges_only_respect_direction_filters() {
    // 1. Outgoing edges only (1-hop & 2-hop outgoing `link` & `path-field`, zero incoming).
    {
        let temp = TempDir::new("links-outgoing-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_with_fm("resource: ./out-p1.md", "See [l1](out-l1.md)."),
        );
        write_file(
            &bundle_dir.join("behaviors/out-l1.md"),
            concept_doc("See [l2](out-l2.md)."),
        );
        write_file(&bundle_dir.join("behaviors/out-l2.md"), concept_doc("# L2"));
        write_file(
            &bundle_dir.join("behaviors/out-p1.md"),
            concept_with_fm("superseded_by: /behaviors/out-p2.md", "# P1"),
        );
        write_file(&bundle_dir.join("behaviors/out-p2.md"), concept_doc("# P2"));

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &["behaviors/out-l1.md", "behaviors/out-p1.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--direction", "out"],
            ),
            &["behaviors/out-l1.md", "behaviors/out-p1.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--depth", "2"],
            ),
            &[
                "behaviors/out-l1.md",
                "behaviors/out-l2.md",
                "behaviors/out-p1.md",
                "behaviors/out-p2.md",
            ],
        );
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--direction", "in"],
        ));
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--depth", "2", "--direction", "in", "--edge", "path-field"],
        ));
    }

    // 2. Incoming edges only (1-hop & 2-hop incoming `link` & `path-field`, zero outgoing).
    {
        let temp = TempDir::new("links-incoming-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_doc("# Sink"),
        );
        write_file(
            &bundle_dir.join("behaviors/in-l1.md"),
            concept_doc("See [deadlinks](deadlinks.md)."),
        );
        write_file(
            &bundle_dir.join("behaviors/in-l2.md"),
            concept_doc("See [l1](in-l1.md)."),
        );
        write_file(
            &bundle_dir.join("behaviors/in-p1.md"),
            concept_with_fm("resource: /behaviors/deadlinks.md", "# IP1"),
        );
        write_file(
            &bundle_dir.join("behaviors/in-p2.md"),
            concept_with_fm("computation: ./in-p1.md", "# IP2"),
        );

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &["behaviors/in-l1.md", "behaviors/in-p1.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--direction", "in"],
            ),
            &["behaviors/in-l1.md", "behaviors/in-p1.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--depth", "2"],
            ),
            &[
                "behaviors/in-l1.md",
                "behaviors/in-l2.md",
                "behaviors/in-p1.md",
                "behaviors/in-p2.md",
            ],
        );
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--direction", "out"],
        ));
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--depth", "2", "--direction", "out", "--edge", "link"],
        ));
    }
}

#[test]
fn link_edges_only_and_path_field_edges_only_cover_all_okf_reference_forms() {
    // 1. Link edges only (inline, reference-style, GFM table, footnote, percent-encoded).
    {
        let temp = TempDir::new("links-link-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_doc(
                "\
See [inline](out-1.md#top) and [ref][r1].

[r1]: /behaviors/spaced%20concept.md",
            ),
        );
        write_file(
            &bundle_dir.join("behaviors/out-1.md"),
            concept_doc("| A |\n| --- |\n| [two](out-2.md) |"),
        );
        write_file(
            &bundle_dir.join("behaviors/out-2.md"),
            concept_doc("# Out2"),
        );
        write_file(
            &bundle_dir.join("behaviors/spaced concept.md"),
            concept_doc("# Spaced"),
        );
        write_file(
            &bundle_dir.join("behaviors/in-1.md"),
            concept_doc("Footnote[^1].\n\n[^1]: See [deadlinks](deadlinks.md)."),
        );
        write_file(
            &bundle_dir.join("behaviors/in-2.md"),
            concept_doc("See [in-1](in-1.md)."),
        );

        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &[
                "behaviors/in-1.md",
                "behaviors/out-1.md",
                "behaviors/spaced concept.md",
            ],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--edge", "link"],
            ),
            &[
                "behaviors/in-1.md",
                "behaviors/out-1.md",
                "behaviors/spaced concept.md",
            ],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--depth", "2", "--edge", "link"],
            ),
            &[
                "behaviors/in-1.md",
                "behaviors/in-2.md",
                "behaviors/out-1.md",
                "behaviors/out-2.md",
                "behaviors/spaced concept.md",
            ],
        );
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--edge", "path-field"],
        ));
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--depth", "2", "--direction", "in", "--edge", "path-field"],
        ));
    }

    // 2. Path-field edges only (covering all 6 OKF path fields including bare-mapping `sources`).
    {
        let temp = TempDir::new("links-path-field-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_with_fm(
                "\
resource: /pf/res.md#sec
sources:
  - resource: ../pf/src.md
computation: ../pf/comp.md
executor:
  resource: /pf/exec.md
attester:
  resource: ../pf/att.md
superseded_by: /pf/sup.md",
                "# Path-field hub with zero Markdown links",
            ),
        );
        write_file(
            &bundle_dir.join("pf/res.md"),
            concept_with_fm("sources:\n  resource: ./out-2.md", "# Res (bare sources)"),
        );
        write_file(&bundle_dir.join("pf/src.md"), concept_doc("# Src"));
        write_file(&bundle_dir.join("pf/comp.md"), concept_doc("# Comp"));
        write_file(&bundle_dir.join("pf/exec.md"), concept_doc("# Exec"));
        write_file(&bundle_dir.join("pf/att.md"), concept_doc("# Att"));
        write_file(&bundle_dir.join("pf/sup.md"), concept_doc("# Sup"));
        write_file(&bundle_dir.join("pf/out-2.md"), concept_doc("# Out2"));
        write_file(
            &bundle_dir.join("pf/in-1.md"),
            concept_with_fm(
                "sources:\n  resource: /behaviors/deadlinks.md",
                "# Bare source incoming",
            ),
        );
        write_file(
            &bundle_dir.join("pf/in-2.md"),
            concept_with_fm("superseded_by: ./in-1.md", "# In2"),
        );

        let expected_hop1 = &[
            "pf/att.md",
            "pf/comp.md",
            "pf/exec.md",
            "pf/in-1.md",
            "pf/res.md",
            "pf/src.md",
            "pf/sup.md",
        ];
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            expected_hop1,
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--edge", "path-field"],
            ),
            expected_hop1,
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--depth", "2", "--edge", "path-field"],
            ),
            &[
                "pf/att.md",
                "pf/comp.md",
                "pf/exec.md",
                "pf/in-1.md",
                "pf/in-2.md",
                "pf/out-2.md",
                "pf/res.md",
                "pf/src.md",
                "pf/sup.md",
            ],
        );
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--edge", "link"],
        ));
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--depth", "2", "--direction", "out", "--edge", "link"],
        ));
    }
}

#[test]
fn multi_hop_chain_covers_depth_bounds_mixed_direction_deduplication_and_combined_flags() {
    let temp = TempDir::new("links-multi-hop");
    let bundle_dir = temp.child("docs");

    // Outgoing link chain: start -> l1 -> l2 -> l3
    // Outgoing path-field chain: start -> p1 -> p2 -> p3
    // Diamond reached via both `l1` (link) and `p1` (path-field) at depth 2
    // Mixed-direction 2-hop: start -> l1 <- mixed-in
    // Incoming link chain: il2 -> il1 -> start
    // Incoming path-field chain: ip3 -> ip2 -> ip1 -> start
    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_with_fm("resource: /n/p1.md", "See [l1](../n/l1.md)."),
    );
    write_file(
        &bundle_dir.join("n/l1.md"),
        concept_doc("See [l2](l2.md) and [diamond](diamond.md)."),
    );
    write_file(&bundle_dir.join("n/l2.md"), concept_doc("See [l3](l3.md)."));
    write_file(&bundle_dir.join("n/l3.md"), concept_doc("# L3"));
    write_file(
        &bundle_dir.join("n/p1.md"),
        concept_with_fm(
            "sources:\n  - resource: ./p2.md\n  - resource: ./diamond.md",
            "# P1",
        ),
    );
    write_file(
        &bundle_dir.join("n/p2.md"),
        concept_with_fm("superseded_by: /n/p3.md", "# P2"),
    );
    write_file(&bundle_dir.join("n/p3.md"), concept_doc("# P3"));
    write_file(&bundle_dir.join("n/diamond.md"), concept_doc("# Diamond"));
    write_file(
        &bundle_dir.join("n/mixed-in.md"),
        concept_doc("Points to [l1](l1.md)."),
    );
    write_file(
        &bundle_dir.join("n/il1.md"),
        concept_doc("Backlink to [start](../use-cases/check-deadlinks.md)."),
    );
    write_file(
        &bundle_dir.join("n/il2.md"),
        concept_doc("Backlink to [il1](il1.md)."),
    );
    write_file(
        &bundle_dir.join("n/ip1.md"),
        concept_with_fm(
            "executor:\n  resource: /use-cases/check-deadlinks.md",
            "# IP1",
        ),
    );
    write_file(
        &bundle_dir.join("n/ip2.md"),
        concept_with_fm("attester:\n  resource: /n/ip1.md", "# IP2"),
    );
    write_file(
        &bundle_dir.join("n/ip3.md"),
        concept_with_fm("computation: ./ip2.md", "# IP3"),
    );

    // Default (`depth=1, direction=both, edge=all`): 1-hop only.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, "use-cases/check-deadlinks.md", &[]),
        &["n/il1.md", "n/ip1.md", "n/l1.md", "n/p1.md"],
    );

    // `--depth 2` (file path & Concept ID): 1-hop + 2-hop including mixed-direction `n/mixed-in.md`
    // and deduplicated `n/diamond.md`, excluding 3-hop `l3`, `p3`, `ip3`.
    let expected_d2 = &[
        "n/diamond.md",
        "n/il1.md",
        "n/il2.md",
        "n/ip1.md",
        "n/ip2.md",
        "n/l1.md",
        "n/l2.md",
        "n/mixed-in.md",
        "n/p1.md",
        "n/p2.md",
    ];
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--depth", "2"],
        ),
        expected_d2,
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks",
            &["--depth", "2"],
        ),
        expected_d2,
    );

    // `--depth 3`: now also includes 3-hop-only `n/ip3.md`, `n/l3.md`, `n/p3.md`.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks",
            &["--depth", "3"],
        ),
        &[
            "n/diamond.md",
            "n/il1.md",
            "n/il2.md",
            "n/ip1.md",
            "n/ip2.md",
            "n/ip3.md",
            "n/l1.md",
            "n/l2.md",
            "n/l3.md",
            "n/mixed-in.md",
            "n/p1.md",
            "n/p2.md",
            "n/p3.md",
        ],
    );

    // `--depth 2 --direction out --edge link`
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--depth", "2", "--direction", "out", "--edge", "link"],
        ),
        &["n/diamond.md", "n/l1.md", "n/l2.md"],
    );

    // `--depth 2 --direction in --edge path-field` (with Concept ID)
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks",
            &["--depth", "2", "--direction", "in", "--edge", "path-field"],
        ),
        &["n/ip1.md", "n/ip2.md"],
    );

    // Repeated invocation determinism & strictly read-only check (`REQ-LNK-08`).
    let before = fingerprint_tree(&bundle_dir);
    let first = run_links_bundle(&bundle_dir, "use-cases/check-deadlinks", &["--depth", "2"]);
    let second = run_links_bundle(&bundle_dir, "use-cases/check-deadlinks", &["--depth", "2"]);
    let after = fingerprint_tree(&bundle_dir);
    assert_sorted_concept_paths(&first, expected_d2);
    assert_eq!(first.code, second.code);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
    assert_eq!(
        after, before,
        "repeated okfq links invocations must leave the bundle completely unchanged"
    );
}

#[test]
fn cyclic_graph_and_self_link_only_terminate_and_exclude_starting_concept() {
    // 1. Cyclic graph: A -> B -> C -> A, bidirectional A <-> B across link + path-field, plus
    //    self-link on A.
    {
        let temp = TempDir::new("links-cyclic");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_with_fm(
                "resource: ./deadlinks.md\nsuperseded_by: /behaviors/b.md",
                "Self [frag](#top), [self](deadlinks.md), and [b](b.md).",
            ),
        );
        write_file(
            &bundle_dir.join("behaviors/b.md"),
            concept_with_fm("sources:\n  resource: ./deadlinks.md", "See [c](c.md)."),
        );
        write_file(
            &bundle_dir.join("behaviors/c.md"),
            concept_doc("Cycle back to [deadlinks](deadlinks.md)."),
        );

        // Default (`depth=1, direction=both`): reaches B (out/in) and C (in), excludes start.
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks.md", &[]),
            &["behaviors/b.md", "behaviors/c.md"],
        );
        // `--direction out` at depth 1 reaches only B; depth 2 reaches B and C, excludes start.
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks",
                &["--direction", "out"],
            ),
            &["behaviors/b.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks.md",
                &["--depth", "2", "--direction", "out"],
            ),
            &["behaviors/b.md", "behaviors/c.md"],
        );
        // `--depth 2` with Concept ID (explicit and omitted) and larger depth terminate cleanly.
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, "behaviors/deadlinks", &["--depth", "2"]),
            &["behaviors/b.md", "behaviors/c.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(
                &bundle_dir,
                "behaviors/deadlinks",
                &["--depth", "10"],
            ),
            &["behaviors/b.md", "behaviors/c.md"],
        );
    }

    // 2. Self-link only (`#fragment`, own file link, own path fields).
    {
        let temp = TempDir::new("links-self-only");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("behaviors/deadlinks.md"),
            concept_with_fm(
                "resource: ./deadlinks.md#sec\nsuperseded_by: /behaviors/deadlinks.md",
                "Self [frag](#sec) and [file](./deadlinks.md).",
            ),
        );

        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &[],
        ));
        assert_no_concept_paths(&assert_explicit_matches_omitted(
            &bundle_dir,
            "behaviors/deadlinks.md",
            &["--depth", "2"],
        ));
    }
}

#[test]
fn ignored_references_and_excluded_files_do_not_create_edges_or_fail_traversal() {
    let temp = TempDir::new("links-ignored-and-excluded");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    // External files including invalid UTF-8 to prove external symlinks are never read.
    write_file(
        &outside_dir.join("ext-concept.md"),
        concept_doc("See [start](/behaviors/deadlinks.md)."),
    );
    write_file(&outside_dir.join("bad.md"), [0xff_u8, 0xfe]);

    write_file(&bundle_dir.join("assets/diagram.svg"), "<svg/>\n");
    create_dir(&bundle_dir.join("empty-dir"));

    // Reserved, non-concept, dot-path, and malformed files linking TO the starting concepts.
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\ntype: Ignored\nresource: /behaviors/deadlinks.md\n---\nSee [start](behaviors/deadlinks.md) and [valid](behaviors/with-valid.md).\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\n\nSee [start](behaviors/deadlinks.md) and [valid](behaviors/with-valid.md).\n",
    );
    write_file(
        &bundle_dir.join("README.md"),
        "See [start](behaviors/deadlinks.md) and [valid](behaviors/with-valid.md).\n",
    );
    write_file(
        &bundle_dir.join("notes/no-type.md"),
        "---\ntitle: Notes\nresource: /behaviors/deadlinks.md\n---\nSee [start](../behaviors/deadlinks.md) and [valid](../behaviors/with-valid.md).\n",
    );
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_with_fm(
            "resource: /behaviors/deadlinks.md",
            "See [start](/behaviors/deadlinks.md).",
        ),
    );
    write_file(&bundle_dir.join(".hidden/non-utf8.md"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("broken/unclosed.md"),
        "---\ntype: Concept\nresource: /behaviors/deadlinks.md\n[start](/behaviors/deadlinks.md)\n",
    );
    write_file(
        &bundle_dir.join("broken/invalid.md"),
        "---\ntype: [unclosed\n---\nSee [start](/behaviors/deadlinks.md).\n",
    );
    write_file(
        &bundle_dir.join("broken/dup.md"),
        "---\ntype: A\ntype: B\n---\nSee [start](/behaviors/deadlinks.md).\n",
    );
    write_file(
        &bundle_dir.join("broken/seq.md"),
        "---\n- item\n---\nSee [start](/behaviors/deadlinks.md).\n",
    );

    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("ext-concept.md"),
            &bundle_dir.join("ext-concept.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    }

    // Valid neighbor present in bundle, NOT validly linked from `ignored-only`.
    write_file(
        &bundle_dir.join("targets/valid-neighbor.md"),
        concept_doc("# Neighbor"),
    );

    // 1. `ignored non-concept and broken references only` -> exit 0, empty stdout.
    write_file(
        &bundle_dir.join("behaviors/deadlinks.md"),
        concept_with_fm(
            "\
resource: /assets/diagram.svg
sources:
  - resource: https://example.com/spec
  - resource: mailto:alice@example.com
  - resource: all queries in BigQuery project X
  - resource: /missing.md
  - resource: /index.md
  - resource: /log.md
  - resource: /README.md
  - resource: /notes/no-type.md
  - resource: /empty-dir/
  - resource: /targets/Valid-Neighbor.md
  - resource: /.hidden/secret.md
  - resource: ../../outside/ext-concept.md
  - resource: /ext-concept.md
  - resource: /ext-dir/bad.md
  - resource: /broken/dup.md
  - resource: /broken/unclosed.md",
            "\
[broken](missing.md), [url](https://example.com), [asset](/assets/diagram.svg),
[dir](/empty-dir/), [idx](/index.md), [log](/log.md), [readme](/README.md),
[non-concept](/notes/no-type.md), [dot](/.hidden/secret.md),
[outside](../../outside/ext-concept.md), [ext](/ext-concept.md),
[bad-fm](/broken/dup.md), `[code](/targets/valid-neighbor.md)`,
[[targets/valid-neighbor.md]].

```markdown
[fenced](/targets/valid-neighbor.md)
```

    [indented](/targets/valid-neighbor.md)",
        ),
    );

    assert_no_concept_paths(&assert_explicit_matches_omitted(
        &bundle_dir,
        "behaviors/deadlinks.md",
        &[],
    ));

    // 2. `adjacent concepts with ignored references and excluded files` -> exit 0, only valid
    //    adjacent concepts (outgoing link/path-field + incoming link/path-field) listed.
    write_file(
        &bundle_dir.join("targets/valid-out-path.md"),
        concept_doc("# Out Path"),
    );
    write_file(
        &bundle_dir.join("behaviors/with-valid.md"),
        concept_with_fm(
            "\
resource: /targets/valid-out-path.md
sources:
  - resource: https://example.com/spec
  - resource: all queries in BigQuery project X
  - resource: /assets/diagram.svg
  - resource: /empty-dir/
  - resource: /index.md
  - resource: /README.md
  - resource: /.hidden/secret.md
  - resource: /ext-concept.md
  - resource: /broken/dup.md
superseded_by: /missing.md",
            "See [broken](missing.md), [ext](https://example.com), and [valid](/targets/valid-neighbor.md).",
        ),
    );
    write_file(
        &bundle_dir.join("callers/valid-in.md"),
        concept_doc("See [valid](../behaviors/with-valid.md)."),
    );
    write_file(
        &bundle_dir.join("callers/valid-in-path.md"),
        concept_with_fm("superseded_by: /behaviors/with-valid.md", "# In Path"),
    );

    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, "behaviors/with-valid.md", &[]),
        &[
            "callers/valid-in-path.md",
            "callers/valid-in.md",
            "targets/valid-neighbor.md",
            "targets/valid-out-path.md",
        ],
    );
}

#[test]
fn output_is_sorted_by_unicode_code_point_and_handles_crlf_and_dash_prefixed_concepts() {
    let temp = TempDir::new("links-sorting");
    let bundle_dir = temp.child("docs");

    write_file(
        &bundle_dir.join("-start.md"),
        "---\r\ntype: Concept\r\n---\r\n\r\n\
[1](\u{65e5}\u{672c}\u{8a9e}.md) [2](z/last.md) [3](a/first.md) [4](a-b/hyphen.md) [5](B/upper.md)\r\n",
    );
    write_file(&bundle_dir.join("B/upper.md"), concept_doc("# B"));
    write_file(&bundle_dir.join("a-b/hyphen.md"), concept_doc("# a-b"));
    write_file(&bundle_dir.join("a/first.md"), concept_doc("# a"));
    write_file(&bundle_dir.join("z/last.md"), concept_doc("# z"));
    write_file(
        &bundle_dir.join("\u{65e5}\u{672c}\u{8a9e}.md"),
        concept_doc("# jp"),
    );

    let expected = &[
        "B/upper.md",
        "a-b/hyphen.md",
        "a/first.md",
        "z/last.md",
        "\u{65e5}\u{672c}\u{8a9e}.md",
    ];
    // Dash-prefixed concept file is accessible via `./-start.md` and `/-start`.
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, "./-start.md", &[]),
        expected,
    );
    assert_sorted_concept_paths(
        &assert_explicit_matches_omitted(&bundle_dir, "/-start", &[]),
        expected,
    );
}

// -----------------------------------------------------------------------------
// Repository `docs/` bundle verification
// -----------------------------------------------------------------------------

#[test]
fn repository_docs_bundle_traverses_check_deadlinks_with_all_directions_and_depth_2() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = repo_root.join("docs");
    let before = fingerprint_tree(&docs_dir);

    let assert_valid_sorted_paths = |output: &CliOutput, start: &str| -> Vec<String> {
        assert_eq!(
            output.code,
            Some(0),
            "expected exit 0; stdout={:?}, stderr={:?}",
            output.stdout,
            output.stderr
        );
        assert!(
            output.stdout.ends_with('\n'),
            "expected LF-terminated stdout, got {:?}",
            output.stdout
        );
        let paths: Vec<String> = output.stdout.lines().map(str::to_owned).collect();
        assert_eq!(
            output.stderr,
            format!("okfq links: {} results\n", paths.len()),
            "expected exact stderr summary, got {:?}",
            output.stderr
        );
        let mut sorted_copy = paths.clone();
        sorted_copy.sort();
        assert_eq!(paths, sorted_copy, "paths must be sorted ascending");
        let unique: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
        assert_eq!(unique.len(), paths.len(), "paths must be deduplicated");
        for path in &paths {
            assert!(path.ends_with(".md"), "must end with .md: {path}");
            assert!(!path.starts_with("./"), "must not have leading ./: {path}");
            assert_ne!(path, start, "starting concept must be excluded");
            assert!(
                !path.ends_with("/index.md") && path != "index.md",
                "reserved index.md must be excluded: {path}"
            );
            assert!(
                !path.ends_with("/log.md") && path != "log.md",
                "reserved log.md must be excluded: {path}"
            );
        }
        paths
    };

    // 1. `--direction out`
    let out = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "use-cases/check-deadlinks",
            "--direction",
            "out",
        ],
        Some(&repo_root),
    );
    assert_sorted_concept_paths(
        &out,
        &[
            "actors/developer.md",
            "behaviors/deadlinks.md",
            "constraints/specifications/okf-v0-3-conformance.md",
        ],
    );
    let out_paths: BTreeSet<String> =
        assert_valid_sorted_paths(&out, "use-cases/check-deadlinks.md")
            .into_iter()
            .collect();

    // 2. `--direction in`: only the quality assurance pair links to the use case.
    let incoming = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "use-cases/check-deadlinks",
            "--direction",
            "in",
        ],
        Some(&repo_root),
    );
    let pair = "quality-assurance/check-deadlinks.md";
    assert_sorted_concept_paths(&incoming, &[pair]);
    let in_paths = BTreeSet::from([pair.to_owned()]);

    // 2b. `--direction in` of the behavior `behaviors/deadlinks` lists the use case, its
    //     quality assurance pair, and every rule document that cites its requirements.
    let behavior_incoming = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "behaviors/deadlinks",
            "--direction",
            "in",
        ],
        Some(&repo_root),
    );
    let behavior_in_vec = assert_valid_sorted_paths(&behavior_incoming, "behaviors/deadlinks.md");
    for required in [
        "rules/bundle-root-path-isolation.md",
        "rules/explicit-error-handling.md",
        "rules/pure-core-and-io-separation.md",
        "quality-assurance/deadlinks.md",
        "use-cases/check-deadlinks.md",
    ] {
        assert!(
            behavior_in_vec.iter().any(|path| path == required),
            "expected incoming neighbor {required:?} in {behavior_in_vec:#?}"
        );
    }
    assert_eq!(
        behavior_in_vec.len(),
        5,
        "behaviors/deadlinks must have exactly the use case, its quality assurance pair, and the three citing rules as incoming neighbors: {behavior_in_vec:#?}"
    );

    // 3. `--direction both` (and omitted default + `.md` / `./` / `/` / omitted `--bundle` cwd).
    let both = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "use-cases/check-deadlinks",
            "--direction",
            "both",
        ],
        Some(&repo_root),
    );
    let default_run = run_okfq(
        ["links", "--bundle", "docs", "use-cases/check-deadlinks"],
        Some(&repo_root),
    );
    let md_path_run = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "./use-cases/check-deadlinks.md",
        ],
        Some(&repo_root),
    );
    let root_id_run = run_okfq(
        ["links", "--bundle", "docs", "/use-cases/check-deadlinks"],
        Some(&repo_root),
    );
    let omitted_run = run_links_omitted(&docs_dir, "use-cases/check-deadlinks", &[]);

    let both_paths: BTreeSet<String> =
        assert_valid_sorted_paths(&both, "use-cases/check-deadlinks.md")
            .into_iter()
            .collect();
    let expected_union: BTreeSet<String> = out_paths.union(&in_paths).cloned().collect();
    assert_eq!(both_paths, expected_union);
    assert_eq!(both.stdout, default_run.stdout);
    assert_eq!(both.stdout, md_path_run.stdout);
    assert_eq!(both.stdout, root_id_run.stdout);
    assert_eq!(both.stdout, omitted_run.stdout);

    // 3b. `--direction both` of `behaviors/deadlinks` (no outgoing links) equals its `in` set.
    let behavior_both = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "behaviors/deadlinks",
            "--direction",
            "both",
        ],
        Some(&repo_root),
    );
    assert_eq!(behavior_both.stdout, behavior_incoming.stdout);

    // 4. `--depth 2` (includes every 1-hop neighbor plus 2-hop neighbors like the rule documents
    //    that cite `behaviors/deadlinks` requirements and the sibling use cases, excluding
    //    `use-cases/check-deadlinks.md` itself).
    let depth2 = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "use-cases/check-deadlinks",
            "--depth",
            "2",
        ],
        Some(&repo_root),
    );
    let depth2_omitted =
        run_links_omitted(&docs_dir, "use-cases/check-deadlinks", &["--depth", "2"]);
    assert_eq!(depth2.stdout, depth2_omitted.stdout);
    let depth2_paths: BTreeSet<String> =
        assert_valid_sorted_paths(&depth2, "use-cases/check-deadlinks.md")
            .into_iter()
            .collect();
    assert!(
        both_paths.is_subset(&depth2_paths),
        "depth 2 must be a superset of depth 1"
    );
    for required in [
        "rules/bundle-root-path-isolation.md",
        "rules/explicit-error-handling.md",
        "rules/pure-core-and-io-separation.md",
        "use-cases/find-concepts.md",
        "use-cases/format-bundle.md",
        "use-cases/traverse-links.md",
        "use-cases/validate-bundle.md",
    ] {
        assert!(
            depth2_paths.contains(required),
            "expected 2-hop neighbor {required:?} in {depth2_paths:#?}"
        );
    }
    assert!(
        !depth2_paths.contains("use-cases/check-deadlinks.md"),
        "the starting concept must not be listed: {depth2_paths:#?}"
    );

    let after = fingerprint_tree(&docs_dir);
    assert_eq!(after, before, "querying docs/ must never mutate docs/");
}

#[test]
fn host_path_resolution_inside_and_outside_bundle_and_concept_hint_text() {
    const CONCEPT_HINT: &str =
        "Run 'okfq toc' to list concepts, or 'okfq find' to search by type or field.";

    let temp = TempDir::new("links-host-paths");
    let bundle_dir = temp.child("docs");
    let outside_dir = temp.child("outside");

    write_file(
        &bundle_dir.join("use-cases/validate-bundle.md"),
        concept_doc("See [actor](../actors/developer.md)."),
    );
    write_file(
        &bundle_dir.join("actors/developer.md"),
        concept_doc("# Developer"),
    );
    write_file(&bundle_dir.join("index.md"), "# Root Index\n");
    write_file(&bundle_dir.join("log.md"), "# Log\n");
    write_file(&bundle_dir.join("README.md"), "# Plain Readme\n");
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        concept_doc("# Hidden"),
    );
    write_file(&outside_dir.join("external.md"), concept_doc("# External"));
    // Unreadable / non-UTF-8 file outside the bundle proves external files are never read.
    write_file(&outside_dir.join("bad.md"), [0xff_u8, 0xfe]);

    #[cfg(unix)]
    {
        symlink(
            outside_dir.join("external.md"),
            &bundle_dir.join("ext-file.md"),
        );
        symlink(&outside_dir, &bundle_dir.join("ext-dir"));
        symlink(
            bundle_dir.join("use-cases/validate-bundle.md"),
            &bundle_dir.join("alias.md"),
        );
        symlink(
            bundle_dir.join("use-cases"),
            &bundle_dir.join("use-cases-link"),
        );
        symlink(
            bundle_dir.join("use-cases/validate-bundle.md"),
            &bundle_dir.join(".secret-alias.md"),
        );
        symlink(
            bundle_dir.join("use-cases"),
            &bundle_dir.join(".hidden-dir-link"),
        );
        symlink(".", &bundle_dir.join(".dot-root-loop"));
    }

    let canonical_bundle = std::fs::canonicalize(&bundle_dir)
        .expect("bundle canonicalizes")
        .display()
        .to_string();
    let before_bundle = fingerprint_tree(&bundle_dir);
    let before_outside = fingerprint_tree(&outside_dir);

    // 1. Host-relative path (`docs/use-cases/validate-bundle.md`), `./docs/...`, host-relative
    //    without `.md`, and shell-completed absolute path all resolve identically to Concept ID.
    let abs_concept = bundle_dir.join("use-cases/validate-bundle.md");
    let canon_concept = std::fs::canonicalize(&abs_concept).expect("concept path canonicalizes");
    for output in [
        run_okfq(
            [
                "links",
                "--bundle",
                "docs",
                "docs/use-cases/validate-bundle.md",
            ],
            Some(temp.path()),
        ),
        run_okfq(
            [
                "links",
                "--bundle",
                "docs",
                "./docs/use-cases/validate-bundle.md",
            ],
            Some(temp.path()),
        ),
        run_okfq(
            [
                "links",
                "--bundle",
                "docs",
                "docs/use-cases/validate-bundle",
            ],
            Some(temp.path()),
        ),
        run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                abs_concept.as_os_str(),
            ],
            None,
        ),
        run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                canon_concept.as_os_str(),
            ],
            None,
        ),
    ] {
        assert_sorted_concept_paths(&output, &["actors/developer.md"]);
    }

    // 2. Host path inside bundle pointing to reserved (`index.md`, `log.md`), non-concept
    //    (`README.md`), directory (`docs/use-cases`), or missing target emits the discovery hint.
    for (operand, expected_reason) in [
        ("docs/index.md", "reserved file"),
        ("docs/log.md", "reserved file"),
        ("docs/README.md", "not a concept"),
        ("docs/use-cases", "directory"),
        ("docs/use-cases/missing.md", "no in-bundle concept"),
        ("docs/use-cases/Validate-Bundle.md", "no in-bundle concept"),
    ] {
        let out = run_okfq(["links", "--bundle", "docs", operand], Some(temp.path()));
        assert_operational_error(&out, &[operand, expected_reason, CONCEPT_HINT]);
    }

    // 3. Bundle-relative reserved, non-concept, and missing targets also carry the discovery hint.
    for operand in ["index.md", "log.md", "README.md", "no-such-concept"] {
        let out = run_links_bundle(&bundle_dir, operand, &[]);
        assert_operational_error(&out, &[operand, CONCEPT_HINT]);
    }

    // 4. Host path to dot-path inside bundle is rejected as dot-path.
    let dot_out = run_okfq(
        ["links", "--bundle", "docs", "docs/.hidden/secret.md"],
        Some(temp.path()),
    );
    assert_operational_error(&dot_out, &["docs/.hidden/secret.md", "dot-path"]);

    // 5. Host paths outside the canonical bundle root (relative, absolute, nonexistent under
    //    existing outside dir) are rejected naming the canonical bundle root without reading them.
    let abs_outside = outside_dir.join("external.md");
    let abs_outside_bad = outside_dir.join("bad.md");
    let abs_outside_missing = outside_dir.join("missing.md");
    for (args, expected_operand) in [
        (
            vec![
                OsString::from("links"),
                OsString::from("--bundle"),
                OsString::from("docs"),
                OsString::from("outside/external.md"),
            ],
            "outside/external.md".to_owned(),
        ),
        (
            vec![
                OsString::from("links"),
                OsString::from("--bundle"),
                bundle_dir.as_os_str().to_os_string(),
                abs_outside.as_os_str().to_os_string(),
            ],
            abs_outside.display().to_string(),
        ),
        (
            vec![
                OsString::from("links"),
                OsString::from("--bundle"),
                bundle_dir.as_os_str().to_os_string(),
                abs_outside_bad.as_os_str().to_os_string(),
            ],
            abs_outside_bad.display().to_string(),
        ),
        (
            vec![
                OsString::from("links"),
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
        assert!(
            !out.stderr.contains(CONCEPT_HINT),
            "outside-bundle diagnostic should not include concept hint: {:?}",
            out.stderr
        );
    }

    // 6. Symlink containment: in-bundle symlink resolves, external/dot/case-mismatched symlinks fail.
    #[cfg(unix)]
    {
        let in_sym = run_okfq(
            ["links", "--bundle", "docs", "docs/alias.md"],
            Some(temp.path()),
        );
        assert_sorted_concept_paths(&in_sym, &["actors/developer.md"]);

        // Concept accessed through an in-bundle directory symlink resolves; trailing `/` on the
        // directory symlink itself is classified as a directory (not missing).
        let via_dir_sym = run_okfq(
            [
                "links",
                "--bundle",
                "docs",
                "docs/use-cases-link/validate-bundle.md",
            ],
            Some(temp.path()),
        );
        assert_sorted_concept_paths(&via_dir_sym, &["actors/developer.md"]);

        let dir_sym_trailing = run_okfq(
            ["links", "--bundle", "docs", "docs/use-cases-link/"],
            Some(temp.path()),
        );
        assert_operational_error(
            &dir_sym_trailing,
            &["docs/use-cases-link/", "directory", CONCEPT_HINT],
        );

        // Single-component relative symlinks under explicit `--bundle .` preserve dot-path
        // exclusion, case-sensitivity, and external symlink containment.
        for dot_operand in [
            ".secret-alias.md",
            ".hidden-dir-link/validate-bundle.md",
            ".dot-root-loop/use-cases/validate-bundle.md",
        ] {
            let out = run_okfq(["links", "--bundle", ".", dot_operand], Some(&bundle_dir));
            assert_operational_error(&out, &[dot_operand, "dot-path"]);
        }

        // In-bundle dot-prefixed symlink targeting `.` is also rejected under `--bundle docs`.
        let root_loop_out = run_okfq(
            [
                "links",
                "--bundle",
                "docs",
                "docs/.dot-root-loop/use-cases/validate-bundle.md",
            ],
            Some(temp.path()),
        );
        assert_operational_error(
            &root_loop_out,
            &[
                "docs/.dot-root-loop/use-cases/validate-bundle.md",
                "dot-path",
            ],
        );

        // Case-mismatched single-component symlink under `--bundle .` fails case-sensitively on
        // both case-sensitive (Linux) and case-insensitive (macOS) filesystems.
        let case_mismatch_dot = run_okfq(["links", "--bundle", ".", "ALIAS.MD"], Some(&bundle_dir));
        assert_operational_error(
            &case_mismatch_dot,
            &["ALIAS.MD", "no in-bundle concept", CONCEPT_HINT],
        );

        // Single-component external symlink Concept ID under `--bundle .` is rejected naming root.
        let ext_dot = run_okfq(["links", "--bundle", ".", "ext-file"], Some(&bundle_dir));
        assert_operational_error(
            &ext_dot,
            &["ext-file", "outside the bundle root", &canonical_bundle],
        );

        for ext_host in [
            "docs/ext-file.md",
            "docs/ext-file",
            "docs/ext-dir/external.md",
            "docs/ext-dir/bad.md",
            "docs/ext-dir/missing.md",
        ] {
            let ext_out = run_okfq(["links", "--bundle", "docs", ext_host], Some(temp.path()));
            assert_operational_error(
                &ext_out,
                &[ext_host, "outside the bundle root", &canonical_bundle],
            );
        }
    }

    // 7. Bundle located beneath a dot-prefixed parent directory resolves host paths cleanly.
    let dot_parent_bundle = temp.child(".dot-parent/docs");
    write_file(
        &dot_parent_bundle.join("use-cases/validate-bundle.md"),
        concept_doc("See [actor](../actors/developer.md)."),
    );
    write_file(
        &dot_parent_bundle.join("actors/developer.md"),
        concept_doc("# Developer"),
    );
    let dot_parent_abs = dot_parent_bundle.join("use-cases/validate-bundle.md");
    assert_sorted_concept_paths(
        &run_okfq(
            [
                OsStr::new("links"),
                OsStr::new("--bundle"),
                dot_parent_bundle.as_os_str(),
                dot_parent_abs.as_os_str(),
            ],
            None,
        ),
        &["actors/developer.md"],
    );
    assert_sorted_concept_paths(
        &run_okfq(
            [
                "links",
                "--bundle",
                ".dot-parent/docs",
                ".dot-parent/docs/use-cases/validate-bundle.md",
            ],
            Some(temp.path()),
        ),
        &["actors/developer.md"],
    );

    // 8. Dogfood host-relative and absolute paths against repository `docs/`.
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dogfood = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "docs/use-cases/validate-bundle.md",
        ],
        Some(&repo_root),
    );
    assert_eq!(dogfood.code, Some(0));
    assert!(dogfood.stdout.contains("behaviors/validate.md\n"));
    assert_eq!(
        dogfood.stderr,
        format!("okfq links: {} results\n", dogfood.stdout.lines().count())
    );

    let dogfood_abs = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--bundle"),
            OsStr::new("docs"),
            repo_root
                .join("docs/use-cases/validate-bundle.md")
                .as_os_str(),
        ],
        Some(&repo_root),
    );
    assert_eq!(dogfood_abs.code, Some(0));
    assert_eq!(dogfood_abs.stdout, dogfood.stdout);
    assert_eq!(dogfood_abs.stderr, dogfood.stderr);

    let dogfood_index = run_okfq(
        ["links", "--bundle", "docs", "docs/index.md"],
        Some(&repo_root),
    );
    assert_operational_error(
        &dogfood_index,
        &["docs/index.md", "reserved file", CONCEPT_HINT],
    );

    assert_eq!(fingerprint_tree(&bundle_dir), before_bundle);
    assert_eq!(fingerprint_tree(&outside_dir), before_outside);
}

#[test]
fn quiet_suppresses_stderr_summary_while_preserving_results_and_errors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    let normal = run_okfq(
        ["links", "--bundle", "docs", "use-cases/validate-bundle"],
        Some(&repo_root),
    );
    let quiet = run_okfq(
        [
            "links",
            "--quiet",
            "--bundle",
            "docs",
            "use-cases/validate-bundle",
        ],
        Some(&repo_root),
    );
    assert_eq!(normal.code, Some(0));
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, normal.stdout);
    assert_eq!(normal.stderr, "okfq links: 4 results\n");
    assert!(quiet.stderr.is_empty());

    // Zero results with `--quiet` also leaves stderr empty.
    let zero_quiet = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "actors/developer",
            "--direction",
            "out",
            "--quiet",
        ],
        Some(&repo_root),
    );
    assert_eq!(zero_quiet.code, Some(0));
    assert!(zero_quiet.stdout.is_empty());
    assert!(zero_quiet.stderr.is_empty());

    // Operational and usage errors are never suppressed by `--quiet`.
    let missing_quiet = run_okfq(
        ["links", "--quiet", "--bundle", "docs", "no-such-concept"],
        Some(&repo_root),
    );
    assert_operational_error(
        &missing_quiet,
        &[
            "error:",
            "no-such-concept",
            "Run 'okfq toc' to list concepts, or 'okfq find' to search by type or field.",
        ],
    );
    assert!(!missing_quiet.stderr.contains("okfq links:"));

    for (args, needle) in [
        (
            vec!["links", "--quiet", "actors/developer", "--quiet"],
            "duplicate --quiet",
        ),
        (
            vec!["links", "--quiet=true", "actors/developer"],
            "--quiet=true",
        ),
        (vec!["links", "-q", "actors/developer"], "-q"),
        (vec!["links", "--strict", "actors/developer"], "--strict"),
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
fn format_json_fixture_round_trips_counts_and_emits_structured_errors() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs_canonical = std::fs::canonicalize(repo_root.join("docs")).expect("docs canonicalizes");

    // 1. Populated traversal: text↔json count round-trip + exact keys.
    let text_out = run_okfq(
        ["links", "--bundle", "docs", "use-cases/validate-bundle"],
        Some(&repo_root),
    );
    let json_out = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "use-cases/validate-bundle",
            "--format",
            "json",
        ],
        Some(&repo_root),
    );
    assert_eq!(text_out.code, Some(0));
    assert_eq!(json_out.code, Some(0));
    assert_eq!(json_out.stderr, text_out.stderr);
    assert!(json_out.stdout.ends_with('\n') && !json_out.stdout.contains('\r'));
    assert_eq!(json_out.stdout.lines().count(), 1);
    let val: serde_json::Value = serde_json::from_str(&json_out.stdout).expect("valid links JSON");
    assert_eq!(val.as_object().expect("object").len(), 5);
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "links");
    assert_eq!(val["bundle"], docs_canonical.to_string_lossy().as_ref());
    assert_eq!(val["status"], "ok");
    let results = val["results"].as_array().expect("results array");
    let text_lines: Vec<&str> = text_out.stdout.lines().collect();
    assert_eq!(results.len(), text_lines.len());
    assert!(!results.is_empty());
    for (item, expected_path) in results.iter().zip(text_lines.iter()) {
        let obj = item.as_object().expect("result object");
        assert_eq!(obj.len(), 4);
        assert_eq!(obj["path"], *expected_path);
        assert_eq!(obj["hops"], 1);
        let expected_dir = if *expected_path == "quality-assurance/validate-bundle.md" {
            "in"
        } else {
            "out"
        };
        assert_eq!(obj["direction"], expected_dir);
        assert_eq!(obj["kind"], "link");
        assert!(obj.get("field").is_none());
    }

    // 2. Zero results + `--quiet`: empty results array, empty stderr.
    let zero_json = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "--direction",
            "out",
            "--edge",
            "path-field",
            "actors/developer",
            "--format=json",
            "--quiet",
        ],
        Some(&repo_root),
    );
    assert_eq!(zero_json.code, Some(0));
    assert!(zero_json.stderr.is_empty());
    let zero_val: serde_json::Value =
        serde_json::from_str(&zero_json.stdout).expect("valid zero links JSON");
    assert_eq!(zero_val["results"], serde_json::json!([]));

    // 3. Structured JSON errors for unknown concept, usage error, and missing bundle path.
    let unknown_concept = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "no-such-concept",
            "--format",
            "json",
        ],
        Some(&repo_root),
    );
    assert_eq!(unknown_concept.code, Some(2));
    assert!(unknown_concept.stdout.is_empty());
    let err_val: serde_json::Value =
        serde_json::from_str(&unknown_concept.stderr).expect("valid links JSON error");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "links");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "unknown_concept");
    assert_eq!(err_val["error"]["path"], "no-such-concept");

    let missing_concept = run_okfq(
        ["links", "--bundle", "docs", "--format", "json"],
        Some(&repo_root),
    );
    assert_eq!(missing_concept.code, Some(2));
    assert!(missing_concept.stdout.is_empty());
    let usage_val: serde_json::Value =
        serde_json::from_str(&missing_concept.stderr).expect("valid links usage JSON error");
    assert_eq!(usage_val["error"]["kind"], "usage");

    let temp = TempDir::new("links-json-missing");
    let missing = temp.child("missing");
    let missing_bundle = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--bundle"),
            missing.as_os_str(),
            OsStr::new("a"),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
    );
    assert_eq!(missing_bundle.code, Some(2));
    assert!(missing_bundle.stdout.is_empty());
    let bundle_val: serde_json::Value =
        serde_json::from_str(&missing_bundle.stderr).expect("valid missing bundle JSON error");
    assert_eq!(bundle_val["error"]["kind"], "bundle_not_found");
    assert_eq!(
        bundle_val["error"]["path"],
        missing.to_string_lossy().as_ref()
    );

    let bad_fmt = run_okfq(
        [
            "links",
            "--bundle",
            "docs",
            "actors/developer",
            "--format",
            "yaml",
        ],
        Some(&repo_root),
    );
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

#[test]
fn format_json_reports_hops_direction_edge_kind_path_fields_and_shortest_edge_ties() {
    let parse_json_report = |output: &CliOutput, canonical_bundle: &Path| -> serde_json::Value {
        assert_eq!(
            output.code,
            Some(0),
            "expected exit 0; stdout={:?}, stderr={:?}",
            output.stdout,
            output.stderr
        );
        assert!(output.stdout.ends_with('\n') && !output.stdout.contains('\r'));
        assert_eq!(output.stdout.lines().count(), 1);
        let val: serde_json::Value =
            serde_json::from_str(&output.stdout).expect("valid links JSON report");
        assert_eq!(val.as_object().expect("top-level object").len(), 5);
        assert_eq!(val["schema"], 1);
        assert_eq!(val["command"], "links");
        assert_eq!(val["bundle"], canonical_bundle.to_string_lossy().as_ref());
        assert_eq!(val["status"], "ok");
        val
    };

    // 1. `isolated concept` with `concept file path` + `default` + `--format json` (Row 58).
    {
        let temp = TempDir::new("links-json-isolated");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("use-cases/check-deadlinks.md"),
            concept_doc("# Isolated"),
        );
        write_file(
            &bundle_dir.join("other/unconnected.md"),
            concept_doc("# Unconnected"),
        );
        let canonical = std::fs::canonicalize(&bundle_dir).expect("canonicalize isolated");

        let out = assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--format", "json"],
        );
        assert_eq!(out.stderr, "okfq links: 0 results\n");
        let val = parse_json_report(&out, &canonical);
        assert_eq!(val["results"], serde_json::json!([]));
    }

    // 2. `adjacent concepts` with `concept file path` + `default` (Row 57) and `--quiet` (Row 59)
    //    under `--format json`.
    {
        let temp = TempDir::new("links-json-adjacent");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("use-cases/check-deadlinks.md"),
            concept_with_fm(
                "resource: /targets/out-path.md",
                "See [out link](../targets/out-link.md#sec).",
            ),
        );
        write_file(
            &bundle_dir.join("targets/out-link.md"),
            concept_doc("# Out Link"),
        );
        write_file(
            &bundle_dir.join("targets/out-path.md"),
            concept_doc("# Out Path"),
        );
        write_file(
            &bundle_dir.join("callers/in-link.md"),
            concept_doc("Calls [check](../use-cases/check-deadlinks.md)."),
        );
        write_file(
            &bundle_dir.join("callers/in-path.md"),
            concept_with_fm("superseded_by: /use-cases/check-deadlinks.md", "# In Path"),
        );
        let canonical = std::fs::canonicalize(&bundle_dir).expect("canonicalize adjacent");

        let expected_results = serde_json::json!([
            {
                "path": "callers/in-link.md",
                "hops": 1,
                "direction": "in",
                "kind": "link"
            },
            {
                "path": "callers/in-path.md",
                "hops": 1,
                "direction": "in",
                "kind": "path-field",
                "field": "superseded_by"
            },
            {
                "path": "targets/out-link.md",
                "hops": 1,
                "direction": "out",
                "kind": "link"
            },
            {
                "path": "targets/out-path.md",
                "hops": 1,
                "direction": "out",
                "kind": "path-field",
                "field": "resource"
            }
        ]);

        let default_json = assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--format", "json"],
        );
        assert_eq!(default_json.stderr, "okfq links: 4 results\n");
        let val = parse_json_report(&default_json, &canonical);
        assert_eq!(val["results"], expected_results);

        let quiet_json = assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--quiet", "--format", "json"],
        );
        assert!(quiet_json.stderr.is_empty());
        assert_eq!(quiet_json.stdout, default_json.stdout);
    }

    // 3. `multi-hop chain` with `concept file path` + `--depth 2` + `--format json` (Row 60),
    //    covering 1-hop and 2-hop distances, mixed-direction 2-hop (`n/mixed-in.md`), all six OKF
    //    path-field names across the chains, and shortest-edge tie-breaking (`n/diamond.md`).
    {
        let temp = TempDir::new("links-json-multi-hop");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("use-cases/check-deadlinks.md"),
            concept_with_fm("resource: /n/p1.md", "See [l1](../n/l1.md)."),
        );
        write_file(
            &bundle_dir.join("n/l1.md"),
            concept_doc("See [l2](l2.md) and [diamond](diamond.md)."),
        );
        write_file(&bundle_dir.join("n/l2.md"), concept_doc("See [l3](l3.md)."));
        write_file(&bundle_dir.join("n/l3.md"), concept_doc("# L3"));
        write_file(
            &bundle_dir.join("n/p1.md"),
            concept_with_fm(
                "sources:\n  - resource: ./p2.md\n  - resource: ./diamond.md",
                "# P1",
            ),
        );
        write_file(
            &bundle_dir.join("n/p2.md"),
            concept_with_fm("superseded_by: /n/p3.md", "# P2"),
        );
        write_file(&bundle_dir.join("n/p3.md"), concept_doc("# P3"));
        write_file(&bundle_dir.join("n/diamond.md"), concept_doc("# Diamond"));
        write_file(
            &bundle_dir.join("n/mixed-in.md"),
            concept_doc("Points to [l1](l1.md)."),
        );
        write_file(
            &bundle_dir.join("n/il1.md"),
            concept_doc("Backlink to [start](../use-cases/check-deadlinks.md)."),
        );
        write_file(
            &bundle_dir.join("n/il2.md"),
            concept_doc("Backlink to [il1](il1.md)."),
        );
        write_file(
            &bundle_dir.join("n/ip1.md"),
            concept_with_fm(
                "executor:\n  resource: /use-cases/check-deadlinks.md",
                "# IP1",
            ),
        );
        write_file(
            &bundle_dir.join("n/ip2.md"),
            concept_with_fm("attester:\n  resource: /n/ip1.md", "# IP2"),
        );
        write_file(
            &bundle_dir.join("n/ip3.md"),
            concept_with_fm("computation: ./ip2.md", "# IP3"),
        );
        let canonical = std::fs::canonicalize(&bundle_dir).expect("canonicalize multi-hop");

        let d2_json = assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--depth", "2", "--format", "json"],
        );
        assert_eq!(d2_json.stderr, "okfq links: 10 results\n");
        let val = parse_json_report(&d2_json, &canonical);
        assert_eq!(
            val["results"],
            serde_json::json!([
                {
                    "path": "n/diamond.md",
                    "hops": 2,
                    "direction": "out",
                    "kind": "link"
                },
                {
                    "path": "n/il1.md",
                    "hops": 1,
                    "direction": "in",
                    "kind": "link"
                },
                {
                    "path": "n/il2.md",
                    "hops": 2,
                    "direction": "in",
                    "kind": "link"
                },
                {
                    "path": "n/ip1.md",
                    "hops": 1,
                    "direction": "in",
                    "kind": "path-field",
                    "field": "executor.resource"
                },
                {
                    "path": "n/ip2.md",
                    "hops": 2,
                    "direction": "in",
                    "kind": "path-field",
                    "field": "attester.resource"
                },
                {
                    "path": "n/l1.md",
                    "hops": 1,
                    "direction": "out",
                    "kind": "link"
                },
                {
                    "path": "n/l2.md",
                    "hops": 2,
                    "direction": "out",
                    "kind": "link"
                },
                {
                    "path": "n/mixed-in.md",
                    "hops": 2,
                    "direction": "in",
                    "kind": "link"
                },
                {
                    "path": "n/p1.md",
                    "hops": 1,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "resource"
                },
                {
                    "path": "n/p2.md",
                    "hops": 2,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "sources[].resource"
                }
            ])
        );

        // With `--edge path-field --depth 3`, `n/diamond.md` is reached via `sources[].resource`,
        // and 3-hop `n/ip3.md` (`computation`) and `n/p3.md` (`superseded_by`) report `"hops": 3`.
        let pf_d3_json = assert_explicit_matches_omitted(
            &bundle_dir,
            "use-cases/check-deadlinks.md",
            &["--depth", "3", "--edge", "path-field", "--format", "json"],
        );
        assert_eq!(pf_d3_json.stderr, "okfq links: 7 results\n");
        let pf_val = parse_json_report(&pf_d3_json, &canonical);
        assert_eq!(
            pf_val["results"],
            serde_json::json!([
                {
                    "path": "n/diamond.md",
                    "hops": 2,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "sources[].resource"
                },
                {
                    "path": "n/ip1.md",
                    "hops": 1,
                    "direction": "in",
                    "kind": "path-field",
                    "field": "executor.resource"
                },
                {
                    "path": "n/ip2.md",
                    "hops": 2,
                    "direction": "in",
                    "kind": "path-field",
                    "field": "attester.resource"
                },
                {
                    "path": "n/ip3.md",
                    "hops": 3,
                    "direction": "in",
                    "kind": "path-field",
                    "field": "computation"
                },
                {
                    "path": "n/p1.md",
                    "hops": 1,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "resource"
                },
                {
                    "path": "n/p2.md",
                    "hops": 2,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "sources[].resource"
                },
                {
                    "path": "n/p3.md",
                    "hops": 3,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "superseded_by"
                }
            ])
        );
    }

    // 4. Bidirectional and multi-edge tie-breaking (`"out"` before `"in"`, `"link"` before
    //    `"path-field"`, `"field"` ascending by Unicode code point, bare-mapping `sources`).
    {
        let temp = TempDir::new("links-json-ties");
        let bundle_dir = temp.child("docs");
        write_file(
            &bundle_dir.join("a.md"),
            concept_with_fm(
                "superseded_by: /b.md\nresource: /c.md\nsources:\n  resource: /c.md",
                "# A",
            ),
        );
        write_file(
            &bundle_dir.join("b.md"),
            concept_doc("Incoming link [a](a.md) loses to outgoing path-field under both."),
        );
        write_file(&bundle_dir.join("c.md"), concept_doc("# C"));
        let canonical = std::fs::canonicalize(&bundle_dir).expect("canonicalize ties");

        let both_out = assert_explicit_matches_omitted(&bundle_dir, "a.md", &["--format", "json"]);
        let both_val = parse_json_report(&both_out, &canonical);
        assert_eq!(
            both_val["results"],
            serde_json::json!([
                {
                    "path": "b.md",
                    "hops": 1,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "superseded_by"
                },
                {
                    "path": "c.md",
                    "hops": 1,
                    "direction": "out",
                    "kind": "path-field",
                    "field": "resource"
                }
            ])
        );

        let in_only = assert_explicit_matches_omitted(
            &bundle_dir,
            "a.md",
            &["--direction", "in", "--format", "json"],
        );
        let in_val = parse_json_report(&in_only, &canonical);
        assert_eq!(
            in_val["results"],
            serde_json::json!([
                {
                    "path": "b.md",
                    "hops": 1,
                    "direction": "in",
                    "kind": "link"
                }
            ])
        );
    }
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("links-ancestor-note");
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    // The concept has no outgoing links, so nothing is written to standard output.
    let output = run_links_bundle(&fixture.guides, "validate-bundle", &[]);
    assert_eq!(output.code, Some(0));
    assert!(
        output.stdout.is_empty(),
        "stdout={:?} stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(output.stderr, format!("{note}okfq links: 0 results\n"));

    let quiet = run_links_bundle(&fixture.guides, "validate-bundle", &["--quiet"]);
    assert_eq!(quiet.code, Some(0));
    assert!(quiet.stdout.is_empty());
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    let root = run_links_bundle(&fixture.bundle_root, "handbook/guides/validate-bundle", &[]);
    assert_eq!(root.code, Some(0));
    assert_eq!(root.stderr, "okfq links: 0 results\n");
}

// -----------------------------------------------------------------------------
// Rows recorded under `## Uncovered` of `docs/quality-assurance/links.md`, and the rows 38 and 64
// check that does not depend on the privilege of the runner
// -----------------------------------------------------------------------------

/// `adjacent concepts`: `use-cases/check-deadlinks.md` has two outgoing and two incoming neighbors
/// (the fixture of `adjacent_concepts_cover_default_direction_edge_forms_and_flag_ordering`).
fn write_adjacent_concepts_bundle(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_with_fm(
            "resource: /targets/out-path.md",
            "See [out link](../targets/out-link.md#sec).",
        ),
    );
    write_file(
        &bundle_dir.join("targets/out-link.md"),
        concept_doc("# Out Link"),
    );
    write_file(
        &bundle_dir.join("targets/out-path.md"),
        concept_doc("# Out Path"),
    );
    write_file(
        &bundle_dir.join("callers/in-link.md"),
        concept_doc("Calls [check](../use-cases/check-deadlinks.md)."),
    );
    write_file(
        &bundle_dir.join("callers/in-path.md"),
        concept_with_fm("superseded_by: /use-cases/check-deadlinks.md", "# In Path"),
    );
}

const ADJACENT_PATHS: &[&str] = &[
    "callers/in-link.md",
    "callers/in-path.md",
    "targets/out-link.md",
    "targets/out-path.md",
];

/// Row 7 under `--format json`: an invalid `--depth`, `--direction` or `--edge` value with
/// `--bundle <path>` writes the `JSON error object`. Nearest existing runs: the `usage` and
/// `unknown_concept` blocks of `format_json_fixture_round_trips_counts_and_emits_structured_errors`.
#[test]
fn invalid_traversal_options_with_format_json_emit_json_error_object() {
    let temp = TempDir::new("links-invalid-options-json");
    let bundle_dir = temp.child("docs");
    write_file(
        &bundle_dir.join("use-cases/check-deadlinks.md"),
        concept_doc("# Check"),
    );
    let before = fingerprint_tree(&bundle_dir);

    let cases: &[(&[&str], &str)] = &[
        (&["--depth", "0"], "--depth"),
        (&["--depth=abc"], "--depth"),
        (&["--depth", "-1"], "--depth"),
        (&["--direction", "sideways"], "--direction"),
        (&["--direction=OUT"], "--direction"),
        (&["--edge", "wikilink"], "--edge"),
        (&["--edge=ALL"], "--edge"),
    ];
    for (option_args, needle) in cases {
        for format_args in [&["--format", "json"][..], &["--format=json"][..]] {
            let mut args: Vec<&str> = option_args.to_vec();
            args.extend_from_slice(format_args);
            let output = run_links_bundle(&bundle_dir, "use-cases/check-deadlinks", &args);

            assert_eq!(
                output.code,
                Some(2),
                "args={args:?}, stderr={:?}",
                output.stderr
            );
            assert!(output.stdout.is_empty(), "stdout={:?}", output.stdout);
            assert!(output.stderr.ends_with('\n') && output.stderr.lines().count() == 1);
            let value: serde_json::Value =
                serde_json::from_str(&output.stderr).expect("stderr must be a JSON error object");
            assert_eq!(value["schema"], 1);
            assert_eq!(value["command"], "links");
            assert_eq!(value["status"], "error");
            assert_eq!(value["error"]["kind"], "invalid_query");
            assert!(
                value["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(needle)),
                "message={:?}",
                value["error"]["message"]
            );
            assert!(value["error"].get("path").is_none());
        }
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Row 27: a host path for the starting concept at the `adjacent concepts` level, with
/// `--bundle <path>`. Nearest existing run: the first block of
/// `host_path_resolution_inside_and_outside_bundle_and_concept_hint_text`.
#[test]
fn host_path_for_adjacent_concepts_resolves_like_the_concept_file_path() {
    let temp = TempDir::new("links-host-path-adjacent");
    let bundle_dir = temp.child("docs");
    write_adjacent_concepts_bundle(&bundle_dir);
    let before = fingerprint_tree(&bundle_dir);

    let absolute = bundle_dir.join("use-cases/check-deadlinks.md");
    let absolute_str = absolute.to_str().expect("test path must be UTF-8");
    for operand in [
        "docs/use-cases/check-deadlinks.md",
        "./docs/use-cases/check-deadlinks.md",
        "docs/use-cases/check-deadlinks",
        absolute_str,
    ] {
        let output = run_okfq(["links", "--bundle", "docs", operand], Some(temp.path()));
        assert_sorted_concept_paths(&output, ADJACENT_PATHS);
    }
    assert_eq!(fingerprint_tree(&bundle_dir), before);
}

/// Rows 55 and 56: `--quiet` on a completed `text` run at `adjacent concepts` and at
/// `isolated concept`, with a `concept file path` and `--bundle <path>`. Nearest existing runs:
/// `links --quiet --bundle docs use-cases/validate-bundle` and `zero_quiet` in
/// `quiet_suppresses_stderr_summary_while_preserving_results_and_errors`.
#[test]
fn quiet_on_completed_text_runs_at_adjacent_and_isolated_concepts() {
    let temp = TempDir::new("links-quiet-text");
    let adjacent_dir = temp.child("adjacent");
    write_adjacent_concepts_bundle(&adjacent_dir);
    let isolated_dir = temp.child("isolated");
    write_file(
        &isolated_dir.join("use-cases/check-deadlinks.md"),
        concept_doc("# Isolated concept with no concept-to-concept edges"),
    );
    write_file(
        &isolated_dir.join("other/unconnected.md"),
        concept_doc("# Another unconnected concept"),
    );

    for quiet_args in [&["--quiet"][..], &["--depth", "1", "--quiet"][..]] {
        // Row 55.
        let adjacent = assert_explicit_matches_omitted(
            &adjacent_dir,
            "use-cases/check-deadlinks.md",
            quiet_args,
        );
        assert_eq!(adjacent.code, Some(0));
        assert_eq!(adjacent.stdout, format!("{}\n", ADJACENT_PATHS.join("\n")));
        assert!(adjacent.stderr.is_empty(), "stderr={:?}", adjacent.stderr);

        // Row 56.
        let isolated = assert_explicit_matches_omitted(
            &isolated_dir,
            "use-cases/check-deadlinks.md",
            quiet_args,
        );
        assert_eq!(isolated.code, Some(0));
        assert!(isolated.stdout.is_empty(), "stdout={:?}", isolated.stdout);
        assert!(isolated.stderr.is_empty(), "stderr={:?}", isolated.stderr);
    }

    // `--quiet` before `--bundle` gives the same outcome as after `<concept>`.
    let leading = run_okfq(
        [
            OsStr::new("links"),
            OsStr::new("--quiet"),
            OsStr::new("--bundle"),
            adjacent_dir.as_os_str(),
            OsStr::new("use-cases/check-deadlinks.md"),
        ],
        None,
    );
    assert_eq!(leading.code, Some(0));
    assert_eq!(leading.stdout, format!("{}\n", ADJACENT_PATHS.join("\n")));
    assert!(leading.stderr.is_empty());
}

/// Rows 38 and 64: an unreadable in-bundle `.md` file, run as an unprivileged user. Where the test
/// runs as an unprivileged user permission bits are enforced and `okfq` runs as that user; where
/// they are not enforced (a privileged runner), `okfq` is run as the unprivileged user `nobody`
/// (uid and gid `65534`) from a copy of the binary placed inside the world-readable fixture, so
/// the check is never vacuous. Nearest existing run: the second block of
/// `unreadable_bundle_root_file_and_inaccessible_cwd_exit_2`.
#[cfg(unix)]
#[test]
fn unreadable_md_file_exits_2_naming_bundle_path_and_file_as_an_unprivileged_user() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;

    const UNPRIVILEGED_ID: u32 = 65534;

    let drop_privileges = !permission_bits_are_enforced();

    let temp = TempDir::new("links-unreadable-md-unprivileged");
    let set_mode = |path: &Path, mode: u32| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .expect("permissions must be settable");
    };
    set_mode(temp.path(), 0o755);

    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("behaviors/deadlinks.md"),
        concept_doc("# Deadlinks"),
    );
    let locked_md = bundle_dir.join("concepts/locked.md");
    write_file(&locked_md, concept_doc("# Locked"));
    for dir in [
        bundle_dir.clone(),
        bundle_dir.join("behaviors"),
        bundle_dir.join("concepts"),
    ] {
        set_mode(&dir, 0o755);
    }
    set_mode(&bundle_dir.join("behaviors/deadlinks.md"), 0o644);

    let binary = temp.child("okfq");
    std::fs::copy(OKFQ_BIN, &binary).expect("okfq binary must be copyable");
    set_mode(&binary, 0o755);

    let run = |args: &[&str], cwd: Option<&Path>| {
        let mut command = Command::new(&binary);
        command.args(args);
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        if drop_privileges {
            command.uid(UNPRIVILEGED_ID).gid(UNPRIVILEGED_ID);
        }
        let output = command.output().expect("okfq binary must execute");
        CliOutput {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
            stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
        }
    };

    let _guard = UnreadableGuard::new(locked_md.clone(), 0o644);
    let bundle_str = bundle_dir.display().to_string();
    let canonical_bundle_str = bundle_dir
        .canonicalize()
        .expect("bundle dir canonicalizable")
        .display()
        .to_string();

    // Row 38: `--bundle <path>`.
    assert_operational_error(
        &run(
            &["links", "--bundle", &bundle_str, "behaviors/deadlinks.md"],
            None,
        ),
        &[&bundle_str, "concepts/locked.md"],
    );
    // Row 64: `--bundle` omitted.
    assert_operational_error(
        &run(&["links", "behaviors/deadlinks.md"], Some(&bundle_dir)),
        &[&canonical_bundle_str, "concepts/locked.md"],
    );
}

/// The scenario `Traverse a cyclic graph up to depth 2`: a three-concept cycle
/// (`a.md` -> `b.md` -> `c.md` -> `a.md`), a `concept file path` and `--depth 2` in `text` mode.
/// Nearest existing run: the first block of
/// `cyclic_graph_and_self_link_only_terminate_and_exclude_starting_concept`, which passes
/// `--depth 2` with a `concept ID` (and with `--direction out` for a `concept file path`).
#[test]
fn three_concept_cycle_with_concept_file_path_and_depth_2_terminates_and_excludes_start() {
    let temp = TempDir::new("links-three-cycle-depth-2");
    let bundle_dir = temp.child("docs");
    write_file(&bundle_dir.join("a.md"), concept_doc("See [b](b.md)."));
    write_file(&bundle_dir.join("b.md"), concept_doc("See [c](c.md)."));
    write_file(&bundle_dir.join("c.md"), concept_doc("See [a](a.md)."));

    for concept in ["a.md", "./a.md"] {
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, concept, &["--depth", "2"]),
            &["b.md", "c.md"],
        );
        assert_sorted_concept_paths(
            &assert_explicit_matches_omitted(&bundle_dir, concept, &["--depth=2"]),
            &["b.md", "c.md"],
        );
    }
}
