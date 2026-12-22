//! Shared helpers for filesystem-boundary integration tests: RAII temporary directories,
//! RAII permission guards, and read-only tree fingerprinting.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Unique temporary directory under `std::env::temp_dir()` removed recursively on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a unique temporary directory whose name starts with `test_name`.
    pub fn new(test_name: &str) -> Self {
        let unique = format!(
            "okfq-test-{}-{}-{}",
            test_name,
            std::process::id(),
            TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir(&path).expect("temporary directory must be creatable");
        Self { path }
    }

    /// Returns the temporary directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `relative_path` joined to the temporary directory.
    pub fn child(&self, relative_path: &str) -> PathBuf {
        self.path.join(relative_path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!(
                "failed to remove temporary directory {}: {error}",
                self.path.display()
            );
        }
    }
}

/// RAII guard that removes permissions from a path and restores them on drop so temporary
/// directories always clean up cleanly even when a test assertion fails.
#[cfg(unix)]
pub struct UnreadableGuard {
    path: PathBuf,
    restore_mode: u32,
}

#[cfg(unix)]
impl UnreadableGuard {
    /// Sets `path` to mode `0o000` and restores `restore_mode` when dropped.
    pub fn new(path: PathBuf, restore_mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000))
            .expect("permissions must be removable");
        Self { path, restore_mode }
    }
}

#[cfg(unix)]
impl Drop for UnreadableGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            fs::set_permissions(&self.path, fs::Permissions::from_mode(self.restore_mode))
        {
            eprintln!(
                "failed to restore permissions on {}: {error}",
                self.path.display()
            );
        }
    }
}

/// Creates the directory `path` and all missing parent directories.
pub fn create_dir(path: &Path) {
    fs::create_dir_all(path).expect("directory must be creatable");
}

/// Writes `content` to the file at `path`, creating missing parent directories.
pub fn write_file(path: &Path, content: impl AsRef<[u8]>) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent directory must be creatable");
    }
    fs::write(path, content).expect("file must be writable");
}

/// Creates a symbolic link at `link` pointing to `target` (Unix only).
#[cfg(unix)]
pub fn symlink(target: impl AsRef<Path>, link: &Path) {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).expect("parent directory must be creatable");
    }
    std::os::unix::fs::symlink(target.as_ref(), link).expect("symbolic link must be creatable");
}

/// Returns `true` when the current process respects `0o000` permission bits (false when running
/// as root or under capabilities that bypass DAC permission checks).
#[cfg(unix)]
pub fn permission_bits_are_enforced() -> bool {
    let dir = TempDir::new("perm-probe");
    let file = dir.child("probe");
    write_file(&file, b"probe");
    let _guard = UnreadableGuard::new(file.clone(), 0o600);
    fs::read(&file).is_err()
}

/// Content and metadata of one filesystem entry, captured without following symbolic links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryFingerprint {
    pub kind: &'static str,
    pub symlink_target: Option<PathBuf>,
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub readonly: bool,
    pub content: Option<Vec<u8>>,
}

/// Captures every entry under `root` (excluding `root` itself) keyed by path relative to `root`.
pub fn fingerprint_tree(root: &Path) -> BTreeMap<PathBuf, EntryFingerprint> {
    let mut tree = BTreeMap::new();
    visit(root, root, &mut tree);
    tree
}

fn visit(root: &Path, dir: &Path, tree: &mut BTreeMap<PathBuf, EntryFingerprint>) {
    let mut children: Vec<_> = fs::read_dir(dir)
        .expect("directory must be listable")
        .map(|entry| entry.expect("directory entry must be readable"))
        .collect();
    children.sort_by_key(fs::DirEntry::file_name);

    for child in children {
        let path = child.path();
        let metadata = fs::symlink_metadata(&path).expect("entry metadata must be readable");
        let file_type = metadata.file_type();
        let (kind, symlink_target, content) = if file_type.is_symlink() {
            (
                "symlink",
                Some(fs::read_link(&path).expect("link target must be readable")),
                None,
            )
        } else if file_type.is_dir() {
            ("dir", None, None)
        } else if file_type.is_file() {
            (
                "file",
                None,
                Some(fs::read(&path).expect("file must be readable")),
            )
        } else {
            ("other", None, None)
        };
        tree.insert(
            path.strip_prefix(root)
                .expect("entry lies under root")
                .to_path_buf(),
            EntryFingerprint {
                kind,
                symlink_target,
                len: metadata.len(),
                modified: metadata.modified().ok(),
                readonly: metadata.permissions().readonly(),
                content,
            },
        );
        if file_type.is_dir() {
            visit(root, &path, tree);
        }
    }
}

/// Renders `n` followed by `singular` when `n == 1` and `plural` otherwise, mirroring the
/// singular-for-one wording of every `okfq` stderr summary line.
#[allow(dead_code)]
pub fn counted(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n == 1 { singular } else { plural })
}
