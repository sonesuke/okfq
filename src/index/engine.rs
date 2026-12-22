//! Tantivy index construction, strictly read-only opening, and weighted BM25 search with
//! deterministic tie-breaking and snippet selection (`docs/behaviors/build-index.md`,
//! `docs/behaviors/search.md`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use tantivy::collector::{Collector, Count, SegmentCollector};
use tantivy::directory::error::OpenReadError;
use tantivy::directory::{Directory, RamDirectory};
use tantivy::query::{BooleanQuery, BoostQuery, Query, TermQuery};
use tantivy::schema::IndexRecordOption;
use tantivy::tokenizer::TokenStream;
use tantivy::{
    DocAddress, DocId, Index, IndexReader, IndexSettings, IndexWriter, ReloadPolicy, Score,
    Searcher, SegmentOrdinal, SegmentReader, TantivyDocument, TantivyError, Term,
};

use crate::core::{
    DEFAULT_SNIPPET_MAX_COLUMNS, INDEXED_FIELD_SPECS, MatchedField, MatchedTermSpan,
    QueryExplanation, SearchDocument, SearchFieldKind, SearchLanguage, SearchMatch, TokenHitCount,
    UtcTimestamp, select_snippet_pair_with_fallback,
};
use crate::index::directory::{ReadOnlyDirectory, clone_io_error, open_writable_directory};
use crate::index::error::IndexError;
use crate::index::metadata::{
    CURRENT_TOKENIZER_SIGNATURE, INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION, IndexMetadata,
};
use crate::index::schema::IndexSchema;
use crate::index::tokenizer::SearchTokenizers;

/// Single-thread Tantivy writer memory budget (16 MiB, safely above Tantivy's 15 MiB minimum).
const WRITER_MEMORY_BUDGET_BYTES: usize = 16 * 1024 * 1024;

/// Tantivy's own metadata file name inside an index directory (`meta.json`).
const TANTIVY_META_FILENAME: &str = "meta.json";

/// Synthetic display path used in [`IndexError`] diagnostics for pure in-memory indexes.
const IN_MEMORY_INDEX_PATH: &str = "<in-memory-index>";

/// Single ranked concept hit returned by weighted BM25 search (`docs/behaviors/search.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    /// Bundle-relative concept file path (`.md` suffix, `/` separator, no leading `./` or `/`).
    pub path: String,
    /// Single-line plain-text snippet bounded to at most 120 Unicode UAX #11 display columns with
    /// `...` elisions (or frontmatter `description` / `title` fallback on title-only matches),
    /// without highlight markers or escaping (used in `--format json`).
    pub snippet: String,
    /// Single-line text-mode snippet derived from the same 120-column window as [`Self::snippet`],
    /// with matched query terms wrapped in `[[` / `]]` (counted as zero display width) and literal
    /// `[` / `]` in source text escaped as `[\[` / `[\]]` (before `\:` line escaping).
    pub marked_snippet: String,
    /// Matched query term UTF-8 byte spans in the concept's `headings` and `body` text, sorted
    /// deterministically. Empty when the query matched solely in frontmatter `title`.
    pub matched_spans: Vec<MatchedTermSpan>,
    /// Deduplicated matched query term occurrences across `title`, `headings`, and `body` with
    /// exact UTF-8 byte offsets into each stored field text, ordered by field (`title`,
    /// `headings`, `body`) then ascending `(start, end)`.
    pub matches: Vec<SearchMatch>,
    /// Summed weighted BM25 relevance score across matching fields and languages.
    pub score: f32,
}

/// Opened, strictly read-only Tantivy search index handle supporting BM25 queries and metadata
/// inspection.
pub struct SearchIndex {
    path: PathBuf,
    schema: IndexSchema,
    metadata: IndexMetadata,
    reader: IndexReader,
    tokenizers: SearchTokenizers,
}

