//! Bundle-confined writer for overwriting validated existing in-bundle `.md` files in `format`
//! write mode (`docs/designs/pure-core-and-io-separation.md`,
//! `docs/designs/bundle-root-path-isolation.md`, `REQ-FMT-04`, `REQ-FMT-07`, `REQ-FMT-11`).
//!
//! This module is the only place in `okfq` permitted to write to the bundle filesystem and is
//! invoked exclusively by `okfq format` in `write` mode (`--check` absent). Writes occur only as a
//! final phase after all pure formatting succeeded (`formatted.errors.is_empty()`) and all changed
//! targets pass bundle-root path and containment validation. It never creates new files or
//! directories, never deletes or renames entries, never modifies permissions, never writes to
//! dot-paths, non-`.md` assets, or external-target symbolic links, and never touches files whose
//! existing bytes already match the formatted content.

use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf, is_separator};

use crate::bundle::error::{OperationalError, WritePathRejection};
use crate::bundle::root::BundleRoot;
use crate::core::bundle::{is_dot_path_segment, is_markdown_path};
use crate::core::bundle_format::FormattedBundle;

/// A validated bundle-relative `.md` path safe to pass to bundle-confined write functions
/// (`docs/designs/bundle-root-path-isolation.md`).
///
/// A `BundleMarkdownPath` can only be constructed through [`BundleMarkdownPath::parse`], which
/// rejects empty paths, NUL bytes, root or prefix components, `.` or `..` traversal components,
/// empty path segments, dot-path segments (starting with `.`), and paths not ending with exact
/// case-sensitive `.md`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BundleMarkdownPath(String);

impl BundleMarkdownPath {
    /// Validates `relative_path` as a normalized bundle-relative `.md` path.
    ///
    /// # Errors
    ///
    /// Returns [`OperationalError::WriteTargetRejected`] retaining the candidate path and the
    /// specific [`WritePathRejection`] when `relative_path` violates any lexical rule.
    pub fn parse(relative_path: impl AsRef<str>) -> Result<Self, OperationalError> {
        let raw = relative_path.as_ref();
        validate_relative_markdown_path(raw).map_err(|reason| {
            OperationalError::WriteTargetRejected {
                path: PathBuf::from(raw),
                reason,
                source: None,
            }
        })?;
        Ok(Self(raw.to_owned()))
    }

    /// Validates `relative_path` and roots any diagnostic rejection path at `root` when safe.
    fn parse_under_root(root: &BundleRoot, relative_path: &str) -> Result<Self, OperationalError> {
        validate_relative_markdown_path(relative_path).map_err(|reason| {
            OperationalError::WriteTargetRejected {
                path: rejection_diagnostic_path(root, relative_path),
                reason,
                source: None,
            }
        })?;
        Ok(Self(relative_path.to_owned()))
    }

    /// Returns the validated bundle-relative `.md` path string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for BundleMarkdownPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for BundleMarkdownPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Outcome of attempting to write one formatted in-bundle Markdown file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WriteOutcome {
    /// The existing in-bundle `.md` file was overwritten because its bytes differed from the
    /// formatted content.
    Written,
    /// The existing in-bundle `.md` file already matched the formatted content byte-for-byte and
    /// was left untouched.
    Unchanged,
}

/// Operational error reported by [`write_formatted_bundle`] when pre-write target validation or
/// the final write phase fails (`REQ-FMT-01`, `REQ-FMT-04`, `REQ-FMT-06`, `REQ-FMT-07`,
/// `REQ-FMT-11`).
///
/// Retains the underlying [`OperationalError`] together with the deterministic sorted list of
/// bundle-relative paths already overwritten on disk before the failure occurred (empty when the
/// failure occurred during pre-write validation or on the first file).
#[derive(Debug)]
pub struct BundleWriteError {
    /// Underlying boundary rejection or filesystem I/O failure on the failing file.
    pub error: OperationalError,
    /// Bundle-relative paths of in-bundle `.md` files already overwritten on disk before the
    /// failure occurred.
    pub already_written: Vec<String>,
}

