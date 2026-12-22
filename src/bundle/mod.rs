//! Filesystem adapter for OKF bundles.
//!
//! This module is the only place in `okfq` that touches the bundle filesystem. It validates the
//! `--bundle path` into a canonical [`BundleRoot`], confines all read-only traversal and loading
//! in [`load_bundle`] to that root while excluding dot-paths (except scoped read-only loading of
//! direct `.json` files under bundle-root `.schema/` into [`crate::BundleSnapshot::schema_entries`])
//! and external-target symbolic links to produce an in-memory [`crate::BundleSnapshot`] for the
//! pure core, and provides the dedicated bundle-confined writer ([`write_markdown_file`] and
//! [`write_formatted_bundle`]) invoked solely by `okfq format` in write mode as a final phase
//! after all pure formatting succeeded to overwrite existing validated in-bundle `.md` files whose
//! formatted bytes differ from original bytes. All failures are reported as typed
//! [`OperationalError`] or [`BundleWriteError`] values instead of panicking.

mod error;
mod loader;
mod root;
mod writer;

pub use crate::bundle::error::{NotDirectoryKind, OperationalError, WritePathRejection};
pub use crate::bundle::loader::load_bundle;
pub use crate::bundle::root::{AncestorBundleHint, BundleRoot, HostPathResolution};
pub use crate::bundle::writer::{
    BundleMarkdownPath, BundleWriteError, WriteOutcome, write_formatted_bundle, write_markdown_file,
};
