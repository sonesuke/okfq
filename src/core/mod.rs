//! Pure OKF v0.3 parsing, validation, canonical YAML 1.2 frontmatter and Markdown/GFM table
//! formatting, reference extraction, URI resolution, dead-link checking, concept filtering,
//! bundle concept-graph traversal, directory table-of-contents building/rendering, SHA-256
//! hashing, and search document extraction / tokenizer configuration / snippet selection core.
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
pub mod hash;
pub mod links;
pub mod markdown_format;
pub mod reference;
pub mod schema;
pub mod search;
pub mod timestamp;
pub mod toc;
pub mod uri;
pub mod validate;

pub use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_dot_path_segment, is_markdown_path,
    is_reserved_filename,
};
pub use crate::core::bundle_format::{
    FormatCheckFinding, FormatDiffReason, FormatDifference, FormattedBundle, FormattedDocument,
    FormattedFile, format_bundle, format_document,
};
pub use crate::core::deadlinks::{
    DeadLinkDiagnostic, DeadLinkFinding, check_deadlinks, diagnose_deadlinks,
};
pub use crate::core::find::{
    AbsentFilterValue, FindQuery, FindQueryError, FindReport, MatchPattern, RawFindQuery,
    TrustTier, TypeCount, WhereErrorKind, WherePredicate, compute_trust_tier, effective_status,
    evaluate_find, find_concepts, is_concept_stale, list_concept_types,
};
pub use crate::core::frontmatter::{
    FrontmatterError, FrontmatterSplit, YamlMapping, YamlValue, declares_okf_version,
    is_concept_frontmatter, parse_frontmatter, parse_frontmatter_yaml, split_frontmatter,
};
pub use crate::core::frontmatter_format::{
    FormatError, FormatErrorCause, FormattedFrontmatter, extract_and_format_frontmatter,
    format_frontmatter, format_frontmatter_block, format_frontmatter_yaml, format_yaml_mapping,
};
pub use crate::core::hash::{sha256, sha256_hex};
pub use crate::core::links::{
    ConceptGraph, Depth, DepthErrorKind, EdgeFilter, EdgeKind, EdgeLabel, LinkDirection,
    LinksQuery, LinksQueryError, PathField, RawLinksQuery, ReachedConcept, StepDirection,
    UnknownConceptReason, evaluate_links, resolve_starting_concept, traverse_links,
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
pub use crate::core::search::{
    BODY_BM25_WEIGHT, DEFAULT_SNIPPET_MAX_COLUMNS, ENGLISH_TOKENIZER_NAME, HEADINGS_BM25_WEIGHT,
    INDEXED_FIELD_SPECS, IndexedFieldSpec, JAPANESE_TOKENIZER_NAME, MatchedField, MatchedTermSpan,
    PassageKind, QueryExplanation, SNIPPET_MARKER_ESCAPE_CLOSE, SNIPPET_MARKER_ESCAPE_OPEN,
    SNIPPET_MATCH_END, SNIPPET_MATCH_START, SearchDocument, SearchFieldKind, SearchLanguage,
    SearchMatch, SearchPassage, SelectedSnippet, TITLE_BM25_WEIGHT, TokenHitCount,
    escape_snippet_marker_chars, extract_search_document, extract_search_documents,
    extract_search_documents_with_mtimes, field_bm25_weight, indexed_field_spec,
    indexed_field_specs, select_document_snippet, select_document_snippet_pair, select_snippet,
    select_snippet_pair, select_snippet_pair_with_fallback, select_snippet_with_fallback,
    strip_snippet_markers, tokenizer_name, truncate_to_display_width,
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
