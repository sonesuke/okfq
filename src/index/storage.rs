//! Dedicated index-directory I/O adapter with platform cache placement (`etcetera`),
//! deterministic `<bundle-key>` derivation, canonical containment verification, and scoped
//! per-bundle Tantivy index persistence (`docs/behaviors/build-index.md`,
//! `docs/behaviors/search.md`, `docs/use-cases/index-bundle.md` `REQ-IDX-04`,
//! `docs/rules/pure-core-and-io-separation.md`,
//! `docs/rules/bundle-root-path-isolation.md`).
//!
//! This module is the sole place in `okfq` permitted to resolve platform cache directories (via
//! `etcetera::app_strategy::choose_native_strategy`) and to create, replace, or remove Tantivy
//! index and freshness metadata files inside `<cache_dir>/index/<bundle-key>/`. It never creates,
//! modifies, or deletes any file or directory under `&BundleRoot` and never invokes
//! `std::fs::hard_link`, `std::fs::set_permissions`, or `std::env` directly.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::fs::{self, DirEntry};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use etcetera::app_strategy::{AppStrategy, AppStrategyArgs, choose_native_strategy};

use crate::bundle::BundleRoot;
use crate::core::{SearchDocument, UtcTimestamp, sha256_hex};
use crate::index::engine::{
    SearchHit, SearchIndex, build_index_with_context, open_index, open_index_with_tokenizers,
    read_index_metadata,
};
use crate::index::error::{IndexError, IndexPathRejection};
use crate::index::metadata::{INDEX_SCHEMA_VERSION, IndexMetadata, IndexState, compare_freshness};
use crate::index::tokenizer::SearchTokenizers;

const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// Length in lowercase hexadecimal characters of a derived `<bundle-key>` (`16` hex characters,
/// representing the leading 64 bits of the SHA-256 digest of the canonical bundle root path).
pub const BUNDLE_KEY_HEX_LEN: usize = 16;

/// Subdirectory name under the application cache root holding per-bundle index directories.
pub const INDEX_CACHE_SUBDIR: &str = "index";

const APP_TOP_LEVEL_DOMAIN: &str = "org";
const APP_AUTHOR: &str = "sonesuke";
const APP_NAME: &str = "okfq";

/// Derives the deterministic `<bundle-key>` for `root` as the first 16 lowercase hexadecimal
/// characters of the SHA-256 digest of `root.canonical_path()`'s OS bytes
/// (`docs/behaviors/build-index.md`, `docs/use-cases/index-bundle.md` `REQ-IDX-04`,
/// `docs/rules/bundle-root-path-isolation.md`).
///
/// This function is pure: it never reads any file or directory under `root`, never accesses
/// environment variables, and always returns a single 16-character lowercase `[0-9a-f]` path
/// segment free of path separators or traversal components.
#[must_use]
pub fn derive_bundle_key(root: &BundleRoot) -> String {
    let digest = sha256_hex(root.canonical_path().as_os_str().as_encoded_bytes());
    digest.chars().take(BUNDLE_KEY_HEX_LEN).collect()
}

/// Validated per-bundle search index directory under the platform cache directory
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`,
/// `docs/rules/bundle-root-path-isolation.md`).
///
/// Resolves `<cache_dir>/index/<bundle-key>/` where `<bundle-key>` is derived deterministically
/// from `&BundleRoot` via [`derive_bundle_key`].
///
/// - [`Self::for_bundle`], [`Self::new_in`], [`Self::read_metadata`], [`Self::open`],
///   [`Self::open_with_tokenizers`], and [`Self::search`] are strictly read-only and never
///   create, modify, or delete any filesystem entry.
/// - [`Self::build`], [`Self::build_with_tokenizers`], [`Self::sync`], [`Self::open_or_build`],
///   and [`Self::open_or_build_with_tokenizers`] create missing cache directories (when verified
///   disjoint from `&BundleRoot`), replace any existing index files strictly inside
///   `<cache_dir>/index/<bundle-key>/` when a build or rebuild is required, and write the fresh
///   Tantivy index and `okfq-index-meta.json` there without ever modifying `&BundleRoot` (and
///   performing zero writes when an existing valid index is already up to date).
/// - [`Self::remove`] deletes the verified non-symlink per-bundle index directory
///   `<cache_dir>/index/<bundle-key>/` if it exists, creating no cache directories and never
///   modifying `&BundleRoot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexDirectory {
    cache_dir: PathBuf,
    index_root: PathBuf,
    path: PathBuf,
    bundle_key: String,
    bundle_canonical_path: PathBuf,
}

impl IndexDirectory {
    /// Resolves the per-bundle index directory under the platform cache directory via `etcetera`
    /// (`choose_native_strategy` with `top_level_domain = "org"`, `author = "sonesuke"`,
    /// `app_name = "okfq"` -> `cache_dir()` joined with `index/<bundle-key>`).
    ///
    /// On Linux this honors `XDG_CACHE_HOME` (`$XDG_CACHE_HOME/okfq/index/<bundle-key>/`,
    /// defaulting to `~/.cache/okfq/index/<bundle-key>/`); on macOS this resolves to
    /// `~/Library/Caches/org.sonesuke.okfq/index/<bundle-key>/`.
    ///
    /// Strictly read-only: creates no directories on disk.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CacheDirUnavailable`] when `etcetera` cannot determine the home
    /// directory, [`IndexError::BoundaryViolation`] when the resolved cache index hierarchy
    /// violates symlink containment or overlaps `root`, [`IndexError::NotADirectory`] when an
    /// existing component is not a directory, or [`IndexError::Io`] on filesystem inspection
    /// failure.
    pub fn for_bundle(root: &BundleRoot) -> Result<Self, IndexError> {
        let cache_dir = resolve_platform_cache_dir()?;
        Self::new_in(&cache_dir, root)
    }

    /// Resolves the per-bundle index directory under an explicit application `cache_root`
    /// (`<cache_root>/index/<bundle-key>/`), accepting `&BundleRoot` for `<bundle-key>`
    /// derivation and overlap verification without consulting ambient environment variables.
    ///
    /// Strictly read-only: creates no directories on disk.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::BoundaryViolation`] when `cache_root` is empty, relative, contains
    /// `..` traversal components, escapes containment via symbolic links, or overlaps `root`;
    /// [`IndexError::NotADirectory`] when an existing component is not a directory; or
    /// [`IndexError::Io`] when existing paths cannot be inspected.
    pub fn new_in(cache_root: impl AsRef<Path>, root: &BundleRoot) -> Result<Self, IndexError> {
        let cache_dir = cache_root.as_ref().to_path_buf();
        validate_cache_root_lexically(&cache_dir)?;

        let bundle_key = derive_bundle_key(root);
        let index_root = cache_dir.join(INDEX_CACHE_SUBDIR);
        let path = index_root.join(&bundle_key);
        let directory = Self {
            cache_dir,
            index_root,
            path,
            bundle_key,
            bundle_canonical_path: root.canonical_path().to_path_buf(),
        };

        directory.validate_boundary_readonly()?;
        Ok(directory)
    }

