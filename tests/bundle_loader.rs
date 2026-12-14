//! Filesystem-boundary integration tests for `okfq::bundle` (`BundleRoot`, `OperationalError`,
//! and `load_bundle`) including scoped bundle-root `.schema/*.json` loading and non-regression
//! across pure core and CLI commands.

mod common;

use std::error::Error;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::Command;

use okfq::{
    BundleRoot, DeadLinkFinding, FindQuery, LinksQuery, NotDirectoryKind, OperationalError,
    RawLinksQuery, RawTocQuery, ReferenceKind, SchemaEntry, TocQuery, UtcTimestamp,
    check_deadlinks, find_concepts, format_bundle, load_bundle, render_bundle_toc, traverse_links,
    validate_bundle,
};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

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
    assert!(empty_snapshot.schema_entries().is_empty());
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
                line: 3,
                column: 1,
                kind: ReferenceKind::Resource,
                target: "/assets/diagram.png".into(),
            },
            DeadLinkFinding {
                source_path: "UseCases/Check.md".into(),
                line: 8,
                column: 38,
                kind: ReferenceKind::MarkdownLink,
                target: "../Actors/developer.md".into(),
            },
            DeadLinkFinding {
                source_path: "UseCases/Check.md".into(),
                line: 9,
                column: 5,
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
                line: 2,
                column: 1,
                kind: ReferenceKind::MarkdownLink,
                target: "extfile.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                line: 2,
                column: 35,
                kind: ReferenceKind::MarkdownLink,
                target: "Sub/extdir/nested/doc.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                line: 3,
                column: 1,
                kind: ReferenceKind::MarkdownLink,
                target: "dangling.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                line: 3,
                column: 30,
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

#[test]
fn missing_empty_or_non_directory_root_schema_yields_empty_schema_entries() {
    // 1. Missing `.schema/` yields an empty schema entry list.
    {
        let temp = TempDir::new("schema-missing");
        let bundle_dir = temp.child("bundle");
        write_file(
            &bundle_dir.join("note.md"),
            "---\ntype: Note\n---\n\n# Note\n",
        );

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("bundle without .schema/ must load");
        assert!(snapshot.schema_entries().is_empty());
    }

    // 2. Empty `.schema/` directory yields an empty schema entry list and is excluded from
    //    general traversal results.
    {
        let temp = TempDir::new("schema-empty-dir");
        let bundle_dir = temp.child("bundle");
        create_dir(&bundle_dir.join(".schema"));
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("bundle with empty .schema/ must load");
        assert!(snapshot.schema_entries().is_empty());
        assert!(snapshot.directories().is_empty());
        assert_eq!(
            snapshot.files().iter().cloned().collect::<Vec<_>>(),
            vec!["index.md".to_owned()]
        );
    }

    // 3. Regular file named `.schema` (not a directory) is skipped without reading.
    {
        let temp = TempDir::new("schema-regular-file");
        let bundle_dir = temp.child("bundle");
        write_file(&bundle_dir.join(".schema"), [0xff_u8, 0xfe]);
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("regular file .schema must be ignored");
        assert!(snapshot.schema_entries().is_empty());
        assert!(snapshot.directories().is_empty());
        assert_eq!(
            snapshot.files().iter().cloned().collect::<Vec<_>>(),
            vec!["index.md".to_owned()]
        );
    }
}

#[test]
fn loads_direct_bundle_root_schema_json_files_case_preserving_and_ignores_non_json_nested_and_subdir_schemas()
 {
    let temp = TempDir::new("schema-discovery");
    // Place bundle inside a dot-prefixed parent directory to verify ancestor dot-segments do not
    // interfere with bundle-root `.schema/` loading.
    let bundle_dir = temp.child(".workspace/bundle");

    let a_content = "{\n  \"x-okf-type\": \"Alpha\",\n  \"type\": \"object\"\n}\n";
    let b_content = "{\"x-okf-type\":\"Beta\",\"required\":[\"type\",\"title\"]}\n";
    let mixed_case_content =
        "{\"x-okf-type\":\"Metric\",\"description\":\"Unicode: \u{65e5}\u{672c}\u{8a9e}\"}\n";
    // Syntactically invalid JSON that is still valid UTF-8 must be loaded verbatim so the pure
    // core validator reports it as a conformance finding rather than an operational error.
    let raw_invalid_json = "{not valid json\n";

    write_file(&bundle_dir.join("index.md"), "# Bundle\n");
    write_file(&bundle_dir.join(".schema/b.json"), b_content);
    write_file(&bundle_dir.join(".schema/a.json"), a_content);
    write_file(&bundle_dir.join(".schema/Metric.json"), mixed_case_content);
    write_file(
        &bundle_dir.join(".schema/invalid-syntax.json"),
        raw_invalid_json,
    );

    // Ignored entries inside `.schema/`: non-`.json` files, wrong extension case, dot-files,
    // and nested subdirectories (even a directory whose name ends with `.json`). Invalid UTF-8
    // bytes prove ignored entries are never read.
    write_file(&bundle_dir.join(".schema/README.txt"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join(".schema/notes.md"),
        "---\ntype: [unclosed\n---\n\n[broken](missing.md)\n",
    );
    write_file(&bundle_dir.join(".schema/UPPER.JSON"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/a.json.bak"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/.hidden.json"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/.json"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".schema/nested/c.json"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join(".schema/nested.json/d.json"),
        [0xff_u8, 0xfe],
    );

    // Ignored `.schema/` inside a subdirectory (invalid UTF-8 proves it is never read).
    write_file(&bundle_dir.join("sub/.schema/x.json"), [0xff_u8, 0xfe]);
    write_file(
        &bundle_dir.join("sub/doc.md"),
        "---\ntype: Alpha\n---\n\n# Doc\n",
    );

    let before = fingerprint_tree(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("bundle with .schema/ must load");
    let after = fingerprint_tree(&bundle_dir);

    assert_eq!(after, before, "loading .schema/ must be strictly read-only");

    assert_eq!(
        snapshot.schema_entries(),
        &[
            SchemaEntry::new(".schema/Metric.json", mixed_case_content),
            SchemaEntry::new(".schema/a.json", a_content),
            SchemaEntry::new(".schema/b.json", b_content),
            SchemaEntry::new(".schema/invalid-syntax.json", raw_invalid_json),
        ]
    );
    assert_eq!(
        snapshot.schema_entry(".schema/Metric.json"),
        Some(&SchemaEntry::new(".schema/Metric.json", mixed_case_content))
    );
    assert_eq!(snapshot.schema_entry(".schema/metric.json"), None);

    // `.schema/` and its contents never appear in general traversal fields.
    assert_eq!(
        snapshot.directories().iter().cloned().collect::<Vec<_>>(),
        vec!["sub".to_owned()]
    );
    assert_eq!(
        snapshot.files().iter().cloned().collect::<Vec<_>>(),
        vec!["index.md".to_owned(), "sub/doc.md".to_owned()]
    );
    assert_eq!(
        snapshot
            .markdown_files()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec!["index.md".to_owned(), "sub/doc.md".to_owned()]
    );
    assert!(snapshot.external_symlinks().is_empty());
    assert!(!snapshot.contains_directory(".schema"));
    assert!(!snapshot.contains_file(".schema/a.json"));
    assert!(!snapshot.has_target(".schema", true));
    assert!(!snapshot.has_target(".schema/a.json", false));
}

#[test]
fn ignores_differently_cased_root_schema_directory_even_on_case_insensitive_filesystems() {
    let temp = TempDir::new("schema-dir-case");
    let bundle_dir = temp.child("bundle");
    write_file(&bundle_dir.join("index.md"), "# Bundle\n");
    write_file(&bundle_dir.join(".SCHEMA/a.json"), [0xff_u8, 0xfe]);

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("differently cased .SCHEMA/ must be ignored");
    assert!(snapshot.schema_entries().is_empty());
    assert!(snapshot.directories().is_empty());
    assert_eq!(
        snapshot.files().iter().cloned().collect::<Vec<_>>(),
        vec!["index.md".to_owned()]
    );
}

#[cfg(unix)]
#[test]
fn enforces_symlink_isolation_and_skips_loops_dangling_and_dot_escapes_under_schema_dir() {
    let temp = TempDir::new("schema-symlinks");
    let bundle_dir = temp.child("bundle");
    // Sibling sharing the `"bundle"` string prefix guards against string-prefix containment bugs.
    let prefix_sibling_dir = temp.child("bundle-outside");
    let outside_dir = temp.child("outside");

    let a_content = "{\"x-okf-type\":\"Alpha\"}\n";
    let shared_content = "{\"x-okf-type\":\"Shared\"}\n";

    write_file(&bundle_dir.join("index.md"), "# Bundle\n");
    write_file(&bundle_dir.join("actors/dev.md"), "# Dev\n");
    write_file(&bundle_dir.join("shared/metric.json"), shared_content);
    write_file(&bundle_dir.join(".schema/a.json"), a_content);
    write_file(&bundle_dir.join(".schema/.hidden.json"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join(".hidden/secret.json"), [0xff_u8, 0xfe]);
    write_file(&bundle_dir.join("sub/.schema/x.json"), [0xff_u8, 0xfe]);

    // External targets with invalid UTF-8 bytes prove they are never read.
    write_file(&outside_dir.join("evil.json"), [0xff_u8, 0xfe]);
    write_file(&prefix_sibling_dir.join("sibling.json"), [0xff_u8, 0xfe]);

    // Excluded symlinks under `.schema/`:
    // - direct external link, sibling-prefix escape, multi-hop external chain
    symlink(
        outside_dir.join("evil.json"),
        &bundle_dir.join(".schema/link.json"),
    );
    symlink(
        prefix_sibling_dir.join("sibling.json"),
        &bundle_dir.join(".schema/sibling-link.json"),
    );
    symlink("link.json", &bundle_dir.join(".schema/hop-link.json"));
    // - self-referential link (`.schema/loop.json`), mutual loop, dangling link
    symlink("loop.json", &bundle_dir.join(".schema/loop.json"));
    symlink("loop-b.json", &bundle_dir.join(".schema/loop-a.json"));
    symlink("loop-a.json", &bundle_dir.join(".schema/loop-b.json"));
    symlink("missing.json", &bundle_dir.join(".schema/dangling.json"));
    // - symlink to an in-bundle directory
    symlink("../actors", &bundle_dir.join(".schema/dir-link.json"));
    // - symlinks targeting other dot-paths or hidden dot-files inside `.schema/`
    symlink(
        "../.hidden/secret.json",
        &bundle_dir.join(".schema/dot-escape.json"),
    );
    symlink(
        "../sub/.schema/x.json",
        &bundle_dir.join(".schema/subdir-schema-link.json"),
    );
    symlink(
        ".hidden.json",
        &bundle_dir.join(".schema/dot-in-schema.json"),
    );

    // Valid in-bundle symlinks to regular files:
    symlink("a.json", &bundle_dir.join(".schema/alias.json"));
    symlink(
        "../shared/metric.json",
        &bundle_dir.join(".schema/shared-link.json"),
    );

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let snapshot = load_bundle(&root).expect("invalid schema symlinks must be skipped cleanly");

    assert_eq!(
        snapshot.schema_entries(),
        &[
            SchemaEntry::new(".schema/a.json", a_content),
            SchemaEntry::new(".schema/alias.json", a_content),
            SchemaEntry::new(".schema/shared-link.json", shared_content),
        ]
    );
    // External symlinks inside `.schema/` must not pollute `external_symlinks` or `files`.
    assert!(snapshot.external_symlinks().is_empty());
    assert!(snapshot.contains_file("shared/metric.json"));
    assert!(!snapshot.contains_file(".schema/a.json"));
    assert!(!snapshot.contains_file(".schema/alias.json"));
    assert!(!snapshot.contains_file(".schema/shared-link.json"));
}

#[cfg(unix)]
#[test]
fn handles_root_schema_directory_as_symlink_safely() {
    let temp = TempDir::new("root-schema-symlink");
    let outside_schemas = temp.child("outside-schemas");
    write_file(&outside_schemas.join("evil.json"), [0xff_u8, 0xfe]);

    // 1. `.schema` symlink pointing outside the bundle root is skipped without reading.
    {
        let bundle_dir = temp.child("ext-root-schema");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        symlink(&outside_schemas, &bundle_dir.join(".schema"));

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("external .schema symlink must be skipped");
        assert!(snapshot.schema_entries().is_empty());
        assert!(snapshot.external_symlinks().is_empty());
    }

    // 2. `.schema` symlink pointing to a sibling sharing the bundle prefix is skipped.
    {
        let bundle_dir = temp.child("prefix-bundle");
        let sibling_dir = temp.child("prefix-bundle-outside");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&sibling_dir.join("evil.json"), [0xff_u8, 0xfe]);
        symlink(&sibling_dir, &bundle_dir.join(".schema"));

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("prefix-sibling .schema symlink must be skipped");
        assert!(snapshot.schema_entries().is_empty());
    }

    // 3. Self-referential, dangling, dot-path, and regular-file `.schema` symlinks are skipped.
    for (name, setup) in [
        ("self-loop", ".schema"),
        ("dangling", "no-such-dir"),
        ("dot-target", ".hidden-schemas"),
        ("file-target", "plain.txt"),
    ] {
        let bundle_dir = temp.child(&format!("root-schema-{name}"));
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&bundle_dir.join("plain.txt"), "not a dir\n");
        write_file(
            &bundle_dir.join(".hidden-schemas/secret.json"),
            [0xff_u8, 0xfe],
        );
        symlink(setup, &bundle_dir.join(".schema"));

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("unusable .schema symlink must be skipped");
        assert!(
            snapshot.schema_entries().is_empty(),
            "case {name} must yield empty schema entries"
        );
    }

    // 4. `.schema` symlink pointing to an in-bundle non-dot directory loads its direct `.json` files.
    {
        let bundle_dir = temp.child("in-bundle-schema-link");
        let ok_content = "{\"x-okf-type\":\"Concept\"}\n";
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&bundle_dir.join("schemas/concept.json"), ok_content);
        symlink("schemas", &bundle_dir.join(".schema"));

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot =
            load_bundle(&root).expect("in-bundle .schema directory symlink must load schemas");
        assert_eq!(
            snapshot.schema_entries(),
            &[SchemaEntry::new(".schema/concept.json", ok_content)]
        );
    }
}

#[test]
fn non_utf8_schema_json_file_returns_typed_operational_error() {
    let temp = TempDir::new("schema-non-utf8");
    let bundle_dir = temp.child("bundle");
    let bad_schema = bundle_dir.join(".schema/bad-utf8.json");
    write_file(&bundle_dir.join("index.md"), "# Bundle\n");
    write_file(&bad_schema, [0xff_u8, 0xfe, 0xfd]);

    let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
    let error = load_bundle(&root).expect_err("non-UTF-8 .schema/*.json must fail");
    assert_eq!(error.path(), bad_schema.as_path());
    assert!(
        error
            .to_string()
            .contains(&bad_schema.display().to_string()),
        "error message should name failing schema path: {error}"
    );
    match &error {
        OperationalError::FileNotUtf8 { path, .. } => assert_eq!(path, &bad_schema),
        other => panic!("expected FileNotUtf8, got {other:?}"),
    }
    assert!(error.source().is_some());
}

#[cfg(unix)]
#[test]
fn unreadable_schema_dir_and_json_files_return_operational_errors_while_ignored_unreadable_entries_are_skipped()
 {
    if !permission_bits_are_enforced() {
        return;
    }

    // 1. Unreadable `.schema/*.json` file returns FileUnreadable retaining path and cause.
    {
        let temp = TempDir::new("schema-unreadable-file");
        let bundle_dir = temp.child("bundle");
        let locked_schema = bundle_dir.join(".schema/locked.json");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&locked_schema, "{\"x-okf-type\":\"Locked\"}\n");
        let _guard = UnreadableGuard::new(locked_schema.clone(), 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let error = load_bundle(&root).expect_err("unreadable .schema/*.json must fail");
        assert_eq!(error.path(), locked_schema.as_path());
        assert!(
            error
                .to_string()
                .contains(&locked_schema.display().to_string()),
            "error message should name failing schema path: {error}"
        );
        assert!(matches!(error, OperationalError::FileUnreadable { .. }));
        assert!(error.source().is_some());
    }

    // 2. Unreadable `.schema/` directory returns DirectoryUnreadable retaining path and cause.
    {
        let temp = TempDir::new("schema-unreadable-dir");
        let bundle_dir = temp.child("bundle");
        let schema_dir = bundle_dir.join(".schema");
        create_dir(&schema_dir);
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        let _guard = UnreadableGuard::new(schema_dir.clone(), 0o700);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let error = load_bundle(&root).expect_err("unreadable .schema/ directory must fail");
        assert_eq!(error.path(), schema_dir.as_path());
        assert!(
            error
                .to_string()
                .contains(&schema_dir.display().to_string()),
            "error message should name failing .schema path: {error}"
        );
        assert!(matches!(
            error,
            OperationalError::DirectoryUnreadable { .. }
        ));
        assert!(error.source().is_some());
    }

    // 3. In-bundle symlink inside `.schema/` pointing to an unreadable in-bundle file returns
    //    FileUnreadable naming the `.schema/*.json` path.
    {
        let temp = TempDir::new("schema-unreadable-symlink");
        let bundle_dir = temp.child("bundle");
        let target_file = bundle_dir.join("shared/locked.json");
        let link_file = bundle_dir.join(".schema/locked-link.json");
        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&target_file, "{\"x-okf-type\":\"Locked\"}\n");
        symlink("../shared/locked.json", &link_file);
        let _guard = UnreadableGuard::new(target_file, 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let error = load_bundle(&root).expect_err("unreadable symlinked schema must fail");
        assert_eq!(error.path(), link_file.as_path());
        assert!(matches!(error, OperationalError::FileUnreadable { .. }));
        assert!(error.source().is_some());
    }

    // 4. Unreadable ignored entries (`.schema/locked.txt`, `.schema/locked-sub`,
    //    `sub/.schema/locked.json`, and external symlink targets) are skipped without error.
    {
        let temp = TempDir::new("schema-unreadable-ignored");
        let bundle_dir = temp.child("bundle");
        let outside_locked_file = temp.child("outside/locked.json");
        let locked_txt = bundle_dir.join(".schema/locked.txt");
        let locked_nested = bundle_dir.join(".schema/locked-sub");
        let locked_sub_schema = bundle_dir.join("sub/.schema/locked.json");

        write_file(&bundle_dir.join("index.md"), "# Bundle\n");
        write_file(&bundle_dir.join(".schema/ok.json"), "{}\n");
        write_file(&locked_txt, "ignored\n");
        create_dir(&locked_nested);
        write_file(&locked_sub_schema, "{}\n");
        write_file(&outside_locked_file, "{}\n");
        symlink(
            &outside_locked_file,
            &bundle_dir.join(".schema/ext-locked.json"),
        );

        let _g1 = UnreadableGuard::new(locked_txt, 0o600);
        let _g2 = UnreadableGuard::new(locked_nested, 0o700);
        let _g3 = UnreadableGuard::new(locked_sub_schema, 0o600);
        let _g4 = UnreadableGuard::new(outside_locked_file, 0o600);

        let root = BundleRoot::new(&bundle_dir).expect("bundle root must validate");
        let snapshot = load_bundle(&root).expect("ignored unreadable entries must be skipped");
        assert_eq!(
            snapshot.schema_entries(),
            &[SchemaEntry::new(".schema/ok.json", "{}\n")]
        );
    }
}

fn populate_regression_bundle(bundle_dir: &Path) {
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
tags:
  - core
---

# Alpha

See [Beta](beta.md) and broken schema links [schema-file](../.schema/a.json) and [schema-dir](../.schema/).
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

See [Asset](/assets/diagram.txt).
",
    );
    write_file(&bundle_dir.join("assets/diagram.txt"), "diagram\n");
}

fn run_okfq_args(args: &[&OsStr]) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    let output = Command::new(OKFQ_BIN)
        .args(args)
        .output()
        .expect("okfq binary must execute");
    (output.status.code(), output.stdout, output.stderr)
}

