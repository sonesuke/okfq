//! Typed errors of the Tantivy BM25 search index engine (`docs/rules/explicit-error-handling.md`).

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use etcetera::HomeDirError;
use tantivy::TantivyError;

/// Reason a platform cache directory, cache index parent, per-bundle index directory, or an
/// entry inside it was rejected by the index-directory isolation boundary
/// (`docs/rules/bundle-root-path-isolation.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IndexPathRejection {
    /// The supplied cache root path is empty, relative, or contains `..` traversal components.
    InvalidCacheRoot,
    /// The cache index parent, per-bundle index directory, or an entry inside it resolves outside
    /// the resolved cache index root.
    EscapesCacheRoot,
    /// The cache index parent, per-bundle index directory, or an entry inside it is a symbolic
    /// link (disallowed so index operations cannot escape or alias outside the per-bundle index
    /// directory).
    SymlinkNotAllowed,
    /// A symbolic link encountered while validating the cache or index directory could not be
    /// canonicalized (such as a dangling link or symbolic link loop).
    UnresolvableSymlink,
    /// The resolved cache index parent or per-bundle index directory overlaps the canonical
    /// bundle root.
    OverlapsBundleRoot,
}

impl fmt::Display for IndexPathRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCacheRoot => {
                f.write_str("cache root path must be a normalized absolute directory path")
            }
            Self::EscapesCacheRoot => {
                f.write_str("path resolves outside the resolved cache index root")
            }
            Self::SymlinkNotAllowed => {
                f.write_str("symbolic links are not permitted in the index directory hierarchy")
            }
            Self::UnresolvableSymlink => f.write_str("symbolic link could not be canonicalized"),
            Self::OverlapsBundleRoot => {
                f.write_str("index directory overlaps the canonical bundle root")
            }
        }
    }
}