    /// Returns the resolved per-bundle index directory path (`<cache_dir>/index/<bundle-key>`).
    #[must_use]
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    /// Returns the application cache directory path (`<cache_dir>`).
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        self.cache_dir.as_path()
    }

    /// Returns the cache index parent directory path (`<cache_dir>/index`).
    #[must_use]
    pub fn index_root(&self) -> &Path {
        self.index_root.as_path()
    }

    /// Returns the deterministic 16-character lowercase hexadecimal `<bundle-key>`.
    #[must_use]
    pub fn bundle_key(&self) -> &str {
        self.bundle_key.as_str()
    }

    /// Reads and validates persisted [`IndexMetadata`] from this index directory strictly
    /// read-only, without creating directories, loading Tantivy segments, or initializing the
    /// Vaporetto model.
    ///
    /// Returns `Ok(None)` when the per-bundle index directory does not exist or contains no
    /// index yet.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::BoundaryViolation`] on symlink escape or bundle-root overlap,
    /// [`IndexError::NotADirectory`] or [`IndexError::Io`] on inaccessible directories, or
    /// [`IndexError::CorruptMetadata`] when on-disk metadata is partial or malformed.
    pub fn read_metadata(&self) -> Result<Option<IndexMetadata>, IndexError> {
        let Some(canonical_dir) = self.validate_existing_index_dir_readonly()? else {
            return Ok(None);
        };
        verify_entries_contained(
            &canonical_dir,
            &canonical_dir,
            &self.path,
            &self.bundle_canonical_path,
        )?;
        read_index_metadata(&canonical_dir)
    }

    /// Opens an existing Tantivy search index in this directory strictly read-only (zero writes
    /// and zero lockfile creation), verifying directory containment, metadata, schema version,
    /// and tokenizer signature (`docs/behaviors/search.md`).
    ///
    /// Returns `Ok(None)` when the per-bundle index directory does not exist or contains no
    /// index yet.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when the directory violates path containment, is unreadable or not
    /// a directory, or contains corrupt or incompatible index data.
    pub fn open(&self) -> Result<Option<SearchIndex>, IndexError> {
        let Some(canonical_dir) = self.validate_existing_index_dir_readonly()? else {
            return Ok(None);
        };
        verify_entries_contained(
            &canonical_dir,
            &canonical_dir,
            &self.path,
            &self.bundle_canonical_path,
        )?;
        open_index(&canonical_dir)
    }

    /// Opens an existing Tantivy search index in this directory strictly read-only reusing
    /// caller-supplied `tokenizers` (avoiding repeated Vaporetto model loading without global
    /// mutable state).
    ///
    /// Returns `Ok(None)` when the per-bundle index directory does not exist or contains no
    /// index yet.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when the directory violates path containment, is unreadable or not
    /// a directory, or contains corrupt or incompatible index data.
    pub fn open_with_tokenizers(
        &self,
        tokenizers: &SearchTokenizers,
    ) -> Result<Option<SearchIndex>, IndexError> {
        let Some(canonical_dir) = self.validate_existing_index_dir_readonly()? else {
            return Ok(None);
        };
        verify_entries_contained(
            &canonical_dir,
            &canonical_dir,
            &self.path,
            &self.bundle_canonical_path,
        )?;
        open_index_with_tokenizers(&canonical_dir, tokenizers)
    }

    /// Convenience helper that opens the existing index in this directory strictly read-only and
    /// runs weighted BM25 search for `query` up to `limit` hits.
    ///
    /// Returns `Ok(None)` when no index exists yet for this bundle.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification, index opening, or search fails.
    pub fn search(&self, query: &str, limit: usize) -> Result<Option<Vec<SearchHit>>, IndexError> {
        let Some(index) = self.open()? else {
            return Ok(None);
        };
        index.search(query, limit).map(Some)
    }

    /// Creates the per-bundle index directory if missing, replaces any existing index strictly
    /// inside `<cache_dir>/index/<bundle-key>/`, and builds a fresh Tantivy index for `documents`
    /// (`docs/behaviors/build-index.md`, `docs/rules/bundle-root-path-isolation.md`).
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory
    /// cannot be created or written, tokenizer initialization fails, or Tantivy indexing fails.
    pub fn build(&self, documents: &[SearchDocument]) -> Result<IndexMetadata, IndexError> {
        let built_at = current_utc_timestamp_io(&self.path)?;
        self.build_at(documents, built_at)
    }

    /// Creates or replaces the per-bundle Tantivy index for `documents`, recording `built_at` as
    /// the last-built UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) and `&BundleRoot`'s canonical path in
    /// `okfq-index-meta.json` (`docs/behaviors/build-index.md`).
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory
    /// cannot be created or written, tokenizer initialization fails, or Tantivy indexing fails.
    pub fn build_at(
        &self,
        documents: &[SearchDocument],
        built_at: UtcTimestamp,
    ) -> Result<IndexMetadata, IndexError> {
        self.validate_boundary_readonly()?;
        let tokenizers = SearchTokenizers::new()?;
        self.build_with_tokenizers_at(documents, &tokenizers, built_at)
    }

    /// Creates or replaces the per-bundle Tantivy index for `documents` reusing caller-supplied
    /// `tokenizers` (avoiding repeated Vaporetto model initialization without global mutable
    /// state).
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory
    /// cannot be created or cleared, or Tantivy indexing fails.
    pub fn build_with_tokenizers(
        &self,
        documents: &[SearchDocument],
        tokenizers: &SearchTokenizers,
    ) -> Result<IndexMetadata, IndexError> {
        let built_at = current_utc_timestamp_io(&self.path)?;
        self.build_with_tokenizers_at(documents, tokenizers, built_at)
    }

    /// Creates or replaces the per-bundle Tantivy index for `documents` reusing caller-supplied
    /// `tokenizers` and recording explicit `built_at` UTC timestamp in `okfq-index-meta.json`.
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory
    /// cannot be created or cleared, or Tantivy indexing fails.
    pub fn build_with_tokenizers_at(
        &self,
        documents: &[SearchDocument],
        tokenizers: &SearchTokenizers,
        built_at: UtcTimestamp,
    ) -> Result<IndexMetadata, IndexError> {
        let canonical_dir = self.prepare_writable_index_dir()?;
        build_index_with_context(
            &canonical_dir,
            documents,
            tokenizers,
            Some(&self.bundle_canonical_path),
            Some(built_at),
        )
    }

    /// Synchronizes this per-bundle index directory against `documents` using the freshness rule
    /// of `okfq index` (`docs/behaviors/build-index.md`), distinguishing [`IndexState::Built`],
    /// [`IndexState::Rebuilt`], and [`IndexState::UpToDate`].
    ///
    /// - When no prior index exists (`read_metadata()` returns `Ok(None)`), builds a fresh index
    ///   and returns [`IndexState::Built`] (whether `force` is `false` or `true`).
    /// - When an existing index is stale or corrupt/incompatible (`is_rebuildable()`) or
    ///   `force == true`, rebuilds the index from scratch and returns [`IndexState::Rebuilt`].
    /// - When an existing valid index matches `documents` and `force == false`, performs zero
    ///   writes (without loading Tantivy segments or tokenizers) and returns
    ///   [`IndexState::UpToDate`].
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, or Tantivy indexing fails.
    pub fn sync(
        &self,
        documents: &[SearchDocument],
        force: bool,
    ) -> Result<(IndexMetadata, IndexState), IndexError> {
        match self.read_metadata() {
            Ok(None) => {
                let metadata = self.build(documents)?;
                Ok((metadata, IndexState::Built))
            }
            Ok(Some(metadata)) => {
                if force || !self.is_metadata_fresh(&metadata, documents) {
                    let rebuilt = self.build(documents)?;
                    Ok((rebuilt, IndexState::Rebuilt))
                } else {
                    Ok((metadata, IndexState::UpToDate))
                }
            }
            Err(error) if error.is_rebuildable() => {
                let rebuilt = self.build(documents)?;
                Ok((rebuilt, IndexState::Rebuilt))
            }
            Err(error) => Err(error),
        }
    }

    /// Synchronizes this per-bundle index directory against `documents` like [`Self::sync`],
    /// recording explicit `built_at` UTC timestamp whenever a build or rebuild occurs.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, or Tantivy indexing fails.
    pub fn sync_at(
        &self,
        documents: &[SearchDocument],
        force: bool,
        built_at: UtcTimestamp,
    ) -> Result<(IndexMetadata, IndexState), IndexError> {
        match self.read_metadata() {
            Ok(None) => {
                let metadata = self.build_at(documents, built_at)?;
                Ok((metadata, IndexState::Built))
            }
            Ok(Some(metadata)) => {
                if force || !self.is_metadata_fresh(&metadata, documents) {
                    let rebuilt = self.build_at(documents, built_at)?;
                    Ok((rebuilt, IndexState::Rebuilt))
                } else {
                    Ok((metadata, IndexState::UpToDate))
                }
            }
            Err(error) if error.is_rebuildable() => {
                let rebuilt = self.build_at(documents, built_at)?;
                Ok((rebuilt, IndexState::Rebuilt))
            }
            Err(error) => Err(error),
        }
    }

    /// Opens this per-bundle search index, automatically building or rebuilding it against
    /// `documents` when missing, stale, or corrupt/incompatible using the same freshness rule as
    /// `okfq index`, and leaving an already up-to-date index untouched (`docs/behaviors/search.md`).
    ///
    /// Never creates, modifies, or deletes any file or directory under `&BundleRoot`; writes occur
    /// exclusively inside `<cache_dir>/index/<bundle-key>/` and only when the state is
    /// [`IndexState::Built`] or [`IndexState::Rebuilt`].
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, tokenizer initialization fails, or
    /// Tantivy indexing/opening fails.
    pub fn open_or_build(
        &self,
        documents: &[SearchDocument],
    ) -> Result<(SearchIndex, IndexState), IndexError> {
        let plan = self.plan_auto_refresh(documents)?;
        let tokenizers = SearchTokenizers::new()?;
        self.execute_auto_refresh(plan, documents, &tokenizers, None)
    }

    /// Opens or automatically builds/rebuilds this per-bundle search index like
    /// [`Self::open_or_build`], recording explicit `built_at` UTC timestamp whenever a build or
    /// rebuild occurs.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, tokenizer initialization fails, or
    /// Tantivy indexing/opening fails.
    pub fn open_or_build_at(
        &self,
        documents: &[SearchDocument],
        built_at: UtcTimestamp,
    ) -> Result<(SearchIndex, IndexState), IndexError> {
        let plan = self.plan_auto_refresh(documents)?;
        let tokenizers = SearchTokenizers::new()?;
        self.execute_auto_refresh(plan, documents, &tokenizers, Some(built_at))
    }

    /// Opens or automatically builds/rebuilds this per-bundle search index like
    /// [`Self::open_or_build`], reusing caller-supplied `tokenizers` so the Vaporetto model is not
    /// loaded repeatedly.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, or Tantivy indexing/opening fails.
    pub fn open_or_build_with_tokenizers(
        &self,
        documents: &[SearchDocument],
        tokenizers: &SearchTokenizers,
    ) -> Result<(SearchIndex, IndexState), IndexError> {
        let plan = self.plan_auto_refresh(documents)?;
        self.execute_auto_refresh(plan, documents, tokenizers, None)
    }

    /// Opens or automatically builds/rebuilds this per-bundle search index reusing caller-supplied
    /// `tokenizers` and recording explicit `built_at` UTC timestamp whenever a build or rebuild
    /// occurs.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when containment verification fails, the cache or index directory is
    /// inaccessible or unwritable when building/rebuilding, or Tantivy indexing/opening fails.
    pub fn open_or_build_with_tokenizers_at(
        &self,
        documents: &[SearchDocument],
        tokenizers: &SearchTokenizers,
        built_at: UtcTimestamp,
    ) -> Result<(SearchIndex, IndexState), IndexError> {
        let plan = self.plan_auto_refresh(documents)?;
        self.execute_auto_refresh(plan, documents, tokenizers, Some(built_at))
    }

    /// Deletes the verified non-symlink per-bundle index directory
    /// (`<cache_dir>/index/<bundle-key>/`) for this bundle if it exists, without creating any
    /// cache directories and without modifying any file or directory under `&BundleRoot`
    /// (`docs/behaviors/build-index.md`, `docs/rules/bundle-root-path-isolation.md`).
    ///
    /// Returns `Ok(true)` when an existing cached index directory for this bundle was removed, or
    /// `Ok(false)` when no cached index directory existed for this bundle.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::BoundaryViolation`] when `<cache_dir>/index`, `<bundle-key>`, or any
    /// entry inside it is a symbolic link, escapes containment, or overlaps `&BundleRoot`
    /// (rejected before any deletions occur); [`IndexError::NotADirectory`] when an existing
    /// component is not a directory; or [`IndexError::Io`] when inspecting or removing the index
    /// directory fails.
    pub fn remove(&self) -> Result<bool, IndexError> {
        let Some(canonical_dir) = self.validate_existing_index_dir_readonly()? else {
            return Ok(false);
        };

        // Pass 1: inspect every existing entry strictly read-only before removing anything so a
        // malicious or unexpected symlink inside the directory is rejected without partial deletes.
        verify_entries_contained(
            &canonical_dir,
            &canonical_dir,
            &self.path,
            &self.bundle_canonical_path,
        )?;

        // Pass 2: remove verified existing entries strictly inside `canonical_dir`, then remove
        // `canonical_dir` itself.
        clear_verified_directory_contents(&canonical_dir, &self.path)?;
        fs::remove_dir(&canonical_dir).map_err(|source| IndexError::Io {
            path: self.path.clone(),
            operation: "remove index directory",
            source,
        })?;

        Ok(true)
    }

    fn is_metadata_fresh(&self, metadata: &IndexMetadata, documents: &[SearchDocument]) -> bool {
        let expected_bundle_path = self.bundle_canonical_path.to_string_lossy();
        compare_freshness(metadata, documents).is_up_to_date()
            && metadata.bundle_path.as_deref() == Some(expected_bundle_path.as_ref())
            && metadata.built_at.is_some()
    }

    fn plan_auto_refresh(
        &self,
        documents: &[SearchDocument],
    ) -> Result<AutoRefreshPlan, IndexError> {
        match self.read_metadata() {
            Ok(None) => Ok(AutoRefreshPlan::Build),
            Ok(Some(metadata)) => {
                if !self.is_metadata_fresh(&metadata, documents) {
                    Ok(AutoRefreshPlan::Rebuild)
                } else {
                    Ok(AutoRefreshPlan::OpenExisting)
                }
            }
            Err(error) if error.is_rebuildable() => Ok(AutoRefreshPlan::Rebuild),
            Err(error) => Err(error),
        }
    }

    fn execute_auto_refresh(
        &self,
        plan: AutoRefreshPlan,
        documents: &[SearchDocument],
        tokenizers: &SearchTokenizers,
        explicit_built_at: Option<UtcTimestamp>,
    ) -> Result<(SearchIndex, IndexState), IndexError> {
        let build_with = |this: &Self| -> Result<IndexMetadata, IndexError> {
            let built_at = match explicit_built_at {
                Some(ts) => ts,
                None => current_utc_timestamp_io(&this.path)?,
            };
            this.build_with_tokenizers_at(documents, tokenizers, built_at)
        };

        match plan {
            AutoRefreshPlan::Build => {
                let _metadata = build_with(self)?;
                let index = self.open_just_built(tokenizers)?;
                Ok((index, IndexState::Built))
            }
            AutoRefreshPlan::Rebuild => {
                let _metadata = build_with(self)?;
                let index = self.open_just_built(tokenizers)?;
                Ok((index, IndexState::Rebuilt))
            }
            AutoRefreshPlan::OpenExisting => match self.open_with_tokenizers(tokenizers) {
                Ok(Some(index)) => Ok((index, IndexState::UpToDate)),
                Ok(None) => {
                    let _metadata = build_with(self)?;
                    let index = self.open_just_built(tokenizers)?;
                    Ok((index, IndexState::Built))
                }
                Err(error) if error.is_rebuildable() => {
                    let _metadata = build_with(self)?;
                    let index = self.open_just_built(tokenizers)?;
                    Ok((index, IndexState::Rebuilt))
                }
                Err(error) => Err(error),
            },
        }
    }

    fn open_just_built(&self, tokenizers: &SearchTokenizers) -> Result<SearchIndex, IndexError> {
        self.open_with_tokenizers(tokenizers)?
            .ok_or_else(|| IndexError::DirectoryNotFound {
                path: self.path.clone(),
            })
    }

    /// Validates cache-root, `index` parent, and per-bundle index directory containment strictly
    /// read-only without returning the optional canonical path.
    fn validate_boundary_readonly(&self) -> Result<(), IndexError> {
        self.validate_existing_index_dir_readonly().map(|_| ())
    }

    /// Inspects `<cache_dir>`, `<cache_dir>/index`, and `<cache_dir>/index/<bundle-key>` strictly
    /// read-only via `std::fs::symlink_metadata` and canonical containment checks.
    ///
    /// Returns `Ok(Some(canonical_index_dir))` when the per-bundle index directory currently
    /// exists and satisfies all boundary invariants, or `Ok(None)` when any part of the hierarchy
    /// does not yet exist on disk and the projected canonical path does not overlap
    /// `&BundleRoot`.
    fn validate_existing_index_dir_readonly(&self) -> Result<Option<PathBuf>, IndexError> {
        let canonical_cache_dir = match inspect_cache_root_state(&self.cache_dir)? {
            CacheRootState::Existing { canonical } => canonical,
            CacheRootState::Missing {
                projected_canonical,
                ..
            } => {
                let projected_index_root = projected_canonical.join(INDEX_CACHE_SUBDIR);
                let projected_index_dir = projected_index_root.join(&self.bundle_key);
                verify_projected_non_overlap(
                    &projected_index_root,
                    &projected_index_dir,
                    &self.index_root,
                    &self.path,
                    &self.bundle_canonical_path,
                )?;
                return Ok(None);
            }
        };

        let Some(canonical_index_root) = inspect_contained_child_dir(
            &canonical_cache_dir,
            INDEX_CACHE_SUBDIR,
            &self.index_root,
            &canonical_cache_dir,
            &self.bundle_canonical_path,
            false,
        )?
        else {
            let projected_index_root = canonical_cache_dir.join(INDEX_CACHE_SUBDIR);
            let projected_index_dir = projected_index_root.join(&self.bundle_key);
            verify_projected_non_overlap(
                &projected_index_root,
                &projected_index_dir,
                &self.index_root,
                &self.path,
                &self.bundle_canonical_path,
            )?;
            return Ok(None);
        };

        let Some(canonical_index_dir) = inspect_contained_child_dir(
            &canonical_index_root,
            &self.bundle_key,
            &self.path,
            &canonical_index_root,
            &self.bundle_canonical_path,
            true,
        )?
        else {
            let projected_index_dir = canonical_index_root.join(&self.bundle_key);
            if paths_overlap(&projected_index_dir, &self.bundle_canonical_path) {
                return Err(IndexError::BoundaryViolation {
                    path: self.path.clone(),
                    reason: IndexPathRejection::OverlapsBundleRoot,
                    source: None,
                });
            }
            return Ok(None);
        };

        Ok(Some(canonical_index_dir))
    }

    /// Creates any missing cache directories (verified disjoint from `&BundleRoot`), verifies
    /// strict `symlink_metadata` + canonical containment of `<cache_dir>/index` and
    /// `<cache_dir>/index/<bundle-key>`, verifies that every existing entry inside the per-bundle
    /// index directory is contained without symbolic links, and clears existing entries so a
    /// fresh Tantivy index can be built cleanly from scratch.
    fn prepare_writable_index_dir(&self) -> Result<PathBuf, IndexError> {
        let canonical_cache_dir = ensure_cache_root_dir(
            &self.cache_dir,
            &self.index_root,
            &self.path,
            &self.bundle_key,
            &self.bundle_canonical_path,
        )?;

        let canonical_index_root = ensure_contained_child_dir(
            &canonical_cache_dir,
            INDEX_CACHE_SUBDIR,
            &self.index_root,
            &canonical_cache_dir,
            &self.bundle_canonical_path,
            false,
        )?;

        let canonical_index_dir = ensure_contained_child_dir(
            &canonical_index_root,
            &self.bundle_key,
            &self.path,
            &canonical_index_root,
            &self.bundle_canonical_path,
            true,
        )?;

        // Pass 1: inspect every existing entry strictly read-only before removing anything so a
        // malicious or unexpected symlink inside the directory is rejected without partial deletes.
        verify_entries_contained(
            &canonical_index_dir,
            &canonical_index_dir,
            &self.path,
            &self.bundle_canonical_path,
        )?;

        // Pass 2: remove verified existing entries strictly inside `canonical_index_dir`.
        clear_verified_directory_contents(&canonical_index_dir, &self.path)?;

        Ok(canonical_index_dir)
    }
}

