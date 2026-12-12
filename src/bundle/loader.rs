//! Read-only directory traversal and file loading confined to a validated bundle root.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, DirEntry};
use std::path::{Component, Path, PathBuf};
use std::str;

use crate::bundle::error::OperationalError;
use crate::bundle::root::BundleRoot;
use crate::core::bundle::{BundleSnapshot, is_dot_path_segment, is_json_path, is_markdown_path};

const SCHEMA_DIR_NAME: &str = ".schema";

/// Loads an in-memory [`BundleSnapshot`] of the bundle rooted at `root` using read-only
/// filesystem access (`REQ-DL-06`, `REQ-DL-07`, `REQ-VAL-05`, `REQ-VAL-07`).
///
/// Traversal rules:
///
/// - Directory entries are inspected with `std::fs::symlink_metadata`, never following symbolic
///   links implicitly, and are visited in sorted entry-name order for deterministic results.
/// - General traversal skips every entry whose filename starts with `.` without reading or
///   descending into it (OKF v0.3 Section 3.2), so `.schema/` and all other dot-paths never
///   appear in [`BundleSnapshot::directories`], [`BundleSnapshot::files`],
///   [`BundleSnapshot::markdown_files`], or [`BundleSnapshot::external_symlinks`].
/// - Symbolic links are followed only when `std::fs::canonicalize` resolves them to a non-dot
///   path inside the canonical bundle root. Symbolic links whose canonical target lies outside
///   the canonical bundle root are recorded on [`BundleSnapshot`] by their exact case-preserving
///   bundle-relative path without reading or descending into the external target so
///   [`crate::core::check_deadlinks`] can classify references resolving to or beneath them as
///   external (`REQ-DL-04`, `REQ-DL-06`). Symbolic links targeting in-bundle dot-paths or failing
///   canonicalization (such as dangling links or symlink loops) are skipped without reading,
///   descending, or recording. Active canonical directories on the traversal stack are tracked so
///   symbolic link cycles terminate cleanly.
/// - Entry names are recorded exactly as reported by [`DirEntry::file_name`], preserving case for
///   consistent case-sensitive target matching across case-sensitive and case-insensitive
///   filesystems.
/// - In-bundle `.md` files (by exact case-sensitive extension) are read read-only into UTF-8
///   strings; any other regular file is recorded as an asset without being read.
/// - As the sole scoped exception to dot-path exclusion (`docs/designs/bundle-root-path-isolation.md`),
///   direct non-dot `.json` regular files (and symbolic links resolving to regular files inside
///   the canonical bundle root without traversing other dot-paths) under an exact bundle-root
///   `.schema/` directory are read read-only into UTF-8 strings and stored solely in
///   [`BundleSnapshot::schema_entries`]. `.schema/` directories in subdirectories, nested
///   directories inside `.schema/`, non-`.json` files, dot-files inside `.schema/`, and symbolic
///   links escaping the canonical bundle root or failing canonicalization (such as dangling links
///   or self-referential loops) are skipped without reading.
/// - Entries that are not regular files, directories, or symbolic links (such as FIFOs or sockets)
///   and entries whose names are not valid UTF-8 are skipped.
///
/// Unreadable directories (including bundle-root `.schema/`), entries, `.md` files, and direct
/// `.schema/*.json` files, as well as `.md` and `.schema/*.json` files that are not valid UTF-8,
/// are returned as typed [`OperationalError`] values retaining the failing path and underlying
/// cause.
pub fn load_bundle(root: &BundleRoot) -> Result<BundleSnapshot, OperationalError> {
    let mut snapshot = BundleSnapshot::new();
    let mut active_directories = BTreeSet::new();
    active_directories.insert(root.canonical_path().to_path_buf());

    walk_directory(
        root,
        root.canonical_path(),
        None,
        &mut snapshot,
        &mut active_directories,
    )?;

    load_bundle_schemas(root, &mut snapshot)?;

    Ok(snapshot)
}

