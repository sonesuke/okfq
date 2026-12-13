//! Validated canonical bundle root.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::bundle::error::{NotDirectoryKind, OperationalError};
use crate::core::bundle::is_dot_path_segment;

/// Result of resolving a caller-supplied host filesystem path against a validated [`BundleRoot`].
///
/// Used by the CLI adapter for `links <concept>` and `toc <subdir>` operands without reading file
/// contents outside the canonical bundle root (`docs/designs/bundle-root-path-isolation.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPathResolution {
    /// The host path canonicalized inside the canonical bundle root with case-matching in-bundle
    /// segments. The string is the normalized bundle-relative path using `/` separators (`""`
    /// when the host path resolves to the bundle root directory itself).
    InsideBundle(String),
    /// The host path exists on the host filesystem and canonicalizes outside the canonical bundle
    /// root.
    OutsideBundleRoot,
    /// The host path itself does not exist, but an existing non-root ancestor canonicalizes
    /// outside the canonical bundle root.
    OutsideBundleRootAncestor,
    /// The input did not resolve to an existing host path (or failed case-sensitive matching for
    /// an in-bundle path segment), so caller-side bundle-relative diagnostics apply.
    NotMatched,
}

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

    /// Resolves a caller-supplied host filesystem path (relative or absolute) against this
    /// validated canonical bundle root without reading file contents outside the bundle root.
    ///
    /// Canonicalizes `candidate` to preserve symbolic link containment
    /// (`docs/designs/bundle-root-path-isolation.md`), verifies that every in-bundle path segment
    /// matches its exact on-disk casing (preventing case-insensitive host filesystems from
    /// silently matching case-mismatched bundle paths), preserves in-bundle dot-path traversal
    /// detection so pure core rejects dot-paths, and strips the canonical bundle-root prefix to
    /// produce a `/` separated bundle-relative path.
    #[must_use]
    pub fn resolve_host_path(&self, candidate: &Path) -> HostPathResolution {
        if candidate.as_os_str().is_empty() || candidate.as_os_str().as_encoded_bytes().contains(&0)
        {
            return HostPathResolution::NotMatched;
        }

        if let Ok(canonical) = fs::canonicalize(candidate) {
            if !self.contains(&canonical) {
                return HostPathResolution::OutsideBundleRoot;
            }
            return self.resolve_canonical_in_bundle(candidate, &canonical);
        }

        if self.has_outside_existing_ancestor(candidate) {
            return HostPathResolution::OutsideBundleRootAncestor;
        }

        HostPathResolution::NotMatched
    }

    /// Resolves a caller-supplied host path for `links <concept>`, checking `<candidate>.md`
    /// first when `raw` does not end with `.md` or `/` (matching Concept ID precedence over a
    /// sibling directory) and preserving a trailing `/` on non-root directory paths.
    #[must_use]
    pub fn resolve_host_concept_path(&self, candidate: &Path, raw: &str) -> HostPathResolution {
        if candidate.as_os_str().is_empty() || candidate.as_os_str().as_encoded_bytes().contains(&0)
        {
            return HostPathResolution::NotMatched;
        }

        if !raw.ends_with(".md") && !raw.ends_with('/') {
            let mut with_md = candidate.as_os_str().to_os_string();
            with_md.push(".md");
            let md_candidate = PathBuf::from(with_md);
            match self.resolve_host_path(&md_candidate) {
                HostPathResolution::InsideBundle(rel) => {
                    return HostPathResolution::InsideBundle(rel);
                }
                HostPathResolution::OutsideBundleRoot => {
                    // Report an external-target symbolic link located inside the bundle root, but
                    // do not reject a bare Concept ID solely because `<cwd>/<id>.md` exists
                    // outside the bundle.
                    if self.parent_is_in_bundle(&md_candidate) {
                        return HostPathResolution::OutsideBundleRoot;
                    }
                }
                HostPathResolution::OutsideBundleRootAncestor | HostPathResolution::NotMatched => {}
            }
        }

        match self.resolve_host_path(candidate) {
            HostPathResolution::InsideBundle(mut rel) => {
                if raw.ends_with('/') && !rel.is_empty() {
                    rel.push('/');
                }
                HostPathResolution::InsideBundle(rel)
            }
            other => other,
        }
    }

    fn resolve_canonical_in_bundle(
        &self,
        candidate: &Path,
        canonical: &Path,
    ) -> HostPathResolution {
        let Some(peeled_dot_path) = self.verify_in_bundle_ancestors(candidate) else {
            return HostPathResolution::NotMatched;
        };

        if let Some(dot_path) = peeled_dot_path {
            return HostPathResolution::InsideBundle(dot_path);
        }

        let Ok(relative) = self.strip_canonical_root(canonical) else {
            return HostPathResolution::NotMatched;
        };
        let Some(rel_str) = normalized_relative_string(relative) else {
            return HostPathResolution::NotMatched;
        };
        HostPathResolution::InsideBundle(rel_str)
    }

    /// Verifies exact on-disk casing of every in-bundle path segment of `candidate` up to
    /// `self.canonical_path`.
    ///
    /// Returns `None` when any in-bundle segment fails case-sensitive matching or fails metadata
    /// inspection (failing closed), `Some(Some(path))` when an in-bundle dot-path segment was
    /// traversed (returning that dot-prefixed relative path so pure core rejects it as `DotPath`),
    /// and `Some(None)` when all in-bundle segments match case-sensitively without traversing a
    /// dot-path.
    fn verify_in_bundle_ancestors(&self, candidate: &Path) -> Option<Option<String>> {
        let mut peeled_segments: Vec<String> = Vec::new();
        let mut saw_dot_path = false;

        for ancestor in candidate.ancestors() {
            if ancestor.as_os_str().is_empty() {
                break;
            }
            let Ok(anc_canon) = fs::canonicalize(ancestor) else {
                return None;
            };
            if !self.contains(&anc_canon) {
                break;
            }

            let is_bundle_root = anc_canon == self.canonical_path;
            let Some(Component::Normal(name)) = ancestor.components().next_back() else {
                continue;
            };
            let Some(raw_parent) = ancestor.parent() else {
                if is_bundle_root {
                    break;
                }
                return None;
            };
            let inspect_path = path_without_trailing_separator(raw_parent, name);
            let Ok(meta) = fs::symlink_metadata(&inspect_path) else {
                return None;
            };

            if meta.file_type().is_symlink() {
                let parent_dir = normalize_parent_dir(raw_parent);
                let Ok(parent_canon) = fs::canonicalize(parent_dir) else {
                    return None;
                };
                if !self.contains(&parent_canon) {
                    // Symlink lives outside the bundle root and points inside (or to the bundle
                    // root itself); never call `read_dir` outside the canonical bundle root.
                    break;
                }
                if !has_exact_dir_entry(&parent_canon, name) {
                    return None;
                }
            } else {
                if is_bundle_root {
                    break;
                }
                if anc_canon.file_name() != Some(name) {
                    return None;
                }
            }

            let name_str = name.to_str()?;
            if is_dot_path_segment(name_str) {
                saw_dot_path = true;
            }
            peeled_segments.push(name_str.to_owned());
        }

        if saw_dot_path {
            peeled_segments.reverse();
            Some(Some(peeled_segments.join("/")))
        } else {
            Some(None)
        }
    }

    fn has_outside_existing_ancestor(&self, candidate: &Path) -> bool {
        for ancestor in candidate.ancestors().skip(1) {
            if is_trivial_ancestor(ancestor) {
                continue;
            }
            if let Ok(anc_canon) = fs::canonicalize(ancestor) {
                return !self.contains(&anc_canon);
            }
        }
        false
    }

    fn parent_is_in_bundle(&self, candidate: &Path) -> bool {
        let Some(parent) = candidate.parent() else {
            return false;
        };
        let parent_dir = normalize_parent_dir(parent);
        fs::canonicalize(parent_dir).is_ok_and(|parent_canon| self.contains(&parent_canon))
    }
}