/// Summary of one per-bundle search index directory under `<cache_dir>/index/` returned by
/// [`IndexCache::list_indexes`] and [`IndexCache::prune_indexes`]
/// (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedIndexEntry {
    /// Canonical absolute bundle root path recorded in `okfq-index-meta.json`, or `None` when
    /// metadata is unreadable, corrupt, missing, or from an older schema version lacking a
    /// recorded bundle path.
    pub bundle: Option<String>,
    /// Directory name (`<bundle-key>`) directly under `<cache_dir>/index/`.
    pub bundle_key: String,
    /// Last-built UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) recorded in `okfq-index-meta.json`, or
    /// `None` when unavailable.
    pub built_at: Option<String>,
    /// Number of indexed concepts recorded in `okfq-index-meta.json`, or `None` when metadata is
    /// unreadable, corrupt, or missing.
    pub concepts: Option<usize>,
}

impl CachedIndexEntry {
    /// Compares two cached index entries in deterministic listing/pruning order: entries with a
    /// recorded canonical bundle path first in ascending Unicode code point order (ties broken by
    /// ascending `bundle_key`), followed by entries lacking a recorded bundle path sorted by
    /// ascending `bundle_key`.
    #[must_use]
    pub fn cmp_order(&self, other: &Self) -> Ordering {
        self.bundle
            .is_none()
            .cmp(&other.bundle.is_none())
            .then_with(|| {
                self.bundle
                    .as_deref()
                    .unwrap_or("")
                    .cmp(other.bundle.as_deref().unwrap_or(""))
            })
            .then_with(|| self.bundle_key.cmp(&other.bundle_key))
    }
}

