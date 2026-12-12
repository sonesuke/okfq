//! Pure in-memory representation of an OKF bundle snapshot and path helpers.

use std::collections::{BTreeMap, BTreeSet};

/// Returns `true` when `segment` is an OKF v0.3 dot-path segment
/// (a segment starting with `.` other than `.` or `..`).
#[must_use]
pub fn is_dot_path_segment(segment: &str) -> bool {
    segment.starts_with('.') && segment != "." && segment != ".."
}

/// Returns `true` when any `/`-delimited segment of `bundle_relative_path`
/// is an OKF v0.3 dot-path segment.
#[must_use]
pub fn has_dot_path_segment(bundle_relative_path: &str) -> bool {
    bundle_relative_path.split('/').any(is_dot_path_segment)
}

/// Returns `true` when `bundle_relative_path` has a reserved OKF v0.3 filename
/// (`index.md` or `log.md`, case-sensitive) at any directory level.
#[must_use]
pub fn is_reserved_filename(bundle_relative_path: &str) -> bool {
    let trimmed = bundle_relative_path.trim_matches('/');
    matches!(trimmed.rsplit('/').next(), Some("index.md" | "log.md"))
}

/// Returns `true` when `bundle_relative_path` ends with `.md` (case-sensitive).
#[must_use]
pub fn is_markdown_path(bundle_relative_path: &str) -> bool {
    bundle_relative_path.ends_with(".md")
}

/// Case-preserving in-memory snapshot of an OKF bundle's directories, files,
/// UTF-8 Markdown file contents, and external-target symbolic link paths, keyed by
/// bundle-relative paths.
///
/// Paths use forward-slash (`/`) separators without leading or trailing slashes.
/// The empty path `""` denotes the bundle root directory itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BundleSnapshot {
    directories: BTreeSet<String>,
    files: BTreeSet<String>,
    markdown_files: BTreeMap<String, String>,
    external_symlinks: BTreeSet<String>,
}

impl BundleSnapshot {
    /// Creates an empty bundle snapshot representing an empty bundle root directory.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a bundle-relative directory path and all of its ancestor directories.
    ///
    /// Passing `""` or `"/"` is a no-op because the bundle root directory always exists.
    pub fn insert_directory(&mut self, path: impl AsRef<str>) {
        let Some(normalized) = normalize_snapshot_path(path.as_ref()) else {
            return;
        };
        self.insert_parent_directories(&normalized);
        self.directories.insert(normalized);
    }

    /// Records a bundle-relative non-Markdown file (asset) path and its ancestor directories.
    pub fn insert_file(&mut self, path: impl AsRef<str>) {
        let Some(normalized) = normalize_snapshot_path(path.as_ref()) else {
            return;
        };
        self.insert_parent_directories(&normalized);
        self.files.insert(normalized);
    }

    /// Records a bundle-relative UTF-8 Markdown file path, its contents, and its ancestor
    /// directories.
    pub fn insert_markdown(&mut self, path: impl AsRef<str>, content: impl Into<String>) {
        let Some(normalized) = normalize_snapshot_path(path.as_ref()) else {
            return;
        };
        self.insert_parent_directories(&normalized);
        self.files.insert(normalized.clone());
        self.markdown_files.insert(normalized, content.into());
    }

    /// Records the exact case-preserving bundle-relative path of a symbolic link whose canonical
    /// target lies outside the canonical bundle root, together with its ancestor directories.
    ///
    /// External-target symbolic links are never read or descended into and are excluded from
    /// in-bundle `files`, `directories`, and `markdown_files`; recording their bundle-relative
    /// paths allows [`crate::core::check_deadlinks`] to classify in-bundle references resolving
    /// to or beneath them as external (`REQ-DL-04`, `REQ-DL-06`).
    pub fn insert_external_symlink(&mut self, path: impl AsRef<str>) {
        let Some(normalized) = normalize_snapshot_path(path.as_ref()) else {
            return;
        };
        self.insert_parent_directories(&normalized);
        self.external_symlinks.insert(normalized);
    }

    /// Returns all recorded bundle-relative directory paths in deterministic sorted order.
    #[must_use]
    pub fn directories(&self) -> &BTreeSet<String> {
        &self.directories
    }