/// Operational or data-integrity failure while resolving the platform cache directory, verifying
/// index-directory path containment, initializing tokenizers, reading or writing index metadata,
/// building a Tantivy index, opening an index read-only, or running BM25 search
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`,
/// `docs/rules/explicit-error-handling.md`).
///
/// Every path-scoped variant retains the failing index directory (or file) path and, where an
/// underlying cause exists, exposes it through [`Error::source`].
#[derive(Debug)]
pub enum IndexError {
    /// The platform cache directory could not be determined via `etcetera` (for example, the
    /// user's home directory is unavailable).
    CacheDirUnavailable {
        /// Underlying home-directory resolution error reported by `etcetera`.
        source: HomeDirError,
    },
    /// The cache root, cache index parent, per-bundle index directory, or an entry inside it
    /// violated the index-directory isolation boundary
    /// (`docs/rules/bundle-root-path-isolation.md`).
    BoundaryViolation {
        /// Failing cache or index directory (or entry) path.
        path: PathBuf,
        /// Specific boundary rule that rejected the path.
        reason: IndexPathRejection,
        /// Underlying I/O error when canonicalizing a symbolic link failed.
        source: Option<io::Error>,
    },
    /// Initializing the Japanese (schema slot `"vaporetto"`) or English (`"en_stem"`) tokenizer
    /// failed.
    TokenizerInit {
        /// Registered tokenizer identifier that failed to initialize (`"vaporetto"` or
        /// `"en_stem"`).
        tokenizer: &'static str,
        /// Human-readable diagnostic describing the initialization failure.
        message: String,
    },
    /// The caller-supplied index path exists on disk but is not a directory.
    NotADirectory {
        /// Failing index directory path as supplied by the caller.
        path: PathBuf,
    },
    /// The caller-supplied index directory does not exist when attempting to build an index.
    DirectoryNotFound {
        /// Failing index directory path as supplied by the caller.
        path: PathBuf,
    },
    /// Attempted to create a fresh index inside a directory that already contains an index.
    IndexAlreadyExists {
        /// Failing index directory path as supplied by the caller.
        path: PathBuf,
    },
    /// Filesystem I/O failure while inspecting, opening, reading, or writing the index directory.
    Io {
        /// Failing index directory or file path.
        path: PathBuf,
        /// Short description of the index operation that failed.
        operation: &'static str,
        /// Underlying filesystem I/O error.
        source: io::Error,
    },
    /// The persisted index schema version, tokenizer signature, or Tantivy schema fields do not
    /// match the current `okfq` index format.
    IncompatibleSchema {
        /// Failing index directory path.
        path: PathBuf,
        /// Schema version expected by this build of `okfq`.
        expected_version: u32,
        /// Schema version found in the index metadata, if it could be parsed.
        found_version: Option<u32>,
        /// Human-readable detail describing the incompatibility.
        detail: String,
    },
    /// The persisted freshness metadata (`okfq-index-meta.json`) is missing alongside an existing
    /// Tantivy index, present without a Tantivy index, or malformed.
    CorruptMetadata {
        /// Failing index directory or metadata file path.
        path: PathBuf,
        /// Human-readable detail describing the metadata corruption.
        detail: String,
    },
    /// A stored document retrieved from the Tantivy doc store is missing required fields or has
    /// malformed stored passage data.
    CorruptDocument {
        /// Failing index directory path.
        path: PathBuf,
        /// Human-readable detail describing the document corruption.
        detail: String,
    },
    /// A Tantivy index read, write, commit, or search operation failed.
    Tantivy {
        /// Failing index directory path.
        path: PathBuf,
        /// Short description of the Tantivy operation that failed.
        operation: &'static str,
        /// Underlying Tantivy error.
        source: TantivyError,
    },
}

impl IndexError {
    /// Returns the failing filesystem path retained by this error, or `None` for path-independent
    /// cache-resolution or tokenizer initialization errors.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::CacheDirUnavailable { .. } | Self::TokenizerInit { .. } => None,
            Self::BoundaryViolation { path, .. }
            | Self::NotADirectory { path }
            | Self::DirectoryNotFound { path }
            | Self::IndexAlreadyExists { path }
            | Self::Io { path, .. }
            | Self::IncompatibleSchema { path, .. }
            | Self::CorruptMetadata { path, .. }
            | Self::CorruptDocument { path, .. }
            | Self::Tantivy { path, .. } => Some(path.as_path()),
        }
    }

    /// Returns `true` when this error indicates incompatible or corrupt on-disk index data that
    /// `okfq index` should treat as stale and rebuild from scratch (rather than an inaccessible
    /// filesystem/permission or path-boundary error).
    #[must_use]
    pub const fn is_rebuildable(&self) -> bool {
        match self {
            Self::IncompatibleSchema { .. }
            | Self::CorruptMetadata { .. }
            | Self::CorruptDocument { .. } => true,
            Self::Tantivy { source, .. } => matches!(
                source,
                TantivyError::DataCorruption(_)
                    | TantivyError::IncompatibleIndex(_)
                    | TantivyError::SchemaError(_)
                    | TantivyError::InvalidArgument(_)
            ),
            Self::CacheDirUnavailable { .. }
            | Self::BoundaryViolation { .. }
            | Self::TokenizerInit { .. }
            | Self::NotADirectory { .. }
            | Self::DirectoryNotFound { .. }
            | Self::IndexAlreadyExists { .. }
            | Self::Io { .. } => false,
        }
    }
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CacheDirUnavailable { source } => {
                write!(
                    f,
                    "cannot determine platform cache directory for search index: {source}"
                )
            }
            Self::BoundaryViolation {
                path,
                reason,
                source: Some(source),
            } => write!(
                f,
                "refused to access index path '{}': {reason}: {source}",
                path.display()
            ),
            Self::BoundaryViolation {
                path,
                reason,
                source: None,
            } => write!(
                f,
                "refused to access index path '{}': {reason}",
                path.display()
            ),
            Self::TokenizerInit { tokenizer, message } => {
                write!(f, "failed to initialize '{tokenizer}' tokenizer: {message}")
            }
            Self::NotADirectory { path } => {
                write!(f, "index path '{}' is not a directory", path.display())
            }
            Self::DirectoryNotFound { path } => {
                write!(f, "index directory '{}' does not exist", path.display())
            }
            Self::IndexAlreadyExists { path } => {
                write!(
                    f,
                    "index directory '{}' already contains an existing index",
                    path.display()
                )
            }
            Self::Io {
                path,
                operation,
                source,
            } => write!(f, "failed to {operation} at '{}': {source}", path.display()),
            Self::IncompatibleSchema {
                path,
                expected_version,
                found_version: Some(found),
                detail,
            } => write!(
                f,
                "incompatible search index schema at '{}' (expected version {expected_version}, found {found}): {detail}",
                path.display()
            ),
            Self::IncompatibleSchema {
                path,
                expected_version,
                found_version: None,
                detail,
            } => write!(
                f,
                "incompatible search index schema at '{}' (expected version {expected_version}): {detail}",
                path.display()
            ),
            Self::CorruptMetadata { path, detail } => write!(
                f,
                "corrupt search index metadata at '{}': {detail}",
                path.display()
            ),
            Self::CorruptDocument { path, detail } => write!(
                f,
                "corrupt search index document at '{}': {detail}",
                path.display()
            ),
            Self::Tantivy {
                path,
                operation,
                source,
            } => write!(f, "failed to {operation} at '{}': {source}", path.display()),
        }
    }
}

impl Error for IndexError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CacheDirUnavailable { source } => Some(source),
            Self::BoundaryViolation { source, .. } => {
                source.as_ref().map(|err| err as &(dyn Error + 'static))
            }
            Self::Io { source, .. } => Some(source),
            Self::Tantivy { source, .. } => Some(source),
            Self::TokenizerInit { .. }
            | Self::NotADirectory { .. }
            | Self::DirectoryNotFound { .. }
            | Self::IndexAlreadyExists { .. }
            | Self::IncompatibleSchema { .. }
            | Self::CorruptMetadata { .. }
            | Self::CorruptDocument { .. } => None,
        }
    }
}