/// Outcome of [`IndexCache::prune_indexes`] separating removed and retained per-bundle index
/// directories (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruneReport {
    /// Per-bundle index directories removed because their recorded canonical bundle path no
    /// longer existed on disk as a directory or their metadata was unreadable, corrupt, missing,
    /// or from an incompatible schema version, sorted by [`CachedIndexEntry::cmp_order`].
    pub pruned: Vec<CachedIndexEntry>,
    /// Per-bundle index directories retained untouched because their recorded canonical bundle
    /// path still exists on disk as a directory, sorted by [`CachedIndexEntry::cmp_order`].
    pub kept: Vec<CachedIndexEntry>,
}

/// Validated application search-index cache root (`<cache_dir>/index/`) resolved via `etcetera`
/// (`choose_native_strategy` `cache_dir()`) or an explicit caller-supplied cache directory
/// (`docs/behaviors/build-index.md`, `docs/rules/bundle-root-path-isolation.md`).
///
/// - [`Self::for_platform`], [`Self::new_in`], and [`Self::list_indexes`] are strictly read-only
///   and never create, modify, or delete any filesystem entry.
/// - [`Self::prune_indexes`] deletes only verified non-symlink per-bundle index directories
///   strictly contained inside `<cache_dir>/index/` whose recorded canonical bundle path no
///   longer exists on disk as a directory or whose metadata cannot be read; direct non-directory
///   files and symlinked `<cache_dir>/index/<key>` entries are skipped without following or
///   deleting symlink targets, and no file or directory under any bundle root is ever modified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexCache {
    cache_dir: PathBuf,
    index_root: PathBuf,
}

