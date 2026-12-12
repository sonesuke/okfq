//! Bundle-confined writer for overwriting validated existing in-bundle `.md` files in `format`
//! write mode (`docs/designs/pure-core-and-io-separation.md`,
//! `docs/designs/bundle-root-path-isolation.md`, `REQ-FMT-04`, `REQ-FMT-07`).
//!
//! This module is the only place in `okfq` permitted to write to the bundle filesystem and is
//! invoked exclusively by `okfq format` in `write` mode (`--check` absent). It never creates new
//! files or directories, never deletes or renames entries, never modifies permissions, never
//! writes to dot-paths, non-`.md` assets, or external-target symbolic links, and never touches
//! files whose existing bytes already match the formatted content.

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

/// Writes every changed file in `formatted` under `root` in deterministic sorted bundle-relative
/// path order, leaving unchanged files and files with [`crate::FormatError`] untouched
/// (`REQ-FMT-04`, `REQ-FMT-07`).
///
/// Returns the bundle-relative paths of files actually overwritten on disk.
///
/// # Errors
///
/// Returns a typed [`OperationalError`] retaining the failing path and underlying cause on any
/// boundary rejection or filesystem I/O failure.
pub fn write_formatted_bundle(
    root: &BundleRoot,
    formatted: &FormattedBundle,
) -> Result<Vec<String>, OperationalError> {
    let mut written = Vec::new();
    for file in formatted.changed_files() {
        let path = BundleMarkdownPath::parse_under_root(root, &file.path)?;
        if write_markdown_file(root, &path, &file.content)? == WriteOutcome::Written {
            written.push(file.path.clone());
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
    use std::path::Path;

    use super::BundleMarkdownPath;
    use crate::bundle::error::{OperationalError, WritePathRejection};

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
}
