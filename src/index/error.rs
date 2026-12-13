//! Typed errors of the Tantivy BM25 search index engine (`docs/designs/explicit-error-handling.md`).

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use tantivy::TantivyError;

/// Operational or data-integrity failure while initializing tokenizers, reading or writing index
/// metadata, building a Tantivy index, opening an index read-only, or running BM25 search
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`,
/// `docs/designs/explicit-error-handling.md`).
///
/// Every path-scoped variant retains the failing index directory (or file) path and, where an
/// underlying cause exists, exposes it through [`Error::source`].
#[derive(Debug)]
pub enum IndexError {
    /// Initializing the embedded Japanese (`vaporetto`) or English (`en_stem`) tokenizer failed.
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
    /// tokenizer initialization errors.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::TokenizerInit { .. } => None,
            Self::NotADirectory { path }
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
    /// filesystem/permission error).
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
            Self::TokenizerInit { .. }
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