impl IndexCache {
    /// Resolves the platform search-index cache root via `etcetera` (`choose_native_strategy`
    /// `cache_dir()` joined with `index`).
    ///
    /// Strictly read-only: creates no directories on disk.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CacheDirUnavailable`] when `etcetera` cannot determine the home
    /// directory, [`IndexError::BoundaryViolation`] when `<cache_dir>` or `<cache_dir>/index`
    /// violates symlink containment, [`IndexError::NotADirectory`] when an existing component is
    /// not a directory, or [`IndexError::Io`] on filesystem inspection failure.
    pub fn for_platform() -> Result<Self, IndexError> {
        let cache_dir = resolve_platform_cache_dir()?;
        Self::new_in(&cache_dir)
    }

    /// Resolves the search-index cache root under an explicit application `cache_root`
    /// (`<cache_root>/index/`) without consulting ambient environment variables.
    ///
    /// Strictly read-only: creates no directories on disk.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::BoundaryViolation`] when `cache_root` is empty, relative, contains
    /// `..`, or `<cache_root>/index` is a symbolic link or escapes containment;
    /// [`IndexError::NotADirectory`] when an existing component is not a directory; or
    /// [`IndexError::Io`] when existing paths cannot be inspected.
    pub fn new_in(cache_root: impl AsRef<Path>) -> Result<Self, IndexError> {
        let cache_dir = cache_root.as_ref().to_path_buf();
        validate_cache_root_lexically(&cache_dir)?;
        let index_root = cache_dir.join(INDEX_CACHE_SUBDIR);
        let cache = Self {
            cache_dir,
            index_root,
        };
        cache.validate_existing_index_root_readonly().map(|_| ())?;
        Ok(cache)
    }

    /// Returns the application cache directory path (`<cache_dir>`).
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        self.cache_dir.as_path()
    }

    /// Returns the cache index parent directory path (`<cache_dir>/index`).
    #[must_use]
    pub fn index_root(&self) -> &Path {
        self.index_root.as_path()
    }

    /// Lists all verified non-symlink per-bundle index directories under `<cache_dir>/index/`
    /// strictly read-only, sorted by [`CachedIndexEntry::cmp_order`].
    ///
    /// Returns `Ok(vec![])` when `<cache_dir>` or `<cache_dir>/index/` does not exist or contains
    /// zero per-bundle index directories. Direct non-directory files and symlinked `index/<key>`
    /// entries are skipped without following or reading symlink targets.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when `<cache_dir>/index/` cannot be inspected or listed, or when a
    /// real per-bundle index directory is unreadable or contains a forbidden internal symbolic
    /// link.
    pub fn list_indexes(&self) -> Result<Vec<CachedIndexEntry>, IndexError> {
        let Some(canonical_index_root) = self.validate_existing_index_root_readonly()? else {
            return Ok(Vec::new());
        };
        let inspected = self.inspect_entries(&canonical_index_root)?;
        let mut entries: Vec<CachedIndexEntry> =
            inspected.into_iter().map(|item| item.entry).collect();
        entries.sort_by(CachedIndexEntry::cmp_order);
        Ok(entries)
    }

    /// Deletes verified non-symlink per-bundle index directories strictly contained inside
    /// `<cache_dir>/index/` whose recorded canonical bundle path no longer exists on disk as a
    /// directory or whose metadata cannot be read or lacks a current-schema bundle path.
    ///
    /// Direct non-directory files and symlinked `index/<key>` entries are skipped without
    /// following or deleting symlink targets. Indexes of existing bundles remain untouched, and
    /// no file or directory under any bundle root is ever created, modified, or deleted.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] when `<cache_dir>/index/` cannot be inspected or listed, when a
    /// real per-bundle index directory contains a forbidden internal symbolic link (rejected
    /// before any deletions occur), or when removing a verified stale index directory fails.
    pub fn prune_indexes(&self) -> Result<PruneReport, IndexError> {
        let Some(canonical_index_root) = self.validate_existing_index_root_readonly()? else {
            return Ok(PruneReport {
                pruned: Vec::new(),
                kept: Vec::new(),
            });
        };

        // Pass 1: inspect and containment-verify every real per-bundle index directory before
        // deleting anything so an unexpected internal symlink rejects cleanly with zero partial
        // deletions.
        let inspected = self.inspect_entries(&canonical_index_root)?;

        let mut pruned = Vec::new();
        let mut kept = Vec::new();

        for item in inspected {
            let should_keep = match (&item.entry.bundle, item.schema_version) {
                (Some(bundle_path_str), Some(version)) if version == INDEX_SCHEMA_VERSION => {
                    let bundle_path = Path::new(bundle_path_str);
                    if !bundle_path.is_absolute() {
                        false
                    } else {
                        bundle_directory_exists_or_indeterminate(bundle_path)
                    }
                }
                _ => false,
            };

            if should_keep {
                kept.push(item.entry);
            } else {
                remove_verified_cached_index_dir(
                    &canonical_index_root,
                    &item.canonical_dir,
                    &item.diagnostic_path,
                    item.entry.bundle.as_deref(),
                )?;
                pruned.push(item.entry);
            }
        }

        pruned.sort_by(CachedIndexEntry::cmp_order);
        kept.sort_by(CachedIndexEntry::cmp_order);

        Ok(PruneReport { pruned, kept })
    }

    fn validate_existing_index_root_readonly(&self) -> Result<Option<PathBuf>, IndexError> {
        let canonical_cache_dir = match inspect_cache_root_state(&self.cache_dir)? {
            CacheRootState::Existing { canonical } => canonical,
            CacheRootState::Missing { .. } => return Ok(None),
        };

        let candidate = canonical_cache_dir.join(INDEX_CACHE_SUBDIR);
        let metadata = match fs::symlink_metadata(&candidate) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) if err.kind() == io::ErrorKind::NotADirectory => {
                return Err(IndexError::NotADirectory {
                    path: self.index_root.clone(),
                });
            }
            Err(source) => {
                return Err(IndexError::Io {
                    path: self.index_root.clone(),
                    operation: "inspect index directory",
                    source,
                });
            }
        };

        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            return Err(classify_cache_symlink_rejection(
                &candidate,
                &self.index_root,
                &canonical_cache_dir,
            ));
        }
        if !file_type.is_dir() {
            return Err(IndexError::NotADirectory {
                path: self.index_root.clone(),
            });
        }

        let canonical = fs::canonicalize(&candidate).map_err(|source| IndexError::Io {
            path: self.index_root.clone(),
            operation: "canonicalize index directory",
            source,
        })?;

        if !canonical.starts_with(&canonical_cache_dir)
            || canonical.parent() != Some(canonical_cache_dir.as_path())
        {
            return Err(IndexError::BoundaryViolation {
                path: self.index_root.clone(),
                reason: IndexPathRejection::EscapesCacheRoot,
                source: None,
            });
        }

        Ok(Some(canonical))
    }

    fn inspect_entries(
        &self,
        canonical_index_root: &Path,
    ) -> Result<Vec<InspectedCachedIndex>, IndexError> {
        let dir_entries = read_sorted_dir_entries(canonical_index_root, &self.index_root)?;
        let mut results = Vec::new();

        for dir_entry in dir_entries {
            let entry_name = dir_entry.file_name();
            let entry_path = dir_entry.path();
            let entry_diagnostic = self.index_root.join(&entry_name);

            let file_type = fs::symlink_metadata(&entry_path)
                .map_err(|source| IndexError::Io {
                    path: entry_diagnostic.clone(),
                    operation: "inspect index entry",
                    source,
                })?
                .file_type();

            // Skip symlinked `index/<key>` entries and non-directory files (such as `.DS_Store`)
            // without following, reading, or deleting symlink targets.
            if file_type.is_symlink() || !file_type.is_dir() {
                continue;
            }

            let canonical_dir = fs::canonicalize(&entry_path).map_err(|source| IndexError::Io {
                path: entry_diagnostic.clone(),
                operation: "canonicalize index directory",
                source,
            })?;

            if !canonical_dir.starts_with(canonical_index_root)
                || canonical_dir.parent() != Some(canonical_index_root)
            {
                return Err(IndexError::BoundaryViolation {
                    path: entry_diagnostic,
                    reason: IndexPathRejection::EscapesCacheRoot,
                    source: None,
                });
            }

            verify_cache_entries_contained(&canonical_dir, &canonical_dir, &entry_diagnostic)?;

            let bundle_key = entry_name.to_string_lossy().into_owned();
            let (entry, schema_version) = match read_index_metadata(&canonical_dir) {
                Ok(Some(meta)) => (
                    CachedIndexEntry {
                        bundle: meta.bundle_path,
                        bundle_key,
                        built_at: meta.built_at,
                        concepts: Some(meta.documents.len()),
                    },
                    Some(meta.schema_version),
                ),
                Ok(None) => (
                    CachedIndexEntry {
                        bundle: None,
                        bundle_key,
                        built_at: None,
                        concepts: None,
                    },
                    None,
                ),
                Err(error) if error.is_rebuildable() => (
                    CachedIndexEntry {
                        bundle: None,
                        bundle_key,
                        built_at: None,
                        concepts: None,
                    },
                    None,
                ),
                Err(error) => return Err(error),
            };

            results.push(InspectedCachedIndex {
                canonical_dir,
                diagnostic_path: entry_diagnostic,
                entry,
                schema_version,
            });
        }

        Ok(results)
    }
}

