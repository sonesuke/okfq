//! Filesystem-boundary integration tests for `okfq::bundle` writer APIs (`BundleMarkdownPath`,
//! `BundleWriteError`, `WriteOutcome`, `WritePathRejection`, `write_markdown_file`, and
//! `write_formatted_bundle`).

mod common;

use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;

use okfq::bundle::{
    BundleMarkdownPath, BundleWriteError, WriteOutcome, WritePathRejection, write_formatted_bundle,
    write_markdown_file,
};
use okfq::{
    BundleRoot, FormattedBundle, FormattedFile, OperationalError, format_bundle, load_bundle,
};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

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

#[test]
fn overwrites_changed_markdown_file_and_skips_unchanged_file_without_touching_metadata() {
    let temp = TempDir::new("writer-changed-and-unchanged");
    let bundle_dir = temp.child("bundle");
    let doc_path = bundle_dir.join("concepts/metric.md");
    let clean_path = bundle_dir.join("concepts/clean.md");
    let asset_path = bundle_dir.join("assets/diagram.svg");

    write_file(&doc_path, "---\ntype:   Metric\n---\n#  Metric\n");
    write_file(&clean_path, "---\ntype: Metric\n---\n\n# Clean\n");
    write_file(&asset_path, "<svg>untouched</svg>\n");

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let before = fingerprint_tree(&bundle_dir);

    let metric_rel = BundleMarkdownPath::parse("concepts/metric.md").expect("valid path");
    let clean_rel = BundleMarkdownPath::parse("concepts/clean.md").expect("valid path");

    // Calling writer with identical content returns Unchanged and never touches file metadata.
    let unchanged = write_markdown_file(&root, &clean_rel, "---\ntype: Metric\n---\n\n# Clean\n")
        .expect("unchanged write must succeed");
    assert_eq!(unchanged, WriteOutcome::Unchanged);
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "unchanged file must not be reopened or modified"
    );

    // Calling writer with changed content overwrites only the target file.
    let updated_text = "---\ntype: Metric\n---\n\n# Metric\n";
    let written =
        write_markdown_file(&root, &metric_rel, updated_text).expect("changed write must succeed");
    assert_eq!(written, WriteOutcome::Written);
    assert_eq!(
        fs::read_to_string(&doc_path).expect("updated file readable"),
        updated_text
    );

    let after = fingerprint_tree(&bundle_dir);
    assert_eq!(
        after.get(&PathBuf::from("concepts/clean.md")),
        before.get(&PathBuf::from("concepts/clean.md"))
    );
    assert_eq!(
        after.get(&PathBuf::from("assets/diagram.svg")),
        before.get(&PathBuf::from("assets/diagram.svg"))
    );

    // Second write with the same content is a no-op returning Unchanged.
    let second = write_markdown_file(&root, &metric_rel, updated_text)
        .expect("idempotent write must succeed");
    assert_eq!(second, WriteOutcome::Unchanged);
    assert_eq!(fingerprint_tree(&bundle_dir), after);
}

#[test]
fn writes_cleanly_inside_dot_prefixed_parent_directory_and_symlinked_bundle_root() {
    let temp = TempDir::new("writer-dot-parent-and-root-link");
    let bundle_dir = temp.child(".workspace/docs");
    let doc_path = bundle_dir.join("concepts/note.md");
    write_file(&doc_path, "#   Note\n");

    let dot_parent_root =
        BundleRoot::new(&bundle_dir).expect("bundle inside dot-parent must validate");
    let rel = BundleMarkdownPath::parse("concepts/note.md").expect("valid path");
    assert_eq!(
        write_markdown_file(&dot_parent_root, &rel, "# Note\n")
            .expect("write inside dot-parent bundle must succeed"),
        WriteOutcome::Written
    );
    assert_eq!(
        fs::read_to_string(&doc_path).expect("note readable"),
        "# Note\n"
    );

    #[cfg(unix)]
    {
        let root_link = temp.child("docs-link");
        symlink(&bundle_dir, &root_link);
        let link_root = BundleRoot::new(&root_link).expect("symlink bundle root must validate");
        assert_eq!(
            write_markdown_file(&link_root, &rel, "# Updated via Link\n")
                .expect("write via symlink bundle root must succeed"),
            WriteOutcome::Written
        );
        assert_eq!(
            fs::read_to_string(&doc_path).expect("note readable"),
            "# Updated via Link\n"
        );

        let missing_rel = BundleMarkdownPath::parse("missing.md").expect("valid path");
        let err = write_markdown_file(&link_root, &missing_rel, "# X\n")
            .expect_err("missing target must fail");
        assert_eq!(err.path(), root_link.join("missing.md").as_path());
    }
}

