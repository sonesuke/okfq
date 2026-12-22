//! Tantivy BM25 search index schema, offline Japanese (CJK bigram, schema slot `vaporetto`)
//! and English (`en_stem`)
//! tokenization, versioned freshness metadata, index construction, strictly read-only BM25
//! search with snippet selection, and the dedicated per-bundle XDG/platform cache index directory
//! adapter (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`,
//! `docs/use-cases/index-bundle.md` `REQ-IDX-04`, `docs/rules/pure-core-and-io-separation.md`,
//! `docs/rules/bundle-root-path-isolation.md`).
//!
//! All filesystem writes in this module are confined strictly to validated per-bundle index
//! directories (`<cache_dir>/index/<bundle-key>/`) resolved via `etcetera`
//! (`choose_native_strategy` `cache_dir()`) or an explicit caller-supplied cache root. It never
//! creates, modifies, or deletes any file or directory under `&BundleRoot`, and never accesses
//! `std::env`, processes, standard streams, global mutable state, or network clients directly.

mod directory;
mod engine;
mod error;
mod metadata;
mod schema;
mod storage;
mod tokenizer;

pub use crate::index::engine::{
    SearchHit, SearchIndex, build_index, build_index_in_ram, build_index_with_tokenizers,
    open_index, open_index_with_tokenizers, read_index_metadata, search_index,
};
pub use crate::index::error::{IndexError, IndexPathRejection};
pub use crate::index::metadata::{
    CURRENT_TOKENIZER_SIGNATURE, INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION, IndexFreshness,
    IndexMetadata, IndexState, IndexedDocumentMeta, StaleReason, compare_freshness,
    format_utc_rfc3339_seconds, is_utc_rfc3339_seconds,
};
pub use crate::index::schema::{
    IndexSchema, PATH_FIELD_NAME, STORED_BODY_FIELD_NAME, STORED_DESCRIPTION_FIELD_NAME,
    STORED_HEADINGS_FIELD_NAME, STORED_PASSAGES_FIELD_NAME, STORED_TITLE_FIELD_NAME,
};
pub use crate::index::storage::{
    BUNDLE_KEY_HEX_LEN, CachedIndexEntry, INDEX_CACHE_SUBDIR, IndexCache, IndexDirectory,
    PruneReport, derive_bundle_key,
};
pub use crate::index::tokenizer::SearchTokenizers;

#[cfg(test)]
mod tests;