impl fmt::Debug for SearchIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchIndex")
            .field("path", &self.path)
            .field("doc_count", &self.metadata.documents.len())
            .field("schema_version", &self.metadata.schema_version)
            .finish_non_exhaustive()
    }
}

impl SearchIndex {
    /// Returns the filesystem path (or `<in-memory-index>`) associated with this index handle.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    /// Returns the validated [`IndexMetadata`] persisted with this index.
    #[must_use]
    pub const fn metadata(&self) -> &IndexMetadata {
        &self.metadata
    }

    /// Returns the validated [`IndexSchema`] of this index.
    #[must_use]
    pub const fn schema(&self) -> &IndexSchema {
        &self.schema
    }

    /// Returns the number of indexed concepts recorded in [`Self::metadata`].
    #[must_use]
    pub fn doc_count(&self) -> usize {
        self.metadata.documents.len()
    }

    /// Executes a weighted Japanese + English BM25 search for `query`, returning up to `limit`
    /// [`SearchHit`] results ordered by descending BM25 score with ties broken deterministically
    /// by ascending lexicographical `path` and snippets bounded to
    /// [`DEFAULT_SNIPPET_MAX_COLUMNS`] (120) display columns (`docs/behaviors/search.md`).
    ///
    /// Queries that produce zero indexable tokens (for example, empty, whitespace-only,
    /// punctuation-only, or English stop-word-only queries) and `limit == 0` return `Ok(vec![])`
    /// cleanly without error or panicking.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] if Tantivy query execution fails or a stored document is corrupt.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, IndexError> {
        self.search_with_snippet_columns(query, limit, DEFAULT_SNIPPET_MAX_COLUMNS)
    }

    /// Executes a weighted BM25 search like [`Self::search`] with an explicit `max_snippet_columns`
    /// display-width bound.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] if Tantivy query execution fails or a stored document is corrupt.
    pub fn search_with_snippet_columns(
        &self,
        query: &str,
        limit: usize,
        max_snippet_columns: usize,
    ) -> Result<Vec<SearchHit>, IndexError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let ja_terms = self
            .tokenizers
            .tokenize_terms(SearchLanguage::Japanese, query);
        let en_terms = self
            .tokenizers
            .tokenize_terms(SearchLanguage::English, query);

        let Some(tantivy_query) = build_weighted_bm25_query(&self.schema, &ja_terms, &en_terms)
        else {
            return Ok(Vec::new());
        };

        let searcher = self.reader.searcher();
        let mut scored_docs = searcher
            .search(&tantivy_query, &AllScoresCollector)
            .map_err(|source| IndexError::Tantivy {
                path: self.path.clone(),
                operation: "execute search query",
                source,
            })?;

        if scored_docs.is_empty() {
            return Ok(Vec::new());
        }

        // Order all matching `(score, DocAddress)` pairs by descending score so we can trim
        // strictly below the `limit`-th score while preserving every tie at the cutoff score.
        scored_docs.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });

        if scored_docs.len() > limit
            && let Some(&(cutoff_score, _)) = scored_docs.get(limit.saturating_sub(1))
        {
            let keep_len = scored_docs
                .iter()
                .take_while(|(score, _)| score.total_cmp(&cutoff_score) != Ordering::Less)
                .count();
            scored_docs.truncate(keep_len);
        }

        let mut candidates = Vec::with_capacity(scored_docs.len());
        for (score, doc_addr) in scored_docs {
            let doc: TantivyDocument =
                searcher
                    .doc(doc_addr)
                    .map_err(|source| IndexError::Tantivy {
                        path: self.path.clone(),
                        operation: "retrieve matched document",
                        source,
                    })?;
            let stored = self.schema.decode_document(&doc, &self.path)?;
            candidates.push((score, stored));
        }

        // Break ties deterministically by ascending lexicographical (Unicode code point) `path`.
        candidates.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.path.cmp(&right.1.path))
        });
        candidates.truncate(limit);

        let ja_term_set: BTreeSet<String> = ja_terms.into_iter().collect();
        let en_term_set: BTreeSet<String> = en_terms.into_iter().collect();

        let mut hits = Vec::with_capacity(candidates.len());
        for (score, stored) in candidates {
            let mut matched_spans = Vec::new();
            self.tokenizers.collect_matched_spans(
                MatchedField::Headings,
                &stored.headings,
                &ja_term_set,
                &en_term_set,
                &mut matched_spans,
            );
            self.tokenizers.collect_matched_spans(
                MatchedField::Body,
                &stored.body,
                &ja_term_set,
                &en_term_set,
                &mut matched_spans,
            );
            matched_spans.sort_by(|left, right| {
                left.field
                    .cmp(&right.field)
                    .then_with(|| left.byte_range.start.cmp(&right.byte_range.start))
                    .then_with(|| left.byte_range.end.cmp(&right.byte_range.end))
            });
            matched_spans.dedup();

            let title_spans = collect_text_matched_ranges(
                &self.tokenizers,
                &stored.title,
                &ja_term_set,
                &en_term_set,
            );

            let matches = build_field_matches(
                &stored.title,
                &stored.headings,
                &stored.body,
                &title_spans,
                &matched_spans,
            );

            let title_fallback = (!stored.title.is_empty()).then_some(stored.title.as_str());
            let selected = select_snippet_pair_with_fallback(
                &stored.passages,
                &matched_spans,
                &title_spans,
                stored.description.as_deref(),
                title_fallback,
                max_snippet_columns,
            );

            hits.push(SearchHit {
                path: stored.path,
                snippet: selected.plain,
                marked_snippet: selected.marked,
                matched_spans,
                matches,
                score,
            });
        }

        Ok(hits)
    }

    /// Tokenizes `query` for both Japanese (context-independent CJK character-bigram; unigram for
    /// single-character runs) and English (`en_stem`) and counts the number of distinct indexed
    /// concepts matching each token across that language's indexed fields (`title`, `headings`,
    /// `body`), independent of `--limit` (`docs/behaviors/search.md`, `REQ-SRCH-11`).
    ///
    /// # Errors
    ///
    /// Returns [`IndexError`] if Tantivy count execution fails.
    pub fn explain_query(&self, query: &str) -> Result<QueryExplanation, IndexError> {
        let ja_terms = self
            .tokenizers
            .tokenize_terms(SearchLanguage::Japanese, query);
        let en_terms = self
            .tokenizers
            .tokenize_terms(SearchLanguage::English, query);

        let searcher = self.reader.searcher();
        let japanese = count_language_token_hits(
            &searcher,
            &self.schema,
            &self.path,
            SearchLanguage::Japanese,
            &ja_terms,
        )?;
        let english = count_language_token_hits(
            &searcher,
            &self.schema,
            &self.path,
            SearchLanguage::English,
            &en_terms,
        )?;

        Ok(QueryExplanation { japanese, english })
    }
}

