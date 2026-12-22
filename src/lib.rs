//! Library for `okfq`: a pure OKF core, a read-only bundle filesystem adapter, and a Tantivy
//! BM25 search index engine.

pub mod bundle;
pub mod core;
pub mod index;

pub use crate::bundle::{BundleRoot, NotDirectoryKind, OperationalError, load_bundle};

pub use crate::index::{
    BUNDLE_KEY_HEX_LEN, CURRENT_TOKENIZER_SIGNATURE, CachedIndexEntry, INDEX_CACHE_SUBDIR,
    INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION, IndexCache, IndexDirectory, IndexError,
    IndexFreshness, IndexMetadata, IndexPathRejection, IndexSchema, IndexState,
    IndexedDocumentMeta, PATH_FIELD_NAME, PruneReport, STORED_BODY_FIELD_NAME,
    STORED_DESCRIPTION_FIELD_NAME, STORED_HEADINGS_FIELD_NAME, STORED_PASSAGES_FIELD_NAME,
    STORED_TITLE_FIELD_NAME, SearchHit, SearchIndex, SearchTokenizers, StaleReason, build_index,
    build_index_in_ram, build_index_with_tokenizers, compare_freshness, derive_bundle_key,
    format_utc_rfc3339_seconds, is_utc_rfc3339_seconds, open_index, open_index_with_tokenizers,
    read_index_metadata, search_index,
};

pub use crate::core::bundle::{SchemaEntry, is_json_path};

pub use crate::core::{
    AbsentFilterValue, BODY_BM25_WEIGHT, BundleSnapshot, ConceptGraph, DEFAULT_SNIPPET_MAX_COLUMNS,
    DRAFT_2020_12_META_SCHEMA_URI, DeadLinkDiagnostic, DeadLinkFinding, Depth, DepthErrorKind,
    ENGLISH_TOKENIZER_NAME, EdgeFilter, EdgeKind, EdgeLabel, ExtractedReference, FindQuery,
    FindQueryError, FindReport, FormatCheckFinding, FormatDiffReason, FormatDifference,
    FormatError, FormatErrorCause, FormattedBundle, FormattedDocument, FormattedFile,
    FormattedFrontmatter, FrontmatterError, FrontmatterSplit, HEADINGS_BM25_WEIGHT,
    INDEXED_FIELD_SPECS, IndexedFieldSpec, JAPANESE_TOKENIZER_NAME, LinkDirection, LinksQuery,
    LinksQueryError, MatchPattern, MatchedField, MatchedTermSpan, PassageKind, PathField,
    QueryExplanation, RawFindQuery, RawLinksQuery, RawTocQuery, ReachedConcept, ReferenceKind,
    ResolvedReference, SNIPPET_MARKER_ESCAPE_CLOSE, SNIPPET_MARKER_ESCAPE_OPEN, SNIPPET_MATCH_END,
    SNIPPET_MATCH_START, SchemaRefError, SchemaRefTarget, SchemaRegistry, SearchDocument,
    SearchFieldKind, SearchLanguage, SearchMatch, SearchPassage, SelectedSnippet, StepDirection,
    TITLE_BM25_WEIGHT, TocDepthErrorKind, TocNode, TocQuery, TocQueryError, TocSubdirErrorKind,
    TokenHitCount, TrustTier, TypeCount, UnknownConceptReason, UnrepresentableYamlError,
    UtcTimestamp, ValidationFinding, ValidationRule, ValidationSeverity, WhereErrorKind,
    WherePredicate, YamlMapping, YamlValue, build_toc, check_deadlinks, compute_trust_tier,
    declares_okf_version, diagnose_deadlinks, display_width, effective_status,
    escape_snippet_marker_chars, evaluate_find, evaluate_links, extract_and_format_frontmatter,
    extract_document_references, extract_markdown_links, extract_okf_path_fields,
    extract_search_document, extract_search_documents, extract_search_documents_with_mtimes,
    field_bm25_weight, find_concepts, format_bundle, format_document, format_frontmatter,
    format_frontmatter_block, format_frontmatter_yaml, format_markdown_body, format_yaml_mapping,
    has_dot_path_segment, has_uri_scheme, indexed_field_spec, indexed_field_specs,
    is_bundle_root_schema_path, is_concept_frontmatter, is_concept_stale, is_dot_path_segment,
    is_iso_full_date, is_markdown_path, is_okf_timestamp, is_reserved_filename,
    is_rfc3339_date_time, is_rfc3986_relative_ref, list_concept_types, parse_frontmatter,
    parse_frontmatter_yaml, parse_okf_timestamp, parse_toc_depth, render_bundle_toc, render_toc,
    resolve_schema_ref, resolve_starting_concept, resolve_toc_subdir, resolve_uri_reference,
    select_document_snippet, select_document_snippet_pair, select_snippet, select_snippet_pair,
    select_snippet_pair_with_fallback, select_snippet_with_fallback, sha256, sha256_hex,
    split_frontmatter, strip_snippet_markers, tokenizer_name, traverse_links,
    truncate_to_display_width, validate_bundle, yaml_mapping_to_json,
};

/// Returns the `okfq` package name.
#[must_use]
pub const fn package_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

#[cfg(test)]
mod tests {
    use super::package_name;

    #[test]
    fn package_name_is_okfq() {
        assert_eq!(package_name(), "okfq");
    }
}