#[test]
fn refuses_missing_file_and_non_regular_entries_without_creating_files() {
    let temp = TempDir::new("writer-missing-and-non-file");
    let bundle_dir = temp.child("bundle");
    create_dir(&bundle_dir.join("dir-named.md"));
    write_file(&bundle_dir.join("index.md"), "# Index\n");

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let before = fingerprint_tree(&bundle_dir);

    // Missing top-level file: never created.
    let missing_rel = BundleMarkdownPath::parse("new-file.md").expect("valid path");
    let missing_err = write_markdown_file(&root, &missing_rel, "# New\n")
        .expect_err("missing target must be rejected");
    assert_eq!(missing_err.path(), bundle_dir.join("new-file.md").as_path());
    match &missing_err {
        OperationalError::WriteTargetRejected {
            reason,
            source: Some(source),
            ..
        } => {
            assert_eq!(*reason, WritePathRejection::TargetNotFound);
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("expected WriteTargetRejected(TargetNotFound), got {other:?}"),
    }
    assert!(missing_err.source().is_some());

    // Missing nested file under missing directory: never created.
    let nested_missing = BundleMarkdownPath::parse("no-dir/new.md").expect("valid path");
    let nested_err = write_markdown_file(&root, &nested_missing, "# New\n")
        .expect_err("missing parent must be rejected");
    assert!(matches!(
        nested_err,
        OperationalError::WriteTargetRejected {
            reason: WritePathRejection::TargetNotFound,
            ..
        }
    ));

    // Traversal through a regular file used as parent segment: rejected.
    let through_file = BundleMarkdownPath::parse("index.md/child.md").expect("valid path");
    let through_err = write_markdown_file(&root, &through_file, "# Child\n")
        .expect_err("non-directory parent must be rejected");
    assert!(matches!(
        through_err,
        OperationalError::WriteTargetRejected {
            reason: WritePathRejection::TargetNotFound,
            ..
        }
    ));

    // Directory whose name ends with `.md`: rejected as NotRegularFile.
    let dir_rel = BundleMarkdownPath::parse("dir-named.md").expect("valid path");
    let dir_err = write_markdown_file(&root, &dir_rel, "# Not a file\n")
        .expect_err("directory must be rejected");
    assert_eq!(dir_err.path(), bundle_dir.join("dir-named.md").as_path());
    assert!(matches!(
        dir_err,
        OperationalError::WriteTargetRejected {
            reason: WritePathRejection::NotRegularFile,
            source: None,
            ..
        }
    ));

    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "rejected writes must not create or modify any entry"
    );
}