/// Builds a fresh Tantivy search index in the caller-supplied existing empty directory
/// `index_dir`, indexing one document per [`SearchDocument`], committing cleanly, and atomically
/// persisting versioned [`IndexMetadata`] (`docs/behaviors/build-index.md`).
///
/// Filesystem access is strictly confined to `index_dir` via Tantivy's directory APIs; this
/// function never creates `index_dir` itself and never reads or writes the bundle directory.
///
/// # Errors
///
/// Returns [`IndexError`] if `index_dir` is missing, not a directory, unwritable, already
/// contains an index, or if tokenizer initialization or Tantivy indexing fails.
pub fn build_index(
    index_dir: &Path,
    documents: &[SearchDocument],
) -> Result<IndexMetadata, IndexError> {
    let tokenizers = SearchTokenizers::new()?;
    build_index_with_tokenizers(index_dir, documents, &tokenizers)
}

/// Builds a fresh Tantivy search index in `index_dir` reusing caller-supplied `tokenizers`
/// (avoiding repeated Vaporetto model loading across multiple builds without global mutable
/// state).
///
/// # Errors
///
/// Returns [`IndexError`] on directory, schema, Tantivy, or metadata write failure.
pub fn build_index_with_tokenizers(
    index_dir: &Path,
    documents: &[SearchDocument],
    tokenizers: &SearchTokenizers,
) -> Result<IndexMetadata, IndexError> {
    build_index_with_context(index_dir, documents, tokenizers, None, None)
}