fn normalize_parent_dir(parent: &Path) -> &Path {
    if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    }
}

fn path_without_trailing_separator(parent: &Path, name: &OsStr) -> PathBuf {
    if parent.as_os_str().is_empty() {
        PathBuf::from(name)
    } else {
        parent.join(name)
    }
}

fn is_trivial_ancestor(path: &Path) -> bool {
    if path.as_os_str().is_empty() {
        return true;
    }
    // Skip filesystem root (`/`, `C:\`) and single `.` relative prefix.
    if path.parent().is_none() {
        return true;
    }
    let mut components = path.components();
    matches!(components.next(), Some(Component::CurDir)) && components.next().is_none()
}

fn has_exact_dir_entry(canonical_dir: &Path, expected_name: &OsStr) -> bool {
    let Ok(read_dir) = fs::read_dir(canonical_dir) else {
        return false;
    };
    for entry in read_dir {
        let Ok(entry) = entry else {
            continue;
        };
        if entry.file_name() == expected_name {
            return true;
        }
    }
    false
}

fn normalized_relative_string(relative: &Path) -> Option<String> {
    let mut segments = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(segment) => segments.push(segment.to_str()?),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(segments.join("/"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{BundleRoot, HostPathResolution};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "okfq-bundle-root-{label}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("temp dir creatable");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            if let Err(err) = fs::remove_dir_all(&self.0) {
                eprintln!("failed to remove {}: {err}", self.0.display());
            }
        }
    }

    #[test]
    fn resolves_host_paths_inside_outside_case_sensitive_and_dot_paths() {
        let temp = TempDir::new("resolve");
        let bundle_dir = temp.0.join("docs");
        let outside_dir = temp.0.join("outside");
        fs::create_dir_all(bundle_dir.join("use-cases")).expect("use-cases dir");
        fs::create_dir_all(bundle_dir.join(".hidden")).expect(".hidden dir");
        fs::create_dir_all(&outside_dir).expect("outside dir");

        let concept = bundle_dir.join("use-cases/validate-bundle.md");
        fs::write(&concept, "---\ntype: Use Case\n---\n").expect("concept file");
        let hidden = bundle_dir.join(".hidden/secret.md");
        fs::write(&hidden, "---\ntype: Concept\n---\n").expect("hidden file");
        let outside = outside_dir.join("other.md");
        fs::write(&outside, "---\ntype: Concept\n---\n").expect("outside file");

        let root = BundleRoot::new(&bundle_dir).expect("bundle root valid");

        // Absolute path inside bundle root (including non-canonical `/var` prefix on macOS).
        assert_eq!(
            root.resolve_host_path(&concept),
            HostPathResolution::InsideBundle("use-cases/validate-bundle.md".into())
        );
        // Bundle root itself resolves to empty relative string.
        assert_eq!(
            root.resolve_host_path(&bundle_dir),
            HostPathResolution::InsideBundle(String::new())
        );
        // Concept path without `.md` resolves via `resolve_host_concept_path`.
        assert_eq!(
            root.resolve_host_concept_path(
                &bundle_dir.join("use-cases/validate-bundle"),
                "docs/use-cases/validate-bundle"
            ),
            HostPathResolution::InsideBundle("use-cases/validate-bundle.md".into())
        );
        // Trailing `/` preserved for directory disambiguation.
        assert_eq!(
            root.resolve_host_concept_path(&bundle_dir.join("use-cases"), "docs/use-cases/"),
            HostPathResolution::InsideBundle("use-cases/".into())
        );
        // Case mismatch inside bundle is rejected even on case-insensitive filesystems.
        assert_eq!(
            root.resolve_host_path(&bundle_dir.join("use-cases/Validate-Bundle.md")),
            HostPathResolution::NotMatched
        );
        // Dot-path inside bundle resolves to its dot-prefixed relative path for pure-core DotPath.
        assert_eq!(
            root.resolve_host_path(&hidden),
            HostPathResolution::InsideBundle(".hidden/secret.md".into())
        );
        // Existing file and nonexistent file under existing dir outside bundle root are rejected.
        assert_eq!(
            root.resolve_host_path(&outside),
            HostPathResolution::OutsideBundleRoot
        );
        assert_eq!(
            root.resolve_host_path(&outside_dir.join("missing.md")),
            HostPathResolution::OutsideBundleRootAncestor
        );
        // Missing file inside bundle root returns NotMatched (not OutsideBundleRoot).
        assert_eq!(
            root.resolve_host_path(&bundle_dir.join("use-cases/missing.md")),
            HostPathResolution::NotMatched
        );
        // Bundle-root-relative missing path starting with `/` returns NotMatched.
        assert_eq!(
            root.resolve_host_path(Path::new("/no-such-top-level-okfq-dir/missing.md")),
            HostPathResolution::NotMatched
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // External symlink inside bundle is rejected as OutsideBundleRoot.
            let ext_link = bundle_dir.join("ext-link.md");
            symlink(&outside, &ext_link).expect("ext symlink");
            assert_eq!(
                root.resolve_host_path(&ext_link),
                HostPathResolution::OutsideBundleRoot
            );
            assert_eq!(
                root.resolve_host_concept_path(&bundle_dir.join("ext-link"), "docs/ext-link"),
                HostPathResolution::OutsideBundleRoot
            );

            // External symlink dir + nonexistent child is rejected as OutsideBundleRootAncestor.
            let ext_dir_link = bundle_dir.join("ext-dir");
            symlink(&outside_dir, &ext_dir_link).expect("ext dir symlink");
            assert_eq!(
                root.resolve_host_path(&ext_dir_link.join("missing.md")),
                HostPathResolution::OutsideBundleRootAncestor
            );

            // In-bundle symlink resolves to its canonical bundle-relative path.
            let in_link = bundle_dir.join("alias.md");
            symlink(&concept, &in_link).expect("in-bundle symlink");
            assert_eq!(
                root.resolve_host_path(&in_link),
                HostPathResolution::InsideBundle("use-cases/validate-bundle.md".into())
            );
            // Case-mismatched symlink name rejected.
            assert_eq!(
                root.resolve_host_path(&bundle_dir.join("ALIAS.MD")),
                HostPathResolution::NotMatched
            );

            // Symlink inside `.hidden/` pointing to a valid concept preserves `.hidden/` prefix.
            let dot_link = bundle_dir.join(".hidden/sneaky.md");
            symlink(&concept, &dot_link).expect("dot symlink");
            assert_eq!(
                root.resolve_host_path(&dot_link),
                HostPathResolution::InsideBundle(".hidden/sneaky.md".into())
            );

            // In-bundle dot-prefixed symlink targeting the bundle root (`.`) preserves its dot-path.
            let dot_root_loop = bundle_dir.join(".dot-root-loop");
            symlink(".", &dot_root_loop).expect("dot root loop symlink");
            assert_eq!(
                root.resolve_host_path(&dot_root_loop.join("use-cases/validate-bundle.md")),
                HostPathResolution::InsideBundle(
                    ".dot-root-loop/use-cases/validate-bundle.md".into()
                )
            );
            assert_eq!(
                root.resolve_host_path(&dot_root_loop),
                HostPathResolution::InsideBundle(".dot-root-loop".into())
            );
            assert_eq!(
                root.resolve_host_path(&PathBuf::from(format!("{}/", dot_root_loop.display()))),
                HostPathResolution::InsideBundle(".dot-root-loop".into())
            );
            assert_eq!(
                root.resolve_host_path(&dot_root_loop.join("use-cases/..")),
                HostPathResolution::InsideBundle(".dot-root-loop/use-cases".into())
            );

            // Non-dot in-bundle directory symlink resolves both without and with a trailing `/`,
            // while a case-mismatched spelling fails even with a trailing `/`.
            let dir_link = bundle_dir.join("sublink");
            symlink(bundle_dir.join("use-cases"), &dir_link).expect("in-bundle dir symlink");
            assert_eq!(
                root.resolve_host_path(&dir_link),
                HostPathResolution::InsideBundle("use-cases".into())
            );
            let dir_link_trailing = PathBuf::from(format!("{}/", dir_link.display()));
            assert_eq!(
                root.resolve_host_path(&dir_link_trailing),
                HostPathResolution::InsideBundle("use-cases".into())
            );
            assert_eq!(
                root.resolve_host_concept_path(&dir_link_trailing, "docs/sublink/"),
                HostPathResolution::InsideBundle("use-cases/".into())
            );
            assert_eq!(
                root.resolve_host_path(&PathBuf::from(format!(
                    "{}/SUBLINK/",
                    bundle_dir.display()
                ))),
                HostPathResolution::NotMatched
            );

            // External symlink pointing to the bundle root itself still resolves in-bundle files.
            let external_root_alias = temp.0.join("docs-link");
            symlink(&bundle_dir, &external_root_alias).expect("external root alias");
            let aliased_root = BundleRoot::new(&external_root_alias).expect("aliased root valid");
            assert_eq!(
                aliased_root
                    .resolve_host_path(&external_root_alias.join("use-cases/validate-bundle.md")),
                HostPathResolution::InsideBundle("use-cases/validate-bundle.md".into())
            );
        }

        // Helper normalization checks for single-component relative paths and trailing separators.
        assert_eq!(super::normalize_parent_dir(Path::new("")), Path::new("."));
        assert_eq!(
            super::normalize_parent_dir(Path::new("docs")),
            Path::new("docs")
        );
        assert_eq!(
            super::path_without_trailing_separator(Path::new(""), std::ffi::OsStr::new("sublink")),
            PathBuf::from("sublink")
        );
        assert_eq!(
            super::path_without_trailing_separator(
                Path::new("docs"),
                std::ffi::OsStr::new("sublink")
            ),
            PathBuf::from("docs/sublink")
        );
    }
}