/// Recursively enumerates the canonical directory at `directory_path`, whose bundle-relative path
/// is `relative_dir` (`None` for the bundle root itself).
fn walk_directory(
    root: &BundleRoot,
    directory_path: &Path,
    relative_dir: Option<&str>,
    snapshot: &mut BundleSnapshot,
    active_directories: &mut BTreeSet<PathBuf>,
) -> Result<(), OperationalError> {
    let dir_diagnostic_path = root.diagnostic_path(relative_dir);
    let read_dir = fs::read_dir(directory_path).map_err(|source| match relative_dir {
        None => OperationalError::BundleRootUnreadable {
            path: dir_diagnostic_path.clone(),
            source,
        },
        Some(_) => OperationalError::DirectoryUnreadable {
            path: dir_diagnostic_path.clone(),
            source,
        },
    })?;

    let mut entries = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| match relative_dir {
            None => OperationalError::BundleRootUnreadable {
                path: dir_diagnostic_path.clone(),
                source,
            },
            Some(_) => OperationalError::DirectoryUnreadable {
                path: dir_diagnostic_path.clone(),
                source,
            },
        })?;
        entries.push(entry);
    }
    entries.sort_by_key(DirEntry::file_name);

    for entry in entries {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        // OKF v0.3 Section 3.2: dot-paths are excluded without reading or descending into them.
        if name.starts_with('.') {
            continue;
        }

        let relative_path = match relative_dir {
            None => name.to_owned(),
            Some(parent) => format!("{parent}/{name}"),
        };
        let entry_diagnostic_path = root.diagnostic_path(Some(&relative_path));
        let entry_path = entry.path();

        let file_type = fs::symlink_metadata(&entry_path)
            .map_err(|source| OperationalError::EntryUnreadable {
                path: entry_diagnostic_path.clone(),
                source,
            })?
            .file_type();

        if file_type.is_dir() {
            let canonical_dir = fs::canonicalize(&entry_path).map_err(|source| {
                OperationalError::DirectoryUnreadable {
                    path: entry_diagnostic_path.clone(),
                    source,
                }
            })?;
            if !root.contains(&canonical_dir) {
                continue;
            }
            snapshot.insert_directory(&relative_path);
            descend_directory(
                root,
                canonical_dir,
                &relative_path,
                snapshot,
                active_directories,
            )?;
        } else if file_type.is_file() {
            record_file(
                snapshot,
                &entry_path,
                &entry_diagnostic_path,
                &relative_path,
            )?;
        } else if file_type.is_symlink() {
            match resolve_symlink(root, &entry_path) {
                SymlinkResolution::InBundle(target) => {
                    let target_type = fs::symlink_metadata(&target)
                        .map_err(|source| OperationalError::EntryUnreadable {
                            path: entry_diagnostic_path.clone(),
                            source,
                        })?
                        .file_type();
                    if target_type.is_dir() {
                        snapshot.insert_directory(&relative_path);
                        descend_directory(
                            root,
                            target,
                            &relative_path,
                            snapshot,
                            active_directories,
                        )?;
                    } else if target_type.is_file() {
                        record_file(snapshot, &target, &entry_diagnostic_path, &relative_path)?;
                    }
                }
                SymlinkResolution::External => {
                    snapshot.insert_external_symlink(&relative_path);
                }
                SymlinkResolution::Skip => {}
            }
        }
    }

    Ok(())
}

/// Descends into `canonical_dir` unless it is already an active ancestor on the current traversal
/// stack, preventing symbolic link cycles while keeping non-cyclic traversal order-independent.
fn descend_directory(
    root: &BundleRoot,
    canonical_dir: PathBuf,
    relative_path: &str,
    snapshot: &mut BundleSnapshot,
    active_directories: &mut BTreeSet<PathBuf>,
) -> Result<(), OperationalError> {
    if !active_directories.insert(canonical_dir.clone()) {
        return Ok(());
    }
    let result = walk_directory(
        root,
        &canonical_dir,
        Some(relative_path),
        snapshot,
        active_directories,
    );
    active_directories.remove(&canonical_dir);
    result
}

/// Records `file_path` under the bundle-relative `relative_path`, reading `.md` files into UTF-8.
fn record_file(
    snapshot: &mut BundleSnapshot,
    file_path: &Path,
    diagnostic_path: &Path,
    relative_path: &str,
) -> Result<(), OperationalError> {
    if !is_markdown_path(relative_path) {
        snapshot.insert_file(relative_path);
        return Ok(());
    }

    let bytes = fs::read(file_path).map_err(|source| OperationalError::FileUnreadable {
        path: diagnostic_path.to_path_buf(),
        source,
    })?;
    let content = str::from_utf8(&bytes).map_err(|source| OperationalError::FileNotUtf8 {
        path: diagnostic_path.to_path_buf(),
        source,
    })?;
    snapshot.insert_markdown(relative_path, content);
    Ok(())
}