/// Builds a fresh Tantivy search index in `index_dir`, recording optional canonical `bundle_path`
/// and last-built UTC timestamp `built_at` in `okfq-index-meta.json`.
pub(crate) fn build_index_with_context(
    index_dir: &Path,
    documents: &[SearchDocument],
    tokenizers: &SearchTokenizers,
    bundle_path: Option<&Path>,
    built_at: Option<UtcTimestamp>,
) -> Result<IndexMetadata, IndexError> {
    let mmap_dir = open_writable_directory(index_dir)?;
    let (_index, metadata) = build_index_in_directory(
        Box::new(mmap_dir),
        index_dir,
        documents,
        tokenizers,
        bundle_path,
        built_at,
    )?;
    Ok(metadata)
}

/// Builds a fresh Tantivy search index purely in memory using [`RamDirectory`] and returns an
/// immediately searchable [`SearchIndex`] without touching the local filesystem.
///
/// # Errors
///
/// Returns [`IndexError`] if Tantivy indexing or metadata encoding fails.
pub fn build_index_in_ram(
    documents: &[SearchDocument],
    tokenizers: &SearchTokenizers,
) -> Result<SearchIndex, IndexError> {
    let ram_dir = RamDirectory::create();
    let virtual_path = Path::new(IN_MEMORY_INDEX_PATH);
    let (index, metadata) = build_index_in_directory(
        Box::new(ram_dir),
        virtual_path,
        documents,
        tokenizers,
        None,
        None,
    )?;
    let schema =
        IndexSchema::from_existing(&index.schema(), virtual_path, Some(metadata.schema_version))?;
    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .map_err(|source| IndexError::Tantivy {
            path: virtual_path.to_path_buf(),
            operation: "open in-memory index reader",
            source,
        })?;
    Ok(SearchIndex {
        path: virtual_path.to_path_buf(),
        schema,
        metadata,
        reader,
        tokenizers: tokenizers.clone(),
    })
}

/// Reads and validates only the persisted [`IndexMetadata`] from `index_dir` strictly read-only,
/// without loading Tantivy segments or initializing the Vaporetto model.
///
/// Returns `Ok(None)` when `index_dir` does not exist or contains neither Tantivy's `meta.json`
/// nor `okfq-index-meta.json`. Preserves parsed `schema_version` and `tokenizer_signature` values
/// so callers can pass the result directly to [`crate::index::compare_freshness`].
///
/// # Errors
///
/// Returns [`IndexError::NotADirectory`], [`IndexError::Io`], or [`IndexError::CorruptMetadata`]
/// when the directory is inaccessible, only one of `meta.json` / `okfq-index-meta.json` exists,
/// or the metadata JSON is malformed.
pub fn read_index_metadata(index_dir: &Path) -> Result<Option<IndexMetadata>, IndexError> {
    let Some(dir) = ReadOnlyDirectory::open(index_dir)? else {
        return Ok(None);
    };
    read_metadata_from_directory(&dir, index_dir)
}

