//! Typed operational errors of the bundle filesystem adapter.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::Utf8Error;

/// Kind of existing filesystem entry found where the `--bundle path` directory was expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotDirectoryKind {
    /// The path exists and is a regular file.
    File,
    /// The path exists but is neither a directory nor a regular file.
    Other,
}

impl fmt::Display for NotDirectoryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File => f.write_str("a regular file"),
            Self::Other => f.write_str("an entry that is not a directory"),
        }
    }
}

/// Reason a write target was rejected by the bundle-confined Markdown writer
/// (`docs/designs/bundle-root-path-isolation.md`, `REQ-FMT-07`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WritePathRejection {
    /// Path is empty, contains empty or NUL segments, or contains root, prefix, `.`, or `..`
    /// traversal components.
    InvalidRelativePath,
    /// Path (or its canonical target inside the bundle root) contains a dot-path segment.
    DotPath,
    /// Path (or its canonical target) does not end with exact case-sensitive `.md`.
    NotMarkdown,
    /// Target does not exist (the writer only overwrites existing files and never creates files).
    TargetNotFound,
    /// Target (or its canonical target) is not a regular file.
    NotRegularFile,
    /// Target or an ancestor symbolic link resolved outside the canonical bundle root.
    OutsideBundleRoot,
    /// Target or an ancestor symbolic link could not be canonicalized (such as a dangling link or
    /// symbolic link loop).
    UnresolvableTarget,
}

impl fmt::Display for WritePathRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRelativePath => {
                f.write_str("path is not a valid normalized bundle-relative path")
            }
            Self::DotPath => f.write_str("dot-paths are excluded from bundle writes"),
            Self::NotMarkdown => f.write_str("only in-bundle .md files may be written"),
            Self::TargetNotFound => {
                f.write_str("target file does not exist (writer never creates new files)")
            }
            Self::NotRegularFile => f.write_str("target is not a regular file"),
            Self::OutsideBundleRoot => {
                f.write_str("target resolves outside the canonical bundle root")
            }
            Self::UnresolvableTarget => {
                f.write_str("target symbolic link could not be resolved inside the bundle root")
            }
        }
    }
}