/// Classification of a symbolic link encountered during bundle traversal.
enum SymlinkResolution {
    /// Canonical target is a non-dot UTF-8 path inside the canonical bundle root.
    InBundle(PathBuf),
    /// Canonical target lies outside the canonical bundle root.
    External,
    /// Link failed canonicalization (for example dangling or `ELOOP`), or resolved to a dot-path
    /// or non-UTF-8 path inside the bundle root.
    Skip,
}

/// Resolves the symbolic link at `link_path` through `std::fs::canonicalize` and classifies it
/// without reading or descending into external targets.
fn resolve_symlink(root: &BundleRoot, link_path: &Path) -> SymlinkResolution {
    // Per docs/designs/bundle-root-path-isolation.md, symbolic links that fail canonicalization
    // (such as dangling links or symlink loops) are skipped without reading or descending.
    let Ok(target) = fs::canonicalize(link_path) else {
        return SymlinkResolution::Skip;
    };
    if !root.contains(&target) {
        return SymlinkResolution::External;
    }
    let Ok(relative) = root.strip_canonical_root(&target) else {
        return SymlinkResolution::Skip;
    };
    for component in relative.components() {
        match component {
            Component::Normal(segment) => {
                let Some(name) = segment.to_str() else {
                    return SymlinkResolution::Skip;
                };
                if is_dot_path_segment(name) {
                    return SymlinkResolution::Skip;
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return SymlinkResolution::Skip;
            }
        }
    }
    SymlinkResolution::InBundle(target)
}

/// Loads direct `.json` regular files (and in-bundle symbolic links to regular files) from an
/// exact bundle-root `.schema/` directory into `snapshot` using read-only filesystem access
/// (`docs/behaviors/validate.md`, `docs/designs/bundle-root-path-isolation.md`).
fn load_bundle_schemas(
    root: &BundleRoot,
    snapshot: &mut BundleSnapshot,
) -> Result<(), OperationalError> {
    let Some(schema_entry_path) = find_root_schema_entry(root)? else {
        return Ok(());
    };

    let schema_diagnostic_path = root.diagnostic_path(Some(SCHEMA_DIR_NAME));
    let Some(canonical_schema_dir) =
        resolve_schema_directory(root, &schema_entry_path, &schema_diagnostic_path)?
    else {
        return Ok(());
    };

    let read_dir = fs::read_dir(&canonical_schema_dir).map_err(|source| {
        OperationalError::DirectoryUnreadable {
            path: schema_diagnostic_path.clone(),
            source,
        }
    })?;

    let mut entries = Vec::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| OperationalError::DirectoryUnreadable {
            path: schema_diagnostic_path.clone(),
            source,
        })?;
        entries.push(entry);
    }
    entries.sort_by_key(DirEntry::file_name);

    for entry in entries {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.starts_with('.') || !is_json_path(name) {
            continue;
        }

        let relative_path = format!("{SCHEMA_DIR_NAME}/{name}");
        let entry_diagnostic_path = root.diagnostic_path(Some(&relative_path));
        let entry_path = entry.path();

        let file_type = fs::symlink_metadata(&entry_path)
            .map_err(|source| OperationalError::EntryUnreadable {
                path: entry_diagnostic_path.clone(),
                source,
            })?
            .file_type();

        if file_type.is_file() {
            read_schema_file(
                snapshot,
                &entry_path,
                &entry_diagnostic_path,
                &relative_path,
            )?;
        } else if file_type.is_symlink() {
            let Some(target) = resolve_schema_symlink(root, &entry_path) else {
                continue;
            };
            let target_type = fs::symlink_metadata(&target)
                .map_err(|source| OperationalError::EntryUnreadable {
                    path: entry_diagnostic_path.clone(),
                    source,
                })?
                .file_type();
            if target_type.is_file() {
                read_schema_file(snapshot, &target, &entry_diagnostic_path, &relative_path)?;
            }
        }
    }

    Ok(())
}