impl BundleWriteError {
    /// Returns the failing filesystem path retained by the underlying [`OperationalError`].
    #[must_use]
    pub fn path(&self) -> &Path {
        self.error.path()
    }

    /// Returns the underlying [`OperationalError`].
    #[must_use]
    pub const fn error(&self) -> &OperationalError {
        &self.error
    }

    /// Returns the bundle-relative paths already overwritten on disk before the failure.
    #[must_use]
    pub fn already_written(&self) -> &[String] {
        &self.already_written
    }
}

impl fmt::Display for BundleWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.already_written.is_empty() {
            write!(f, "{}", self.error)
        } else {
            write!(
                f,
                "{} (already written: {})",
                self.error,
                self.already_written.join(", ")
            )
        }
    }
}

impl Error for BundleWriteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.error)
    }
}

/// Overwrites an existing validated in-bundle `.md` file under `root` when its current bytes
/// differ from `content` (`docs/designs/bundle-root-path-isolation.md`, `REQ-FMT-04`,
/// `REQ-FMT-07`).
///
/// Before opening the file for writing, this function inspects every path segment with
/// `std::fs::symlink_metadata` and verifies via `std::fs::canonicalize` that:
///
/// - every ancestor directory and the target itself exist and resolve inside `root.canonical_path()`,
/// - no canonical path segment relative to `root.canonical_path()` starts with `.`,
/// - the canonical target is a regular file (never a directory, FIFO, socket, or dangling/looping
///   symbolic link), and
/// - the canonical filename ends with exact case-sensitive `.md`.
///
/// If the verified target's existing bytes already equal `content.as_bytes()`, this function
/// returns `Ok(WriteOutcome::Unchanged)` without opening the file for writing. Otherwise it
/// opens the existing file with write + truncate (never `create`) and overwrites it.
///
/// # Errors
///
/// Returns [`OperationalError::WriteTargetRejected`] for boundary violations,
/// [`OperationalError::EntryUnreadable`] or [`OperationalError::FileUnreadable`] if metadata or
/// existing bytes cannot be read, and [`OperationalError::FileUnwritable`] if overwriting fails.
pub fn write_markdown_file(
    root: &BundleRoot,
    relative_path: &BundleMarkdownPath,
    content: &str,
) -> Result<WriteOutcome, OperationalError> {
    let diagnostic_path = root.diagnostic_path(Some(relative_path.as_str()));
    let canonical_target = resolve_writable_target(root, relative_path, &diagnostic_path)?;

    let existing =
        fs::read(&canonical_target).map_err(|source| OperationalError::FileUnreadable {
            path: diagnostic_path.clone(),
            source,
        })?;
    if existing == content.as_bytes() {
        return Ok(WriteOutcome::Unchanged);
    }

    let mut file = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&canonical_target)
        .map_err(|source| OperationalError::FileUnwritable {
            path: diagnostic_path.clone(),
            source,
        })?;
    file.write_all(content.as_bytes())
        .map_err(|source| OperationalError::FileUnwritable {
            path: diagnostic_path.clone(),
            source,
        })?;
    file.flush()
        .map_err(|source| OperationalError::FileUnwritable {
            path: diagnostic_path,
            source,
        })?;

    Ok(WriteOutcome::Written)
}