/// Operational failure while validating the `--bundle path`, loading a bundle, or writing a
/// formatted in-bundle Markdown file on the local filesystem (`REQ-DL-01`, `REQ-DL-05`,
/// `REQ-FMT-01`, `REQ-FMT-06`, `REQ-FMT-07`).
///
/// Operational errors are distinct from bundle findings such as [`crate::DeadLinkFinding`],
/// [`crate::ValidationFinding`], and [`crate::FormatError`]: every variant retains the failing
/// filesystem path and, where an underlying cause exists, that cause.
#[derive(Debug)]
pub enum OperationalError {
    /// The `--bundle path` does not exist on the local filesystem.
    BundleRootNotFound {
        /// The `--bundle path` exactly as supplied by the caller.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
    /// The `--bundle path` exists but is not a directory.
    BundleRootNotDirectory {
        /// The `--bundle path` exactly as supplied by the caller.
        path: PathBuf,
        /// Kind of entry found instead of a directory.
        found: NotDirectoryKind,
    },
    /// The `--bundle path` exists but could not be inspected, resolved, or read.
    BundleRootUnreadable {
        /// The `--bundle path` exactly as supplied by the caller.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
    /// A subdirectory under the bundle root could not be listed or resolved.
    DirectoryUnreadable {
        /// Path of the directory that could not be read, rooted at the caller-supplied `--bundle path`.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
    /// A directory entry under the bundle root could not be inspected with `symlink_metadata`.
    EntryUnreadable {
        /// Path of the entry that could not be inspected, rooted at the caller-supplied `--bundle path`.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
    /// An in-bundle `.md` file or bundle-root `.schema/*.json` file could not be read.
    FileUnreadable {
        /// Path of the file that could not be read, rooted at the caller-supplied `--bundle path`.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
    /// An in-bundle `.md` file or bundle-root `.schema/*.json` file is not valid UTF-8.
    FileNotUtf8 {
        /// Path of the file that is not valid UTF-8, rooted at the caller-supplied `--bundle path`.
        path: PathBuf,
        /// Underlying UTF-8 decoding error.
        source: Utf8Error,
    },
    /// A write target violated the bundle-confined `.md` write boundary
    /// (`docs/designs/bundle-root-path-isolation.md`, `REQ-FMT-07`).
    WriteTargetRejected {
        /// Failing path (rooted at the caller-supplied `--bundle path` when associated with a
        /// [`crate::BundleRoot`], or the raw candidate path during lexical validation).
        path: PathBuf,
        /// Specific boundary rule that rejected the target.
        reason: WritePathRejection,
        /// Underlying I/O error when target inspection or canonicalization failed.
        source: Option<io::Error>,
    },
    /// An existing validated in-bundle `.md` file could not be written.
    FileUnwritable {
        /// Path of the file that could not be written, rooted at the caller-supplied `--bundle path`.
        path: PathBuf,
        /// Underlying I/O error reported by the filesystem.
        source: io::Error,
    },
}

impl OperationalError {
    /// Returns the failing filesystem path retained by this error.
    ///
    /// For bundle-root errors this is the `--bundle path` exactly as supplied by the caller; for
    /// subdirectory and file errors it is the failing path rooted at the caller-supplied
    /// `--bundle path`.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::BundleRootNotFound { path, .. }
            | Self::BundleRootNotDirectory { path, .. }
            | Self::BundleRootUnreadable { path, .. }
            | Self::DirectoryUnreadable { path, .. }
            | Self::EntryUnreadable { path, .. }
            | Self::FileUnreadable { path, .. }
            | Self::FileNotUtf8 { path, .. }
            | Self::WriteTargetRejected { path, .. }
            | Self::FileUnwritable { path, .. } => path,
        }
    }
}

impl fmt::Display for OperationalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BundleRootNotFound { path, source } => write!(
                f,
                "--bundle path '{}' does not exist: {source}",
                path.display()
            ),
            Self::BundleRootNotDirectory { path, found } => write!(
                f,
                "--bundle path '{}' is not a directory (found {found})",
                path.display()
            ),
            Self::BundleRootUnreadable { path, source } => write!(
                f,
                "--bundle path '{}' could not be read or resolved: {source}",
                path.display()
            ),
            Self::DirectoryUnreadable { path, source } => {
                write!(f, "cannot read directory '{}': {source}", path.display())
            }
            Self::EntryUnreadable { path, source } => write!(
                f,
                "cannot inspect directory entry '{}': {source}",
                path.display()
            ),
            Self::FileUnreadable { path, source } => {
                write!(f, "cannot read file '{}': {source}", path.display())
            }
            Self::FileNotUtf8 { path, source } => {
                write!(f, "file '{}' is not valid UTF-8: {source}", path.display())
            }
            Self::WriteTargetRejected {
                path,
                reason,
                source: Some(source),
            } => write!(
                f,
                "refused to write '{}': {reason}: {source}",
                path.display()
            ),
            Self::WriteTargetRejected {
                path,
                reason,
                source: None,
            } => write!(f, "refused to write '{}': {reason}", path.display()),
            Self::FileUnwritable { path, source } => write!(
                f,
                "cannot write Markdown file '{}': {source}",
                path.display()
            ),
        }
    }
}

