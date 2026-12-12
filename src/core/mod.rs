//! Pure OKF v0.3 parsing, reference extraction, URI resolution, and dead-link checking core.
//!
//! All modules under `core` operate exclusively on explicit in-memory inputs and return
//! deterministic typed outputs without performing filesystem, environment, process, stdio, or
//! wall-clock I/O.

pub mod bundle;
pub mod deadlinks;
pub mod frontmatter;
pub mod reference;
pub mod uri;

pub use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_dot_path_segment, is_markdown_path,
    is_reserved_filename,
};
pub use crate::core::deadlinks::{DeadLinkFinding, check_deadlinks};
pub use crate::core::frontmatter::{
    FrontmatterError, FrontmatterSplit, YamlMapping, YamlValue, is_concept_frontmatter,
    parse_frontmatter, parse_frontmatter_yaml, split_frontmatter,
};
pub use crate::core::reference::{
    ExtractedReference, ReferenceKind, extract_document_references, extract_markdown_links,
    extract_okf_path_fields,
};
pub use crate::core::uri::{
    ResolvedReference, has_uri_scheme, is_rfc3986_relative_ref, resolve_uri_reference,
};