/// Locates an entry whose exact case-sensitive filename is `.schema` directly under `root`, so
/// differently cased names (such as `.SCHEMA`) are ignored even on case-insensitive filesystems.
fn find_root_schema_entry(root: &BundleRoot) -> Result<Option<PathBuf>, OperationalError> {
    let root_diagnostic_path = root.diagnostic_path(None);
    let read_dir = fs::read_dir(root.canonical_path()).map_err(|source| {
        OperationalError::BundleRootUnreadable {
            path: root_diagnostic_path.clone(),
            source,
        }
    })?;

    for entry in read_dir {
        let entry = entry.map_err(|source| OperationalError::BundleRootUnreadable {
            path: root_diagnostic_path.clone(),
            source,
        })?;
        if entry.file_name() == OsStr::new(SCHEMA_DIR_NAME) {
            return Ok(Some(entry.path()));
        }
    }

    Ok(None)
}

/// Verifies via `std::fs::symlink_metadata` and `std::fs::canonicalize` that `<bundle-root>/.schema`
/// resolves to a directory inside `root` without escaping the canonical bundle root or traversing
/// other dot-paths.
fn resolve_schema_directory(
    root: &BundleRoot,
    schema_entry_path: &Path,
    schema_diagnostic_path: &Path,
) -> Result<Option<PathBuf>, OperationalError> {
    let file_type = fs::symlink_metadata(schema_entry_path)
        .map_err(|source| OperationalError::EntryUnreadable {
            path: schema_diagnostic_path.to_path_buf(),
            source,
        })?
        .file_type();

    if file_type.is_dir() {
        let canonical_dir = fs::canonicalize(schema_entry_path).map_err(|source| {
            OperationalError::DirectoryUnreadable {
                path: schema_diagnostic_path.to_path_buf(),
                source,
            }
        })?;
        if !is_allowed_in_bundle_schema_target(root, &canonical_dir) {
            return Ok(None);
        }
        Ok(Some(canonical_dir))
    } else if file_type.is_symlink() {
        let Some(target) = resolve_schema_symlink(root, schema_entry_path) else {
            return Ok(None);
        };
        let target_type = fs::symlink_metadata(&target)
            .map_err(|source| OperationalError::EntryUnreadable {
                path: schema_diagnostic_path.to_path_buf(),
                source,
            })?
            .file_type();
        if target_type.is_dir() {
            Ok(Some(target))
        } else {
            Ok(None)
        }
    } else {
        Ok(None)
    }
}

/// Resolves a symbolic link at `<bundle-root>/.schema` or directly beneath it through
/// `std::fs::canonicalize`, returning `None` when canonicalization fails (for example dangling
/// links or symlink loops) or when the canonical target escapes `root` or traverses a dot-path
/// other than the bundle-root `.schema` directory.
fn resolve_schema_symlink(root: &BundleRoot, link_path: &Path) -> Option<PathBuf> {
    // Per docs/designs/bundle-root-path-isolation.md, symbolic links that fail canonicalization
    // (such as dangling links or self-referential loops) or escape the canonical bundle root are
    // skipped without reading.
    let Ok(target) = fs::canonicalize(link_path) else {
        return None;
    };
    if !is_allowed_in_bundle_schema_target(root, &target) {
        return None;
    }
    Some(target)
}

/// Returns `true` when `canonical_target` lies inside `root` with UTF-8 normal components and no
/// dot-path segment other than a leading bundle-root `.schema` directory.
fn is_allowed_in_bundle_schema_target(root: &BundleRoot, canonical_target: &Path) -> bool {
    if !root.contains(canonical_target) {
        return false;
    }
    let Ok(relative) = root.strip_canonical_root(canonical_target) else {
        return false;
    };
    for (index, component) in relative.components().enumerate() {
        match component {
            Component::Normal(segment) => {
                let Some(name) = segment.to_str() else {
                    return false;
                };
                if is_dot_path_segment(name) && !(index == 0 && name == SCHEMA_DIR_NAME) {
                    return false;
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return false;
            }
        }
    }
    true
}

/// Reads a validated bundle-root `.schema/*.json` file into UTF-8 and records it in `snapshot`'s
/// `.schema` entry list.
fn read_schema_file(
    snapshot: &mut BundleSnapshot,
    file_path: &Path,
    diagnostic_path: &Path,
    relative_path: &str,
) -> Result<(), OperationalError> {
    let bytes = fs::read(file_path).map_err(|source| OperationalError::FileUnreadable {
        path: diagnostic_path.to_path_buf(),
        source,
    })?;
    let content = str::from_utf8(&bytes).map_err(|source| OperationalError::FileNotUtf8 {
        path: diagnostic_path.to_path_buf(),
        source,
    })?;
    snapshot.insert_schema(relative_path, content);
    Ok(())
}