/// Opens an existing Tantivy search index in `index_dir` strictly read-only (zero writes and zero
/// lockfile creation), verifying its metadata, schema version, tokenizer signature, and Tantivy
/// schema (`docs/behaviors/search.md`).
///
/// Returns `Ok(None)` when `index_dir` does not exist or contains no index yet.
///
/// # Errors
///
/// Returns [`IndexError`] when `index_dir` is not a directory, unreadable, corrupt, missing
/// metadata, or incompatible with [`INDEX_SCHEMA_VERSION`] / [`CURRENT_TOKENIZER_SIGNATURE`].
pub fn open_index(index_dir: &Path) -> Result<Option<SearchIndex>, IndexError> {
    let Some(dir) = ReadOnlyDirectory::open(index_dir)? else {
        return Ok(None);
    };
    let Some(metadata) = read_metadata_from_directory(&dir, index_dir)? else {
        return Ok(None);
    };
    let tokenizers = SearchTokenizers::new()?;
    open_from_directory_and_metadata(dir, index_dir, metadata, &tokenizers).map(Some)
}

/// Opens an existing Tantivy search index in `index_dir` strictly read-only using caller-supplied
/// `tokenizers` (avoiding repeated Vaporetto model initialization without global mutable state).
///
/// Returns `Ok(None)` when `index_dir` does not exist or contains no index yet.
///
/// # Errors
///
/// Returns [`IndexError`] when `index_dir` is not a directory, unreadable, corrupt, missing
/// metadata, or incompatible with the current schema or tokenizer configuration.
pub fn open_index_with_tokenizers(
    index_dir: &Path,
    tokenizers: &SearchTokenizers,
) -> Result<Option<SearchIndex>, IndexError> {
    let Some(dir) = ReadOnlyDirectory::open(index_dir)? else {
        return Ok(None);
    };
    let Some(metadata) = read_metadata_from_directory(&dir, index_dir)? else {
        return Ok(None);
    };
    open_from_directory_and_metadata(dir, index_dir, metadata, tokenizers).map(Some)
}

/// Convenience helper that opens the existing index at `index_dir` strictly read-only and runs
/// weighted BM25 search for `query` up to `limit` hits.
///
/// Returns `Ok(None)` when no index exists at `index_dir`.
///
/// # Errors
///
/// Returns [`IndexError`] when the index is unreadable, corrupt, incompatible, or search fails.
pub fn search_index(
    index_dir: &Path,
    query: &str,
    limit: usize,
) -> Result<Option<Vec<SearchHit>>, IndexError> {
    let Some(index) = open_index(index_dir)? else {
        return Ok(None);
    };
    index.search(query, limit).map(Some)
}

fn build_index_in_directory(
    directory: Box<dyn Directory>,
    index_path: &Path,
    documents: &[SearchDocument],
    tokenizers: &SearchTokenizers,
    bundle_path: Option<&Path>,
    built_at: Option<UtcTimestamp>,
) -> Result<(Index, IndexMetadata), IndexError> {
    let tantivy_meta_exists = check_entry_exists(
        directory.as_ref(),
        Path::new(TANTIVY_META_FILENAME),
        index_path,
    )?;
    let okfq_meta_exists = check_entry_exists(
        directory.as_ref(),
        Path::new(INDEX_METADATA_FILENAME),
        index_path,
    )?;
    if tantivy_meta_exists || okfq_meta_exists {
        return Err(IndexError::IndexAlreadyExists {
            path: index_path.to_path_buf(),
        });
    }

    let index_schema = IndexSchema::build();
    let index = Index::create(
        directory,
        index_schema.schema().clone(),
        IndexSettings::default(),
    )
    .map_err(|source| map_tantivy_create_error(index_path, source))?;
    tokenizers.register_on(&index);

    let mut ordered_docs: BTreeMap<&str, &SearchDocument> = BTreeMap::new();
    for doc in documents {
        ordered_docs.insert(doc.path.as_str(), doc);
    }

    let mut writer: IndexWriter<TantivyDocument> = index
        .writer_with_num_threads(1, WRITER_MEMORY_BUDGET_BYTES)
        .map_err(|source| map_tantivy_write_error(index_path, "create index writer", source))?;

    for doc in ordered_docs.values() {
        let tantivy_doc = index_schema.encode_document(doc, index_path)?;
        writer
            .add_document(tantivy_doc)
            .map_err(|source| map_tantivy_write_error(index_path, "add document", source))?;
    }

    writer
        .commit()
        .map_err(|source| map_tantivy_write_error(index_path, "commit index", source))?;
    writer
        .wait_merging_threads()
        .map_err(|source| map_tantivy_write_error(index_path, "finalize index merges", source))?;

    let metadata = IndexMetadata::from_documents_with_context(documents, bundle_path, built_at);
    let metadata_bytes = metadata.to_json_bytes(index_path)?;
    index
        .directory()
        .atomic_write(Path::new(INDEX_METADATA_FILENAME), &metadata_bytes)
        .map_err(|source| IndexError::Io {
            path: index_path.join(INDEX_METADATA_FILENAME),
            operation: "write index metadata",
            source,
        })?;

    Ok((index, metadata))
}