    /// Returns all recorded bundle-relative file paths (Markdown and assets) in deterministic
    /// sorted order.
    #[must_use]
    pub fn files(&self) -> &BTreeSet<String> {
        &self.files
    }

    /// Returns all recorded bundle-relative UTF-8 Markdown files and their contents in
    /// deterministic sorted order.
    #[must_use]
    pub fn markdown_files(&self) -> &BTreeMap<String, String> {
        &self.markdown_files
    }

    /// Returns all recorded bundle-relative paths of symbolic links pointing outside the
    /// canonical bundle root in deterministic sorted order.
    #[must_use]
    pub fn external_symlinks(&self) -> &BTreeSet<String> {
        &self.external_symlinks
    }

    /// Returns `true` when `path` matches a recorded external-target symbolic link path
    /// case-sensitively or lies beneath one on a `/` segment boundary, without traversing any
    /// dot-path segment beforehand.
    #[must_use]
    pub fn resolves_through_external_symlink(&self, path: &str) -> bool {
        if path.is_empty() || self.external_symlinks.is_empty() {
            return false;
        }

        for (slash_idx, _) in path.match_indices('/') {
            let Some(prefix) = path.get(..slash_idx) else {
                return false;
            };
            let segment = prefix.rsplit('/').next().unwrap_or(prefix);
            if is_dot_path_segment(segment) {
                return false;
            }
            if self.external_symlinks.contains(prefix) {
                return true;
            }
        }

        let last_segment = path.rsplit('/').next().unwrap_or(path);
        if is_dot_path_segment(last_segment) {
            return false;
        }
        self.external_symlinks.contains(path)
    }

    /// Returns `true` when `path` matches an existing non-dot-path file entry case-sensitively.
    #[must_use]
    pub fn contains_file(&self, path: &str) -> bool {
        !path.is_empty() && !has_dot_path_segment(path) && self.files.contains(path)
    }

    /// Returns `true` when `path` matches the bundle root (`""`) or an existing non-dot-path
    /// directory entry case-sensitively.
    #[must_use]
    pub fn contains_directory(&self, path: &str) -> bool {
        if path.is_empty() {
            return true;
        }
        !has_dot_path_segment(path) && self.directories.contains(path)
    }

    /// Returns `true` when `path` resolves to an existing in-bundle target case-sensitively.
    ///
    /// When `require_directory` is `true`, only directories (including the bundle root `""`)
    /// match. When `false`, files (concepts, non-concept `.md` files, assets) and directories
    /// all match. Any path containing a dot-path segment returns `false`.
    #[must_use]
    pub fn has_target(&self, path: &str, require_directory: bool) -> bool {
        if has_dot_path_segment(path) {
            return false;
        }
        if require_directory {
            self.contains_directory(path)
        } else {
            self.contains_file(path) || self.contains_directory(path)
        }
    }

    fn insert_parent_directories(&mut self, normalized_path: &str) {
        for (slash_idx, _) in normalized_path.match_indices('/') {
            if let Some(parent) = normalized_path.get(..slash_idx)
                && !parent.is_empty()
            {
                self.directories.insert(parent.to_owned());
            }
        }
    }
}