impl Error for OperationalError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::BundleRootNotFound { source, .. }
            | Self::BundleRootUnreadable { source, .. }
            | Self::DirectoryUnreadable { source, .. }
            | Self::EntryUnreadable { source, .. }
            | Self::FileUnreadable { source, .. }
            | Self::FileUnwritable { source, .. } => Some(source),
            Self::FileNotUtf8 { source, .. } => Some(source),
            Self::WriteTargetRejected { source, .. } => {
                source.as_ref().map(|err| err as &(dyn Error + 'static))
            }
            Self::BundleRootNotDirectory { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::str;

    use super::{NotDirectoryKind, OperationalError, WritePathRejection};

    #[test]
    fn all_variants_retain_path_display_context_and_source() {
        let invalid_bytes = vec![0xff_u8];
        let utf8_err = str::from_utf8(&invalid_bytes).expect_err("invalid UTF-8");
        let io_err = || io::Error::new(io::ErrorKind::PermissionDenied, "permission denied");

        let cases = [
            (
                OperationalError::BundleRootNotFound {
                    path: PathBuf::from("./missing"),
                    source: io::Error::new(io::ErrorKind::NotFound, "not found"),
                },
                "./missing",
                true,
            ),
            (
                OperationalError::BundleRootNotDirectory {
                    path: PathBuf::from("./README.md"),
                    found: NotDirectoryKind::File,
                },
                "./README.md",
                false,
            ),
            (
                OperationalError::BundleRootNotDirectory {
                    path: PathBuf::from("./pipe"),
                    found: NotDirectoryKind::Other,
                },
                "./pipe",
                false,
            ),
            (
                OperationalError::BundleRootUnreadable {
                    path: PathBuf::from("./locked"),
                    source: io_err(),
                },
                "./locked",
                true,
            ),
            (
                OperationalError::DirectoryUnreadable {
                    path: PathBuf::from("./docs/sub"),
                    source: io_err(),
                },
                "./docs/sub",
                true,
            ),
            (
                OperationalError::EntryUnreadable {
                    path: PathBuf::from("./docs/entry"),
                    source: io_err(),
                },
                "./docs/entry",
                true,
            ),
            (
                OperationalError::FileUnreadable {
                    path: PathBuf::from("./docs/note.md"),
                    source: io_err(),
                },
                "./docs/note.md",
                true,
            ),
            (
                OperationalError::FileUnreadable {
                    path: PathBuf::from("./docs/.schema/metric.json"),
                    source: io_err(),
                },
                "./docs/.schema/metric.json",
                true,
            ),
            (
                OperationalError::FileNotUtf8 {
                    path: PathBuf::from("./docs/bad.md"),
                    source: utf8_err,
                },
                "./docs/bad.md",
                true,
            ),
            (
                OperationalError::FileNotUtf8 {
                    path: PathBuf::from("./docs/.schema/bad.json"),
                    source: utf8_err,
                },
                "./docs/.schema/bad.json",
                true,
            ),
            (
                OperationalError::WriteTargetRejected {
                    path: PathBuf::from("./docs/.hidden/note.md"),
                    reason: WritePathRejection::DotPath,
                    source: None,
                },
                "./docs/.hidden/note.md",
                false,
            ),
            (
                OperationalError::WriteTargetRejected {
                    path: PathBuf::from("./docs/dangling.md"),
                    reason: WritePathRejection::UnresolvableTarget,
                    source: Some(io::Error::new(io::ErrorKind::NotFound, "dangling")),
                },
                "./docs/dangling.md",
                true,
            ),
            (
                OperationalError::FileUnwritable {
                    path: PathBuf::from("./docs/readonly.md"),
                    source: io_err(),
                },
                "./docs/readonly.md",
                true,
            ),
        ];

        for (error, expected_path, has_source) in cases {
            assert_eq!(error.path(), Path::new(expected_path));
            let rendered = error.to_string();
            assert!(
                rendered.contains(expected_path),
                "display '{rendered}' must include '{expected_path}'"
            );
            assert_eq!(error.source().is_some(), has_source);
        }

        // Cover every WritePathRejection display message.
        for reason in [
            WritePathRejection::InvalidRelativePath,
            WritePathRejection::DotPath,
            WritePathRejection::NotMarkdown,
            WritePathRejection::TargetNotFound,
            WritePathRejection::NotRegularFile,
            WritePathRejection::OutsideBundleRoot,
            WritePathRejection::UnresolvableTarget,
        ] {
            assert!(!reason.to_string().is_empty());
        }
    }
}
