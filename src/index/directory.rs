//! Strictly read-only Tantivy [`Directory`] wrapper around [`MmapDirectory`]
//! (`docs/behaviors/search.md`, `docs/designs/pure-core-and-io-separation.md`).
//!
//! Tantivy's `MmapDirectory::acquire_lock` opens `.tantivy-meta.lock` with `write(true)` and
//! `create(true)` whenever an `IndexReader` opens segment readers. Wrapping `MmapDirectory` in
//! [`ReadOnlyDirectory`] ensures that opening and searching an existing index never creates lock
//! files, never mutates the filesystem, and works even when the index directory is read-only.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tantivy::directory::error::{
    DeleteError, LockError, OpenDirectoryError, OpenReadError, OpenWriteError,
};
use tantivy::directory::{
    Directory, DirectoryLock, FileHandle, Lock, META_LOCK, MmapDirectory, WatchCallback,
    WatchHandle, WritePtr,
};

use crate::index::error::IndexError;

/// Strictly read-only Tantivy [`Directory`] backed by an existing on-disk [`MmapDirectory`].
#[derive(Debug, Clone)]
pub(crate) struct ReadOnlyDirectory {
    inner: MmapDirectory,
}

impl ReadOnlyDirectory {
    /// Opens an existing directory strictly read-only.
    ///
    /// Returns `Ok(None)` when `path` does not exist on disk.
    pub(crate) fn open(path: &Path) -> Result<Option<Self>, IndexError> {
        match path.try_exists() {
            Ok(false) => return Ok(None),
            Ok(true) => {}
            Err(source) => {
                return Err(IndexError::Io {
                    path: path.to_path_buf(),
                    operation: "inspect index directory",
                    source,
                });
            }
        }
        match MmapDirectory::open(path) {
            Ok(inner) => Ok(Some(Self { inner })),
            Err(OpenDirectoryError::DoesNotExist(_)) => Ok(None),
            Err(OpenDirectoryError::NotADirectory(_)) => Err(IndexError::NotADirectory {
                path: path.to_path_buf(),
            }),
            Err(OpenDirectoryError::IoError { io_error, .. }) => Err(IndexError::Io {
                path: path.to_path_buf(),
                operation: "open index directory",
                source: clone_io_error(&io_error),
            }),
            Err(OpenDirectoryError::FailedToCreateTempDir(io_error)) => Err(IndexError::Io {
                path: path.to_path_buf(),
                operation: "open index directory",
                source: clone_io_error(&io_error),
            }),
        }
    }
}

impl Directory for ReadOnlyDirectory {
    fn get_file_handle(&self, path: &Path) -> Result<Arc<dyn FileHandle>, OpenReadError> {
        self.inner.get_file_handle(path)
    }

    fn delete(&self, path: &Path) -> Result<(), DeleteError> {
        Err(DeleteError::IoError {
            io_error: Arc::new(read_only_io_error()),
            filepath: PathBuf::from(path),
        })
    }

    fn exists(&self, path: &Path) -> Result<bool, OpenReadError> {
        self.inner.exists(path)
    }

    fn open_write(&self, path: &Path) -> Result<WritePtr, OpenWriteError> {
        Err(OpenWriteError::IoError {
            io_error: Arc::new(read_only_io_error()),
            filepath: PathBuf::from(path),
        })
    }

    fn atomic_read(&self, path: &Path) -> Result<Vec<u8>, OpenReadError> {
        self.inner.atomic_read(path)
    }

    fn atomic_write(&self, _path: &Path, _data: &[u8]) -> io::Result<()> {
        Err(read_only_io_error())
    }

    fn sync_directory(&self) -> io::Result<()> {
        Err(read_only_io_error())
    }

    fn acquire_lock(&self, lock: &Lock) -> Result<DirectoryLock, LockError> {
        if lock.filepath == META_LOCK.filepath {
            // Opening a read-only snapshot never runs garbage collection or writes segments, so
            // satisfying `META_LOCK` in memory avoids creating `.tantivy-meta.lock` on disk.
            Ok(DirectoryLock::from(Box::new(())))
        } else {
            Err(LockError::wrap_io_error(read_only_io_error()))
        }
    }

    fn watch(&self, _watch_callback: WatchCallback) -> tantivy::Result<WatchHandle> {
        Ok(WatchHandle::empty())
    }
}

/// Converts a writable [`MmapDirectory::open`] error into a typed [`IndexError`].
pub(crate) fn open_writable_directory(path: &Path) -> Result<MmapDirectory, IndexError> {
    match path.try_exists() {
        Ok(false) => {
            return Err(IndexError::DirectoryNotFound {
                path: path.to_path_buf(),
            });
        }
        Ok(true) => {}
        Err(source) => {
            return Err(IndexError::Io {
                path: path.to_path_buf(),
                operation: "inspect index directory",
                source,
            });
        }
    }
    match MmapDirectory::open(path) {
        Ok(dir) => Ok(dir),
        Err(OpenDirectoryError::DoesNotExist(_)) => Err(IndexError::DirectoryNotFound {
            path: path.to_path_buf(),
        }),
        Err(OpenDirectoryError::NotADirectory(_)) => Err(IndexError::NotADirectory {
            path: path.to_path_buf(),
        }),
        Err(OpenDirectoryError::IoError { io_error, .. })
        | Err(OpenDirectoryError::FailedToCreateTempDir(io_error)) => Err(IndexError::Io {
            path: path.to_path_buf(),
            operation: "open index directory",
            source: clone_io_error(&io_error),
        }),
    }
}

pub(crate) fn clone_io_error(err: &io::Error) -> io::Error {
    io::Error::new(err.kind(), err.to_string())
}

fn read_only_io_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "search index directory is opened strictly read-only",
    )
}
