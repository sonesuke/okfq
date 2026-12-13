//! Tantivy BM25 search index schema, offline Japanese (`vaporetto`) and English (`en_stem`)
//! tokenization, versioned freshness metadata, index construction, and strictly read-only BM25
//! search with snippet selection (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
//!
//! All filesystem access in this module is confined strictly to caller-supplied Tantivy index
//! directories via Tantivy's `Directory` APIs. It never reads or writes the OKF bundle directory,
//! resolves XDG cache paths, or accesses environment variables, processes, standard streams, wall
//! clocks, global mutable state, or network clients.

mod directory;
mod engine;
mod error;
mod metadata;
mod schema;
mod tokenizer;

pub use crate::index::engine::{
    SearchHit, SearchIndex, build_index, build_index_in_ram, build_index_with_tokenizers,
    open_index, open_index_with_tokenizers, read_index_metadata, search_index,
};
pub use crate::index::error::IndexError;
pub use crate::index::metadata::{
    CURRENT_TOKENIZER_SIGNATURE, INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION, IndexFreshness,
    IndexMetadata, IndexedDocumentMeta, StaleReason, compare_freshness,
};
pub use crate::index::schema::{
    IndexSchema, PATH_FIELD_NAME, STORED_BODY_FIELD_NAME, STORED_DESCRIPTION_FIELD_NAME,
    STORED_HEADINGS_FIELD_NAME, STORED_PASSAGES_FIELD_NAME, STORED_TITLE_FIELD_NAME,
};
pub use crate::index::tokenizer::SearchTokenizers;

#[cfg(test)]
mod tests;