fn read_metadata_from_directory(
    dir: &dyn Directory,
    index_path: &Path,
) -> Result<Option<IndexMetadata>, IndexError> {
    let tantivy_meta_exists =
        check_entry_exists(dir, Path::new(TANTIVY_META_FILENAME), index_path)?;
    let okfq_meta_exists = check_entry_exists(dir, Path::new(INDEX_METADATA_FILENAME), index_path)?;

    if !tantivy_meta_exists && !okfq_meta_exists {
        return Ok(None);
    }
    if tantivy_meta_exists && !okfq_meta_exists {
        return Err(IndexError::CorruptMetadata {
            path: index_path.join(INDEX_METADATA_FILENAME),
            detail: format!(
                "Tantivy index exists without freshness metadata file '{INDEX_METADATA_FILENAME}'"
            ),
        });
    }
    if !tantivy_meta_exists && okfq_meta_exists {
        return Err(IndexError::CorruptMetadata {
            path: index_path.to_path_buf(),
            detail: format!(
                "freshness metadata '{INDEX_METADATA_FILENAME}' exists without Tantivy '{TANTIVY_META_FILENAME}'"
            ),
        });
    }

    let raw_bytes = dir
        .atomic_read(Path::new(INDEX_METADATA_FILENAME))
        .map_err(|err| map_open_read_error(err, &index_path.join(INDEX_METADATA_FILENAME)))?;
    let metadata = IndexMetadata::from_json_bytes(&raw_bytes, index_path)?;
    Ok(Some(metadata))
}

fn open_from_directory_and_metadata(
    dir: ReadOnlyDirectory,
    index_path: &Path,
    metadata: IndexMetadata,
    tokenizers: &SearchTokenizers,
) -> Result<SearchIndex, IndexError> {
    if metadata.schema_version != INDEX_SCHEMA_VERSION {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version: Some(metadata.schema_version),
            detail: "persisted index schema_version does not match current okfq version".to_owned(),
        });
    }

    if metadata.tokenizer_signature != CURRENT_TOKENIZER_SIGNATURE {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version: Some(metadata.schema_version),
            detail: format!(
                "tokenizer signature '{}' does not match expected '{}'",
                metadata.tokenizer_signature, CURRENT_TOKENIZER_SIGNATURE
            ),
        });
    }

    let index = Index::open(dir).map_err(|source| map_tantivy_open_error(index_path, source))?;
    let schema =
        IndexSchema::from_existing(&index.schema(), index_path, Some(metadata.schema_version))?;
    tokenizers.register_on(&index);

    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()
        .map_err(|source| map_tantivy_open_error(index_path, source))?;

    Ok(SearchIndex {
        path: index_path.to_path_buf(),
        schema,
        metadata,
        reader,
        tokenizers: tokenizers.clone(),
    })
}