#[test]
fn presence_of_schema_directory_leaves_existing_traversal_and_command_outputs_byte_identical() {
    let temp = TempDir::new("schema-non-regression");
    let without_schema_dir = temp.child("without-schema");
    let with_schema_dir = temp.child("with-schema");

    populate_regression_bundle(&without_schema_dir);
    populate_regression_bundle(&with_schema_dir);

    let a_content = "{\"x-okf-type\":\"Concept\",\"type\":\"object\"}\n";
    let b_content = "{\"x-okf-type\":\"Other\",\"type\":\"object\"}\n";
    write_file(&with_schema_dir.join(".schema/a.json"), a_content);
    write_file(&with_schema_dir.join(".schema/b.json"), b_content);
    write_file(&with_schema_dir.join(".schema/README.txt"), "ignored\n");
    write_file(
        &with_schema_dir.join(".schema/note.md"),
        "---\ntype: Concept\n---\n\n# Ignored\n",
    );
    write_file(&with_schema_dir.join(".schema/nested/c.json"), "{}\n");
    write_file(&with_schema_dir.join("concepts/.schema/x.json"), "{}\n");

    #[cfg(unix)]
    {
        let outside_dir = temp.child("outside");
        write_file(&outside_dir.join("evil.json"), [0xff_u8, 0xfe]);
        symlink(
            outside_dir.join("evil.json"),
            &with_schema_dir.join(".schema/link.json"),
        );
        symlink("loop.json", &with_schema_dir.join(".schema/loop.json"));
    }

    let before_with_schema = fingerprint_tree(&with_schema_dir);

    let without_root = BundleRoot::new(&without_schema_dir).expect("baseline root must validate");
    let with_root = BundleRoot::new(&with_schema_dir).expect("schema root must validate");
    let snap_without = load_bundle(&without_root).expect("baseline bundle must load");
    let snap_with = load_bundle(&with_root).expect("schema bundle must load");

    assert!(snap_without.schema_entries().is_empty());
    assert_eq!(
        snap_with.schema_entries(),
        &[
            SchemaEntry::new(".schema/a.json", a_content),
            SchemaEntry::new(".schema/b.json", b_content),
        ]
    );

    // Every general snapshot field consumed by existing commands is identical.
    assert_eq!(snap_with.directories(), snap_without.directories());
    assert_eq!(snap_with.files(), snap_without.files());
    assert_eq!(snap_with.markdown_files(), snap_without.markdown_files());
    assert_eq!(
        snap_with.external_symlinks(),
        snap_without.external_symlinks()
    );

    // Every pure core command produces identical results (including `.schema/` links still
    // reported as broken deadlinks because `.schema/` is never a valid in-bundle target).
    let deadlinks_without = check_deadlinks(&snap_without);
    let deadlinks_with = check_deadlinks(&snap_with);
    assert_eq!(deadlinks_with, deadlinks_without);
    assert_eq!(
        deadlinks_with,
        vec![
            DeadLinkFinding {
                source_path: "concepts/alpha.md".into(),
                line: 11,
                column: 45,
                kind: ReferenceKind::MarkdownLink,
                target: "../.schema/a.json".into(),
            },
            DeadLinkFinding {
                source_path: "concepts/alpha.md".into(),
                line: 11,
                column: 82,
                kind: ReferenceKind::MarkdownLink,
                target: "../.schema/".into(),
            },
        ]
    );

    assert_eq!(validate_bundle(&snap_with), validate_bundle(&snap_without));
    assert_eq!(format_bundle(&snap_with), format_bundle(&snap_without));

    let now = UtcTimestamp::parse("2026-12-13T00:00:00Z").expect("valid timestamp");
    assert_eq!(
        find_concepts(&snap_with, &FindQuery::default(), now),
        find_concepts(&snap_without, &FindQuery::default(), now)
    );

    let links_query = LinksQuery::from_raw(RawLinksQuery {
        concept: "concepts/alpha".into(),
        depth: None,
        direction: None,
        edge: None,
    })
    .expect("valid links query");
    assert_eq!(
        traverse_links(&snap_with, &links_query),
        traverse_links(&snap_without, &links_query)
    );

    let toc_query = TocQuery::from_raw(RawTocQuery {
        subdir: None,
        depth: None,
    })
    .expect("valid toc query");
    assert_eq!(
        render_bundle_toc(&snap_with, &toc_query),
        render_bundle_toc(&snap_without, &toc_query)
    );

    // Every compiled-binary CLI command produces byte-identical exit code, stdout, and stderr.
    let commands: [&[&str]; 6] = [
        &["deadlinks"],
        &["validate"],
        &["format", "--check"],
        &["find"],
        &["links", "concepts/alpha"],
        &["toc"],
    ];
    for cmd in commands {
        let mut args_without: Vec<&OsStr> = cmd.iter().map(OsStr::new).collect();
        args_without.push(OsStr::new("--bundle"));
        args_without.push(without_schema_dir.as_os_str());

        let mut args_with: Vec<&OsStr> = cmd.iter().map(OsStr::new).collect();
        args_with.push(OsStr::new("--bundle"));
        args_with.push(with_schema_dir.as_os_str());

        let out_without = run_okfq_args(&args_without);
        let out_with = run_okfq_args(&args_with);
        assert_eq!(
            out_with, out_without,
            "CLI output for {cmd:?} must be byte-identical with or without .schema/"
        );
    }

    let after_with_schema = fingerprint_tree(&with_schema_dir);
    assert_eq!(
        after_with_schema, before_with_schema,
        "read-only commands must leave bundle with .schema/ completely unchanged"
    );
}