struct InspectedCachedIndex {
    canonical_dir: PathBuf,
    diagnostic_path: PathBuf,
    entry: CachedIndexEntry,
    schema_version: Option<u32>,
}

fn resolve_platform_cache_dir() -> Result<PathBuf, IndexError> {
    let strategy = choose_native_strategy(AppStrategyArgs {
        top_level_domain: APP_TOP_LEVEL_DOMAIN.to_owned(),
        author: APP_AUTHOR.to_owned(),
        app_name: APP_NAME.to_owned(),
    })
    .map_err(|source| IndexError::CacheDirUnavailable { source })?;
    Ok(strategy.cache_dir())
}

fn current_utc_timestamp_io(diagnostic_path: &Path) -> Result<UtcTimestamp, IndexError> {
    let invalid_clock = || IndexError::Io {
        path: diagnostic_path.to_path_buf(),
        operation: "read current UTC timestamp",
        source: io::Error::new(
            io::ErrorKind::InvalidData,
            "system clock timestamp is outside representable UTC range",
        ),
    };
    let time = SystemTime::now();
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            let unix_seconds = i64::try_from(duration.as_secs()).map_err(|_| invalid_clock())?;
            UtcTimestamp::from_unix_secs_nanos(unix_seconds, duration.subsec_nanos())
                .ok_or_else(invalid_clock)
        }
        Err(before_epoch) => {
            let delta = before_epoch.duration();
            let secs = delta.as_secs();
            let nanos = delta.subsec_nanos();
            let (unix_i128, subsec_nanos) = if nanos == 0 {
                (-i128::from(secs), 0)
            } else {
                let subsec_nanos = NANOS_PER_SECOND
                    .checked_sub(nanos)
                    .ok_or_else(invalid_clock)?;
                (-(i128::from(secs) + 1), subsec_nanos)
            };
            let unix_seconds = i64::try_from(unix_i128).map_err(|_| invalid_clock())?;
            UtcTimestamp::from_unix_secs_nanos(unix_seconds, subsec_nanos).ok_or_else(invalid_clock)
        }
    }
}

fn bundle_directory_exists_or_indeterminate(bundle_path: &Path) -> bool {
    match fs::metadata(bundle_path) {
        Ok(meta) => meta.is_dir(),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            false
        }
        // Preserve the cached index when a transient or permission I/O error prevents proving
        // that the bundle path no longer exists.
        Err(_) => true,
    }
}

fn remove_verified_cached_index_dir(
    canonical_index_root: &Path,
    canonical_entry_dir: &Path,
    diagnostic_path: &Path,
    recorded_bundle: Option<&str>,
) -> Result<(), IndexError> {
    let file_type = fs::symlink_metadata(canonical_entry_dir)
        .map_err(|source| IndexError::Io {
            path: diagnostic_path.to_path_buf(),
            operation: "inspect index directory",
            source,
        })?
        .file_type();

    if file_type.is_symlink() {
        return Err(classify_cache_symlink_rejection(
            canonical_entry_dir,
            diagnostic_path,
            canonical_index_root,
        ));
    }
    if !file_type.is_dir() {
        return Err(IndexError::NotADirectory {
            path: diagnostic_path.to_path_buf(),
        });
    }
    if !canonical_entry_dir.starts_with(canonical_index_root)
        || canonical_entry_dir.parent() != Some(canonical_index_root)
    {
        return Err(IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::EscapesCacheRoot,
            source: None,
        });
    }
    if let Some(bundle_str) = recorded_bundle
        && paths_overlap(canonical_entry_dir, Path::new(bundle_str))
    {
        return Err(IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::OverlapsBundleRoot,
            source: None,
        });
    }

    clear_verified_directory_contents(canonical_entry_dir, diagnostic_path)?;
    fs::remove_dir(canonical_entry_dir).map_err(|source| IndexError::Io {
        path: diagnostic_path.to_path_buf(),
        operation: "remove stale index directory",
        source,
    })
}

fn verify_cache_entries_contained(
    canonical_index_dir: &Path,
    current_dir: &Path,
    diagnostic_dir: &Path,
) -> Result<(), IndexError> {
    let entries = read_sorted_dir_entries(current_dir, diagnostic_dir)?;

    for entry in entries {
        let entry_name = entry.file_name();
        let entry_path = entry.path();
        let entry_diagnostic = diagnostic_dir.join(&entry_name);

        let file_type = fs::symlink_metadata(&entry_path)
            .map_err(|source| IndexError::Io {
                path: entry_diagnostic.clone(),
                operation: "inspect index entry",
                source,
            })?
            .file_type();

        if file_type.is_symlink() {
            return Err(classify_cache_symlink_rejection(
                &entry_path,
                &entry_diagnostic,
                canonical_index_dir,
            ));
        }

        let canonical_entry = fs::canonicalize(&entry_path).map_err(|source| IndexError::Io {
            path: entry_diagnostic.clone(),
            operation: "canonicalize index entry",
            source,
        })?;

        if !canonical_entry.starts_with(canonical_index_dir) {
            return Err(IndexError::BoundaryViolation {
                path: entry_diagnostic,
                reason: IndexPathRejection::EscapesCacheRoot,
                source: None,
            });
        }

        if file_type.is_dir() {
            verify_cache_entries_contained(
                canonical_index_dir,
                &canonical_entry,
                &entry_diagnostic,
            )?;
        }
    }

    Ok(())
}

