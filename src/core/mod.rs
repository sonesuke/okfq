//! Pure OKF v0.3 parsing, validation, canonical YAML 1.2 frontmatter and Markdown/GFM table
//! formatting, reference extraction, URI resolution, dead-link checking, concept filtering,
//! bundle concept-graph traversal, and directory table-of-contents building/rendering core.
//!
//! All modules under `core` operate exclusively on explicit in-memory inputs and return
//! deterministic typed outputs without performing filesystem, environment, process, stdio, or
//! wall-clock I/O.

pub mod bundle;
pub mod bundle_format;
pub mod deadlinks;
pub mod find;
pub mod frontmatter;
pub mod frontmatter_format;
pub mod links;
pub mod markdown_format;
pub mod reference;
pub mod schema;
pub mod timestamp;
pub mod toc;
pub mod uri;
pub mod validate;

pub use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_dot_path_segment, is_markdown_path,
    is_reserved_filename,
};
pub use crate::core::bundle_format::{
    FormattedBundle, FormattedDocument, FormattedFile, format_bundle, format_document,
};
pub use crate::core::deadlinks::{DeadLinkFinding, check_deadlinks};
pub use crate::core::find::{
    FindQuery, FindQueryError, MatchPattern, RawFindQuery, TrustTier, WhereErrorKind,
    WherePredicate, compute_trust_tier, effective_status, find_concepts, is_concept_stale,
};
pub use crate::core::frontmatter::{
    FrontmatterError, FrontmatterSplit, YamlMapping, YamlValue, is_concept_frontmatter,
    parse_frontmatter, parse_frontmatter_yaml, split_frontmatter,
};
pub use crate::core::frontmatter_format::{
    FormatError, FormatErrorCause, FormattedFrontmatter, extract_and_format_frontmatter,
    format_frontmatter, format_frontmatter_block, format_frontmatter_yaml, format_yaml_mapping,
};
pub use crate::core::links::{
    ConceptGraph, Depth, DepthErrorKind, EdgeFilter, EdgeKind, LinkDirection, LinksQuery,
    LinksQueryError, RawLinksQuery, UnknownConceptReason, resolve_starting_concept, traverse_links,
};
pub use crate::core::markdown_format::{display_width, format_markdown_body};
pub use crate::core::reference::{
    ExtractedReference, ReferenceKind, extract_document_references, extract_markdown_links,
    extract_okf_path_fields,
};
pub use crate::core::schema::{
    DRAFT_2020_12_META_SCHEMA_URI, SchemaRefError, SchemaRefTarget, SchemaRegistry,
    UnrepresentableYamlError, is_bundle_root_schema_path, resolve_schema_ref, yaml_mapping_to_json,
};
pub use crate::core::timestamp::{
    UtcTimestamp, is_iso_full_date, is_okf_timestamp, is_rfc3339_date_time, parse_okf_timestamp,
};
pub use crate::core::toc::{
    RawTocQuery, TocDepthErrorKind, TocNode, TocQuery, TocQueryError, TocSubdirErrorKind,
    build_toc, parse_toc_depth, render_bundle_toc, render_toc, resolve_toc_subdir,
};
pub use crate::core::uri::{
    ResolvedReference, has_uri_scheme, is_rfc3986_relative_ref, resolve_uri_reference,
};
pub use crate::core::validate::{
    ValidationFinding, ValidationRule, ValidationSeverity, validate_bundle,
};