/// Writes every changed file in `formatted` under `root` as a final phase only after all pure
/// formatting succeeded (`!formatted.has_errors()`), in deterministic sorted bundle-relative path
/// order, leaving unchanged files untouched (`REQ-FMT-04`, `REQ-FMT-07`, `REQ-FMT-11`).
///
/// If `formatted` contains any [`crate::FormatError`], this function performs zero filesystem
/// writes and returns `Ok(Vec::new())` (all-or-nothing write semantics). Otherwise it first
/// validates every changed target's bundle-relative path and canonical in-bundle `.md`
/// regular-file containment before writing any file on disk, and then performs the writes in a
/// final phase.
///
/// Returns the bundle-relative paths of files actually overwritten on disk.
///
/// # Errors
///
/// Returns a typed [`BundleWriteError`] retaining the failing [`OperationalError`] (path and
/// underlying cause) together with the bundle-relative paths already overwritten on disk before
/// the failure occurred (empty if pre-write validation or the first file failed).
pub fn write_formatted_bundle(
    root: &BundleRoot,
    formatted: &FormattedBundle,
) -> Result<Vec<String>, BundleWriteError> {
    write_formatted_bundle_with(root, formatted, write_markdown_file)
}

fn write_formatted_bundle_with<F>(
    root: &BundleRoot,
    formatted: &FormattedBundle,
    mut write_one: F,
) -> Result<Vec<String>, BundleWriteError>
where
    F: FnMut(&BundleRoot, &BundleMarkdownPath, &str) -> Result<WriteOutcome, OperationalError>,
{
    if formatted.has_errors() {
        return Ok(Vec::new());
    }

    let mut targets = Vec::new();
    for file in formatted.changed_files() {
        let path = BundleMarkdownPath::parse_under_root(root, &file.path).map_err(|error| {
            BundleWriteError {
                error,
                already_written: Vec::new(),
            }
        })?;
        let diagnostic_path = root.diagnostic_path(Some(path.as_str()));
        resolve_writable_target(root, &path, &diagnostic_path).map_err(|error| {
            BundleWriteError {
                error,
                already_written: Vec::new(),
            }
        })?;
        targets.push((path, file.content.as_str()));
    }

    let mut written = Vec::new();
    for (path, content) in targets {
        match write_one(root, &path, content) {
            Ok(WriteOutcome::Written) => written.push(path.as_str().to_owned()),
            Ok(WriteOutcome::Unchanged) => {}
            Err(error) => {
                return Err(BundleWriteError {
                    error,
                    already_written: written,
                });
            }
        }
    }
    Ok(written)
}

fn rejection_diagnostic_path(root: &BundleRoot, raw: &str) -> PathBuf {
    if raw.is_empty() || Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.diagnostic_path(Some(raw))
    }
}

fn validate_relative_markdown_path(raw: &str) -> Result<(), WritePathRejection> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(WritePathRejection::InvalidRelativePath);
    }

    // Check raw segments explicitly because `Path::components()` normalizes away internal `.`
    // segments and repeated separators (`//`).
    let mut last_segment: Option<&str> = None;
    for segment in raw.split(is_separator) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(WritePathRejection::InvalidRelativePath);
        }
        if is_dot_path_segment(segment) {
            return Err(WritePathRejection::DotPath);
        }
        last_segment = Some(segment);
    }

    // Also inspect `Path::components()` to reject platform prefixes (such as Windows drive
    // letters or UNC prefixes) and root/traversal components.
    let mut saw_normal = false;
    for component in Path::new(raw).components() {
        match component {
            Component::Normal(segment) => {
                let Some(name) = segment.to_str() else {
                    return Err(WritePathRejection::InvalidRelativePath);
                };
                if is_dot_path_segment(name) {
                    return Err(WritePathRejection::DotPath);
                }
                saw_normal = true;
            }
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => {
                return Err(WritePathRejection::InvalidRelativePath);
            }
        }
    }

    if !saw_normal {
        return Err(WritePathRejection::InvalidRelativePath);
    }

    let Some(file_name) = last_segment else {
        return Err(WritePathRejection::InvalidRelativePath);
    };
    if !is_markdown_path(file_name) {
        return Err(WritePathRejection::NotMarkdown);
    }

    Ok(())
}