#[test]
fn write_formatted_bundle_is_all_or_nothing_and_prevalidates_out_of_boundary_paths() {
    let temp = TempDir::new("writer-formatted-bundle");
    let bundle_dir = temp.child("bundle");
    let outside_file = temp.child("outside.md");

    write_file(&outside_file, "#   Outside\n");
    write_file(&bundle_dir.join("clean.md"), "# Clean\n");
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty  \r\n");
    write_file(
        &bundle_dir.join("invalid.md"),
        "---\ntype: [unclosed\n---\n",
    );
    write_file(&bundle_dir.join("assets/schema.json"), "{\"a\":1}\n");
    write_file(&bundle_dir.join(".hidden/secret.md"), "#   Hidden\n");

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let before = fingerprint_tree(&bundle_dir);
    let outside_before = fingerprint_tree(temp.path());

    // 1. All-or-nothing: when any file has a FormatError, write_formatted_bundle writes zero files
    //    and leaves the entire bundle untouched byte-for-byte (including mtimes).
    let snapshot = load_bundle(&root).expect("bundle must load");
    let formatted = format_bundle(&snapshot);
    assert!(formatted.has_changes());
    assert!(formatted.has_errors());

    let written_with_errors = write_formatted_bundle(&root, &formatted)
        .expect("write_formatted_bundle must short-circuit without failing on format errors");
    assert!(written_with_errors.is_empty());
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before,
        "all-or-nothing writer must leave every file untouched when any format error exists"
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("dirty.md")).expect("dirty readable"),
        "#   Dirty  \r\n"
    );

    // 2. Once all files are valid, write_formatted_bundle writes only changed valid files.
    fs::remove_file(bundle_dir.join("invalid.md")).expect("invalid file removable");
    let before_valid = fingerprint_tree(&bundle_dir);
    let valid_snapshot = load_bundle(&root).expect("valid bundle must load");
    let valid_formatted = format_bundle(&valid_snapshot);
    assert!(valid_formatted.has_changes());
    assert!(!valid_formatted.has_errors());

    let written = write_formatted_bundle(&root, &valid_formatted)
        .expect("write_formatted_bundle must write valid changed files");
    assert_eq!(written, vec!["dirty.md".to_owned()]);
    assert_eq!(
        fs::read_to_string(bundle_dir.join("dirty.md")).expect("dirty readable"),
        "# Dirty\n"
    );
    let after = fingerprint_tree(&bundle_dir);
    for unchanged_rel in ["clean.md", "assets/schema.json", ".hidden/secret.md"] {
        assert_eq!(
            after.get(&PathBuf::from(unchanged_rel)),
            before_valid.get(&PathBuf::from(unchanged_rel)),
            "{unchanged_rel} must not be modified"
        );
    }
    assert_eq!(
        fingerprint_tree(temp.path()).get(&PathBuf::from("outside.md")),
        outside_before.get(&PathBuf::from("outside.md"))
    );

    // 3. Pre-write validation phase: a crafted FormattedBundle containing a valid changed file
    //    followed by a disallowed path rejects BEFORE writing the first file, with empty
    //    `already_written`.
    write_file(&bundle_dir.join("dirty.md"), "#   Dirty Again\n");
    let before_crafted = fingerprint_tree(&bundle_dir);
    for (bad_path, expected_reason) in [
        ("../outside.md", WritePathRejection::InvalidRelativePath),
        ("/etc/passwd.md", WritePathRejection::InvalidRelativePath),
        (".hidden/secret.md", WritePathRejection::DotPath),
        ("assets/schema.json", WritePathRejection::NotMarkdown),
        ("missing.md", WritePathRejection::TargetNotFound),
    ] {
        let crafted = FormattedBundle {
            files: vec![
                FormattedFile {
                    path: "dirty.md".to_owned(),
                    content: "# Dirty Again\n".to_owned(),
                    changed: true,
                    first_difference: None,
                },
                FormattedFile {
                    path: bad_path.to_owned(),
                    content: "# Overwritten\n".to_owned(),
                    changed: true,
                    first_difference: None,
                },
            ],
            errors: Vec::new(),
        };
        let err: BundleWriteError = write_formatted_bundle(&root, &crafted)
            .expect_err("disallowed path in FormattedBundle must be rejected");
        assert!(
            err.already_written().is_empty(),
            "pre-write rejection must not have written any earlier file for {bad_path:?}"
        );
        assert!(
            matches!(
                err.error(),
                OperationalError::WriteTargetRejected { reason, .. } if *reason == expected_reason
            ),
            "expected {expected_reason:?} for {bad_path:?}, got {err:?}"
        );
    }
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        before_crafted,
        "pre-write validation failure must leave dirty.md untouched"
    );
    assert_eq!(
        fs::read_to_string(&outside_file).expect("outside readable"),
        "#   Outside\n"
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join(".hidden/secret.md")).expect("hidden readable"),
        "#   Hidden\n"
    );
    assert_eq!(
        fs::read_to_string(bundle_dir.join("assets/schema.json")).expect("asset readable"),
        "{\"a\":1}\n"
    );
}