fn normalize_snapshot_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        BundleSnapshot, has_dot_path_segment, is_dot_path_segment, is_markdown_path,
        is_reserved_filename,
    };

    #[test]
    fn reserved_filename_matches_at_every_level_case_sensitively() {
        assert!(is_reserved_filename("index.md"));
        assert!(is_reserved_filename("log.md"));
        assert!(is_reserved_filename("actors/index.md"));
        assert!(is_reserved_filename("a/b/log.md"));

        assert!(!is_reserved_filename("Index.md"));
        assert!(!is_reserved_filename("LOG.md"));
        assert!(!is_reserved_filename("index.md.bak"));
        assert!(!is_reserved_filename("my-index.md"));
    }

    #[test]
    fn dot_path_segment_excludes_dot_and_dotdot() {
        assert!(!is_dot_path_segment("."));
        assert!(!is_dot_path_segment(".."));
        assert!(is_dot_path_segment(".hidden"));
        assert!(is_dot_path_segment(".git"));
        assert!(is_dot_path_segment("..."));

        assert!(has_dot_path_segment(".hidden/note.md"));
        assert!(has_dot_path_segment("a/.env"));
        assert!(!has_dot_path_segment("a/b/c.md"));
        assert!(!has_dot_path_segment("./a/../b.md"));
    }

    #[test]
    fn markdown_path_is_case_sensitive() {
        assert!(is_markdown_path("index.md"));
        assert!(is_markdown_path("a/b.md"));
        assert!(!is_markdown_path("a/b.MD"));
        assert!(!is_markdown_path("a/b.txt"));
    }

    #[test]
    fn snapshot_records_parents_and_matches_case_sensitively() {
        let mut snapshot = BundleSnapshot::new();
        snapshot.insert_markdown("constraints/local/rust.md", "# Rust");
        snapshot.insert_file("assets/Diagram.png");
        snapshot.insert_directory("empty-dir");

        assert!(snapshot.contains_directory(""));
        assert!(snapshot.contains_directory("constraints"));
        assert!(snapshot.contains_directory("constraints/local"));
        assert!(snapshot.contains_directory("assets"));
        assert!(snapshot.contains_directory("empty-dir"));

        assert!(snapshot.contains_file("constraints/local/rust.md"));
        assert!(snapshot.contains_file("assets/Diagram.png"));
        assert!(!snapshot.contains_file("assets/diagram.png"));

        assert!(snapshot.has_target("constraints/local", true));
        assert!(snapshot.has_target("constraints/local", false));
        assert!(snapshot.has_target("constraints/local/rust.md", false));
        assert!(!snapshot.has_target("constraints/local/rust.md", true));
        assert!(!snapshot.has_target("Constraints/Local", true));
    }

    #[test]
    fn snapshot_never_resolves_dot_path_targets() {
        let mut snapshot = BundleSnapshot::new();
        snapshot.insert_markdown(".hidden/note.md", "# Hidden");

        assert!(!snapshot.contains_file(".hidden/note.md"));
        assert!(!snapshot.contains_directory(".hidden"));
        assert!(!snapshot.has_target(".hidden/note.md", false));
        assert!(!snapshot.has_target(".hidden", true));
    }

    #[test]
    fn snapshot_tracks_external_symlinks_case_sensitively_on_segment_boundaries() {
        let mut snapshot = BundleSnapshot::new();
        snapshot.insert_external_symlink("ext-file.md");
        snapshot.insert_external_symlink("sub/ExtDir");
        snapshot.insert_external_symlink(".hidden/ext-in-dot");

        assert!(snapshot.contains_directory("sub"));
        assert!(!snapshot.contains_file("ext-file.md"));
        assert!(!snapshot.contains_directory("sub/ExtDir"));
        assert!(!snapshot.has_target("ext-file.md", false));
        assert!(!snapshot.has_target("sub/ExtDir", true));

        assert!(snapshot.resolves_through_external_symlink("ext-file.md"));
        assert!(snapshot.resolves_through_external_symlink("sub/ExtDir"));
        assert!(snapshot.resolves_through_external_symlink("sub/ExtDir/nested.md"));
        assert!(snapshot.resolves_through_external_symlink("sub/ExtDir/a/b/c.md"));
        assert!(snapshot.resolves_through_external_symlink("sub/ExtDir/.hidden/file.md"));

        // Case mismatches, segment-prefix collisions, empty paths, and dot-path prefixes must not match.
        assert!(!snapshot.resolves_through_external_symlink(""));
        assert!(!snapshot.resolves_through_external_symlink("Ext-File.md"));
        assert!(!snapshot.resolves_through_external_symlink("sub/extdir"));
        assert!(!snapshot.resolves_through_external_symlink("sub/extdir/nested.md"));
        assert!(!snapshot.resolves_through_external_symlink("sub/ExtDir-other.md"));
        assert!(!snapshot.resolves_through_external_symlink("sub/ExtDir-other/nested.md"));
        assert!(!snapshot.resolves_through_external_symlink(".hidden/ext-in-dot"));
        assert!(!snapshot.resolves_through_external_symlink(".hidden/ext-in-dot/a.md"));
    }
}
