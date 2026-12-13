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

/// Returns `true` when `bundle_relative_path` ends with `.json` (case-sensitive).
#[must_use]
pub fn is_json_path(bundle_relative_path: &str) -> bool {
    bundle_relative_path.ends_with(".json")
}

/// A direct `.json` file loaded from the bundle-root `.schema/` directory
/// (`docs/behaviors/validate.md`, `docs/designs/bundle-root-path-isolation.md`).
///
/// Schema entries are stored separately from [`BundleSnapshot::directories`],
/// [`BundleSnapshot::files`], [`BundleSnapshot::markdown_files`], and
/// [`BundleSnapshot::external_symlinks`] so they are never treated as concepts, assets, reserved
/// files, or link/path-field targets.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaEntry {
    /// Case-preserving bundle-relative path (for example `.schema/metric.json`).
    pub path: String,
    /// Raw UTF-8 contents of the `.schema/*.json` file.
    pub content: String,
}

impl SchemaEntry {
    /// Creates a new schema entry from a bundle-relative path and raw UTF-8 file contents.
    #[must_use]
    pub fn new(path: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
        }
    }
}

/// Case-preserving in-memory snapshot of an OKF bundle's directories, files,
/// UTF-8 Markdown file contents, external-target symbolic link paths, and optional
/// bundle-root `.schema/*.json` entries, keyed by bundle-relative paths.
///
/// Paths use forward-slash (`/`) separators without leading or trailing slashes.
/// The empty path `""` denotes the bundle root directory itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BundleSnapshot {
    directories: BTreeSet<String>,
    files: BTreeSet<String>,
    markdown_files: BTreeMap<String, String>,
    external_symlinks: BTreeSet<String>,
    schema_entries: Vec<SchemaEntry>,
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

    /// Records a direct bundle-root `.schema/*.json` entry (case-preserving bundle-relative path
    /// plus raw UTF-8 contents) in deterministic sorted path order.
    ///
    /// Schema entries are intentionally excluded from `directories`, `files`, `markdown_files`,
    /// and `external_symlinks` so `.schema/` and its files are never treated as concepts, assets,
    /// reserved files, or link/path-field targets.
    pub fn insert_schema(&mut self, path: impl AsRef<str>, content: impl Into<String>) {
        let Some(normalized) = normalize_snapshot_path(path.as_ref()) else {
            return;
        };
        match self
            .schema_entries
            .binary_search_by(|entry| entry.path.as_str().cmp(normalized.as_str()))
        {
            Ok(idx) => {
                if let Some(existing) = self.schema_entries.get_mut(idx) {
                    existing.content = content.into();
                }
            }
            Err(idx) => {
                self.schema_entries.insert(
                    idx,
                    SchemaEntry {
                        path: normalized,
                        content: content.into(),
                    },
                );
            }
        }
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

    /// Returns all recorded bundle-root `.schema/*.json` entries in deterministic sorted
    /// bundle-relative path order.
    ///
    /// Empty for bundles without a bundle-root `.schema/` directory or without direct `.json`
    /// files under `.schema/`.
    #[must_use]
    pub fn schema_entries(&self) -> &[SchemaEntry] {
        &self.schema_entries
    }

    /// Returns the recorded `.schema` entry whose bundle-relative path matches `path`
    /// case-sensitively, if present.
    #[must_use]
    pub fn schema_entry(&self, path: &str) -> Option<&SchemaEntry> {
        let idx = self
            .schema_entries
            .binary_search_by(|entry| entry.path.as_str().cmp(path))
            .ok()?;
        self.schema_entries.get(idx)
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
        BundleSnapshot, SchemaEntry, has_dot_path_segment, is_dot_path_segment, is_json_path,
        is_markdown_path, is_reserved_filename,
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
    fn json_path_is_case_sensitive() {
        assert!(is_json_path("metric.json"));
        assert!(is_json_path(".schema/metric.json"));
        assert!(is_json_path(".schema/Metric.v2.json"));
        assert!(!is_json_path(".schema/metric.JSON"));
        assert!(!is_json_path(".schema/metric.Json"));
        assert!(!is_json_path(".schema/metric.json.bak"));
        assert!(!is_json_path(".schema/README.txt"));
        assert!(!is_json_path(""));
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

    #[test]
    fn snapshot_stores_schema_entries_sorted_case_preserving_and_isolated_from_bundle_targets() {
        let mut snapshot = BundleSnapshot::new();
        assert!(snapshot.schema_entries().is_empty());
        assert_eq!(snapshot.schema_entry(".schema/metric.json"), None);

        // Empty and slash-only paths are ignored.
        snapshot.insert_schema("", "{}");
        snapshot.insert_schema("/", "{}");
        assert!(snapshot.schema_entries().is_empty());

        // Out-of-order insertions sort deterministically by exact case-preserving path.
        snapshot.insert_schema(".schema/b.json", "{\"x-okf-type\":\"B\"}\n");
        snapshot.insert_schema("/.schema/a.json/", "{\"x-okf-type\":\"A\"}\n");
        snapshot.insert_schema(".schema/Metric.json", "{\"x-okf-type\":\"Metric\"}\n");
        // Inserting an existing exact path replaces its content without duplicating.
        snapshot.insert_schema(".schema/a.json", "{\"x-okf-type\":\"A-updated\"}\n");

        assert_eq!(
            snapshot.schema_entries(),
            &[
                SchemaEntry::new(".schema/Metric.json", "{\"x-okf-type\":\"Metric\"}\n"),
                SchemaEntry::new(".schema/a.json", "{\"x-okf-type\":\"A-updated\"}\n"),
                SchemaEntry::new(".schema/b.json", "{\"x-okf-type\":\"B\"}\n"),
            ]
        );
        assert_eq!(
            snapshot.schema_entry(".schema/Metric.json"),
            Some(&SchemaEntry::new(
                ".schema/Metric.json",
                "{\"x-okf-type\":\"Metric\"}\n"
            ))
        );
        assert_eq!(snapshot.schema_entry(".schema/metric.json"), None);

        // Schema entries never leak into directories, files, markdown_files, or external_symlinks.
        assert!(snapshot.directories().is_empty());
        assert!(snapshot.files().is_empty());
        assert!(snapshot.markdown_files().is_empty());
        assert!(snapshot.external_symlinks().is_empty());
        assert!(!snapshot.contains_directory(".schema"));
        assert!(!snapshot.contains_file(".schema/a.json"));
        assert!(!snapshot.has_target(".schema", true));
        assert!(!snapshot.has_target(".schema/a.json", false));
        assert!(!snapshot.resolves_through_external_symlink(".schema/a.json"));
    }
}