#[cfg(unix)]
#[test]
fn refuses_external_sibling_prefix_dangling_loop_dot_dir_and_asset_symlinks() {
    let temp = TempDir::new("writer-symlink-boundaries");
    let bundle_dir = temp.child("bundle");
    // Sibling sharing the `"bundle"` string prefix guards against string-prefix containment bugs.
    let prefix_sibling_dir = temp.child("bundle-outside");
    let outside_dir = temp.child("outside");

    create_dir(&bundle_dir.join("sub"));
    write_file(&bundle_dir.join(".hidden/secret.md"), "#   Hidden\n");
    write_file(&bundle_dir.join("assets/diagram.svg"), "<svg/>\n");
    write_file(&bundle_dir.join("assets/UPPER.MD"), "#   Asset\n");
    write_file(&outside_dir.join("ext.md"), "#   External\n");
    write_file(&prefix_sibling_dir.join("sib.md"), "#   Sibling\n");

    symlink(outside_dir.join("ext.md"), &bundle_dir.join("ext-file.md"));
    symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    symlink(
        prefix_sibling_dir.join("sib.md"),
        &bundle_dir.join("ext-sibling.md"),
    );
    symlink("ext-file.md", &bundle_dir.join("ext-hop.md"));
    symlink("no-such-file.md", &bundle_dir.join("dangling.md"));
    symlink("no-such-dir", &bundle_dir.join("dangling-dir"));
    symlink("loop-a.md", &bundle_dir.join("loop-b.md"));
    symlink("loop-b.md", &bundle_dir.join("loop-a.md"));
    symlink(".hidden/secret.md", &bundle_dir.join("dot-file-link.md"));
    symlink(".hidden", &bundle_dir.join("dot-dir-link"));
    symlink("assets/diagram.svg", &bundle_dir.join("asset-link.md"));
    symlink("assets/UPPER.MD", &bundle_dir.join("upper-asset-link.md"));
    symlink("sub", &bundle_dir.join("dir-link.md"));
    symlink(".", &bundle_dir.join("root-link.md"));

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let bundle_before = fingerprint_tree(&bundle_dir);
    let outside_before = fingerprint_tree(&outside_dir);
    let sibling_before = fingerprint_tree(&prefix_sibling_dir);

    let cases = [
        ("ext-file.md", WritePathRejection::OutsideBundleRoot, false),
        (
            "ext-dir/ext.md",
            WritePathRejection::OutsideBundleRoot,
            false,
        ),
        (
            "ext-sibling.md",
            WritePathRejection::OutsideBundleRoot,
            false,
        ),
        ("ext-hop.md", WritePathRejection::OutsideBundleRoot, false),
        ("dangling.md", WritePathRejection::UnresolvableTarget, true),
        (
            "dangling-dir/doc.md",
            WritePathRejection::UnresolvableTarget,
            true,
        ),
        ("loop-a.md", WritePathRejection::UnresolvableTarget, true),
        ("dot-file-link.md", WritePathRejection::DotPath, false),
        ("dot-dir-link/secret.md", WritePathRejection::DotPath, false),
        ("asset-link.md", WritePathRejection::NotMarkdown, false),
        (
            "upper-asset-link.md",
            WritePathRejection::NotMarkdown,
            false,
        ),
        ("dir-link.md", WritePathRejection::NotRegularFile, false),
        ("root-link.md", WritePathRejection::NotRegularFile, false),
    ];

    for (rel_str, expected_reason, expect_source) in cases {
        let rel = BundleMarkdownPath::parse(rel_str).expect("lexically valid relative .md path");
        let err = write_markdown_file(&root, &rel, "# Overwritten\n")
            .expect_err("boundary-violating symlink must be rejected");
        assert_eq!(err.path(), bundle_dir.join(rel_str).as_path());
        match &err {
            OperationalError::WriteTargetRejected { reason, source, .. } => {
                assert_eq!(*reason, expected_reason, "for {rel_str}");
                assert_eq!(source.is_some(), expect_source, "for {rel_str}");
            }
            other => panic!("expected WriteTargetRejected for {rel_str}, got {other:?}"),
        }
        assert_eq!(err.source().is_some(), expect_source);
    }

    // On case-insensitive filesystems (for example macOS APFS), requesting `assets/UPPER.md`
    // canonicalizes to `assets/UPPER.MD` and must be rejected as NotMarkdown rather than writing
    // to a non-`.md` asset.
    let upper_rel = BundleMarkdownPath::parse("assets/UPPER.md").expect("valid path");
    let upper_err = write_markdown_file(&root, &upper_rel, "# Overwritten\n")
        .expect_err("assets/UPPER.md must not overwrite assets/UPPER.MD");
    assert!(matches!(
        upper_err,
        OperationalError::WriteTargetRejected {
            reason: WritePathRejection::NotMarkdown | WritePathRejection::TargetNotFound,
            ..
        }
    ));

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    assert_eq!(fingerprint_tree(&outside_dir), outside_before);
    assert_eq!(fingerprint_tree(&prefix_sibling_dir), sibling_before);
}

#[cfg(unix)]
#[test]
fn allows_valid_in_bundle_symlinks_without_rewriting_canonical_target_twice() {
    let temp = TempDir::new("writer-in-bundle-symlink");
    let bundle_dir = temp.child("bundle");
    let real_doc = bundle_dir.join("real/doc.md");
    let alias_doc = bundle_dir.join("alias.md");

    write_file(&real_doc, "#   Doc  \n");
    symlink("real/doc.md", &alias_doc);

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("bundle must load");
    let formatted = format_bundle(&snapshot);
    assert!(formatted.errors.is_empty());

    let written = write_formatted_bundle(&root, &formatted)
        .expect("in-bundle symlink target must be writable");
    assert_eq!(
        written.len(),
        1,
        "canonical file aliased by an in-bundle symlink must be written only once"
    );
    assert_eq!(
        fs::read_to_string(&real_doc).expect("real doc readable"),
        "# Doc\n"
    );
    assert!(
        fs::symlink_metadata(&alias_doc)
            .expect("alias metadata")
            .file_type()
            .is_symlink(),
        "in-bundle symlink itself must be preserved as a symbolic link"
    );
}

