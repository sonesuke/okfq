//! Validated canonical bundle root.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::bundle::error::{NotDirectoryKind, OperationalError};

/// A `--bundle path` validated to exist, be a directory, and resolve to a canonical path.
///
/// A `BundleRoot` can only be constructed through [`BundleRoot::new`], so every bundle traversal
/// and loading function that accepts `&BundleRoot` operates on a verified canonical root directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleRoot {
    input_path: PathBuf,
    canonical_path: PathBuf,
}

impl BundleRoot {
    /// Validates `input_path` as a bundle root.
    ///
    /// Returns [`OperationalError::BundleRootNotFound`] when the path does not exist,
    /// [`OperationalError::BundleRootNotDirectory`] when it exists but is not a directory, and
    /// [`OperationalError::BundleRootUnreadable`] when it cannot be inspected or resolved through
    /// `std::fs::canonicalize`. Every error retains `input_path` exactly as supplied.
    pub fn new(input_path: impl AsRef<Path>) -> Result<Self, OperationalError> {
        let input_path = input_path.as_ref().to_path_buf();

        let metadata = fs::metadata(&input_path).map_err(|source| {
            if source.kind() == io::ErrorKind::NotFound {
                OperationalError::BundleRootNotFound {
                    path: input_path.clone(),
                    source,
                }
            } else {
                OperationalError::BundleRootUnreadable {
                    path: input_path.clone(),
                    source,
                }
            }
        })?;

        if !metadata.is_dir() {
            let found = if metadata.is_file() {
                NotDirectoryKind::File
            } else {
                NotDirectoryKind::Other
            };
            return Err(OperationalError::BundleRootNotDirectory {
                path: input_path,
                found,
            });
        }

        let canonical_path = fs::canonicalize(&input_path).map_err(|source| {
            OperationalError::BundleRootUnreadable {
                path: input_path.clone(),
                source,
            }
        })?;

        Ok(Self {
            input_path,
            canonical_path,
        })
    }

    /// Returns the `--bundle path` exactly as supplied by the caller, for diagnostics.
    #[must_use]
    pub fn input_path(&self) -> &Path {
        &self.input_path
    }

    /// Returns the canonical absolute bundle root path used for containment checks.
    #[must_use]
    pub fn canonical_path(&self) -> &Path {
        &self.canonical_path
    }

    /// Returns `true` when `canonical_candidate` is the canonical bundle root or lies beneath it.
    pub(crate) fn contains(&self, canonical_candidate: &Path) -> bool {
        canonical_candidate.starts_with(&self.canonical_path)
    }

    /// Returns `canonical_candidate` relative to the canonical bundle root when it lies inside.
    pub(crate) fn strip_canonical_root<'a>(
        &self,
        canonical_candidate: &'a Path,
    ) -> Result<&'a Path, std::path::StripPrefixError> {
        canonical_candidate.strip_prefix(&self.canonical_path)
    }

    /// Formats a bundle-relative path under the caller-supplied `--bundle path` for diagnostics.
    pub(crate) fn diagnostic_path(&self, relative_path: Option<&str>) -> PathBuf {
        match relative_path {
            None => self.input_path.clone(),
            Some(rel) => self.input_path.join(rel),
        }
    }
}