fn classify_cache_symlink_rejection(
    symlink_path: &Path,
    diagnostic_path: &Path,
    containment_root: &Path,
) -> IndexError {
    match fs::canonicalize(symlink_path) {
        Err(source) => IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::UnresolvableSymlink,
            source: Some(source),
        },
        Ok(resolved) => {
            let reason = if !resolved.starts_with(containment_root) {
                IndexPathRejection::EscapesCacheRoot
            } else {
                IndexPathRejection::SymlinkNotAllowed
            };
            IndexError::BoundaryViolation {
                path: diagnostic_path.to_path_buf(),
                reason,
                source: None,
            }
        }
    }
}

enum AutoRefreshPlan {
    Build,
    Rebuild,
    OpenExisting,
}

enum CacheRootState {
    Existing {
        canonical: PathBuf,
    },
    Missing {
        existing_ancestor_canonical: PathBuf,
        missing_segments: Vec<OsString>,
        projected_canonical: PathBuf,
    },
}

fn validate_cache_root_lexically(cache_root: &Path) -> Result<(), IndexError> {
    if cache_root.as_os_str().is_empty()
        || !cache_root.is_absolute()
        || cache_root
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(IndexError::BoundaryViolation {
            path: cache_root.to_path_buf(),
            reason: IndexPathRejection::InvalidCacheRoot,
            source: None,
        });
    }
    Ok(())
}

fn inspect_cache_root_state(cache_root: &Path) -> Result<CacheRootState, IndexError> {
    match fs::symlink_metadata(cache_root) {
        Ok(metadata) => {
            let canonical = resolve_existing_root_dir(cache_root, metadata.file_type())?;
            Ok(CacheRootState::Existing { canonical })
        }
        Err(source) if source.kind() == io::ErrorKind::NotADirectory => {
            Err(IndexError::NotADirectory {
                path: cache_root.to_path_buf(),
            })
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            let mut missing_rev = Vec::new();
            let mut cursor = cache_root;
            loop {
                let Some(file_name) = cursor.file_name() else {
                    return Err(IndexError::Io {
                        path: cache_root.to_path_buf(),
                        operation: "inspect cache directory",
                        source,
                    });
                };
                missing_rev.push(file_name.to_os_string());

                let Some(parent) = cursor.parent() else {
                    return Err(IndexError::Io {
                        path: cache_root.to_path_buf(),
                        operation: "inspect cache directory",
                        source,
                    });
                };

                match fs::symlink_metadata(parent) {
                    Ok(meta) => {
                        let existing_ancestor_canonical =
                            resolve_existing_root_dir(parent, meta.file_type())?;
                        missing_rev.reverse();
                        let mut projected_canonical = existing_ancestor_canonical.clone();
                        for segment in &missing_rev {
                            projected_canonical.push(segment);
                        }
                        return Ok(CacheRootState::Missing {
                            existing_ancestor_canonical,
                            missing_segments: missing_rev,
                            projected_canonical,
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {
                        cursor = parent;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotADirectory => {
                        return Err(IndexError::NotADirectory {
                            path: parent.to_path_buf(),
                        });
                    }
                    Err(err) => {
                        return Err(IndexError::Io {
                            path: parent.to_path_buf(),
                            operation: "inspect cache directory",
                            source: err,
                        });
                    }
                }
            }
        }
        Err(source) => Err(IndexError::Io {
            path: cache_root.to_path_buf(),
            operation: "inspect cache directory",
            source,
        }),
    }
}

fn resolve_existing_root_dir(path: &Path, file_type: fs::FileType) -> Result<PathBuf, IndexError> {
    if file_type.is_symlink() {
        let canonical = fs::canonicalize(path).map_err(|source| IndexError::BoundaryViolation {
            path: path.to_path_buf(),
            reason: IndexPathRejection::UnresolvableSymlink,
            source: Some(source),
        })?;
        let target_type = fs::symlink_metadata(&canonical)
            .map_err(|source| IndexError::Io {
                path: path.to_path_buf(),
                operation: "inspect cache directory",
                source,
            })?
            .file_type();
        if !target_type.is_dir() {
            return Err(IndexError::NotADirectory {
                path: path.to_path_buf(),
            });
        }
        Ok(canonical)
    } else if file_type.is_dir() {
        fs::canonicalize(path).map_err(|source| IndexError::Io {
            path: path.to_path_buf(),
            operation: "canonicalize cache directory",
            source,
        })
    } else {
        Err(IndexError::NotADirectory {
            path: path.to_path_buf(),
        })
    }
}

fn ensure_cache_root_dir(
    cache_root: &Path,
    index_root_diagnostic: &Path,
    index_dir_diagnostic: &Path,
    bundle_key: &str,
    bundle_canonical_path: &Path,
) -> Result<PathBuf, IndexError> {
    match inspect_cache_root_state(cache_root)? {
        CacheRootState::Existing { canonical } => Ok(canonical),
        CacheRootState::Missing {
            existing_ancestor_canonical,
            missing_segments,
            projected_canonical,
        } => {
            let projected_index_root = projected_canonical.join(INDEX_CACHE_SUBDIR);
            let projected_index_dir = projected_index_root.join(bundle_key);
            verify_projected_non_overlap(
                &projected_index_root,
                &projected_index_dir,
                index_root_diagnostic,
                index_dir_diagnostic,
                bundle_canonical_path,
            )?;

            let mut current = existing_ancestor_canonical.clone();
            for segment in missing_segments {
                current.push(&segment);
                if current.starts_with(bundle_canonical_path) {
                    return Err(IndexError::BoundaryViolation {
                        path: cache_root.to_path_buf(),
                        reason: IndexPathRejection::OverlapsBundleRoot,
                        source: None,
                    });
                }
                if let Err(source) = fs::create_dir(&current)
                    && source.kind() != io::ErrorKind::AlreadyExists
                {
                    return Err(IndexError::Io {
                        path: cache_root.to_path_buf(),
                        operation: "create cache directory",
                        source,
                    });
                }
                let meta = fs::symlink_metadata(&current).map_err(|source| IndexError::Io {
                    path: cache_root.to_path_buf(),
                    operation: "inspect cache directory",
                    source,
                })?;
                if meta.file_type().is_symlink() {
                    return Err(classify_symlink_rejection(
                        &current,
                        cache_root,
                        &existing_ancestor_canonical,
                        bundle_canonical_path,
                    ));
                }
                if !meta.file_type().is_dir() {
                    return Err(IndexError::NotADirectory {
                        path: cache_root.to_path_buf(),
                    });
                }
            }

            fs::canonicalize(&current).map_err(|source| IndexError::Io {
                path: cache_root.to_path_buf(),
                operation: "canonicalize cache directory",
                source,
            })
        }
    }
}

fn inspect_contained_child_dir(
    canonical_parent: &Path,
    segment: &str,
    diagnostic_path: &Path,
    containment_root: &Path,
    bundle_canonical_path: &Path,
    check_ancestry_overlap: bool,
) -> Result<Option<PathBuf>, IndexError> {
    let candidate = canonical_parent.join(segment);
    let metadata = match fs::symlink_metadata(&candidate) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotADirectory => {
            return Err(IndexError::NotADirectory {
                path: diagnostic_path.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(IndexError::Io {
                path: diagnostic_path.to_path_buf(),
                operation: "inspect index directory",
                source,
            });
        }
    };

    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        return Err(classify_symlink_rejection(
            &candidate,
            diagnostic_path,
            containment_root,
            bundle_canonical_path,
        ));
    }
    if !file_type.is_dir() {
        return Err(IndexError::NotADirectory {
            path: diagnostic_path.to_path_buf(),
        });
    }

    let canonical = fs::canonicalize(&candidate).map_err(|source| IndexError::Io {
        path: diagnostic_path.to_path_buf(),
        operation: "canonicalize index directory",
        source,
    })?;

    if !canonical.starts_with(containment_root) || canonical.parent() != Some(canonical_parent) {
        return Err(IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::EscapesCacheRoot,
            source: None,
        });
    }

    if canonical.starts_with(bundle_canonical_path)
        || (check_ancestry_overlap && bundle_canonical_path.starts_with(&canonical))
    {
        return Err(IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::OverlapsBundleRoot,
            source: None,
        });
    }

    Ok(Some(canonical))
}

fn ensure_contained_child_dir(
    canonical_parent: &Path,
    segment: &str,
    diagnostic_path: &Path,
    containment_root: &Path,
    bundle_canonical_path: &Path,
    check_ancestry_overlap: bool,
) -> Result<PathBuf, IndexError> {
    if let Some(existing) = inspect_contained_child_dir(
        canonical_parent,
        segment,
        diagnostic_path,
        containment_root,
        bundle_canonical_path,
        check_ancestry_overlap,
    )? {
        return Ok(existing);
    }

    let candidate = canonical_parent.join(segment);
    if candidate.starts_with(bundle_canonical_path)
        || (check_ancestry_overlap && bundle_canonical_path.starts_with(&candidate))
    {
        return Err(IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::OverlapsBundleRoot,
            source: None,
        });
    }

    if let Err(source) = fs::create_dir(&candidate)
        && source.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(IndexError::Io {
            path: diagnostic_path.to_path_buf(),
            operation: "create index directory",
            source,
        });
    }

    match inspect_contained_child_dir(
        canonical_parent,
        segment,
        diagnostic_path,
        containment_root,
        bundle_canonical_path,
        check_ancestry_overlap,
    )? {
        Some(canonical) => Ok(canonical),
        None => Err(IndexError::DirectoryNotFound {
            path: diagnostic_path.to_path_buf(),
        }),
    }
}