fn collect_text_matched_ranges(
    tokenizers: &SearchTokenizers,
    text: &str,
    ja_terms: &BTreeSet<String>,
    en_terms: &BTreeSet<String>,
) -> Vec<Range<usize>> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for (language, terms) in [
        (SearchLanguage::Japanese, ja_terms),
        (SearchLanguage::English, en_terms),
    ] {
        if terms.is_empty() {
            continue;
        }
        let mut analyzer = tokenizers.analyzer(language);
        let mut stream = analyzer.token_stream(text);
        while stream.advance() {
            let token = stream.token();
            if terms.contains(token.text.as_str())
                && token.offset_from < token.offset_to
                && text.get(token.offset_from..token.offset_to).is_some()
            {
                ranges.push(token.offset_from..token.offset_to);
            }
        }
    }
    ranges.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| left.end.cmp(&right.end))
    });
    ranges.dedup();
    ranges
}

fn build_field_matches(
    title: &str,
    headings: &str,
    body: &str,
    title_spans: &[Range<usize>],
    matched_spans: &[MatchedTermSpan],
) -> Vec<SearchMatch> {
    let mut matches = Vec::with_capacity(title_spans.len().saturating_add(matched_spans.len()));

    for range in title_spans {
        if let Some(slice) = title.get(range.start..range.end) {
            matches.push(SearchMatch {
                field: SearchFieldKind::Title,
                start: range.start,
                end: range.end,
                term: slice.to_owned(),
            });
        }
    }

    for span in matched_spans {
        let (field, source) = match span.field {
            MatchedField::Headings => (SearchFieldKind::Headings, headings),
            MatchedField::Body => (SearchFieldKind::Body, body),
        };
        if let Some(slice) = source.get(span.byte_range.start..span.byte_range.end) {
            matches.push(SearchMatch {
                field,
                start: span.byte_range.start,
                end: span.byte_range.end,
                term: slice.to_owned(),
            });
        }
    }

    matches.sort();
    matches.dedup();
    matches
}

fn count_language_token_hits(
    searcher: &Searcher,
    schema: &IndexSchema,
    index_path: &Path,
    language: SearchLanguage,
    terms: &[String],
) -> Result<Vec<TokenHitCount>, IndexError> {
    let mut counts = Vec::with_capacity(terms.len());
    for token in terms {
        let field_queries: Vec<Box<dyn Query>> = SearchFieldKind::ALL
            .iter()
            .map(|&kind| {
                let field = schema.indexed_field(kind, language);
                let term = Term::from_field_text(field, token);
                Box::new(TermQuery::new(term, IndexRecordOption::Basic)) as Box<dyn Query>
            })
            .collect();
        let union = BooleanQuery::union(field_queries);
        let hits = searcher
            .search(&union, &Count)
            .map_err(|source| IndexError::Tantivy {
                path: index_path.to_path_buf(),
                operation: "count query token hits",
                source,
            })?;
        counts.push(TokenHitCount {
            token: token.clone(),
            hits,
        });
    }
    Ok(counts)
}

fn build_weighted_bm25_query(
    schema: &IndexSchema,
    ja_terms: &[String],
    en_terms: &[String],
) -> Option<Box<dyn Query>> {
    let mut field_queries: Vec<Box<dyn Query>> = Vec::with_capacity(INDEXED_FIELD_SPECS.len());

    for spec in INDEXED_FIELD_SPECS {
        let terms = match spec.language {
            SearchLanguage::Japanese => ja_terms,
            SearchLanguage::English => en_terms,
        };
        if terms.is_empty() {
            continue;
        }
        let field = schema.indexed_field(spec.kind, spec.language);
        let term_queries: Vec<Box<dyn Query>> = terms
            .iter()
            .map(|text| {
                let term = Term::from_field_text(field, text);
                Box::new(TermQuery::new(term, IndexRecordOption::WithFreqs)) as Box<dyn Query>
            })
            .collect();
        let field_disjunction = BooleanQuery::union(term_queries);
        let boosted = BoostQuery::new(Box::new(field_disjunction), spec.bm25_weight);
        field_queries.push(Box::new(boosted));
    }

    if field_queries.is_empty() {
        None
    } else {
        Some(Box::new(BooleanQuery::union(field_queries)))
    }
}

