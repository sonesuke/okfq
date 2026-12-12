//! Filesystem-boundary integration tests for `okfq::bundle` (`BundleRoot`, `OperationalError`,
//! and `load_bundle`) paired with `okfq::check_deadlinks`.

mod common;

use std::error::Error;
use std::io;

use okfq::{
    BundleRoot, DeadLinkFinding, NotDirectoryKind, OperationalError, ReferenceKind,
    check_deadlinks, load_bundle,
};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

#[test]
fn missing_path_returns_bundle_root_not_found_naming_input_path() {
    let temp = TempDir::new("missing-root");
    let missing = temp.child("does-not-exist");

    let error = BundleRoot::new(&missing).expect_err("missing path must fail");
    assert_eq!(error.path(), missing.as_path());
    assert!(
        error.to_string().contains(&missing.display().to_string()),
        "error message should name --bundle path: {error}"
    );
    match &error {
        OperationalError::BundleRootNotFound { path, source } => {
            assert_eq!(path, &missing);
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("expected BundleRootNotFound, got {other:?}"),
    }
    assert!(error.source().is_some());
}

#[test]
fn non_directory_file_returns_bundle_root_not_directory_naming_input_path() {
    let temp = TempDir::new("file-root");
    let file = temp.child("README.md");
    write_file(&file, "# Not a directory\n");

    let error = BundleRoot::new(&file).expect_err("regular file must fail");
    assert_eq!(error.path(), file.as_path());
    assert!(
        error.to_string().contains(&file.display().to_string()),
        "error message should name --bundle path: {error}"
    );
    match &error {
        OperationalError::BundleRootNotDirectory { path, found } => {
            assert_eq!(path, &file);
            assert_eq!(*found, NotDirectoryKind::File);
        }
        other => panic!("expected BundleRootNotDirectory, got {other:?}"),
    }
    assert!(error.source().is_none());
}

#[test]
fn bundle_root_inside_dot_prefixed_parent_directory_loads_normally() {
    let temp = TempDir::new("dot-parent");
    let bundle_dir = temp.child(".workspace/docs");
    write_file(&bundle_dir.join("index.md"), "See [note](note.md).\n");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Note\n---\n\n# Note\n",
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle inside dot-parent must validate");
    assert_eq!(root.input_path(), bundle_dir.as_path());
    assert!(root.canonical_path().is_absolute());

    let snapshot = load_bundle(&root).expect("bundle must load");
    assert!(snapshot.contains_file("index.md"));
    assert!(snapshot.contains_file("note.md"));
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[test]
fn empty_bundle_and_empty_subdirectories_load_deterministically() {
    let temp = TempDir::new("empty-bundle");
    let bundle_dir = temp.child("bundle");
    create_dir(&bundle_dir);

    let root = BundleRoot::new(&bundle_dir).expect("empty bundle root must validate");
    let empty_snapshot = load_bundle(&root).expect("empty bundle must load");
    assert!(empty_snapshot.directories().is_empty());
    assert!(empty_snapshot.files().is_empty());
    assert!(empty_snapshot.markdown_files().is_empty());
    assert!(check_deadlinks(&empty_snapshot).is_empty());

    create_dir(&bundle_dir.join("EmptyParent/EmptyChild"));
    write_file(
        &bundle_dir.join("index.md"),
        "See [empty](EmptyParent/EmptyChild/).\n",
    );
    // Input path with dot-segments is preserved for diagnostics while canonical_path is normalized.
    let dot_segment_root = bundle_dir.join("./EmptyParent/..");
    let normalized_root =
        BundleRoot::new(&dot_segment_root).expect("path with dot segments must validate");
    assert_eq!(normalized_root.input_path(), dot_segment_root.as_path());
    assert_eq!(normalized_root.canonical_path(), root.canonical_path());

    let snapshot = load_bundle(&normalized_root).expect("bundle with empty subdirs must load");
    assert!(snapshot.contains_directory("EmptyParent"));
    assert!(snapshot.contains_directory("EmptyParent/EmptyChild"));
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[test]
fn excludes_dot_paths_with_broken_references_and_invalid_utf8() {
    let temp = TempDir::new("dot-exclusion");
    let bundle_dir = temp.child("bundle");

    write_file(&bundle_dir.join("index.md"), "See [guide](guide.md).\n");
    write_file(
        &bundle_dir.join("guide.md"),
        "---\ntype: Guide\n---\n\n# Guide\n",
    );
    // Excluded dot-path with broken Markdown link and broken OKF path field.
    write_file(
        &bundle_dir.join(".hidden/broken.md"),
        "---\ntype: Concept\nresource: /does-not-exist.md\n---\n\n[bad](missing.md)\n",
    );
    // Excluded dot-path with invalid UTF-8 bytes: must never be read.
    write_file(
        &bundle_dir.join(".hidden/invalid.md"),
        [0xff_u8, 0xfe, 0x00],
    );
    write_file(&bundle_dir.join(".secret.md"), "[broken](nope.md)\n");
    write_file(
        &bundle_dir.join("sub/.nested/broken.md"),
        "[broken](missing-nested.md)\n",
    );
    write_file(&bundle_dir.join("sub/.env"), "SECRET=1\n");

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("dot-paths must be skipped without reading");

    assert!(snapshot.contains_directory("sub"));
    assert!(!snapshot.directories().iter().any(|d| d.contains('.')));
    assert!(
        !snapshot
            .files()
            .iter()
            .any(|f| f.starts_with('.') || f.contains("/."))
    );
    assert_eq!(
        snapshot
            .markdown_files()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["guide.md".to_owned(), "index.md".to_owned()]
    );
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[test]
fn non_utf8_markdown_file_fails_while_binary_assets_succeed() {
    let temp = TempDir::new("utf8-check");
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("assets/image.png"),
        [0x89_u8, 0x50, 0x4e, 0x47, 0xff],
    );
    // Uppercase `.MD` is an asset per OKF v0.3 Section 3.2 (case-sensitive `.md`), not read as UTF-8.
    write_file(&bundle_dir.join("assets/UPPER.MD"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("index.md"),
        "See [img](assets/image.png).\n",
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("binary assets must not be decoded as UTF-8");
    assert!(snapshot.contains_file("assets/image.png"));
    assert!(snapshot.contains_file("assets/UPPER.MD"));
    assert!(!snapshot.markdown_files().contains_key("assets/UPPER.MD"));
    assert!(check_deadlinks(&snapshot).is_empty());

    // Now add an invalid-UTF-8 `.md` file and confirm explicit OperationalError::FileNotUtf8.
    let bad_md = bundle_dir.join("broken-encoding.md");
    write_file(&bad_md, [0xff_u8, 0xfe, 0xfd]);

    let error = load_bundle(&root).expect_err("non-UTF-8 .md file must return OperationalError");
    assert_eq!(error.path(), bad_md.as_path());
    assert!(
        error.to_string().contains(&bad_md.display().to_string()),
        "error message should name failing file path: {error}"
    );
    match &error {
        OperationalError::FileNotUtf8 { path, .. } => assert_eq!(path, &bad_md),
        other => panic!("expected FileNotUtf8, got {other:?}"),
    }
    assert!(error.source().is_some());
}

#[test]
fn preserves_exact_entry_casing_and_detects_case_mismatched_targets() {
    let temp = TempDir::new("case-preserving");
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("Actors/Developer.md"),
        "---\ntype: Actor\n---\n\n# Developer\n",
    );
    write_file(&bundle_dir.join("Assets/Diagram.PNG"), b"PNGDATA");
    write_file(
        &bundle_dir.join("UseCases/Check.md"),
        "\
---
type: Use Case
resource: /assets/diagram.png
sources:
  - resource: /Assets/Diagram.PNG
---

See [valid](../Actors/Developer.md), [wrong-file](../Actors/developer.md),
and [wrong-dir](../actors/Developer.md).
",
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("bundle must load");

    assert!(snapshot.contains_directory("Actors"));
    assert!(!snapshot.contains_directory("actors"));
    assert!(snapshot.contains_directory("Assets"));
    assert!(!snapshot.contains_directory("assets"));
    assert!(snapshot.contains_file("Actors/Developer.md"));
    assert!(!snapshot.contains_file("Actors/developer.md"));
    assert!(snapshot.contains_file("Assets/Diagram.PNG"));
    assert!(!snapshot.contains_file("Assets/diagram.png"));

    assert_eq!(
        check_deadlinks(&snapshot),
        vec![
            DeadLinkFinding {
                source_path: "UseCases/Check.md".into(),
                kind: ReferenceKind::Resource,
                target: "/assets/diagram.png".into(),
            },
            DeadLinkFinding {
                source_path: "UseCases/Check.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "../Actors/developer.md".into(),
            },
            DeadLinkFinding {
                source_path: "UseCases/Check.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "../actors/Developer.md".into(),
            },
        ]
    );
}

#[test]
fn read_only_execution_leaves_bundle_unchanged_and_is_repeatable() {
    let temp = TempDir::new("read-only");
    let bundle_dir = temp.child("bundle");
    let outside_dir = temp.child("outside");

    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n\n# Bundle\n\nSee [actor](actors/dev.md) and [log](log.md).\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Log\n\n## 2026-12-12\n\nAdded [dev](actors/dev.md).\n",
    );
    write_file(
        &bundle_dir.join("actors/dev.md"),
        "---\ntype: Actor\nresource: /assets/schema.bin\n---\n\n# Dev\n",
    );
    write_file(&bundle_dir.join("assets/schema.bin"), [0x00_u8, 0x01, 0xff]);
    write_file(&bundle_dir.join(".hidden/broken.md"), "[bad](missing.md)\n");
    write_file(&outside_dir.join("external.md"), "[bad](missing.md)\n");

    #[cfg(unix)]
    {
        symlink("../outside/external.md", &bundle_dir.join("ext-link.md"));
        symlink("actors/dev.md", &bundle_dir.join("dev-alias.md"));
    }

    let before = fingerprint_tree(&bundle_dir);

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let first_snapshot = load_bundle(&root).expect("first load must succeed");
    let first_findings = check_deadlinks(&first_snapshot);

    let second_snapshot = load_bundle(&root).expect("second load must succeed");
    let second_findings = check_deadlinks(&second_snapshot);

    let after = fingerprint_tree(&bundle_dir);

    assert_eq!(first_snapshot, second_snapshot);
    assert_eq!(first_findings, second_findings);
    assert!(first_findings.is_empty());
    assert_eq!(
        after, before,
        "loading a bundle must not mutate any entry or metadata"
    );

    let temp_root = temp.path().to_path_buf();
    drop(temp);
    assert!(
        !temp_root.exists(),
        "RAII TempDir must clean up temporary directory on drop"
    );
}

#[cfg(unix)]
#[test]
fn bundle_root_handles_symlinks_to_directory_file_and_missing_target() {
    let temp = TempDir::new("root-symlinks");
    let real_dir = temp.child("real-bundle");
    let real_file = temp.child("real-file.md");
    write_file(&real_dir.join("index.md"), "# Root\n");
    write_file(&real_file, "# File\n");

    let dir_link = temp.child("bundle-link");
    let file_link = temp.child("file-link");
    let dangling_link = temp.child("dangling-link");
    symlink(&real_dir, &dir_link);
    symlink(&real_file, &file_link);
    symlink(temp.child("missing-target"), &dangling_link);

    let root = BundleRoot::new(&dir_link).expect("symlink to directory must validate");
    assert_eq!(root.input_path(), dir_link.as_path());
    assert_eq!(
        root.canonical_path(),
        std::fs::canonicalize(&real_dir).expect("real_dir canonicalizes")
    );
    let snapshot = load_bundle(&root).expect("bundle via symlink root must load");
    assert!(snapshot.contains_file("index.md"));

    let file_err = BundleRoot::new(&file_link).expect_err("symlink to file must fail");
    assert_eq!(file_err.path(), file_link.as_path());
    assert!(matches!(
        file_err,
        OperationalError::BundleRootNotDirectory {
            found: NotDirectoryKind::File,
            ..
        }
    ));

    let dangling_err =
        BundleRoot::new(&dangling_link).expect_err("dangling symlink root must fail");
    assert_eq!(dangling_err.path(), dangling_link.as_path());
    assert!(matches!(
        dangling_err,
        OperationalError::BundleRootNotFound { .. }
    ));
}

#[cfg(unix)]
#[test]
fn excludes_external_target_symlinks_sibling_prefix_escapes_and_dangling_symlinks() {
    let temp = TempDir::new("external-symlinks");
    let bundle_dir = temp.child("bundle");
    // Sibling sharing the `"bundle"` string prefix guards against string-prefix containment bugs.
    let prefix_sibling_dir = temp.child("bundle-outside");
    let outside_dir = temp.child("outside");

    write_file(&bundle_dir.join("index.md"), "# In-bundle\n");
    write_file(
        &outside_dir.join("broken.md"),
        "---\ntype: Concept\nresource: /missing.md\n---\n\n[broken](missing.md)\n",
    );
    write_file(&outside_dir.join("invalid.md"), [0xff_u8, 0xfe]);
    write_file(
        &prefix_sibling_dir.join("sibling.md"),
        "[broken](missing.md)\n",
    );

    // Direct external file & directory symlinks, prefix-sibling symlink, multi-hop external chain,
    // dangling file & directory symlinks, and pure symlink loop (ELOOP).
    symlink(
        outside_dir.join("broken.md"),
        &bundle_dir.join("ext-file.md"),
    );
    symlink(
        outside_dir.join("invalid.md"),
        &bundle_dir.join("ext-invalid.md"),
    );
    symlink(&outside_dir, &bundle_dir.join("ext-dir"));
    symlink(
        prefix_sibling_dir.join("sibling.md"),
        &bundle_dir.join("ext-sibling.md"),
    );
    symlink("ext-file.md", &bundle_dir.join("ext-hop.md"));
    symlink("no-such-file.md", &bundle_dir.join("dangling.md"));
    symlink("no-such-dir", &bundle_dir.join("dangling-dir"));
    symlink("loop-b.md", &bundle_dir.join("loop-a.md"));
    symlink("loop-a.md", &bundle_dir.join("loop-b.md"));

    // Symlinks pointing into an in-bundle dot-path must also be excluded.
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        "[broken](missing.md)\n",
    );
    symlink(".hidden/secret.md", &bundle_dir.join("dot-file-link.md"));
    symlink(".hidden", &bundle_dir.join("dot-dir-link"));

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("external/dangling/dot symlinks must be skipped");

    assert!(snapshot.directories().is_empty());
    assert_eq!(
        snapshot.files().iter().cloned().collect::<Vec<_>>(),
        vec!["index.md".to_owned()]
    );
    assert_eq!(
        snapshot
            .markdown_files()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["index.md".to_owned()]
    );
    assert_eq!(
        snapshot
            .external_symlinks()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            "ext-dir".to_owned(),
            "ext-file.md".to_owned(),
            "ext-hop.md".to_owned(),
            "ext-invalid.md".to_owned(),
            "ext-sibling.md".to_owned(),
        ]
    );
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[cfg(unix)]
#[test]
fn records_external_symlink_paths_case_sensitively_so_references_to_or_beneath_them_are_omitted() {
    let temp = TempDir::new("external-symlink-references");
    let bundle_dir = temp.child("bundle");
    let outside_dir = temp.child("outside");

    write_file(
        &outside_dir.join("external.md"),
        "[broken-outside](missing.md)\n",
    );
    write_file(
        &outside_dir.join("nested/doc.md"),
        "[broken-nested](missing.md)\n",
    );
    write_file(&bundle_dir.join(".hidden/secret.md"), "# Secret\n");

    symlink(
        outside_dir.join("external.md"),
        &bundle_dir.join("ExtFile.md"),
    );
    symlink(&outside_dir, &bundle_dir.join("Sub/ExtDir"));
    symlink("no-such-file.md", &bundle_dir.join("dangling.md"));
    symlink(".hidden/secret.md", &bundle_dir.join("dot-link.md"));

    write_file(
        &bundle_dir.join("index.md"),
        "\
See [ext-file](ExtFile.md), [ext-dir](Sub/ExtDir/), [ext-nested](Sub/ExtDir/nested/doc.md),
[case-mismatch-file](extfile.md), [case-mismatch-dir](Sub/extdir/nested/doc.md),
[dangling](dangling.md), and [dot-link](dot-link.md).
",
    );
    write_file(
        &bundle_dir.join("Sub/concept.md"),
        "\
---
type: Concept
resource: /ExtFile.md
sources:
  - resource: ./ExtDir/nested/doc.md
---

# Concept
",
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("bundle with external symlink references must load");

    assert_eq!(
        snapshot
            .external_symlinks()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["ExtFile.md".to_owned(), "Sub/ExtDir".to_owned()]
    );
    assert_eq!(
        check_deadlinks(&snapshot),
        vec![
            DeadLinkFinding {
                source_path: "index.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "extfile.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "Sub/extdir/nested/doc.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "dangling.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                kind: ReferenceKind::MarkdownLink,
                target: "dot-link.md".into(),
            },
        ]
    );
}

#[cfg(unix)]
#[test]
fn in_bundle_symlink_cycles_terminate_cleanly() {
    let temp = TempDir::new("symlink-cycles");
    let bundle_dir = temp.child("bundle");

    // Root self-cycle.
    write_file(&bundle_dir.join("index.md"), "# Root\n");
    symlink(".", &bundle_dir.join("root-self"));

    // Subdirectory self-cycle.
    write_file(&bundle_dir.join("self_dir/note.md"), "# Self\n");
    symlink(".", &bundle_dir.join("self_dir/loop"));

    // Ancestor cycle back to bundle root and parent.
    write_file(&bundle_dir.join("anc/child/leaf.md"), "# Leaf\n");
    symlink("../..", &bundle_dir.join("anc/child/to-root"));
    symlink("..", &bundle_dir.join("anc/child/to-parent"));

    // Mutual directory cycle: alpha -> beta -> alpha.
    write_file(&bundle_dir.join("alpha/a.md"), "# Alpha\n");
    write_file(&bundle_dir.join("beta/b.md"), "# Beta\n");
    symlink("../beta", &bundle_dir.join("alpha/to_beta"));
    symlink("../alpha", &bundle_dir.join("beta/to_alpha"));

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("symlink cycles must terminate cleanly");

    assert!(snapshot.contains_file("index.md"));
    assert!(snapshot.contains_file("self_dir/note.md"));
    assert!(snapshot.contains_file("anc/child/leaf.md"));
    assert!(snapshot.contains_file("alpha/a.md"));
    assert!(snapshot.contains_file("beta/b.md"));
    assert!(snapshot.contains_file("alpha/to_beta/b.md"));
    assert!(snapshot.contains_file("beta/to_alpha/a.md"));
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[cfg(unix)]
#[test]
fn follows_valid_in_bundle_symlinks_to_files_and_directories_order_independently() {
    let temp = TempDir::new("valid-in-bundle-symlinks");
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("mid_real/Guide.md"),
        "---\ntype: Guide\n---\n\n# Guide\n\nSee [root-asset](/mid_real/asset.txt).\n",
    );
    write_file(
        &bundle_dir.join("mid_real/Local.md"),
        "---\ntype: Guide\n---\n\n# Local\n\nSee [sibling](asset.txt).\n",
    );
    write_file(&bundle_dir.join("mid_real/asset.txt"), "asset");

    // Both alphabetically earlier and later aliases must resolve identically.
    symlink("mid_real", &bundle_dir.join("aaa_alias"));
    symlink("mid_real", &bundle_dir.join("zzz_alias"));
    symlink("mid_real/Guide.md", &bundle_dir.join("guide-link.md"));
    symlink("mid_real/asset.txt", &bundle_dir.join("asset-link.txt"));

    write_file(
        &bundle_dir.join("index.md"),
        "\
See [real](mid_real/Guide.md), [aaa](aaa_alias/Local.md), [zzz](zzz_alias/Local.md),
[aaa-dir](aaa_alias/), [zzz-dir](zzz_alias/), [file](guide-link.md), [asset](asset-link.txt).
",
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("valid in-bundle symlinks must load");

    assert!(snapshot.contains_directory("aaa_alias"));
    assert!(snapshot.contains_directory("mid_real"));
    assert!(snapshot.contains_directory("zzz_alias"));
    assert!(snapshot.contains_file("aaa_alias/Guide.md"));
    assert!(snapshot.contains_file("aaa_alias/Local.md"));
    assert!(snapshot.contains_file("aaa_alias/asset.txt"));
    assert!(snapshot.contains_file("zzz_alias/Guide.md"));
    assert!(snapshot.contains_file("zzz_alias/Local.md"));
    assert!(snapshot.contains_file("zzz_alias/asset.txt"));
    assert!(snapshot.contains_file("guide-link.md"));
    assert!(snapshot.contains_file("asset-link.txt"));
    assert!(check_deadlinks(&snapshot).is_empty());
}

#[cfg(unix)]
#[test]
fn unreadable_root_subdirectory_and_markdown_file_report_operational_errors_while_unreadable_dot_dir_is_skipped()
 {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Unreadable bundle root directory retains caller-supplied --bundle path.
    {
        let temp = TempDir::new("unreadable-root");
        let bundle_dir = temp.child("bundle");
        create_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(bundle_dir.clone(), 0o700);

        let error = match BundleRoot::new(&bundle_dir) {
            Ok(root) => load_bundle(&root).expect_err("unreadable root must fail"),
            Err(err) => err,
        };
        assert_eq!(error.path(), bundle_dir.as_path());
        assert!(
            error
                .to_string()
                .contains(&bundle_dir.display().to_string()),
            "error should name --bundle path: {error}"
        );
        assert!(matches!(
            error,
            OperationalError::BundleRootUnreadable { .. }
        ));
        assert!(error.source().is_some());
    }

    // 2. Unreadable subdirectory returns DirectoryUnreadable retaining path and cause.
    {
        let temp = TempDir::new("unreadable-subdir");
        let bundle_dir = temp.child("bundle");
        let sub_dir = bundle_dir.join("locked");
        create_dir(&sub_dir);
        let _guard = UnreadableGuard::new(sub_dir.clone(), 0o700);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let error = load_bundle(&root).expect_err("unreadable subdirectory must fail");
        assert_eq!(error.path(), sub_dir.as_path());
        assert!(matches!(
            error,
            OperationalError::DirectoryUnreadable { .. }
        ));
        assert!(error.source().is_some());
    }

    // 3. Unreadable `.md` file returns FileUnreadable retaining path and cause.
    {
        let temp = TempDir::new("unreadable-md");
        let bundle_dir = temp.child("bundle");
        let locked_md = bundle_dir.join("locked.md");
        write_file(&locked_md, "# Locked\n");
        let _guard = UnreadableGuard::new(locked_md.clone(), 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let error = load_bundle(&root).expect_err("unreadable .md file must fail");
        assert_eq!(error.path(), locked_md.as_path());
        assert!(matches!(error, OperationalError::FileUnreadable { .. }));
        assert!(error.source().is_some());
    }

    // 4. Unreadable dot-path directory and unreadable external symlink target are skipped without error.
    {
        let temp = TempDir::new("unreadable-excluded");
        let bundle_dir = temp.child("bundle");
        let hidden_dir = bundle_dir.join(".locked");
        let outside_locked_dir = temp.child("outside-locked");
        create_dir(&hidden_dir);
        create_dir(&outside_locked_dir);
        write_file(&bundle_dir.join("index.md"), "# OK\n");
        symlink(&outside_locked_dir, &bundle_dir.join("ext-locked"));
        let _hidden_guard = UnreadableGuard::new(hidden_dir, 0o700);
        let _outside_guard = UnreadableGuard::new(outside_locked_dir, 0o700);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot =
            load_bundle(&root).expect("unreadable dot-dir and external symlink must be skipped");
        assert_eq!(
            snapshot.files().iter().cloned().collect::<Vec<_>>(),
            vec!["index.md".to_owned()]
        );
    }
}