fn resolve_writable_target(
    root: &BundleRoot,
    relative_path: &BundleMarkdownPath,
    diagnostic_path: &Path,
) -> Result<PathBuf, OperationalError> {
    let segments: Vec<&str> = relative_path.as_str().split(is_separator).collect();
    let Some((file_segment, parent_segments)) = segments.split_last() else {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::InvalidRelativePath,
            source: None,
        });
    };

    let mut current = root.canonical_path().to_path_buf();
    for segment in parent_segments {
        current.push(segment);
        let file_type = inspect_entry_type(&current, diagnostic_path)?;
        if file_type.is_symlink() {
            let resolved = canonicalize_symlink(&current, diagnostic_path)?;
            verify_canonical_in_bundle_dir(root, &resolved, diagnostic_path)?;
            current = resolved;
        } else if !file_type.is_dir() {
            return Err(OperationalError::WriteTargetRejected {
                path: diagnostic_path.to_path_buf(),
                reason: WritePathRejection::TargetNotFound,
                source: None,
            });
        }
    }

    current.push(file_segment);
    let file_type = inspect_entry_type(&current, diagnostic_path)?;
    if !file_type.is_file() && !file_type.is_symlink() {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::NotRegularFile,
            source: None,
        });
    }

    let canonical_target = if file_type.is_symlink() {
        canonicalize_symlink(&current, diagnostic_path)?
    } else {
        fs::canonicalize(&current)
            .map_err(|source| map_non_symlink_fs_error(diagnostic_path, source))?
    };

    verify_canonical_in_bundle_markdown_file(root, &canonical_target, diagnostic_path)?;
    Ok(canonical_target)
}

fn inspect_entry_type(
    path: &Path,
    diagnostic_path: &Path,
) -> Result<fs::FileType, OperationalError> {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type())
        .map_err(|source| map_non_symlink_fs_error(diagnostic_path, source))
}

fn map_non_symlink_fs_error(diagnostic_path: &Path, source: io::Error) -> OperationalError {
    if source.kind() == io::ErrorKind::NotFound {
        OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::TargetNotFound,
            source: Some(source),
        }
    } else {
        OperationalError::EntryUnreadable {
            path: diagnostic_path.to_path_buf(),
            source,
        }
    }
}

fn canonicalize_symlink(
    link_path: &Path,
    diagnostic_path: &Path,
) -> Result<PathBuf, OperationalError> {
    fs::canonicalize(link_path).map_err(|source| OperationalError::WriteTargetRejected {
        path: diagnostic_path.to_path_buf(),
        reason: WritePathRejection::UnresolvableTarget,
        source: Some(source),
    })
}

fn verify_canonical_in_bundle_dir(
    root: &BundleRoot,
    canonical_dir: &Path,
    diagnostic_path: &Path,
) -> Result<(), OperationalError> {
    verify_canonical_containment_and_no_dots(root, canonical_dir, diagnostic_path)?;
    let target_type = inspect_entry_type(canonical_dir, diagnostic_path)?;
    if !target_type.is_dir() {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::TargetNotFound,
            source: None,
        });
    }
    Ok(())
}

fn verify_canonical_in_bundle_markdown_file(
    root: &BundleRoot,
    canonical_target: &Path,
    diagnostic_path: &Path,
) -> Result<(), OperationalError> {
    let last_segment =
        verify_canonical_containment_and_no_dots(root, canonical_target, diagnostic_path)?;
    let target_type = inspect_entry_type(canonical_target, diagnostic_path)?;
    if !target_type.is_file() {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::NotRegularFile,
            source: None,
        });
    }
    let Some(file_name) = last_segment else {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::NotRegularFile,
            source: None,
        });
    };
    if !is_markdown_path(file_name) {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::NotMarkdown,
            source: None,
        });
    }
    Ok(())
}

