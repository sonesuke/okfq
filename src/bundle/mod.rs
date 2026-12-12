//! Read-only filesystem adapter for OKF bundles.
//!
//! This module is the only place in `okfq` that touches the bundle filesystem. It validates the
//! `--bundle path` into a canonical [`BundleRoot`], confines all traversal and reading to that
//! root while excluding dot-paths and external-target symbolic links, and produces an in-memory
//! [`BundleSnapshot`] for the pure core. It never calls filesystem-mutating APIs and reports
//! failures as typed [`OperationalError`] values instead of panicking.

mod error;
mod loader;
mod root;

pub use crate::bundle::error::{NotDirectoryKind, OperationalError};
pub use crate::bundle::loader::load_bundle;
pub use crate::bundle::root::BundleRoot;