fn verify_entries_contained(
    canonical_index_dir: &Path,
    current_dir: &Path,
    diagnostic_dir: &Path,
    bundle_canonical_path: &Path,
) -> Result<(), IndexError> {
    let entries = read_sorted_dir_entries(current_dir, diagnostic_dir)?;

    for entry in entries {
        let entry_name = entry.file_name();
        let entry_path = entry.path();
        let entry_diagnostic = diagnostic_dir.join(&entry_name);

        let file_type = fs::symlink_metadata(&entry_path)
            .map_err(|source| IndexError::Io {
                path: entry_diagnostic.clone(),
                operation: "inspect index entry",
                source,
            })?
            .file_type();

        if file_type.is_symlink() {
            return Err(classify_symlink_rejection(
                &entry_path,
                &entry_diagnostic,
                canonical_index_dir,
                bundle_canonical_path,
            ));
        }

        let canonical_entry = fs::canonicalize(&entry_path).map_err(|source| IndexError::Io {
            path: entry_diagnostic.clone(),
            operation: "canonicalize index entry",
            source,
        })?;

        if !canonical_entry.starts_with(canonical_index_dir) {
            return Err(IndexError::BoundaryViolation {
                path: entry_diagnostic,
                reason: IndexPathRejection::EscapesCacheRoot,
                source: None,
            });
        }

        if paths_overlap(&canonical_entry, bundle_canonical_path) {
            return Err(IndexError::BoundaryViolation {
                path: entry_diagnostic,
                reason: IndexPathRejection::OverlapsBundleRoot,
                source: None,
            });
        }

        if file_type.is_dir() {
            verify_entries_contained(
                canonical_index_dir,
                &canonical_entry,
                &entry_diagnostic,
                bundle_canonical_path,
            )?;
        }
    }

    Ok(())
}

fn clear_verified_directory_contents(
    current_dir: &Path,
    diagnostic_dir: &Path,
) -> Result<(), IndexError> {
    let entries = read_sorted_dir_entries(current_dir, diagnostic_dir)?;

    for entry in entries {
        let entry_name = entry.file_name();
        let entry_path = entry.path();
        let entry_diagnostic = diagnostic_dir.join(&entry_name);

        let file_type = fs::symlink_metadata(&entry_path)
            .map_err(|source| IndexError::Io {
                path: entry_diagnostic.clone(),
                operation: "inspect index entry",
                source,
            })?
            .file_type();

        if file_type.is_symlink() {
            return Err(IndexError::BoundaryViolation {
                path: entry_diagnostic,
                reason: IndexPathRejection::SymlinkNotAllowed,
                source: None,
            });
        }

        if file_type.is_dir() {
            clear_verified_directory_contents(&entry_path, &entry_diagnostic)?;
            fs::remove_dir(&entry_path).map_err(|source| IndexError::Io {
                path: entry_diagnostic,
                operation: "remove existing index subdirectory",
                source,
            })?;
        } else {
            fs::remove_file(&entry_path).map_err(|source| IndexError::Io {
                path: entry_diagnostic,
                operation: "remove existing index file",
                source,
            })?;
        }
    }

    Ok(())
}

fn read_sorted_dir_entries(dir: &Path, diagnostic_dir: &Path) -> Result<Vec<DirEntry>, IndexError> {
    let read_dir = fs::read_dir(dir).map_err(|source| IndexError::Io {
        path: diagnostic_dir.to_path_buf(),
        operation: "list index directory",
        source,
    })?;

    let mut entries = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| IndexError::Io {
            path: diagnostic_dir.to_path_buf(),
            operation: "read index directory entry",
            source,
        })?;
        entries.push(entry);
    }
    entries.sort_by_key(DirEntry::file_name);
    Ok(entries)
}

fn verify_projected_non_overlap(
    projected_index_root: &Path,
    projected_index_dir: &Path,
    index_root_diagnostic: &Path,
    index_dir_diagnostic: &Path,
    bundle_canonical_path: &Path,
) -> Result<(), IndexError> {
    if projected_index_root.starts_with(bundle_canonical_path) {
        return Err(IndexError::BoundaryViolation {
            path: index_root_diagnostic.to_path_buf(),
            reason: IndexPathRejection::OverlapsBundleRoot,
            source: None,
        });
    }
    if paths_overlap(projected_index_dir, bundle_canonical_path) {
        return Err(IndexError::BoundaryViolation {
            path: index_dir_diagnostic.to_path_buf(),
            reason: IndexPathRejection::OverlapsBundleRoot,
            source: None,
        });
    }
    Ok(())
}

fn classify_symlink_rejection(
    symlink_path: &Path,
    diagnostic_path: &Path,
    containment_root: &Path,
    bundle_canonical_path: &Path,
) -> IndexError {
    match fs::canonicalize(symlink_path) {
        Err(source) => IndexError::BoundaryViolation {
            path: diagnostic_path.to_path_buf(),
            reason: IndexPathRejection::UnresolvableSymlink,
            source: Some(source),
        },
        Ok(resolved) => {
            let reason = if paths_overlap(&resolved, bundle_canonical_path) {
                IndexPathRejection::OverlapsBundleRoot
            } else if !resolved.starts_with(containment_root) {
                IndexPathRejection::EscapesCacheRoot
            } else {
                IndexPathRejection::SymlinkNotAllowed
            };
            IndexError::BoundaryViolation {
                path: diagnostic_path.to_path_buf(),
                reason,
                source: None,
            }
        }
    }
}

fn paths_overlap(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}