fn verify_canonical_containment_and_no_dots<'a>(
    root: &BundleRoot,
    canonical_target: &'a Path,
    diagnostic_path: &Path,
) -> Result<Option<&'a str>, OperationalError> {
    if !root.contains(canonical_target) {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::OutsideBundleRoot,
            source: None,
        });
    }
    let Ok(relative) = root.strip_canonical_root(canonical_target) else {
        return Err(OperationalError::WriteTargetRejected {
            path: diagnostic_path.to_path_buf(),
            reason: WritePathRejection::OutsideBundleRoot,
            source: None,
        });
    };

    let mut last_segment: Option<&'a str> = None;
    for component in relative.components() {
        match component {
            Component::Normal(segment) => {
                let Some(name) = segment.to_str() else {
                    return Err(OperationalError::WriteTargetRejected {
                        path: diagnostic_path.to_path_buf(),
                        reason: WritePathRejection::InvalidRelativePath,
                        source: None,
                    });
                };
                if name.starts_with('.') {
                    return Err(OperationalError::WriteTargetRejected {
                        path: diagnostic_path.to_path_buf(),
                        reason: WritePathRejection::DotPath,
                        source: None,
                    });
                }
                last_segment = Some(name);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(OperationalError::WriteTargetRejected {
                    path: diagnostic_path.to_path_buf(),
                    reason: WritePathRejection::OutsideBundleRoot,
                    source: None,
                });
            }
        }
    }

    Ok(last_segment)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{BundleMarkdownPath, BundleWriteError, WriteOutcome, write_formatted_bundle_with};
    use crate::bundle::error::{OperationalError, WritePathRejection};
    use crate::bundle::root::BundleRoot;
    use crate::core::bundle_format::{FormattedBundle, FormattedFile};
    use crate::core::frontmatter_format::{FormatError, FormatErrorCause};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "okfq-writer-unit-{label}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("temp dir creatable");
            Self(path)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepts_valid_normalized_bundle_relative_markdown_paths() {
        for raw in [
            "index.md",
            "log.md",
            "README.md",
            "concepts/metric.md",
            "dir.with.dots/file.v2.md",
            "a/b/c/note.md",
            "concepts/\u{65e5}\u{672c}\u{8a9e}.md",
        ] {
            let parsed = BundleMarkdownPath::parse(raw).expect("valid path must parse");
            assert_eq!(parsed.as_str(), raw);
            assert_eq!(parsed.as_ref(), raw);
            assert_eq!(parsed.to_string(), raw);
        }
    }

    #[test]
    fn rejects_invalid_dot_path_traversal_and_non_markdown_paths() {
        let cases = [
            ("", WritePathRejection::InvalidRelativePath),
            ("/", WritePathRejection::InvalidRelativePath),
            ("/index.md", WritePathRejection::InvalidRelativePath),
            ("a/b.md/", WritePathRejection::InvalidRelativePath),
            ("a//b.md", WritePathRejection::InvalidRelativePath),
            ("./index.md", WritePathRejection::InvalidRelativePath),
            ("a/./b.md", WritePathRejection::InvalidRelativePath),
            ("../outside.md", WritePathRejection::InvalidRelativePath),
            ("a/../b.md", WritePathRejection::InvalidRelativePath),
            ("a\0b.md", WritePathRejection::InvalidRelativePath),
            (".hidden.md", WritePathRejection::DotPath),
            (".md", WritePathRejection::DotPath),
            (".hidden/note.md", WritePathRejection::DotPath),
            ("sub/.hidden/note.md", WritePathRejection::DotPath),
            ("sub/.md", WritePathRejection::DotPath),
            ("assets/diagram.svg", WritePathRejection::NotMarkdown),
            ("assets/UPPER.MD", WritePathRejection::NotMarkdown),
            ("README", WritePathRejection::NotMarkdown),
            ("notes.md.bak", WritePathRejection::NotMarkdown),
            ("note.md ", WritePathRejection::NotMarkdown),
        ];

        for (raw, expected_reason) in cases {
            let err = BundleMarkdownPath::parse(raw).expect_err("invalid path must be rejected");
            assert_eq!(err.path(), Path::new(raw));
            match err {
                OperationalError::WriteTargetRejected { reason, source, .. } => {
                    assert_eq!(reason, expected_reason, "for input {raw:?}");
                    assert!(source.is_none());
                }
                other => panic!("expected WriteTargetRejected for {raw:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn write_formatted_bundle_with_skips_writes_when_errors_present_and_reports_already_written_on_failure()
     {
        let temp = TempDirGuard::new("partial-write");
        fs::write(temp.0.join("a.md"), "#   A\n").expect("a.md writable");
        fs::write(temp.0.join("b.md"), "#   B\n").expect("b.md writable");
        fs::write(temp.0.join("c.md"), "#   C\n").expect("c.md writable");
        let root = BundleRoot::new(&temp.0).expect("root must validate");

        // 1. Any FormatError short-circuits before calling the writer closure at all.
        let with_error = FormattedBundle {
            files: vec![FormattedFile {
                path: "a.md".to_owned(),
                content: "# A\n".to_owned(),
                changed: true,
                first_difference: None,
            }],
            errors: vec![FormatError::new(
                "broken.md",
                FormatErrorCause::UnclosedDelimiter,
            )],
        };
        let mut called = 0usize;
        let written = write_formatted_bundle_with(&root, &with_error, |_, _, _| {
            called += 1;
            Ok(WriteOutcome::Written)
        })
        .expect("errors must short-circuit without failing");
        assert!(written.is_empty());
        assert_eq!(called, 0);

        // 2. Injected write failure after first file aborts remaining writes and names already-written files.
        let all_valid = FormattedBundle {
            files: vec![
                FormattedFile {
                    path: "a.md".to_owned(),
                    content: "# A\n".to_owned(),
                    changed: true,
                    first_difference: None,
                },
                FormattedFile {
                    path: "b.md".to_owned(),
                    content: "# B\n".to_owned(),
                    changed: true,
                    first_difference: None,
                },
                FormattedFile {
                    path: "c.md".to_owned(),
                    content: "# C\n".to_owned(),
                    changed: true,
                    first_difference: None,
                },
            ],
            errors: Vec::new(),
        };
        let mut visited = Vec::new();
        let err: BundleWriteError = write_formatted_bundle_with(&root, &all_valid, |r, p, _| {
            visited.push(p.as_str().to_owned());
            if p.as_str() == "b.md" {
                Err(OperationalError::FileUnwritable {
                    path: r.diagnostic_path(Some(p.as_str())),
                    source: io::Error::new(io::ErrorKind::PermissionDenied, "injected failure"),
                })
            } else {
                Ok(WriteOutcome::Written)
            }
        })
        .expect_err("second file failure must return BundleWriteError");

        assert_eq!(visited, vec!["a.md".to_owned(), "b.md".to_owned()]);
        assert_eq!(err.already_written(), &["a.md".to_owned()]);
        assert_eq!(err.path(), temp.0.join("b.md").as_path());
        assert!(matches!(
            err.error(),
            OperationalError::FileUnwritable { .. }
        ));
        assert!(err.source().is_some());
        let rendered = err.to_string();
        assert!(rendered.contains(&temp.0.join("b.md").display().to_string()));
        assert!(rendered.contains("(already written: a.md)"));

        // 3. Failure on the very first file has empty already_written and omits the parenthetical.
        let first_err = write_formatted_bundle_with(&root, &all_valid, |r, p, _| {
            Err(OperationalError::FileUnwritable {
                path: r.diagnostic_path(Some(p.as_str())),
                source: io::Error::new(io::ErrorKind::PermissionDenied, "first failed"),
            })
        })
        .expect_err("first file failure must return BundleWriteError");
        assert!(first_err.already_written().is_empty());
        assert!(!first_err.to_string().contains("already written"));
    }
}