#[cfg(unix)]
#[test]
fn reports_typed_operational_errors_on_unreadable_and_unwritable_files_while_allowing_unchanged_readonly()
 {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Unreadable `.md` file returns FileUnreadable retaining path and underlying io::Error.
    {
        let temp = TempDir::new("writer-unreadable-file");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("locked.md");
        write_file(&locked_md, "#   Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let rel = BundleMarkdownPath::parse("locked.md").expect("valid path");
        let err = write_markdown_file(&root, &rel, "# Locked\n")
            .expect_err("unreadable target must fail");
        assert_eq!(err.path(), locked_md.as_path());
        assert!(matches!(err, OperationalError::FileUnreadable { .. }));
        assert!(err.source().is_some());
    }

    // 2. Read-only (`0o444`) file whose bytes differ returns FileUnwritable retaining path and
    //    underlying cause without modifying file content.
    {
        let temp = TempDir::new("writer-readonly-changed");
        let bundle_dir = temp.child("bundle");
        let ro_md = bundle_dir.join("sub/readonly.md");
        write_file(&ro_md, "#   Readonly\n");
        let _guard = ReadOnlyGuard::new(ro_md.clone(), 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let rel = BundleMarkdownPath::parse("sub/readonly.md").expect("valid path");
        let err = write_markdown_file(&root, &rel, "# Readonly\n")
            .expect_err("read-only file needing change must return FileUnwritable");
        assert_eq!(err.path(), ro_md.as_path());
        assert!(err.to_string().contains(&ro_md.display().to_string()));
        assert!(matches!(err, OperationalError::FileUnwritable { .. }));
        assert!(err.source().is_some());
        assert_eq!(
            fs::read_to_string(&ro_md).expect("read-only file still readable"),
            "#   Readonly\n"
        );
    }

    // 3. Read-only (`0o444`) file whose bytes already match returns Unchanged without failing.
    {
        let temp = TempDir::new("writer-readonly-unchanged");
        let bundle_dir = temp.child("bundle");
        let ro_clean = bundle_dir.join("clean.md");
        write_file(&ro_clean, "# Clean\n");
        let _guard = ReadOnlyGuard::new(ro_clean.clone(), 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let rel = BundleMarkdownPath::parse("clean.md").expect("valid path");
        let outcome = write_markdown_file(&root, &rel, "# Clean\n")
            .expect("already-formatted read-only file must return Unchanged");
        assert_eq!(outcome, WriteOutcome::Unchanged);
    }
}

#[cfg(unix)]
#[test]
fn write_formatted_bundle_reports_already_written_files_on_write_failure_after_first_file() {
    if !permission_bits_are_enforced() {
        return;
    }

    let temp = TempDir::new("writer-partial-write-failure");
    let bundle_dir = temp.child("bundle");
    let first_md = bundle_dir.join("a_first.md");
    let second_md = bundle_dir.join("b_readonly.md");
    let third_md = bundle_dir.join("c_later.md");

    write_file(&first_md, "#   First\n");
    write_file(&second_md, "#   Second\n");
    write_file(&third_md, "#   Third\n");
    let _guard = ReadOnlyGuard::new(second_md.clone(), 0o600);

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let before = fingerprint_tree(&bundle_dir);
    let snapshot = load_bundle(&root).expect("bundle must load");
    let formatted = format_bundle(&snapshot);
    assert!(!formatted.has_errors());
    assert_eq!(formatted.changed_files().count(), 3);

    let err = write_formatted_bundle(&root, &formatted)
        .expect_err("write failure on second file must return BundleWriteError");
    assert_eq!(err.path(), second_md.as_path());
    assert_eq!(err.already_written(), &["a_first.md".to_owned()]);
    assert!(matches!(
        err.error(),
        OperationalError::FileUnwritable { .. }
    ));
    assert!(err.source().is_some());
    let rendered = err.to_string();
    assert!(rendered.contains(&second_md.display().to_string()));
    assert!(rendered.contains("(already written: a_first.md)"));

    // First file was overwritten; second and third files remain unmodified.
    assert_eq!(
        fs::read_to_string(&first_md).expect("first readable"),
        "# First\n"
    );
    assert_eq!(
        fs::read_to_string(&second_md).expect("second readable"),
        "#   Second\n"
    );
    assert_eq!(
        fs::read_to_string(&third_md).expect("third readable"),
        "#   Third\n"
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