fn check_entry_exists(
    dir: &dyn Directory,
    entry: &Path,
    index_path: &Path,
) -> Result<bool, IndexError> {
    dir.exists(entry)
        .map_err(|err| map_open_read_error(err, &index_path.join(entry)))
}

fn map_open_read_error(err: OpenReadError, path: &Path) -> IndexError {
    match err {
        OpenReadError::FileDoesNotExist(_) => IndexError::CorruptMetadata {
            path: path.to_path_buf(),
            detail: "expected index file vanished while reading".to_owned(),
        },
        OpenReadError::IoError { io_error, .. } => IndexError::Io {
            path: path.to_path_buf(),
            operation: "read index directory",
            source: clone_io_error(&io_error),
        },
        OpenReadError::IncompatibleIndex(incompat) => IndexError::IncompatibleSchema {
            path: path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version: None,
            detail: format!("{incompat:?}"),
        },
    }
}

fn map_tantivy_create_error(index_path: &Path, source: TantivyError) -> IndexError {
    match source {
        TantivyError::IndexAlreadyExists => IndexError::IndexAlreadyExists {
            path: index_path.to_path_buf(),
        },
        TantivyError::IoError(io_error) => IndexError::Io {
            path: index_path.to_path_buf(),
            operation: "create index",
            source: clone_io_error(&io_error),
        },
        other => IndexError::Tantivy {
            path: index_path.to_path_buf(),
            operation: "create index",
            source: other,
        },
    }
}

fn map_tantivy_write_error(
    index_path: &Path,
    operation: &'static str,
    source: TantivyError,
) -> IndexError {
    match source {
        TantivyError::IoError(io_error) => IndexError::Io {
            path: index_path.to_path_buf(),
            operation,
            source: clone_io_error(&io_error),
        },
        other => IndexError::Tantivy {
            path: index_path.to_path_buf(),
            operation,
            source: other,
        },
    }
}

fn map_tantivy_open_error(index_path: &Path, source: TantivyError) -> IndexError {
    match source {
        TantivyError::IoError(io_error) => IndexError::Io {
            path: index_path.to_path_buf(),
            operation: "open index",
            source: clone_io_error(&io_error),
        },
        other => IndexError::Tantivy {
            path: index_path.to_path_buf(),
            operation: "open index",
            source: other,
        },
    }
}

/// Lightweight Tantivy [`Collector`] gathering every matching `(Score, DocAddress)` pair so top-k
/// selection can break score ties deterministically by ascending bundle-relative `path` rather
/// than internal segment `DocAddress` order.
struct AllScoresCollector;

struct SegmentScoresCollector {
    segment_ord: SegmentOrdinal,
    hits: Vec<(Score, DocAddress)>,
}

impl Collector for AllScoresCollector {
    type Fruit = Vec<(Score, DocAddress)>;
    type Child = SegmentScoresCollector;

    fn for_segment(
        &self,
        segment_ord: SegmentOrdinal,
        _segment: &SegmentReader,
    ) -> tantivy::Result<Self::Child> {
        Ok(SegmentScoresCollector {
            segment_ord,
            hits: Vec::new(),
        })
    }

    fn requires_scoring(&self) -> bool {
        true
    }

    fn merge_fruits(
        &self,
        segment_fruits: Vec<Vec<(Score, DocAddress)>>,
    ) -> tantivy::Result<Vec<(Score, DocAddress)>> {
        let total = segment_fruits.iter().map(Vec::len).sum();
        let mut merged = Vec::with_capacity(total);
        for fruit in segment_fruits {
            merged.extend(fruit);
        }
        Ok(merged)
    }
}

impl SegmentCollector for SegmentScoresCollector {
    type Fruit = Vec<(Score, DocAddress)>;

    fn collect(&mut self, doc: DocId, score: Score) {
        self.hits
            .push((score, DocAddress::new(self.segment_ord, doc)));
    }

    fn harvest(self) -> Vec<(Score, DocAddress)> {
        self.hits
    }
}
