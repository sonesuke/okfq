//! Pure OKF v0.3 search document extraction, Japanese/English tokenizer and BM25 field-weight
//! configuration, and UAX #11 display-width-aware snippet selection for `okfq index` and
//! `okfq search` (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`,
//! `docs/designs/pure-core-and-io-separation.md`).
//!
//! All types and functions in this module operate strictly on explicit in-memory inputs and
//! produce deterministic typed outputs without performing filesystem, environment, process,
//! stdio, wall-clock, network, or Tantivy I/O.

use core::borrow::Borrow;
use core::fmt;
use core::ops::Range;
use std::collections::BTreeMap;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_markdown_path, is_reserved_filename,
};
use crate::core::frontmatter::{
    FrontmatterError, YamlMapping, is_concept_frontmatter, parse_frontmatter,
};
use crate::core::hash::sha256_hex;
use crate::core::markdown_format::display_width;
use crate::core::timestamp::UtcTimestamp;

/// Registered tokenizer name for Japanese text fields (`docs/behaviors/build-index.md`).
pub const JAPANESE_TOKENIZER_NAME: &str = "vaporetto";

/// Registered tokenizer name for English stemmed text fields (`docs/behaviors/build-index.md`).
pub const ENGLISH_TOKENIZER_NAME: &str = "en_stem";

/// BM25 boost weight applied to frontmatter `title` fields (`docs/behaviors/build-index.md`).
pub const TITLE_BM25_WEIGHT: f32 = 3.0;

/// BM25 boost weight applied to Markdown ATX heading (`#`..`######`) fields
/// (`docs/behaviors/build-index.md`).
pub const HEADINGS_BM25_WEIGHT: f32 = 2.0;

/// BM25 boost weight applied to Markdown body fields (`docs/behaviors/build-index.md`).
pub const BODY_BM25_WEIGHT: f32 = 1.0;

/// Default maximum display width in monospace columns for single-line search snippets,
/// measured using Unicode UAX #11 standard East Asian Width (`docs/behaviors/search.md`).
pub const DEFAULT_SNIPPET_MAX_COLUMNS: usize = 120;

const ELLIPSIS: &str = "...";
const ELLIPSIS_WIDTH: usize = 3;

/// Opening plain-text marker wrapping each matched query term in a marked text snippet
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
pub const SNIPPET_MATCH_START: &str = "[[";

/// Closing plain-text marker wrapping each matched query term in a marked text snippet
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
pub const SNIPPET_MATCH_END: &str = "]]";

/// Escape sequence replacing a literal `[` in source text inside a marked snippet
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
pub const SNIPPET_MARKER_ESCAPE_OPEN: &str = "[\\[";

/// Escape sequence replacing a literal `]` in source text inside a marked snippet
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
pub const SNIPPET_MARKER_ESCAPE_CLOSE: &str = "[\\]]";

/// Indexing and query tokenization language supported by `okfq index` and `okfq search`
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SearchLanguage {
    /// Japanese tokenization via the `vaporetto` tokenizer.
    Japanese,
    /// English stemming tokenization via the `en_stem` tokenizer.
    English,
}

impl SearchLanguage {
    /// All supported search tokenization languages in deterministic order.
    pub const ALL: [Self; 2] = [Self::Japanese, Self::English];

    /// Returns the registered Tantivy tokenizer identifier for this language.
    #[must_use]
    pub const fn tokenizer_name(self) -> &'static str {
        match self {
            Self::Japanese => JAPANESE_TOKENIZER_NAME,
            Self::English => ENGLISH_TOKENIZER_NAME,
        }
    }

    /// Returns the canonical field-name language suffix (`"ja"` or `"en"`).
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Japanese => "ja",
            Self::English => "en",
        }
    }
}

impl fmt::Display for SearchLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.suffix())
    }
}

/// Logical indexed concept field with its BM25 score weight (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SearchFieldKind {
    /// Frontmatter `title` field (BM25 weight `3.0`).
    Title,
    /// Concatenated Markdown ATX headings `#`..`######` (BM25 weight `2.0`).
    Headings,
    /// Markdown body text excluding YAML frontmatter (BM25 weight `1.0`).
    Body,
}

impl SearchFieldKind {
    /// All indexed logical concept fields in descending BM25 weight order.
    pub const ALL: [Self; 3] = [Self::Title, Self::Headings, Self::Body];

    /// Returns the canonical logical field base name (`"title"`, `"headings"`, or `"body"`).
    #[must_use]
    pub const fn base_name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Headings => "headings",
            Self::Body => "body",
        }
    }

    /// Returns the BM25 score weight for this logical field (`3.0`, `2.0`, or `1.0`).
    #[must_use]
    pub const fn bm25_weight(self) -> f32 {
        match self {
            Self::Title => TITLE_BM25_WEIGHT,
            Self::Headings => HEADINGS_BM25_WEIGHT,
            Self::Body => BODY_BM25_WEIGHT,
        }
    }

    /// Returns the per-language schema field name (for example `"title_ja"`, `"headings_en"`).
    #[must_use]
    pub const fn field_name(self, language: SearchLanguage) -> &'static str {
        match (self, language) {
            (Self::Title, SearchLanguage::Japanese) => "title_ja",
            (Self::Title, SearchLanguage::English) => "title_en",
            (Self::Headings, SearchLanguage::Japanese) => "headings_ja",
            (Self::Headings, SearchLanguage::English) => "headings_en",
            (Self::Body, SearchLanguage::Japanese) => "body_ja",
            (Self::Body, SearchLanguage::English) => "body_en",
        }
    }
}

impl fmt::Display for SearchFieldKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.base_name())
    }
}

/// Pure specification of one per-language tokenized search index field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndexedFieldSpec {
    /// Schema field name (`title_ja`, `title_en`, `headings_ja`, `headings_en`, `body_ja`,
    /// `body_en`).
    pub field_name: &'static str,
    /// Logical source field (`Title`, `Headings`, or `Body`).
    pub kind: SearchFieldKind,
    /// Tokenization language (`Japanese` or `English`).
    pub language: SearchLanguage,
    /// Registered tokenizer identifier (`"vaporetto"` or `"en_stem"`).
    pub tokenizer_name: &'static str,
    /// BM25 boost weight (`3.0` for `title`, `2.0` for `headings`, `1.0` for `body`).
    pub bm25_weight: f32,
}

/// Complete list of the six per-language tokenized index field specifications in deterministic
/// order (`title_ja`, `title_en`, `headings_ja`, `headings_en`, `body_ja`, `body_en`).
pub const INDEXED_FIELD_SPECS: [IndexedFieldSpec; 6] = [
    indexed_field_spec(SearchFieldKind::Title, SearchLanguage::Japanese),
    indexed_field_spec(SearchFieldKind::Title, SearchLanguage::English),
    indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::Japanese),
    indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::English),
    indexed_field_spec(SearchFieldKind::Body, SearchLanguage::Japanese),
    indexed_field_spec(SearchFieldKind::Body, SearchLanguage::English),
];

/// Returns all six per-language tokenized index field specifications in deterministic order.
#[must_use]
pub const fn indexed_field_specs() -> &'static [IndexedFieldSpec; 6] {
    &INDEXED_FIELD_SPECS
}

/// Returns the [`IndexedFieldSpec`] for the given logical field `kind` and `language`.
#[must_use]
pub const fn indexed_field_spec(
    kind: SearchFieldKind,
    language: SearchLanguage,
) -> IndexedFieldSpec {
    IndexedFieldSpec {
        field_name: kind.field_name(language),
        kind,
        language,
        tokenizer_name: language.tokenizer_name(),
        bm25_weight: kind.bm25_weight(),
    }
}

/// Returns the registered tokenizer identifier (`"vaporetto"` or `"en_stem"`) for `language`.
#[must_use]
pub const fn tokenizer_name(language: SearchLanguage) -> &'static str {
    language.tokenizer_name()
}

/// Returns the BM25 score weight (`3.0` for `title`, `2.0` for `headings`, `1.0` for `body`).
#[must_use]
pub const fn field_bm25_weight(kind: SearchFieldKind) -> f32 {
    kind.bm25_weight()
}

/// Structural classification of a plain-text passage extracted from a concept's Markdown body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassageKind {
    /// An ATX Markdown heading (`#`..`######`) outside fenced and indented code blocks.
    Heading {
        /// ATX heading level (`1` for `#` through `6` for `######`).
        level: u8,
    },
    /// A body prose passage (paragraph, list item, GFM table row, or Setext heading text).
    Paragraph,
    /// A fenced or indented code block kept as plain text.
    CodeBlock,
}

/// A single plain-text passage extracted from a concept's Markdown body for snippet selection,
/// carrying exact UTF-8 byte offset ranges into [`SearchDocument::body`] and (for ATX headings)
/// [`SearchDocument::headings`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SearchPassage {
    /// Structural kind of this passage.
    pub kind: PassageKind,
    /// Plain-text content of the passage (Markdown markup and link targets stripped, visible text
    /// retained).
    pub text: String,
    /// Inclusive-start, exclusive-end UTF-8 byte offset range of [`Self::text`] within
    /// [`SearchDocument::body`].
    pub body_byte_range: Range<usize>,
    /// Inclusive-start, exclusive-end UTF-8 byte offset range of [`Self::text`] within
    /// [`SearchDocument::headings`] when [`Self::kind`] is [`PassageKind::Heading`], or `None`
    /// for non-heading passages.
    pub headings_byte_range: Option<Range<usize>>,
}

impl SearchPassage {
    /// Returns `true` when this passage originated from an ATX heading (`#`..`######`).
    #[must_use]
    pub const fn is_heading(&self) -> bool {
        matches!(self.kind, PassageKind::Heading { .. })
    }

    /// Returns the ATX heading level (`1..=6`) when this passage is a heading, or `None`.
    #[must_use]
    pub const fn heading_level(&self) -> Option<u8> {
        match self.kind {
            PassageKind::Heading { level } => Some(level),
            PassageKind::Paragraph | PassageKind::CodeBlock => None,
        }
    }
}

/// Pure in-memory search document extracted from a single OKF v0.3 concept
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDocument {
    /// Bundle-relative concept file path with `.md` suffix, `/` separator, and no leading `./` or
    /// `/`.
    pub path: String,
    /// OKF v0.3 concept ID (`path` without the trailing `.md` suffix, `SPEC.md` Section 2).
    pub concept_id: String,
    /// Indexed frontmatter `title` when `title` is a present, non-empty string; empty (`""`)
    /// otherwise (filename-stem fallback is never applied).
    pub title: String,
    /// Optional single-line frontmatter `description` carried solely as stored snippet-fallback
    /// metadata for title-only matches (`docs/behaviors/search.md`); never indexed into search
    /// fields.
    pub description: Option<String>,
    /// Concatenated ATX heading texts (`#`..`######`) in document order separated by `\n`,
    /// extracted outside fenced and indented code blocks.
    pub headings: String,
    /// Plain-text Markdown body excluding YAML frontmatter, with heading lines included, fenced
    /// and indented code blocks kept as plain text, and link targets retained only as visible
    /// text.
    pub body: String,
    /// Source passages in document order with exact UTF-8 byte offsets into [`Self::body`] and
    /// (for ATX headings) [`Self::headings`].
    pub passages: Vec<SearchPassage>,
    /// Optional concept file modification time supplied explicitly by the caller/loader for index
    /// freshness checks (`None` when not supplied).
    pub modified_time: Option<UtcTimestamp>,
    /// Deterministic 64-character lowercase hexadecimal SHA-256 digest of the raw concept file
    /// UTF-8 bytes for index freshness checks.
    pub content_hash: String,
}

impl SearchDocument {
    /// Returns the indexed plain-text content for the requested logical [`SearchFieldKind`].
    #[must_use]
    pub fn field_text(&self, kind: SearchFieldKind) -> &str {
        match kind {
            SearchFieldKind::Title => self.title.as_str(),
            SearchFieldKind::Headings => self.headings.as_str(),
            SearchFieldKind::Body => self.body.as_str(),
        }
    }
}

/// Field coordinate space for a [`MatchedTermSpan`] used during snippet selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MatchedField {
    /// UTF-8 byte offsets relative to [`SearchDocument::body`].
    Body,
    /// UTF-8 byte offsets relative to [`SearchDocument::headings`].
    Headings,
}

/// A matched query term span in a document's `body` or `headings` text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchedTermSpan {
    /// Indexed text field whose UTF-8 byte coordinates are used by [`Self::byte_range`].
    pub field: MatchedField,
    /// Inclusive-start, exclusive-end UTF-8 byte range of the matched term within `field`.
    pub byte_range: Range<usize>,
}

impl MatchedTermSpan {
    /// Constructs a matched term span whose byte range is relative to [`SearchDocument::body`].
    #[must_use]
    pub const fn body(byte_range: Range<usize>) -> Self {
        Self {
            field: MatchedField::Body,
            byte_range,
        }
    }

    /// Constructs a matched term span whose byte range is relative to
    /// [`SearchDocument::headings`].
    #[must_use]
    pub const fn headings(byte_range: Range<usize>) -> Self {
        Self {
            field: MatchedField::Headings,
            byte_range,
        }
    }
}

/// A single matched query term occurrence within an indexed concept field (`title`, `headings`,
/// or `body`), carrying exact UTF-8 byte offsets into that stored field text
/// (`docs/behaviors/search.md`, `REQ-SRCH-09`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SearchMatch {
    /// Logical indexed field containing the match (`Title`, `Headings`, or `Body`).
    pub field: SearchFieldKind,
    /// Inclusive start UTF-8 byte offset within the stored field text.
    pub start: usize,
    /// Exclusive end UTF-8 byte offset within the stored field text.
    pub end: usize,
    /// Exact matched substring sliced from the stored field text at `start..end`.
    pub term: String,
}

/// Pair of unmarked plain-text and plain-text-marked single-line snippets produced from the same
/// 120-column UAX #11 truncation window (`docs/behaviors/search.md`, `REQ-SRCH-10`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelectedSnippet {
    /// Unmarked, unescaped plain-text snippet bounded to at most `max_columns` UAX #11 display
    /// columns including any `...` elisions (used for `--format json`).
    pub plain: String,
    /// Marked text-mode snippet derived from the same truncation window with matched terms wrapped
    /// in `[[` / `]]` (counted as zero width) and literal `[` / `]` in source text escaped as
    /// `[\[` / `[\]]` (before `\:` colon escaping for `<path>: <snippet>` lines).
    pub marked: String,
}

/// Per-token hit count across all indexed fields of one search language for `okfq search --explain`
/// (`docs/behaviors/search.md`, `REQ-SRCH-11`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TokenHitCount {
    /// Normalized query token produced by the language analyzer.
    pub token: String,
    /// Number of distinct indexed concepts matching [`Self::token`] in at least one indexed field
    /// of that language (independent of `--limit`).
    pub hits: usize,
}

/// Query tokenization and per-token distinct-concept hit counts for `okfq search --explain`
/// (`docs/behaviors/search.md`, `REQ-SRCH-11`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QueryExplanation {
    /// Deduplicated Japanese (`vaporetto`) query tokens and hit counts in order of first
    /// appearance.
    pub japanese: Vec<TokenHitCount>,
    /// Deduplicated English (`en_stem`) query tokens and hit counts in order of first appearance.
    pub english: Vec<TokenHitCount>,
}

impl QueryExplanation {
    /// Renders the four LF-terminated stderr lines (`tokens(ja)`, `tokens(en)`, `hits(ja)`,
    /// `hits(en)`) emitted before the summary by `okfq search --explain`
    /// (`docs/behaviors/search.md`, `REQ-SRCH-11`).
    #[must_use]
    pub fn render_lines(&self) -> String {
        format!(
            "tokens(ja): {}\ntokens(en): {}\nhits(ja): {}\nhits(en): {}\n",
            format_explain_tokens(&self.japanese),
            format_explain_tokens(&self.english),
            format_explain_hits(&self.japanese),
            format_explain_hits(&self.english),
        )
    }
}

fn format_explain_tokens(entries: &[TokenHitCount]) -> String {
    if entries.is_empty() {
        return "(none)".to_owned();
    }
    entries
        .iter()
        .map(|entry| entry.token.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

fn format_explain_hits(entries: &[TokenHitCount]) -> String {
    if entries.is_empty() {
        return "(none)".to_owned();
    }
    entries
        .iter()
        .map(|entry| format!("{}={}", entry.token, entry.hits))
        .collect::<Vec<_>>()
        .join("|")
}

/// Extracts a [`SearchDocument`] from a single candidate bundle-relative `path` and UTF-8
/// `content`, recording optional caller-supplied `modified_time` (`docs/behaviors/build-index.md`,
/// `SPEC.md` Sections 2, 3.1, 3.2, 4, 4.1, 11.1, 11.2).
///
/// Returns `None` when `path` is not a valid non-reserved, non-dot bundle-relative `.md` path,
/// when `content` has no valid YAML 1.2 core-schema mapping frontmatter (including malformed YAML,
/// unclosed delimiters, duplicate keys, or non-mapping roots; skipped cleanly without panicking),
/// or when frontmatter lacks a non-empty string `type`.
#[must_use]
pub fn extract_search_document(
    path: &str,
    content: &str,
    modified_time: Option<UtcTimestamp>,
) -> Option<SearchDocument> {
    if !is_valid_concept_candidate_path(path) {
        return None;
    }

    let (frontmatter, raw_body) = match parse_frontmatter(content) {
        Ok(Some((mapping, body))) => (mapping, body),
        Ok(None) => return None,
        Err(
            FrontmatterError::UnclosedDelimiter
            | FrontmatterError::DuplicateKey { .. }
            | FrontmatterError::InvalidYaml { .. }
            | FrontmatterError::NotAMapping,
        ) => {
            // Per OKF v0.3 Section 3.2 / Section 11.2 and docs/behaviors/build-index.md, `.md`
            // files with malformed YAML frontmatter are skipped cleanly without panicking.
            return None;
        }
    };

    if !is_concept_frontmatter(&frontmatter) {
        return None;
    }

    let concept_id = path.strip_suffix(".md")?.to_owned();
    let title = extract_frontmatter_title(&frontmatter);
    let description = extract_frontmatter_description(&frontmatter);
    let extracted = extract_markdown_body(raw_body);
    let content_hash = sha256_hex(content.as_bytes());

    Some(SearchDocument {
        path: path.to_owned(),
        concept_id,
        title,
        description,
        headings: extracted.headings,
        body: extracted.body,
        passages: extracted.passages,
        modified_time,
        content_hash,
    })
}

/// Extracts [`SearchDocument`]s for all valid concepts in `snapshot` in deterministic ascending
/// lexicographical bundle-relative path order (`docs/behaviors/build-index.md`).
///
/// Sets [`SearchDocument::modified_time`] to `None`; use [`extract_search_documents_with_mtimes`]
/// when file modification times are supplied by the caller/loader.
#[must_use]
pub fn extract_search_documents(snapshot: &BundleSnapshot) -> Vec<SearchDocument> {
    let empty_mtimes: BTreeMap<&str, UtcTimestamp> = BTreeMap::new();
    extract_search_documents_with_mtimes(snapshot, &empty_mtimes)
}

/// Extracts [`SearchDocument`]s for all valid concepts in `snapshot` in deterministic ascending
/// lexicographical bundle-relative path order, attaching any matching modification time from
/// `modified_times` keyed by exact bundle-relative path (`docs/behaviors/build-index.md`).
///
/// Excludes reserved files (`index.md` and `log.md` at every level), non-concept `.md` files,
/// non-`.md` assets, `.schema/` and all other dot-paths, external-target symbolic links, and `.md`
/// files with malformed YAML frontmatter (skipped cleanly without panicking).
#[must_use]
pub fn extract_search_documents_with_mtimes<K>(
    snapshot: &BundleSnapshot,
    modified_times: &BTreeMap<K, UtcTimestamp>,
) -> Vec<SearchDocument>
where
    K: Borrow<str> + Ord,
{
    let mut documents = Vec::new();

    // `BundleSnapshot::markdown_files()` is a `BTreeMap<String, String>`, so iteration order is
    // deterministic and strictly ascending lexicographically by Unicode code point.
    for (path, content) in snapshot.markdown_files() {
        if snapshot.resolves_through_external_symlink(path) {
            continue;
        }
        let modified_time = modified_times.get(path.as_str()).copied();
        if let Some(doc) = extract_search_document(path, content, modified_time) {
            documents.push(doc);
        }
    }

    documents
}

/// Selects the best-matching passage from `passages` given `matched_spans` and formats it onto a
/// single line bounded to at most `max_columns` Unicode UAX #11 display columns with `...`
/// elisions where leading or trailing text is omitted (`docs/behaviors/search.md`).
///
/// Returns `None` when no passage matches any valid non-empty span in `matched_spans`.
#[must_use]
pub fn select_snippet(
    passages: &[SearchPassage],
    matched_spans: &[MatchedTermSpan],
    max_columns: usize,
) -> Option<String> {
    select_snippet_pair(passages, matched_spans, max_columns).map(|pair| pair.plain)
}

/// Selects the best-matching passage from `passages` given `matched_spans` and returns both the
/// unmarked plain-text snippet and the marked text-mode snippet (`[[ ]]` around matched terms,
/// literal `[` / `]` escaped as `[\[` / `[\]]`, markers counted as zero display width) computed
/// from the same `max_columns` UAX #11 display-column window (`docs/behaviors/search.md`,
/// `REQ-SRCH-10`).
///
/// Returns `None` when no passage matches any valid non-empty span in `matched_spans`.
#[must_use]
pub fn select_snippet_pair(
    passages: &[SearchPassage],
    matched_spans: &[MatchedTermSpan],
    max_columns: usize,
) -> Option<SelectedSnippet> {
    let mut best: Option<(usize, usize, usize, Vec<Range<usize>>)> = None;

    for (index, passage) in passages.iter().enumerate() {
        let local_spans = collect_passage_local_spans(passage, matched_spans);
        if local_spans.is_empty() {
            continue;
        }

        let match_count = local_spans.len();
        let matched_bytes: usize = local_spans
            .iter()
            .map(|span| span.end.saturating_sub(span.start))
            .sum();

        let is_better = match &best {
            None => true,
            Some((best_count, best_bytes, _best_idx, _)) => {
                match_count > *best_count
                    || (match_count == *best_count && matched_bytes > *best_bytes)
            }
        };

        if is_better {
            best = Some((match_count, matched_bytes, index, local_spans));
        }
    }

    let (_, _, best_idx, local_spans) = best?;
    let passage = passages.get(best_idx)?;
    Some(format_passage_snippet_pair(
        &passage.text,
        &local_spans,
        max_columns,
    ))
}

/// Selects a formatted single-line snippet for a matched concept, falling back to frontmatter
/// `description` and then frontmatter `title` when no body or ATX heading passage matched
/// (`docs/behaviors/search.md`).
///
/// Every returned string is collapsed onto a single line (internal line breaks and whitespace runs
/// normalized to single ASCII spaces, leading and trailing whitespace trimmed) and bounded to at
/// most `max_columns` UAX #11 display columns including any `...` elisions.
#[must_use]
pub fn select_snippet_with_fallback(
    passages: &[SearchPassage],
    matched_spans: &[MatchedTermSpan],
    description: Option<&str>,
    title: Option<&str>,
    max_columns: usize,
) -> String {
    select_snippet_pair_with_fallback(
        passages,
        matched_spans,
        &[],
        description,
        title,
        max_columns,
    )
    .plain
}

/// Selects both unmarked plain-text and marked text-mode single-line snippets for a matched
/// concept, falling back to frontmatter `description` and then frontmatter `title` (marking any
/// matched terms in `title_spans` when falling back to `title`, and escaping literal `[` / `]` in
/// every marked fallback) when no body or ATX heading passage matched (`docs/behaviors/search.md`,
/// `REQ-SRCH-10`).
#[must_use]
pub fn select_snippet_pair_with_fallback(
    passages: &[SearchPassage],
    matched_spans: &[MatchedTermSpan],
    title_spans: &[Range<usize>],
    description: Option<&str>,
    title: Option<&str>,
    max_columns: usize,
) -> SelectedSnippet {
    if let Some(pair) = select_snippet_pair(passages, matched_spans, max_columns) {
        return pair;
    }

    if let Some(desc) = description.and_then(normalize_single_line) {
        let window = truncate_collapsed_from_start_window(&desc, max_columns);
        return SelectedSnippet {
            plain: render_plain_window(&desc, window),
            marked: render_marked_window(&desc, window, &[]),
        };
    }

    if let Some(raw_title) = title {
        let (collapsed, mapped_spans) = collapse_with_mapped_spans(raw_title, title_spans);
        if !collapsed.is_empty() {
            let window = truncate_collapsed_from_start_window(&collapsed, max_columns);
            return SelectedSnippet {
                plain: render_plain_window(&collapsed, window),
                marked: render_marked_window(&collapsed, window, &mapped_spans),
            };
        }
    }

    SelectedSnippet {
        plain: String::new(),
        marked: String::new(),
    }
}

/// Selects a formatted single-line snippet for `document` given `matched_spans`, applying the
/// `description` then `title` fallback when no body or ATX heading passage matched
/// (`docs/behaviors/search.md`).
#[must_use]
pub fn select_document_snippet(
    document: &SearchDocument,
    matched_spans: &[MatchedTermSpan],
    max_columns: usize,
) -> String {
    select_snippet_with_fallback(
        &document.passages,
        matched_spans,
        document.description.as_deref(),
        (!document.title.is_empty()).then_some(document.title.as_str()),
        max_columns,
    )
}

/// Selects both unmarked and marked single-line snippets for `document` given full field-level
/// `matches` (`title`, `headings`, and `body`), applying the `description` then `title` fallback
/// when no body or ATX heading passage matched (`docs/behaviors/search.md`, `REQ-SRCH-10`).
#[must_use]
pub fn select_document_snippet_pair(
    document: &SearchDocument,
    matches: &[SearchMatch],
    max_columns: usize,
) -> SelectedSnippet {
    let mut matched_spans = Vec::new();
    let mut title_spans = Vec::new();
    for entry in matches {
        match entry.field {
            SearchFieldKind::Title => title_spans.push(entry.start..entry.end),
            SearchFieldKind::Headings => {
                matched_spans.push(MatchedTermSpan::headings(entry.start..entry.end));
            }
            SearchFieldKind::Body => {
                matched_spans.push(MatchedTermSpan::body(entry.start..entry.end));
            }
        }
    }
    select_snippet_pair_with_fallback(
        &document.passages,
        &matched_spans,
        &title_spans,
        document.description.as_deref(),
        (!document.title.is_empty()).then_some(document.title.as_str()),
        max_columns,
    )
}

/// Escapes literal `[` and `]` marker characters in `text` as `[\[` and `[\]]`
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
#[must_use]
pub fn escape_snippet_marker_chars(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped_marker_chars(&mut out, text);
    out
}

/// Decodes a marked text-mode snippet (before `\:` escaping) back to unmarked plain text by
/// decoding `[\[` → `[` and `[\]]` → `]` and removing `[[` / `]]` match markers
/// (`docs/behaviors/search.md`, `REQ-SRCH-10`).
#[must_use]
pub fn strip_snippet_markers(marked: &str) -> String {
    let mut out = String::with_capacity(marked.len());
    let mut rest = marked;
    while let Some(idx) = rest.find(['[', ']']) {
        out.push_str(rest.get(..idx).unwrap_or(""));
        let tail = rest.get(idx..).unwrap_or("");
        if let Some(after) = tail.strip_prefix(SNIPPET_MARKER_ESCAPE_OPEN) {
            out.push('[');
            rest = after;
        } else if let Some(after) = tail.strip_prefix(SNIPPET_MARKER_ESCAPE_CLOSE) {
            out.push(']');
            rest = after;
        } else if let Some(after) = tail.strip_prefix(SNIPPET_MATCH_START) {
            rest = after;
        } else if let Some(after) = tail.strip_prefix(SNIPPET_MATCH_END) {
            rest = after;
        } else {
            let mut chars = tail.chars();
            if let Some(ch) = chars.next() {
                out.push(ch);
            }
            rest = chars.as_str();
        }
    }
    out.push_str(rest);
    out
}

/// Collapses `text` onto a single line and truncates it from the start to at most `max_columns`
/// Unicode UAX #11 display columns, appending `...` when trailing text is omitted.
#[must_use]
pub fn truncate_to_display_width(text: &str, max_columns: usize) -> String {
    let Some(collapsed) = normalize_single_line(text) else {
        return String::new();
    };
    let window = truncate_collapsed_from_start_window(&collapsed, max_columns);
    render_plain_window(&collapsed, window)
}

fn is_valid_concept_candidate_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return false;
    }
    is_markdown_path(path) && !has_dot_path_segment(path) && !is_reserved_filename(path)
}

/// Extracts frontmatter `title` when it is a present, non-empty string (`docs/behaviors/build-index.md`).
///
/// Absent, null, empty, whitespace-only, empty-list, and non-string values yield `""` with no
/// filename-stem fallback.
fn extract_frontmatter_title(frontmatter: &YamlMapping) -> String {
    frontmatter
        .get_str("title")
        .and_then(normalize_single_line)
        .unwrap_or_default()
}

/// Extracts optional frontmatter `description` for stored snippet-fallback metadata
/// (`docs/behaviors/search.md`).
fn extract_frontmatter_description(frontmatter: &YamlMapping) -> Option<String> {
    frontmatter
        .get_str("description")
        .and_then(normalize_single_line)
}

/// Collapses all leading/trailing whitespace and internal runs of Unicode whitespace (including
/// line breaks `\n`, `\r`, `\u{0085}`, `\u{2028}`, `\u{2029}`) to single ASCII spaces.
fn normalize_single_line(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;

    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }

    if out.is_empty() { None } else { Some(out) }
}

/// Normalizes CRLF/CR line endings inside a code block to LF and trims leading/trailing
/// whitespace while preserving internal newlines and indentation.
fn normalize_code_block_text(raw: &str) -> Option<String> {
    let mut normalized = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            normalized.push('\n');
        } else {
            normalized.push(ch);
        }
    }

    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

struct ExtractedBody {
    headings: String,
    body: String,
    passages: Vec<SearchPassage>,
}

impl ExtractedBody {
    fn new() -> Self {
        Self {
            headings: String::new(),
            body: String::new(),
            passages: Vec::new(),
        }
    }

    fn push_passage(&mut self, kind: PassageKind, text: String) {
        if text.is_empty() {
            return;
        }
        if !self.body.is_empty() {
            self.body.push('\n');
        }
        let body_start = self.body.len();
        self.body.push_str(&text);
        let body_end = self.body.len();

        let headings_byte_range = match kind {
            PassageKind::Heading { .. } => {
                if !self.headings.is_empty() {
                    self.headings.push('\n');
                }
                let headings_start = self.headings.len();
                self.headings.push_str(&text);
                let headings_end = self.headings.len();
                Some(headings_start..headings_end)
            }
            PassageKind::Paragraph | PassageKind::CodeBlock => None,
        };

        self.passages.push(SearchPassage {
            kind,
            text,
            body_byte_range: body_start..body_end,
            headings_byte_range,
        });
    }
}

enum BlockKind {
    Heading { level: u8, is_atx: bool },
    Paragraph,
    CodeBlock,
    TableRow,
    Item,
}

struct BlockFrame {
    kind: BlockKind,
    text: String,
    cell_buf: String,
    in_cell: bool,
}

impl BlockFrame {
    const fn new(kind: BlockKind) -> Self {
        Self {
            kind,
            text: String::new(),
            cell_buf: String::new(),
            in_cell: false,
        }
    }

    const fn is_code_block(&self) -> bool {
        matches!(self.kind, BlockKind::CodeBlock)
    }

    fn push_str(&mut self, text: &str) {
        if self.in_cell {
            self.cell_buf.push_str(text);
        } else {
            self.text.push_str(text);
        }
    }

    fn push_char(&mut self, ch: char) {
        if self.in_cell {
            self.cell_buf.push(ch);
        } else {
            self.text.push(ch);
        }
    }
}

fn extract_markdown_body(raw_body: &str) -> ExtractedBody {
    let mut extracted = ExtractedBody::new();
    if raw_body.trim().is_empty() {
        return extracted;
    }

    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    let mut stack: Vec<BlockFrame> = Vec::new();

    for (event, range) in Parser::new_ext(raw_body, options).into_offset_iter() {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    flush_item_buffer(&mut stack, &mut extracted);
                    let is_atx = raw_body
                        .get(range.start..range.end)
                        .is_some_and(is_atx_heading_source);
                    stack.push(BlockFrame::new(BlockKind::Heading {
                        level: heading_level_to_u8(level),
                        is_atx,
                    }));
                }
                Tag::Paragraph => {
                    flush_item_buffer(&mut stack, &mut extracted);
                    stack.push(BlockFrame::new(BlockKind::Paragraph));
                }
                Tag::CodeBlock(_) => {
                    flush_item_buffer(&mut stack, &mut extracted);
                    stack.push(BlockFrame::new(BlockKind::CodeBlock));
                }
                Tag::TableHead | Tag::TableRow => {
                    flush_item_buffer(&mut stack, &mut extracted);
                    stack.push(BlockFrame::new(BlockKind::TableRow));
                }
                Tag::TableCell => {
                    if let Some(frame) = stack.last_mut() {
                        frame.cell_buf.clear();
                        frame.in_cell = true;
                    }
                }
                Tag::Item => {
                    flush_item_buffer(&mut stack, &mut extracted);
                    stack.push(BlockFrame::new(BlockKind::Item));
                }
                Tag::List(_) | Tag::BlockQuote(_) | Tag::Table(_) | Tag::FootnoteDefinition(_) => {
                    flush_item_buffer(&mut stack, &mut extracted);
                }
                // Inline formatting, links, and images emit their visible inner Text/Code events
                // directly into the enclosing block frame without emitting link targets.
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Heading(_) => {
                    if let Some(frame) = stack.pop()
                        && let Some(text) = normalize_single_line(&frame.text)
                    {
                        let kind = match frame.kind {
                            BlockKind::Heading {
                                level,
                                is_atx: true,
                            } => PassageKind::Heading { level },
                            _ => PassageKind::Paragraph,
                        };
                        extracted.push_passage(kind, text);
                    }
                }
                TagEnd::Paragraph | TagEnd::Item => {
                    if let Some(frame) = stack.pop()
                        && let Some(text) = normalize_single_line(&frame.text)
                    {
                        extracted.push_passage(PassageKind::Paragraph, text);
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(frame) = stack.pop()
                        && let Some(text) = normalize_code_block_text(&frame.text)
                    {
                        extracted.push_passage(PassageKind::CodeBlock, text);
                    }
                }
                TagEnd::TableCell => {
                    if let Some(frame) = stack.last_mut() {
                        frame.in_cell = false;
                        if let Some(cell_text) = normalize_single_line(&frame.cell_buf) {
                            if !frame.text.is_empty() {
                                frame.text.push(' ');
                            }
                            frame.text.push_str(&cell_text);
                        }
                        frame.cell_buf.clear();
                    }
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    if let Some(frame) = stack.pop()
                        && !frame.text.is_empty()
                    {
                        extracted.push_passage(PassageKind::Paragraph, frame.text);
                    }
                }
                _ => {}
            },
            Event::Text(text) | Event::Code(text) => {
                if let Some(frame) = stack.last_mut() {
                    frame.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(frame) = stack.last_mut()
                    && !frame.is_code_block()
                {
                    frame.push_char(' ');
                }
            }
            Event::InlineHtml(html) => {
                if is_html_line_break(&html)
                    && let Some(frame) = stack.last_mut()
                    && !frame.is_code_block()
                {
                    frame.push_char(' ');
                }
            }
            Event::Rule => {
                flush_item_buffer(&mut stack, &mut extracted);
            }
            Event::Html(_)
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {}
        }
    }

    extracted
}

/// Flushes accumulated inline text belonging to an open tight `Tag::Item` frame before entering a
/// nested block (such as a sublist, code block, or paragraph).
fn flush_item_buffer(stack: &mut [BlockFrame], extracted: &mut ExtractedBody) {
    if let Some(frame) = stack.last_mut()
        && matches!(frame.kind, BlockKind::Item)
        && !frame.text.is_empty()
    {
        if let Some(text) = normalize_single_line(&frame.text) {
            extracted.push_passage(PassageKind::Paragraph, text);
        }
        frame.text.clear();
    }
}

const fn heading_level_to_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Returns `true` when `source_slice` begins with a CommonMark Section 4.2 ATX heading opening
/// (`0..=3` leading spaces followed by `1..=6` `#` characters followed by space, tab, newline, or
/// end of slice), distinguishing ATX headings from Setext headings (`===` / `---`).
fn is_atx_heading_source(source_slice: &str) -> bool {
    let trimmed = source_slice.trim_start_matches(' ');
    let leading_spaces = source_slice.len().saturating_sub(trimmed.len());
    if leading_spaces > 3 {
        return false;
    }
    let hash_count = trimmed.bytes().take_while(|&byte| byte == b'#').count();
    if hash_count == 0 || hash_count > 6 {
        return false;
    }
    matches!(
        trimmed.as_bytes().get(hash_count),
        None | Some(b' ' | b'\t' | b'\n' | b'\r')
    )
}

/// Returns `true` when an inline HTML tag is a `<br>` line-break element.
fn is_html_line_break(html: &str) -> bool {
    let trimmed = html.trim();
    let Some(inner) = trimmed
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    else {
        return false;
    };
    let name = inner.trim().trim_end_matches('/').trim();
    name.eq_ignore_ascii_case("br")
}

/// Projects `matched_spans` onto `passage`'s local UTF-8 byte coordinates and merges overlapping
/// spans in deterministic ascending order so duplicate hits across languages or fields do not
/// double-count the same match.
fn collect_passage_local_spans(
    passage: &SearchPassage,
    matched_spans: &[MatchedTermSpan],
) -> Vec<Range<usize>> {
    let mut local_spans: Vec<Range<usize>> = Vec::new();

    for span in matched_spans {
        if span.byte_range.start >= span.byte_range.end {
            continue;
        }
        let field_range = match span.field {
            MatchedField::Body => Some(&passage.body_byte_range),
            MatchedField::Headings => passage.headings_byte_range.as_ref(),
        };
        let Some(target_range) = field_range else {
            continue;
        };
        if span.byte_range.start >= target_range.end || span.byte_range.end <= target_range.start {
            continue;
        }
        let local_start = span.byte_range.start.saturating_sub(target_range.start);
        let local_end = span
            .byte_range
            .end
            .min(target_range.end)
            .saturating_sub(target_range.start)
            .min(passage.text.len());
        if local_start < local_end {
            local_spans.push(local_start..local_end);
        }
    }

    merge_ranges(local_spans)
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| left.end.cmp(&right.end))
    });

    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

/// Collapses `raw` onto a single line while projecting every local byte span in `local_spans`
/// onto valid UTF-8 character boundaries of the collapsed string.
fn collapse_with_mapped_spans(
    raw: &str,
    local_spans: &[Range<usize>],
) -> (String, Vec<Range<usize>>) {
    let mut collapsed = String::with_capacity(raw.len());
    let mut pending_space = false;
    let mut mapped: Vec<Option<Range<usize>>> = vec![None; local_spans.len()];

    for (orig_start, ch) in raw.char_indices() {
        let orig_end = orig_start.saturating_add(ch.len_utf8());
        if ch.is_whitespace() {
            if !collapsed.is_empty() {
                pending_space = true;
            }
            continue;
        }

        if pending_space {
            collapsed.push(' ');
            pending_space = false;
        }

        let new_start = collapsed.len();
        collapsed.push(ch);
        let new_end = collapsed.len();

        for (span, slot) in local_spans.iter().zip(mapped.iter_mut()) {
            if span.start < span.end && span.start < orig_end && span.end > orig_start {
                match slot {
                    Some(existing) => {
                        existing.start = existing.start.min(new_start);
                        existing.end = existing.end.max(new_end);
                    }
                    None => {
                        *slot = Some(new_start..new_end);
                    }
                }
            }
        }
    }

    let resolved_spans = merge_ranges(mapped.into_iter().flatten().collect());
    (collapsed, resolved_spans)
}

/// An indivisible display unit in collapsed single-line text keeping any zero-width combining
/// marks attached to their preceding base character so slicing never splits a UTF-8 character or
/// orphans a combining mark after `...`.
#[derive(Debug, Clone, Copy)]
struct TextAtom {
    byte_start: usize,
    byte_end: usize,
    is_space: bool,
}

fn split_text_atoms(text: &str) -> Vec<TextAtom> {
    let mut atoms: Vec<TextAtom> = Vec::new();
    let mut prev_cum_width = 0usize;

    for (byte_start, ch) in text.char_indices() {
        let byte_end = byte_start.saturating_add(ch.len_utf8());
        let cum_width = text.get(..byte_end).map_or(prev_cum_width, display_width);
        let is_space = ch == ' ';

        if !is_space
            && cum_width == prev_cum_width
            && let Some(prev) = atoms.last_mut()
            && !prev.is_space
        {
            prev.byte_end = byte_end;
            continue;
        }

        atoms.push(TextAtom {
            byte_start,
            byte_end,
            is_space,
        });
        prev_cum_width = cum_width;
    }

    atoms
}

fn slice_atoms<'a>(text: &'a str, atoms: &[TextAtom], lo: usize, hi: usize) -> &'a str {
    if lo >= hi {
        return "";
    }
    let Some(first) = atoms.get(lo) else {
        return "";
    };
    let Some(last) = atoms.get(hi.saturating_sub(1)) else {
        return "";
    };
    text.get(first.byte_start..last.byte_end).unwrap_or("")
}

fn atoms_display_width(text: &str, atoms: &[TextAtom], lo: usize, hi: usize) -> usize {
    display_width(slice_atoms(text, atoms, lo, hi))
}

/// Byte range and elision flags of a chosen snippet window inside a single-line collapsed string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SnippetWindow {
    byte_start: usize,
    byte_end: usize,
    leading_ellipsis: bool,
    trailing_ellipsis: bool,
}

impl SnippetWindow {
    const EMPTY: Self = Self {
        byte_start: 0,
        byte_end: 0,
        leading_ellipsis: false,
        trailing_ellipsis: false,
    };

    fn from_atoms(
        atoms: &[TextAtom],
        lo: usize,
        hi: usize,
        leading_ellipsis: bool,
        trailing_ellipsis: bool,
    ) -> Self {
        if lo >= hi {
            return Self::EMPTY;
        }
        let Some(first) = atoms.get(lo) else {
            return Self::EMPTY;
        };
        let Some(last) = atoms.get(hi.saturating_sub(1)) else {
            return Self::EMPTY;
        };
        Self {
            byte_start: first.byte_start,
            byte_end: last.byte_end,
            leading_ellipsis,
            trailing_ellipsis,
        }
    }
}

fn push_escaped_marker_chars(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '[' => out.push_str(SNIPPET_MARKER_ESCAPE_OPEN),
            ']' => out.push_str(SNIPPET_MARKER_ESCAPE_CLOSE),
            _ => out.push(ch),
        }
    }
}

fn render_plain_window(collapsed: &str, window: SnippetWindow) -> String {
    let slice = collapsed
        .get(window.byte_start..window.byte_end)
        .unwrap_or("");
    if slice.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(
        slice
            .len()
            .saturating_add(if window.leading_ellipsis {
                ELLIPSIS.len()
            } else {
                0
            })
            .saturating_add(if window.trailing_ellipsis {
                ELLIPSIS.len()
            } else {
                0
            }),
    );
    if window.leading_ellipsis {
        out.push_str(ELLIPSIS);
    }
    out.push_str(slice);
    if window.trailing_ellipsis {
        out.push_str(ELLIPSIS);
    }
    out
}

fn render_marked_window(
    collapsed: &str,
    window: SnippetWindow,
    mapped_spans: &[Range<usize>],
) -> String {
    let slice = collapsed
        .get(window.byte_start..window.byte_end)
        .unwrap_or("");
    if slice.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(slice.len().saturating_add(16));
    if window.leading_ellipsis {
        out.push_str(ELLIPSIS);
    }

    // `mapped_spans` is already sorted, non-overlapping, non-empty, and aligned to UTF-8 char
    // boundaries in `collapsed` (from `collapse_with_mapped_spans`).
    let mut cursor = window.byte_start;
    for span in mapped_spans {
        if span.end <= window.byte_start {
            continue;
        }
        if span.start >= window.byte_end {
            break;
        }
        let clipped_start = span.start.max(cursor).max(window.byte_start);
        let clipped_end = span.end.min(window.byte_end);
        if clipped_start >= clipped_end {
            continue;
        }
        let Some(before) = collapsed.get(cursor..clipped_start) else {
            continue;
        };
        let Some(matched) = collapsed.get(clipped_start..clipped_end) else {
            continue;
        };
        push_escaped_marker_chars(&mut out, before);
        out.push_str(SNIPPET_MATCH_START);
        push_escaped_marker_chars(&mut out, matched);
        out.push_str(SNIPPET_MATCH_END);
        cursor = clipped_end;
    }

    if let Some(tail) = collapsed.get(cursor..window.byte_end) {
        push_escaped_marker_chars(&mut out, tail);
    }

    if window.trailing_ellipsis {
        out.push_str(ELLIPSIS);
    }
    out
}

fn format_passage_snippet_pair(
    raw_passage: &str,
    local_spans: &[Range<usize>],
    max_columns: usize,
) -> SelectedSnippet {
    if max_columns == 0 {
        return SelectedSnippet {
            plain: String::new(),
            marked: String::new(),
        };
    }

    let (collapsed, mapped_spans) = collapse_with_mapped_spans(raw_passage, local_spans);
    if collapsed.is_empty() {
        return SelectedSnippet {
            plain: String::new(),
            marked: String::new(),
        };
    }

    let window = select_passage_window(&collapsed, &mapped_spans, max_columns);
    SelectedSnippet {
        plain: render_plain_window(&collapsed, window),
        marked: render_marked_window(&collapsed, window, &mapped_spans),
    }
}

fn select_passage_window(
    collapsed: &str,
    mapped_spans: &[Range<usize>],
    max_columns: usize,
) -> SnippetWindow {
    if display_width(collapsed) <= max_columns {
        return SnippetWindow {
            byte_start: 0,
            byte_end: collapsed.len(),
            leading_ellipsis: false,
            trailing_ellipsis: false,
        };
    }

    if max_columns <= ELLIPSIS_WIDTH {
        return take_prefix_window_within_columns(collapsed, max_columns);
    }

    let atoms = split_text_atoms(collapsed);
    if atoms.is_empty() {
        return SnippetWindow::EMPTY;
    }

    let Some((anchor_lo, anchor_hi)) =
        select_anchor_atoms(collapsed, &atoms, mapped_spans, max_columns)
    else {
        return truncate_collapsed_from_start_window(collapsed, max_columns);
    };

    let one_side_budget = max_columns.saturating_sub(ELLIPSIS_WIDTH);

    // Case 1: Start-aligned (no leading `...`, trailing `...` only) when the anchor starts at the
    // beginning or ends within the start-aligned window.
    if anchor_lo == 0 || atoms_display_width(collapsed, &atoms, 0, anchor_hi) <= one_side_budget {
        return select_start_aligned_window(
            collapsed,
            &atoms,
            anchor_hi,
            one_side_budget,
            max_columns,
        );
    }

    // Case 2: End-aligned (leading `...` only, no trailing `...`) when the entire suffix from the
    // start of the anchor fits within `one_side_budget`.
    if atoms_display_width(collapsed, &atoms, anchor_lo, atoms.len()) <= one_side_budget {
        return select_end_aligned_window(
            collapsed,
            &atoms,
            anchor_lo,
            one_side_budget,
            max_columns,
        );
    }

    // Case 3: Middle window with both leading and trailing `...` elisions (requires room for at
    // least one display column of content alongside both `...` markers).
    let two_side_elision = ELLIPSIS_WIDTH.saturating_mul(2);
    if max_columns <= two_side_elision {
        return select_start_aligned_window(collapsed, &atoms, 0, one_side_budget, max_columns);
    }

    let middle_budget = max_columns.saturating_sub(two_side_elision);
    select_middle_window(
        collapsed,
        &atoms,
        anchor_lo,
        anchor_hi,
        middle_budget,
        one_side_budget,
        max_columns,
    )
}

fn select_anchor_atoms(
    collapsed: &str,
    atoms: &[TextAtom],
    mapped_spans: &[Range<usize>],
    max_columns: usize,
) -> Option<(usize, usize)> {
    let first = mapped_spans.first()?;
    let (first_lo, first_hi) = span_to_atom_range(atoms, first)?;

    if mapped_spans.len() > 1
        && let Some(last) = mapped_spans.last()
        && let Some((_, last_hi)) = span_to_atom_range(atoms, last)
    {
        let two_side_budget = max_columns.saturating_sub(ELLIPSIS_WIDTH.saturating_mul(2));
        if atoms_display_width(collapsed, atoms, first_lo, last_hi) <= two_side_budget {
            return Some((first_lo, last_hi));
        }
    }

    Some((first_lo, first_hi))
}

fn span_to_atom_range(atoms: &[TextAtom], span: &Range<usize>) -> Option<(usize, usize)> {
    let lo = atoms.iter().position(|atom| atom.byte_end > span.start)?;
    let hi = atoms
        .iter()
        .position(|atom| atom.byte_start >= span.end)
        .unwrap_or(atoms.len())
        .max(lo.saturating_add(1))
        .min(atoms.len());
    Some((lo, hi))
}

fn select_start_aligned_window(
    collapsed: &str,
    atoms: &[TextAtom],
    min_keep_hi: usize,
    budget: usize,
    max_columns: usize,
) -> SnippetWindow {
    let mut hi = expand_right(collapsed, atoms, 0, budget);
    let protected_hi = min_keep_hi.min(hi);
    hi = snap_right_to_word_boundary(collapsed, atoms, 0, hi, protected_hi, budget);
    hi = trim_trailing_spaces(atoms, 0, hi);

    let slice = slice_atoms(collapsed, atoms, 0, hi);
    if slice.is_empty() {
        return take_prefix_window_within_columns(collapsed, max_columns);
    }
    SnippetWindow::from_atoms(atoms, 0, hi, false, true)
}

fn select_end_aligned_window(
    collapsed: &str,
    atoms: &[TextAtom],
    max_keep_lo: usize,
    budget: usize,
    max_columns: usize,
) -> SnippetWindow {
    let total = atoms.len();
    let mut lo = expand_left(collapsed, atoms, total, budget);
    let protected_lo = max_keep_lo.max(lo);
    lo = snap_left_to_word_boundary(collapsed, atoms, lo, total, protected_lo, budget);
    lo = trim_leading_spaces(atoms, lo, total);

    let slice = slice_atoms(collapsed, atoms, lo, total);
    if slice.is_empty() {
        return take_suffix_window_within_columns(collapsed, atoms, max_columns);
    }
    SnippetWindow::from_atoms(atoms, lo, total, true, false)
}

fn select_middle_window(
    collapsed: &str,
    atoms: &[TextAtom],
    anchor_lo: usize,
    anchor_hi: usize,
    middle_budget: usize,
    one_side_budget: usize,
    max_columns: usize,
) -> SnippetWindow {
    let anchor_width = atoms_display_width(collapsed, atoms, anchor_lo, anchor_hi);

    let mut lo = if anchor_width >= middle_budget {
        anchor_lo
    } else {
        let remaining = middle_budget.saturating_sub(anchor_width);
        let target_left = remaining / 3;
        expand_left(collapsed, atoms, anchor_lo, target_left)
    };

    if lo > 0 && lo < anchor_lo {
        lo = snap_left_past_partial_word(atoms, lo, anchor_lo);
    }
    lo = trim_leading_spaces(atoms, lo, atoms.len());

    let mut hi = expand_right(collapsed, atoms, lo, middle_budget);

    // If the computed window actually reaches either boundary of the passage, promote to single-
    // sided elision so we do not emit a redundant `...` and can show 3 extra columns of context.
    if lo == 0 {
        return select_start_aligned_window(
            collapsed,
            atoms,
            anchor_hi,
            one_side_budget,
            max_columns,
        );
    }
    if hi >= atoms.len() {
        return select_end_aligned_window(
            collapsed,
            atoms,
            anchor_lo,
            one_side_budget,
            max_columns,
        );
    }

    let protected_hi = anchor_hi.min(hi);
    hi = snap_right_to_word_boundary(collapsed, atoms, lo, hi, protected_hi, middle_budget);
    hi = trim_trailing_spaces(atoms, lo, hi);
    lo = trim_leading_spaces(atoms, lo, hi);

    let slice = slice_atoms(collapsed, atoms, lo, hi);
    if slice.is_empty() {
        return take_slice_window_from_within_columns(collapsed, atoms, anchor_lo, max_columns);
    }
    SnippetWindow::from_atoms(atoms, lo, hi, true, true)
}

fn truncate_collapsed_from_start_window(collapsed: &str, max_columns: usize) -> SnippetWindow {
    if max_columns == 0 || collapsed.is_empty() {
        return SnippetWindow::EMPTY;
    }
    if display_width(collapsed) <= max_columns {
        return SnippetWindow {
            byte_start: 0,
            byte_end: collapsed.len(),
            leading_ellipsis: false,
            trailing_ellipsis: false,
        };
    }
    if max_columns <= ELLIPSIS_WIDTH {
        return take_prefix_window_within_columns(collapsed, max_columns);
    }

    let atoms = split_text_atoms(collapsed);
    let budget = max_columns.saturating_sub(ELLIPSIS_WIDTH);
    select_start_aligned_window(collapsed, &atoms, 0, budget, max_columns)
}

fn take_prefix_window_within_columns(collapsed: &str, max_columns: usize) -> SnippetWindow {
    let atoms = split_text_atoms(collapsed);
    let hi = expand_right(collapsed, &atoms, 0, max_columns);
    let hi = trim_trailing_spaces(&atoms, 0, hi);
    SnippetWindow::from_atoms(&atoms, 0, hi, false, false)
}

fn take_suffix_window_within_columns(
    collapsed: &str,
    atoms: &[TextAtom],
    max_columns: usize,
) -> SnippetWindow {
    let total = atoms.len();
    let lo = expand_left(collapsed, atoms, total, max_columns);
    let lo = trim_leading_spaces(atoms, lo, total);
    SnippetWindow::from_atoms(atoms, lo, total, false, false)
}

fn take_slice_window_from_within_columns(
    collapsed: &str,
    atoms: &[TextAtom],
    start: usize,
    max_columns: usize,
) -> SnippetWindow {
    let lo = trim_leading_spaces(atoms, start.min(atoms.len()), atoms.len());
    let hi = expand_right(collapsed, atoms, lo, max_columns);
    let hi = trim_trailing_spaces(atoms, lo, hi);
    SnippetWindow::from_atoms(atoms, lo, hi, false, false)
}

/// Returns the largest `hi` (`lo..=atoms.len()`) such that `display_width(slice(lo..hi)) <= budget`.
fn expand_right(collapsed: &str, atoms: &[TextAtom], lo: usize, budget: usize) -> usize {
    let mut hi = lo;
    while hi < atoms.len() {
        let next = hi.saturating_add(1);
        if atoms_display_width(collapsed, atoms, lo, next) <= budget {
            hi = next;
        } else {
            break;
        }
    }
    hi
}

/// Returns the smallest `lo` (`0..=hi`) such that `display_width(slice(lo..hi)) <= budget`.
fn expand_left(collapsed: &str, atoms: &[TextAtom], hi: usize, budget: usize) -> usize {
    let mut lo = hi;
    while lo > 0 {
        let prev = lo.saturating_sub(1);
        if atoms_display_width(collapsed, atoms, prev, hi) <= budget {
            lo = prev;
        } else {
            break;
        }
    }
    lo
}

/// Snaps `hi` leftward to a space boundary when the cut splits an ASCII/spaced word and snapping
/// preserves both the matched anchor (`protected_hi`) and at least half of `budget`.
fn snap_right_to_word_boundary(
    collapsed: &str,
    atoms: &[TextAtom],
    lo: usize,
    hi: usize,
    protected_hi: usize,
    budget: usize,
) -> usize {
    if hi >= atoms.len() || hi <= lo {
        return hi;
    }
    // Already ending right before or on a space boundary.
    if atoms.get(hi).is_some_and(|atom| atom.is_space)
        || atoms
            .get(hi.saturating_sub(1))
            .is_some_and(|atom| atom.is_space)
    {
        return hi;
    }

    let min_width = budget / 2;
    let mut cursor = hi;
    while cursor > protected_hi.max(lo) {
        cursor = cursor.saturating_sub(1);
        if atoms.get(cursor).is_some_and(|atom| atom.is_space) {
            if atoms_display_width(collapsed, atoms, lo, cursor) >= min_width {
                return cursor;
            }
            break;
        }
    }
    hi
}

/// Snaps `lo` rightward past a space boundary when the cut splits an ASCII/spaced word and
/// snapping preserves both the matched anchor (`protected_lo`) and at least half of `budget`.
fn snap_left_to_word_boundary(
    collapsed: &str,
    atoms: &[TextAtom],
    lo: usize,
    hi: usize,
    protected_lo: usize,
    budget: usize,
) -> usize {
    if lo == 0 || lo >= hi {
        return lo;
    }
    // Already starting right after or on a space boundary.
    if atoms
        .get(lo.saturating_sub(1))
        .is_some_and(|atom| atom.is_space)
        || atoms.get(lo).is_some_and(|atom| atom.is_space)
    {
        return lo;
    }

    let min_width = budget / 2;
    let limit = protected_lo.min(hi);
    let mut cursor = lo;
    while cursor < limit {
        if atoms.get(cursor).is_some_and(|atom| atom.is_space) {
            let candidate = cursor.saturating_add(1);
            if candidate <= limit
                && atoms_display_width(collapsed, atoms, candidate, hi) >= min_width
            {
                return candidate;
            }
            break;
        }
        cursor = cursor.saturating_add(1);
    }
    lo
}

/// Advances `lo` past a single cut-off leading ASCII/spaced word before `anchor_lo` so a middle
/// window starts cleanly on a word boundary when spaces exist between `lo` and `anchor_lo`.
fn snap_left_past_partial_word(atoms: &[TextAtom], lo: usize, anchor_lo: usize) -> usize {
    if lo == 0 || lo >= anchor_lo {
        return lo;
    }
    if atoms
        .get(lo.saturating_sub(1))
        .is_some_and(|atom| atom.is_space)
        || atoms.get(lo).is_some_and(|atom| atom.is_space)
    {
        return lo;
    }

    let mut cursor = lo;
    while cursor < anchor_lo {
        if atoms.get(cursor).is_some_and(|atom| atom.is_space) {
            return cursor.saturating_add(1).min(anchor_lo);
        }
        cursor = cursor.saturating_add(1);
    }
    lo
}

fn trim_leading_spaces(atoms: &[TextAtom], mut lo: usize, hi: usize) -> usize {
    while lo < hi && atoms.get(lo).is_some_and(|atom| atom.is_space) {
        lo = lo.saturating_add(1);
    }
    lo
}

fn trim_trailing_spaces(atoms: &[TextAtom], lo: usize, mut hi: usize) -> usize {
    while hi > lo
        && atoms
            .get(hi.saturating_sub(1))
            .is_some_and(|atom| atom.is_space)
    {
        hi = hi.saturating_sub(1);
    }
    hi
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{
        BODY_BM25_WEIGHT, DEFAULT_SNIPPET_MAX_COLUMNS, ENGLISH_TOKENIZER_NAME,
        HEADINGS_BM25_WEIGHT, INDEXED_FIELD_SPECS, IndexedFieldSpec, JAPANESE_TOKENIZER_NAME,
        MatchedField, MatchedTermSpan, PassageKind, QueryExplanation, SNIPPET_MARKER_ESCAPE_CLOSE,
        SNIPPET_MARKER_ESCAPE_OPEN, SNIPPET_MATCH_END, SNIPPET_MATCH_START, SearchDocument,
        SearchFieldKind, SearchLanguage, SearchMatch, SearchPassage, SelectedSnippet,
        TITLE_BM25_WEIGHT, TokenHitCount, escape_snippet_marker_chars, extract_search_document,
        extract_search_documents, extract_search_documents_with_mtimes, field_bm25_weight,
        indexed_field_spec, indexed_field_specs, select_document_snippet,
        select_document_snippet_pair, select_snippet, select_snippet_pair,
        select_snippet_pair_with_fallback, select_snippet_with_fallback, strip_snippet_markers,
        tokenizer_name, truncate_to_display_width,
    };
    use crate::core::bundle::BundleSnapshot;
    use crate::core::hash::sha256_hex;
    use crate::core::markdown_format::display_width;
    use crate::core::timestamp::UtcTimestamp;

    fn assert_passage_invariants(doc: &SearchDocument) {
        for passage in &doc.passages {
            assert!(
                !passage.text.is_empty(),
                "passages must be non-empty in {}",
                doc.path
            );
            assert_eq!(
                doc.body.get(passage.body_byte_range.clone()),
                Some(passage.text.as_str()),
                "body_byte_range must slice exact passage text in {}",
                doc.path
            );
            match passage.kind {
                PassageKind::Heading { level } => {
                    assert!((1..=6).contains(&level));
                    assert!(passage.is_heading());
                    assert_eq!(passage.heading_level(), Some(level));
                    let range = passage
                        .headings_byte_range
                        .clone()
                        .expect("ATX heading passage must record headings_byte_range");
                    assert_eq!(
                        doc.headings.get(range),
                        Some(passage.text.as_str()),
                        "headings_byte_range must slice exact heading text in {}",
                        doc.path
                    );
                }
                PassageKind::Paragraph | PassageKind::CodeBlock => {
                    assert!(!passage.is_heading());
                    assert_eq!(passage.heading_level(), None);
                    assert_eq!(passage.headings_byte_range, None);
                }
            }
        }
    }

    #[test]
    fn tokenizer_configuration_and_bm25_weights_match_specification() {
        assert_eq!(JAPANESE_TOKENIZER_NAME, "vaporetto");
        assert_eq!(ENGLISH_TOKENIZER_NAME, "en_stem");
        assert_eq!(TITLE_BM25_WEIGHT, 3.0);
        assert_eq!(HEADINGS_BM25_WEIGHT, 2.0);
        assert_eq!(BODY_BM25_WEIGHT, 1.0);
        assert_eq!(DEFAULT_SNIPPET_MAX_COLUMNS, 120);

        assert_eq!(
            SearchLanguage::ALL,
            [SearchLanguage::Japanese, SearchLanguage::English]
        );
        assert_eq!(SearchLanguage::Japanese.suffix(), "ja");
        assert_eq!(SearchLanguage::English.suffix(), "en");
        assert_eq!(SearchLanguage::Japanese.to_string(), "ja");
        assert_eq!(SearchLanguage::English.to_string(), "en");
        assert_eq!(tokenizer_name(SearchLanguage::Japanese), "vaporetto");
        assert_eq!(tokenizer_name(SearchLanguage::English), "en_stem");

        assert_eq!(
            SearchFieldKind::ALL,
            [
                SearchFieldKind::Title,
                SearchFieldKind::Headings,
                SearchFieldKind::Body,
            ]
        );
        assert_eq!(SearchFieldKind::Title.base_name(), "title");
        assert_eq!(SearchFieldKind::Headings.base_name(), "headings");
        assert_eq!(SearchFieldKind::Body.base_name(), "body");
        assert_eq!(SearchFieldKind::Title.to_string(), "title");
        assert_eq!(SearchFieldKind::Headings.to_string(), "headings");
        assert_eq!(SearchFieldKind::Body.to_string(), "body");

        assert_eq!(field_bm25_weight(SearchFieldKind::Title), 3.0);
        assert_eq!(field_bm25_weight(SearchFieldKind::Headings), 2.0);
        assert_eq!(field_bm25_weight(SearchFieldKind::Body), 1.0);

        let expected = [
            IndexedFieldSpec {
                field_name: "title_ja",
                kind: SearchFieldKind::Title,
                language: SearchLanguage::Japanese,
                tokenizer_name: "vaporetto",
                bm25_weight: 3.0,
            },
            IndexedFieldSpec {
                field_name: "title_en",
                kind: SearchFieldKind::Title,
                language: SearchLanguage::English,
                tokenizer_name: "en_stem",
                bm25_weight: 3.0,
            },
            IndexedFieldSpec {
                field_name: "headings_ja",
                kind: SearchFieldKind::Headings,
                language: SearchLanguage::Japanese,
                tokenizer_name: "vaporetto",
                bm25_weight: 2.0,
            },
            IndexedFieldSpec {
                field_name: "headings_en",
                kind: SearchFieldKind::Headings,
                language: SearchLanguage::English,
                tokenizer_name: "en_stem",
                bm25_weight: 2.0,
            },
            IndexedFieldSpec {
                field_name: "body_ja",
                kind: SearchFieldKind::Body,
                language: SearchLanguage::Japanese,
                tokenizer_name: "vaporetto",
                bm25_weight: 1.0,
            },
            IndexedFieldSpec {
                field_name: "body_en",
                kind: SearchFieldKind::Body,
                language: SearchLanguage::English,
                tokenizer_name: "en_stem",
                bm25_weight: 1.0,
            },
        ];

        assert_eq!(indexed_field_specs(), &expected);
        assert_eq!(INDEXED_FIELD_SPECS, expected);

        for spec in expected {
            assert_eq!(indexed_field_spec(spec.kind, spec.language), spec);
            assert_eq!(spec.kind.field_name(spec.language), spec.field_name);
        }
    }

    #[test]
    fn extracts_atx_headings_levels_1_to_6_excluding_code_blocks_setext_and_html_comments() {
        let content = "\
---
type: Concept
title: Heading Extraction
---

# Level One
  ## Level Two ##
### Level Three with [`code`](../code.md) and **bold** ###
#### Level Four
##### Level Five
###### Level Six

####### Seven hashes is a paragraph

#NoSpaceIsParagraph

> ## Quoted ATX Heading

- ### Listed ATX Heading

Setext H1 Heading
=================

Setext H2 Heading
-----------------

#NotAtxSetext
=============

```markdown
# Fenced Heading Must Be Ignored
## Also Ignored
```

~~~txt
### Tilde Fence Heading Ignored
~~~

    # Indented Code Block Heading Ignored

<!--
# HTML Comment Heading Ignored
-->

##
###   ###
";
        let doc = extract_search_document("guides/headings.md", content, None)
            .expect("valid concept document");
        assert_passage_invariants(&doc);

        assert_eq!(doc.path, "guides/headings.md");
        assert_eq!(doc.concept_id, "guides/headings");
        assert_eq!(doc.title, "Heading Extraction");
        assert_eq!(
            doc.headings,
            [
                "Level One",
                "Level Two",
                "Level Three with code and bold",
                "Level Four",
                "Level Five",
                "Level Six",
                "Quoted ATX Heading",
                "Listed ATX Heading",
            ]
            .join("\n")
        );

        let heading_levels: Vec<(u8, &str)> = doc
            .passages
            .iter()
            .filter_map(|p| p.heading_level().map(|level| (level, p.text.as_str())))
            .collect();
        assert_eq!(
            heading_levels,
            vec![
                (1, "Level One"),
                (2, "Level Two"),
                (3, "Level Three with code and bold"),
                (4, "Level Four"),
                (5, "Level Five"),
                (6, "Level Six"),
                (2, "Quoted ATX Heading"),
                (3, "Listed ATX Heading"),
            ]
        );

        // Setext headings and code blocks remain in `body` as non-heading passages.
        assert!(doc.body.contains("Setext H1 Heading"));
        assert!(doc.body.contains("Setext H2 Heading"));
        assert!(doc.body.contains("#NotAtxSetext"));
        assert!(doc.body.contains("# Fenced Heading Must Be Ignored"));
        assert!(doc.body.contains("### Tilde Fence Heading Ignored"));
        assert!(doc.body.contains("# Indented Code Block Heading Ignored"));
        // Link target `../code.md` and HTML comments are excluded.
        assert!(!doc.headings.contains("../code.md"));
        assert!(!doc.body.contains("../code.md"));
        assert!(!doc.body.contains("HTML Comment Heading Ignored"));
    }

    #[test]
    fn extracts_setext_free_and_heading_free_documents_and_body_links_tables_lists_code_footnotes()
    {
        let content = "\
---
type: Behavior
title: Body Features
description: Covers body extraction without headings.
tags:
  - secret-tag-must-not-be-indexed
x-owner: secret-owner-must-not-be-indexed
status: stable
---

First paragraph with [visible inline](../actors/developer.md#role), [reference text][spec],
inline `okfq index`, ![diagram alt](assets/arch.png), and <https://example.com/auto>.

- Tight bullet one with **strong** text
  - Nested tight bullet with [nested link](sub/item.md)
- Tight bullet two[^fn1]

| Column A | Column B |
| -------- | -------- |
| Cell one | [Cell link](cell.md) |

```rust
fn bm25_weight() -> f32 {
    3.0
}
```

[^fn1]: Footnote body text with [footnote link](foot.md).

[spec]: https://example.com/SPEC.md \"OKF Spec\"
";
        let doc = extract_search_document("behaviors/body.md", content, None)
            .expect("valid concept document");
        assert_passage_invariants(&doc);

        assert_eq!(doc.headings, "");
        assert_eq!(doc.title, "Body Features");
        assert_eq!(
            doc.description.as_deref(),
            Some("Covers body extraction without headings.")
        );

        // Link targets, footnote markers, tags, description, and other frontmatter keys never leak
        // into indexed fields (`title`, `headings`, `body`).
        for excluded in [
            "../actors/developer.md",
            "https://example.com/SPEC.md",
            "assets/arch.png",
            "sub/item.md",
            "cell.md",
            "foot.md",
            "secret-tag-must-not-be-indexed",
            "secret-owner-must-not-be-indexed",
            "Covers body extraction without headings.",
            "status: stable",
            "---",
        ] {
            assert!(
                !doc.title.contains(excluded),
                "title must not contain {excluded:?}"
            );
            assert!(
                !doc.headings.contains(excluded),
                "headings must not contain {excluded:?}"
            );
            assert!(
                !doc.body.contains(excluded),
                "body must not contain {excluded:?}"
            );
        }

        // Visible text from links, images, autolinks, tight lists, tables, fenced code blocks, and
        // footnotes is retained cleanly in `body` and `passages`.
        for expected in [
            "visible inline",
            "reference text",
            "okfq index",
            "diagram alt",
            "https://example.com/auto",
            "Tight bullet one with strong text",
            "Nested tight bullet with nested link",
            "Tight bullet two",
            "Column A Column B",
            "Cell one Cell link",
            "fn bm25_weight() -> f32 {\n    3.0\n}",
            "Footnote body text with footnote link.",
        ] {
            assert!(
                doc.body.contains(expected),
                "body must contain {expected:?}, got:\n{}",
                doc.body
            );
        }

        assert!(
            doc.passages
                .iter()
                .any(|p| p.kind == PassageKind::CodeBlock && p.text.contains("fn bm25_weight"))
        );

        // `field_text` dispatches to the exact three indexed fields.
        assert_eq!(doc.field_text(SearchFieldKind::Title), doc.title.as_str());
        assert_eq!(
            doc.field_text(SearchFieldKind::Headings),
            doc.headings.as_str()
        );
        assert_eq!(doc.field_text(SearchFieldKind::Body), doc.body.as_str());
    }

    #[test]
    fn title_and_description_never_fallback_to_filename_stem_and_handle_all_yaml_absent_forms() {
        let cases = [
            ("absent.md", "---\ntype: Concept\n---\nBody\n", "", None),
            (
                "null.md",
                "---\ntype: Concept\ntitle: null\ndescription: ~\n---\nBody\n",
                "",
                None,
            ),
            (
                "empty-str.md",
                "---\ntype: Concept\ntitle: \"\"\ndescription: \"\"\n---\nBody\n",
                "",
                None,
            ),
            (
                "whitespace.md",
                "---\ntype: Concept\ntitle: \"  \\n\\t \"\ndescription: \"  \\r\\n \"\n---\nBody\n",
                "",
                None,
            ),
            (
                "empty-list.md",
                "---\ntype: Concept\ntitle: []\ndescription: []\n---\nBody\n",
                "",
                None,
            ),
            (
                "non-string.md",
                "---\ntype: Concept\ntitle: 42\ndescription: true\n---\nBody\n",
                "",
                None,
            ),
            (
                "seq-map.md",
                "---\ntype: Concept\ntitle: [a, b]\ndescription:\n  k: v\n---\nBody\n",
                "",
                None,
            ),
            (
                "yaml12-plain.md",
                "---\ntype: Concept\ntitle: yes\ndescription: no\n---\nBody\n",
                "yes",
                Some("no"),
            ),
            (
                "multiline.md",
                "---\ntype: Concept\ntitle: \"  Multi\\n  Line\\tTitle \"\ndescription: |\n  First line.\n\n  Second   line.\n---\nBody\n",
                "Multi Line Title",
                Some("First line. Second line."),
            ),
        ];

        for (path, content, expected_title, expected_desc) in cases {
            let doc = extract_search_document(path, content, None)
                .expect("concept with valid type must still be indexed");
            assert_eq!(doc.title, expected_title, "title mismatch for {path}");
            assert_eq!(
                doc.description.as_deref(),
                expected_desc,
                "description mismatch for {path}"
            );
            assert_eq!(doc.concept_id, path.strip_suffix(".md").expect("md suffix"));
            assert_eq!(doc.content_hash, sha256_hex(content.as_bytes()));
        }
    }

    #[test]
    fn filters_concepts_only_excludes_reserved_assets_dot_paths_symlinks_malformed_and_sorts_deterministically()
     {
        let empty = BundleSnapshot::new();
        assert!(extract_search_documents(&empty).is_empty());

        let mut bundle = BundleSnapshot::new();

        // Valid concepts (including case-distinct Index.md and LOG.md, and CRLF line endings).
        bundle.insert_markdown(
            "z-last/concept.md",
            "---\ntype: Concept\ntitle: Last\n---\n# Last\nBody Z.\n",
        );
        bundle.insert_markdown(
            "a-first/concept.md",
            "---\r\ntype: Concept\r\ntitle: First\r\n---\r\n# First\r\nBody A.\r\n",
        );
        bundle.insert_markdown(
            "Index.md",
            "---\ntype: Concept\ntitle: Uppercase Index\n---\nNot reserved.\n",
        );
        bundle.insert_markdown(
            "sub/LOG.md",
            "---\ntype: Concept\n---\nUppercase log is a concept with empty title.\n",
        );
        // Concept with frontmatter only and empty body is still valid.
        bundle.insert_markdown(
            "empty-body.md",
            "---\ntype: Concept\ntitle: Title Only\ndescription: Fallback desc\n---\n",
        );

        // Reserved files at every level (excluded even with concept frontmatter).
        bundle.insert_markdown(
            "index.md",
            "---\ntype: Concept\ntitle: Root Index\n---\n# Root Index\n",
        );
        bundle.insert_markdown(
            "a-first/index.md",
            "---\ntype: Concept\ntitle: Sub Index\n---\n# Sub Index\n",
        );
        bundle.insert_markdown(
            "log.md",
            "---\ntype: Concept\ntitle: Root Log\n---\n# Root Log\n",
        );
        bundle.insert_markdown(
            "a-first/log.md",
            "---\ntype: Concept\ntitle: Sub Log\n---\n# Sub Log\n",
        );

        // Non-concept `.md` files (no frontmatter, absent/null/empty/blank/non-string type).
        bundle.insert_markdown("README.md", "# Readme without frontmatter\n");
        bundle.insert_markdown("notes/no-type.md", "---\ntitle: Notes\n---\nBody\n");
        bundle.insert_markdown("notes/null-type.md", "---\ntype: null\n---\nBody\n");
        bundle.insert_markdown("notes/empty-type.md", "---\ntype: \"\"\n---\nBody\n");
        bundle.insert_markdown("notes/blank-type.md", "---\ntype: \"   \"\n---\nBody\n");
        bundle.insert_markdown("notes/list-type.md", "---\ntype: []\n---\nBody\n");
        bundle.insert_markdown("notes/int-type.md", "---\ntype: 123\n---\nBody\n");
        bundle.insert_markdown("notes/bool-type.md", "---\ntype: true\n---\nBody\n");

        // Malformed YAML frontmatter `.md` files (skipped cleanly without panicking).
        bundle.insert_markdown("broken/unclosed.md", "---\ntype: Concept\n# Unclosed\n");
        bundle.insert_markdown("broken/syntax.md", "---\ntype: [broken\n---\nBody\n");
        bundle.insert_markdown(
            "broken/dup-key.md",
            "---\ntype: Concept\ntype: Duplicate\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/nested-dup.md",
            "---\ntype: Concept\ngenerated:\n  by: a\n  by: b\n---\nBody\n",
        );
        bundle.insert_markdown("broken/seq-root.md", "---\n- a\n- b\n---\nBody\n");
        bundle.insert_markdown("broken/scalar-root.md", "---\njust a string\n---\nBody\n");
        bundle.insert_markdown("broken/empty-fm.md", "---\n---\nBody\n");
        bundle.insert_markdown("broken/multi-doc.md", "---\ntype: A\n...\ntype: B\n---\n");

        // Non-`.md` assets (source files, JSON/YAML, PDF, uppercase `.MD`).
        bundle.insert_file("src/main.rs");
        bundle.insert_file("scripts/tool.py");
        bundle.insert_file("config/settings.json");
        bundle.insert_file("config/settings.yaml");
        bundle.insert_file("assets/spec.pdf");
        bundle.insert_markdown("assets/UPPER.MD", "---\ntype: Concept\n---\nBody\n");

        // Dot-paths and `.schema/`.
        bundle.insert_markdown(".hidden/note.md", "---\ntype: Concept\n---\nBody\n");
        bundle.insert_markdown("a-first/.dot.md", "---\ntype: Concept\n---\nBody\n");
        bundle.insert_markdown(".schema/concept.md", "---\ntype: Concept\n---\nBody\n");
        bundle.insert_schema(".schema/concept.json", "{\"x-okf-type\":\"Concept\"}\n");

        // External-target symbolic links (even if synthetic markdown exists beneath them).
        bundle.insert_external_symlink("ext-link.md");
        bundle.insert_markdown("ext-link.md", "---\ntype: Concept\n---\nLeaked\n");
        bundle.insert_external_symlink("ext-dir");
        bundle.insert_markdown("ext-dir/leaked.md", "---\ntype: Concept\n---\nLeaked\n");

        // Invalid path shapes rejected by direct `extract_search_document`.
        assert_eq!(
            extract_search_document("/leading.md", "---\ntype: Concept\n---\n", None),
            None
        );
        assert_eq!(
            extract_search_document("./dot-slash.md", "---\ntype: Concept\n---\n", None),
            None
        );
        assert_eq!(
            extract_search_document("a/../b.md", "---\ntype: Concept\n---\n", None),
            None
        );
        assert_eq!(
            extract_search_document("a//b.md", "---\ntype: Concept\n---\n", None),
            None
        );

        let ts_first = UtcTimestamp::parse("2026-06-30T10:00:00Z").expect("valid timestamp");
        let ts_last = UtcTimestamp::parse("2026-06-30T12:34:56.789Z").expect("valid timestamp");
        let mtimes = BTreeMap::from([
            ("a-first/concept.md", ts_first),
            ("z-last/concept.md", ts_last),
        ]);

        let docs = extract_search_documents_with_mtimes(&bundle, &mtimes);
        let paths: Vec<&str> = docs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "Index.md",
                "a-first/concept.md",
                "empty-body.md",
                "sub/LOG.md",
                "z-last/concept.md",
            ]
        );

        for doc in &docs {
            assert_passage_invariants(doc);
            assert_eq!(doc.content_hash.len(), 64);
        }

        assert_eq!(docs[0].modified_time, None);
        assert_eq!(docs[1].modified_time, Some(ts_first));
        assert_eq!(docs[2].modified_time, None);
        assert_eq!(docs[2].body, "");
        assert!(docs[2].passages.is_empty());
        assert_eq!(docs[3].title, "");
        assert_eq!(docs[4].modified_time, Some(ts_last));

        // Convenience wrapper without modification times keeps every `modified_time` as `None`
        // while producing identical extracted content and hashes.
        let docs_no_mtime = extract_search_documents(&bundle);
        assert_eq!(docs_no_mtime.len(), docs.len());
        for (without, with_mt) in docs_no_mtime.iter().zip(docs.iter()) {
            assert_eq!(without.modified_time, None);
            assert_eq!(without.path, with_mt.path);
            assert_eq!(without.concept_id, with_mt.concept_id);
            assert_eq!(without.title, with_mt.title);
            assert_eq!(without.description, with_mt.description);
            assert_eq!(without.headings, with_mt.headings);
            assert_eq!(without.body, with_mt.body);
            assert_eq!(without.passages, with_mt.passages);
            assert_eq!(without.content_hash, with_mt.content_hash);
        }
    }

    #[test]
    fn preserves_japanese_english_and_mixed_language_text_and_content_hash_sensitivity() {
        let ja_content = "\
---
type: Concept
title: \u{65e5}\u{672c}\u{8a9e}\u{691c}\u{7d22}\u{30a8}\u{30f3}\u{30b8}\u{30f3}
description: BM25\u{306b}\u{3088}\u{308b}\u{5168}\u{6587}\u{691c}\u{7d22}\u{3002}
tags:
  - \u{30bf}\u{30b0}\u{9664}\u{5916}
---

# \u{691c}\u{7d22}\u{30a4}\u{30f3}\u{30c7}\u{30c3}\u{30af}\u{30b9}

OKF v0.3\u{30d0}\u{30f3}\u{30c9}\u{30eb}\u{306e}[\u{6982}\u{5ff5}](./other.md)\u{3092}BM25\u{3067}\u{691c}\u{7d22}\u{3057}\u{307e}\u{3059}\u{3002}

## Mixed \u{8a9e}\u{5f59} Tokenization

English stemming and \u{65e5}\u{672c}\u{8a9e}\u{5f62}\u{614b}\u{7d20}\u{89e3}\u{6790} work together.
";
        let doc = extract_search_document("ja/search.md", ja_content, None)
            .expect("valid mixed-language concept");
        assert_passage_invariants(&doc);

        assert_eq!(
            doc.title,
            "\u{65e5}\u{672c}\u{8a9e}\u{691c}\u{7d22}\u{30a8}\u{30f3}\u{30b8}\u{30f3}"
        );
        assert_eq!(
            doc.description.as_deref(),
            Some("BM25\u{306b}\u{3088}\u{308b}\u{5168}\u{6587}\u{691c}\u{7d22}\u{3002}")
        );
        assert_eq!(
            doc.headings,
            "\u{691c}\u{7d22}\u{30a4}\u{30f3}\u{30c7}\u{30c3}\u{30af}\u{30b9}\nMixed \u{8a9e}\u{5f59} Tokenization"
        );
        assert!(doc.body.contains(
            "OKF v0.3\u{30d0}\u{30f3}\u{30c9}\u{30eb}\u{306e}\u{6982}\u{5ff5}\u{3092}BM25\u{3067}\u{691c}\u{7d22}\u{3057}\u{307e}\u{3059}\u{3002}"
        ));
        assert!(doc.body.contains(
            "English stemming and \u{65e5}\u{672c}\u{8a9e}\u{5f62}\u{614b}\u{7d20}\u{89e3}\u{6790} work together."
        ));
        assert!(!doc.body.contains("./other.md"));
        assert!(!doc.body.contains("\u{30bf}\u{30b0}\u{9664}\u{5916}"));

        // Modifying a single character changes `content_hash` deterministically.
        let modified = ja_content.replace("together.", "seamlessly.");
        let doc_modified = extract_search_document("ja/search.md", &modified, None)
            .expect("valid modified concept");
        assert_ne!(doc.content_hash, doc_modified.content_hash);
        assert_eq!(doc.content_hash, sha256_hex(ja_content.as_bytes()));
    }

    #[test]
    fn snippet_selector_picks_best_matching_passage_and_deduplicates_cross_field_hits() {
        let content = "\
---
type: Concept
title: Search Ranking
description: Fallback description text.
---

# Search Ranking

Intro mentions search once.

Second paragraph discusses search ranking, BM25 scoring, and search snippets in detail.

## Tokenization Details

Japanese vaporetto and English en_stem tokenizers.
";
        let doc = extract_search_document("ranking.md", content, None).expect("valid concept");
        assert_passage_invariants(&doc);

        let body_search_1 =
            doc.body.find("Intro mentions search").expect("found") + "Intro mentions ".len();
        let body_search_2 = doc
            .body
            .find("Second paragraph discusses search")
            .expect("found")
            + "Second paragraph discusses ".len();
        let body_search_3 = doc.body.find("and search snippets").expect("found") + "and ".len();
        let heading_search = doc.headings.find("Search").expect("found");

        // Passage 2 ("Second paragraph...") has 2 distinct matches vs 1 in heading (even when
        // reported in both `headings` and `body`) and 1 in paragraph 1.
        let spans = vec![
            MatchedTermSpan::headings(heading_search..heading_search + "Search".len()),
            MatchedTermSpan::body(0.."Search".len()),
            MatchedTermSpan::body(body_search_1..body_search_1 + "search".len()),
            MatchedTermSpan::body(body_search_2..body_search_2 + "search".len()),
            MatchedTermSpan::body(body_search_3..body_search_3 + "search".len()),
        ];

        let snippet = select_document_snippet(&doc, &spans, DEFAULT_SNIPPET_MAX_COLUMNS);
        assert_eq!(
            snippet,
            "Second paragraph discusses search ranking, BM25 scoring, and search snippets in detail."
        );

        // Heading-only match selects the ATX heading passage via `MatchedField::Headings`.
        let tok_pos = doc.headings.find("Tokenization").expect("found");
        let heading_span = MatchedTermSpan::headings(tok_pos..tok_pos + "Tokenization".len());
        assert_eq!(heading_span.field, MatchedField::Headings);
        let heading_only =
            select_snippet(&doc.passages, &[heading_span], DEFAULT_SNIPPET_MAX_COLUMNS);
        assert_eq!(heading_only.as_deref(), Some("Tokenization Details"));

        // Tie-breaking: longer matched span wins when match count ties; earlier passage wins when
        // both match count and total matched bytes tie.
        let p0_start = doc.passages[1].body_byte_range.start;
        let p1_start = doc.passages[2].body_byte_range.start;
        assert_eq!(
            select_snippet(
                &doc.passages,
                &[
                    MatchedTermSpan::body(p0_start..p0_start + 5),
                    MatchedTermSpan::body(p1_start..p1_start + 5),
                ],
                DEFAULT_SNIPPET_MAX_COLUMNS,
            )
            .as_deref(),
            Some("Intro mentions search once.")
        );
        assert_eq!(
            select_snippet(
                &doc.passages,
                &[
                    MatchedTermSpan::body(p0_start..p0_start + 5),
                    MatchedTermSpan::body(p1_start..p1_start + 12),
                ],
                DEFAULT_SNIPPET_MAX_COLUMNS,
            )
            .as_deref(),
            Some(
                "Second paragraph discusses search ranking, BM25 scoring, and search snippets in detail."
            )
        );
    }

    #[test]
    fn snippet_selector_handles_title_only_fallback_to_description_then_title_then_empty() {
        let with_desc = extract_search_document(
            "a.md",
            "---\ntype: Concept\ntitle: Deadlinks\ndescription: \"Checks broken   in-bundle\\nlinks.\"\n---\nUnmatched body.\n",
            None,
        )
        .expect("valid");
        assert_eq!(
            select_snippet(&with_desc.passages, &[], DEFAULT_SNIPPET_MAX_COLUMNS),
            None
        );
        assert_eq!(
            select_document_snippet(&with_desc, &[], DEFAULT_SNIPPET_MAX_COLUMNS),
            "Checks broken in-bundle links."
        );

        // Long description falls back and truncates to <= 120 columns with trailing `...`.
        let long_desc = "word ".repeat(40);
        let with_long_desc = extract_search_document(
            "b.md",
            &format!(
                "---\ntype: Concept\ntitle: Short\ndescription: \"{long_desc}\"\n---\nBody.\n"
            ),
            None,
        )
        .expect("valid");
        let desc_snippet =
            select_document_snippet(&with_long_desc, &[], DEFAULT_SNIPPET_MAX_COLUMNS);
        assert!(desc_snippet.ends_with("..."));
        assert!(!desc_snippet.starts_with("..."));
        assert!(display_width(&desc_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // Absent/empty description falls back to normalized `title`.
        let title_only = extract_search_document(
            "c.md",
            "---\ntype: Concept\ntitle: Only Title Available\ndescription: []\n---\nBody.\n",
            None,
        )
        .expect("valid");
        assert_eq!(
            select_document_snippet(&title_only, &[], DEFAULT_SNIPPET_MAX_COLUMNS),
            "Only Title Available"
        );

        // Neither description nor title -> empty string.
        let neither = extract_search_document("d.md", "---\ntype: Concept\n---\nBody.\n", None)
            .expect("valid");
        assert_eq!(
            select_document_snippet(&neither, &[], DEFAULT_SNIPPET_MAX_COLUMNS),
            ""
        );

        // Direct fallback helper with raw unnormalized description/title.
        assert_eq!(
            select_snippet_with_fallback(
                &[],
                &[],
                Some("  \n\t "),
                Some("  Fallback\n  Title  "),
                DEFAULT_SNIPPET_MAX_COLUMNS
            ),
            "Fallback Title"
        );
    }

    #[test]
    fn snippet_truncation_enforces_120_uax11_columns_across_ascii_cjk_ambiguous_and_elisions() {
        // 1. Long ASCII passage with match near start -> trailing `...` only.
        let long_ascii = format!(
            "Target term appears near the beginning of this passage followed by {}",
            "alpha beta gamma delta ".repeat(10)
        );
        let passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: long_ascii.clone(),
            body_byte_range: 0..long_ascii.len(),
            headings_byte_range: None,
        };
        let start_snippet = select_snippet(
            core::slice::from_ref(&passage),
            &[MatchedTermSpan::body(0.."Target".len())],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("start match");
        assert!(!start_snippet.starts_with("..."));
        assert!(start_snippet.ends_with("..."));
        assert!(start_snippet.contains("Target"));
        assert!(display_width(&start_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // 2. Long ASCII passage with match in the middle -> both leading and trailing `...`.
        let middle_text = format!(
            "{}NEEDLE_TOKEN {}",
            "prefix word sequence ".repeat(10),
            "suffix word sequence ".repeat(10)
        );
        let needle_start = middle_text.find("NEEDLE_TOKEN").expect("needle");
        let middle_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: middle_text.clone(),
            body_byte_range: 0..middle_text.len(),
            headings_byte_range: None,
        };
        let middle_snippet = select_snippet(
            &[middle_passage],
            &[MatchedTermSpan::body(
                needle_start..needle_start + "NEEDLE_TOKEN".len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("middle match");
        assert!(middle_snippet.starts_with("..."));
        assert!(middle_snippet.ends_with("..."));
        assert!(middle_snippet.contains("NEEDLE_TOKEN"));
        assert!(display_width(&middle_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // 3. Long ASCII passage with match at the very end -> leading `...` only.
        let end_text = format!("{}TAIL_MARKER.", "leading context word ".repeat(10));
        let tail_start = end_text.find("TAIL_MARKER").expect("tail");
        let end_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: end_text.clone(),
            body_byte_range: 0..end_text.len(),
            headings_byte_range: None,
        };
        let end_snippet = select_snippet(
            &[end_passage],
            &[MatchedTermSpan::body(
                tail_start..tail_start + "TAIL_MARKER".len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("end match");
        assert!(end_snippet.starts_with("..."));
        assert!(!end_snippet.ends_with("..."));
        assert!(end_snippet.contains("TAIL_MARKER."));
        assert!(display_width(&end_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // 4. Full-width Japanese CJK characters (2 display columns each): 65 kanji = 130 cols.
        let ja_65 = "\u{6f22}".repeat(65);
        let ja_start = truncate_to_display_width(&ja_65, DEFAULT_SNIPPET_MAX_COLUMNS);
        // 58 kanji (116 cols) + "..." (3 cols) = 119 <= 120; 59 kanji would be 118 + 3 = 121.
        assert_eq!(ja_start, format!("{}...", "\u{6f22}".repeat(58)));
        assert_eq!(display_width(&ja_start), 119);

        // 5. Middle match inside 150-kanji Japanese passage (300 cols):
        // "..." (3) + 57 kanji (114) + "..." (3) = 120 cols exact, never splitting UTF-8.
        let ja_keyword = "\u{691c}\u{7d22}";
        let ja_middle = format!(
            "{}{ja_keyword}{}",
            "\u{3042}".repeat(75),
            "\u{3044}".repeat(75)
        );
        let ja_needle = ja_middle.find(ja_keyword).expect("ja needle");
        let ja_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: ja_middle.clone(),
            body_byte_range: 0..ja_middle.len(),
            headings_byte_range: None,
        };
        let ja_snippet = select_snippet(
            &[ja_passage],
            &[MatchedTermSpan::body(
                ja_needle..ja_needle + ja_keyword.len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("ja middle snippet");
        assert!(ja_snippet.starts_with("..."));
        assert!(ja_snippet.ends_with("..."));
        assert!(ja_snippet.contains(ja_keyword));
        assert_eq!(display_width(&ja_snippet), DEFAULT_SNIPPET_MAX_COLUMNS);

        // 6. Ambiguous (A) symbols (U+00A7 section, U+2014 em dash) count as 1 column just like
        // `okfq format`, Fullwidth (F) Latin counts as 2, combining diacritics stay attached.
        let exact_120_ambiguous = format!("{}\u{00a7}\u{2014}", "a".repeat(118));
        assert_eq!(display_width(&exact_120_ambiguous), 120);
        assert_eq!(
            truncate_to_display_width(&exact_120_ambiguous, DEFAULT_SNIPPET_MAX_COLUMNS),
            exact_120_ambiguous
        );

        let combining = format!("{}e\u{0301}{}", "x".repeat(10), "y".repeat(20));
        let comb_truncated = truncate_to_display_width(&combining, 14);
        assert!(display_width(&comb_truncated) <= 14);
        assert!(comb_truncated.contains("e\u{0301}"));
        assert!(comb_truncated.ends_with("..."));

        // 7. Multiline code block collapses onto a single line without line breaks while mapping
        // matched byte offsets accurately across collapsed whitespace, and tolerates non-UTF-8
        // boundary offsets safely without panicking.
        let multiline_code = "fn first() {\n    let alpha = 1;\n    let target_value = 42;\n}";
        let target_offset = multiline_code.find("target_value").expect("found");
        let code_passage = SearchPassage {
            kind: PassageKind::CodeBlock,
            text: multiline_code.to_owned(),
            body_byte_range: 10..10 + multiline_code.len(),
            headings_byte_range: None,
        };
        let code_snippet = select_snippet(
            &[code_passage],
            &[MatchedTermSpan::body(
                10 + target_offset..10 + target_offset + "target_value".len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("code snippet");
        assert!(!code_snippet.contains('\n'));
        assert_eq!(
            code_snippet,
            "fn first() { let alpha = 1; let target_value = 42; }"
        );

        // Non-UTF-8-boundary offsets inside multi-byte Japanese text and extreme `max_columns`
        // values never panic, always obey `display_width <= max_columns`, and never emit bare
        // `"..."` or `"......"` when at least one character fits.
        let ja_sample = "\u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30b9}\u{30c8}\u{6587}\u{5b57}\u{5217}";
        let mid_utf8_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: ja_sample.to_owned(),
            body_byte_range: 0..ja_sample.len(),
            headings_byte_range: None,
        };
        for max_cols in 0..=12 {
            let s = select_snippet(
                core::slice::from_ref(&mid_utf8_passage),
                &[MatchedTermSpan::body(1..5)],
                max_cols,
            )
            .expect("mid-char offset still resolves safely");
            assert!(
                display_width(&s) <= max_cols,
                "width {} exceeded max_cols {} for {:?}",
                display_width(&s),
                max_cols,
                s
            );
            assert!(!s.contains('\n'));
            if max_cols >= 2 {
                assert_ne!(
                    s, "...",
                    "must not emit bare ellipsis at max_cols={max_cols}"
                );
                assert_ne!(
                    s, "......",
                    "must not emit empty double ellipsis at max_cols={max_cols}"
                );
            }
        }

        // Middle match on narrow `max_columns = 7` over 2-column CJK never emits `"......"`.
        let five_kana = "\u{3042}\u{3044}\u{3046}\u{3048}\u{304a}";
        let five_kanji = SearchPassage {
            kind: PassageKind::Paragraph,
            text: five_kana.to_owned(),
            body_byte_range: 0..five_kana.len(),
            headings_byte_range: None,
        };
        let u_pos = "\u{3042}\u{3044}".len();
        let narrow_ja = select_snippet(
            &[five_kanji],
            &[MatchedTermSpan::body(u_pos..u_pos + "\u{3046}".len())],
            7,
        )
        .expect("narrow CJK match");
        assert!(display_width(&narrow_ja) <= 7);
        assert_ne!(narrow_ja, "......");
        assert!(narrow_ja.contains('\u{3046}'));
    }

    #[test]
    fn snippet_selector_handles_word_boundaries_multi_span_long_tokens_and_invalid_spans() {
        // Middle English window snaps cleanly on both left and right word boundaries.
        let text = format!(
            "{}NEEDLE_WORD {}",
            "alpha beta gamma delta epsilon ".repeat(5),
            "zeta eta theta iota kappa ".repeat(5)
        );
        let needle_pos = text.find("NEEDLE_WORD").expect("needle");
        let passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: text.clone(),
            body_byte_range: 0..text.len(),
            headings_byte_range: None,
        };
        let middle = select_snippet(
            core::slice::from_ref(&passage),
            &[MatchedTermSpan::body(
                needle_pos..needle_pos + "NEEDLE_WORD".len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("middle snippet");
        assert!(middle.starts_with("..."));
        assert!(middle.ends_with("..."));
        assert!(middle.contains("NEEDLE_WORD"));
        assert!(display_width(&middle) <= DEFAULT_SNIPPET_MAX_COLUMNS);
        // Clean left word boundary: starts with a full word from the repeated vocabulary.
        let inner = middle
            .strip_prefix("...")
            .and_then(|s| s.strip_suffix("..."))
            .expect("both elisions");
        let first_word = inner.split(' ').next().expect("first word");
        assert!(
            matches!(
                first_word,
                "alpha" | "beta" | "gamma" | "delta" | "epsilon" | "NEEDLE_WORD"
            ),
            "expected clean left word boundary, got {first_word:?} in {middle:?}"
        );

        // Multiple spans close enough in the middle are framed together in one window.
        let first_span_pos = text.find("delta epsilon NEEDLE_WORD").expect("span1");
        let second_span_pos = text.find("zeta eta").expect("span2");
        let multi_window = select_snippet(
            &[passage],
            &[
                MatchedTermSpan::body(first_span_pos..first_span_pos + "delta".len()),
                MatchedTermSpan::body(second_span_pos..second_span_pos + "zeta".len()),
            ],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("multi-span snippet");
        assert!(multi_window.contains("delta"));
        assert!(multi_window.contains("zeta"));
        assert!(display_width(&multi_window) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // Single matched token wider than `max_columns` in the middle still stays <= 120 columns.
        let giant_token = "T".repeat(150);
        let giant_text = format!(
            "{} {} {}",
            "prefix ".repeat(30),
            giant_token,
            "suffix ".repeat(30)
        );
        let giant_pos = giant_text.find(&giant_token).expect("giant");
        let giant_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: giant_text.clone(),
            body_byte_range: 0..giant_text.len(),
            headings_byte_range: None,
        };
        let giant_snippet = select_snippet(
            &[giant_passage],
            &[MatchedTermSpan::body(
                giant_pos..giant_pos + giant_token.len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("giant token snippet");
        assert!(giant_snippet.starts_with("..."));
        assert!(giant_snippet.ends_with("..."));
        assert!(giant_snippet.contains("TTTT"));
        assert!(display_width(&giant_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

        // Empty, inverted (`start >= end`), and out-of-range spans are safely ignored.
        let short = SearchPassage {
            kind: PassageKind::Paragraph,
            text: "Short passage.".to_owned(),
            body_byte_range: 10..24,
            headings_byte_range: None,
        };
        let inverted_start = 20usize;
        let inverted_end = 15usize;
        assert_eq!(
            select_snippet(
                &[short],
                &[
                    MatchedTermSpan::body(12..12),
                    MatchedTermSpan::body(inverted_start..inverted_end),
                    MatchedTermSpan::body(0..10),
                    MatchedTermSpan::body(24..100),
                    MatchedTermSpan::headings(0..5),
                ],
                DEFAULT_SNIPPET_MAX_COLUMNS,
            ),
            None
        );
    }

    #[test]
    fn extracts_inline_html_breaks_hard_breaks_tight_item_code_blocks_and_is_repeatable() {
        let content = "\
---
type: Concept
title: Inline Edge Cases
---

## Escaped \\# Heading

Line one  
Line two<br>Line three<br/><span>Visible</span><!-- hidden -->

- Item text before code
  ```python
  # python comment
  print(\"hi\")
  ```
- Loose second item

  Second paragraph in loose item.
";
        let mut snapshot = BundleSnapshot::new();
        snapshot.insert_markdown("edge/inline.md", content);

        let ts = UtcTimestamp::from_unix_secs_nanos(1_700_000_000, 123_456_789).expect("valid ts");
        let owned_mtimes = BTreeMap::from([(String::from("edge/inline.md"), ts)]);
        let first_run = extract_search_documents_with_mtimes(&snapshot, &owned_mtimes);
        let second_run = extract_search_documents_with_mtimes(&snapshot, &owned_mtimes);
        assert_eq!(first_run, second_run);
        assert_eq!(first_run.len(), 1);

        let doc = &first_run[0];
        assert_passage_invariants(doc);
        assert_eq!(doc.modified_time, Some(ts));
        assert_eq!(doc.headings, "Escaped # Heading");
        assert!(doc.body.contains("Line one Line two Line three Visible"));
        assert!(!doc.body.contains("hidden"));
        assert!(doc.body.contains("Item text before code"));
        assert!(doc.body.contains("# python comment\nprint(\"hi\")"));
        assert!(doc.body.contains("Second paragraph in loose item."));
        assert!(
            !doc.headings.contains("python comment"),
            "fenced code block inside list item must not contribute to headings"
        );
    }

    #[test]
    fn marked_snippets_wrap_terms_escape_brackets_and_count_markers_as_zero_width() {
        assert_eq!(SNIPPET_MATCH_START, "[[");
        assert_eq!(SNIPPET_MATCH_END, "]]");
        assert_eq!(SNIPPET_MARKER_ESCAPE_OPEN, "[\\[");
        assert_eq!(SNIPPET_MARKER_ESCAPE_CLOSE, "[\\]]");

        // 1. English multi-term marking + literal `[` / `]` escaping outside, adjacent to, and
        //    nested inside source brackets (`[[literal]]`, `[search]`, `[\[` / `[\]]`).
        let en_text = "Array [search] and [[raw]] plus [\\[] match engine here.";
        let search_pos = en_text.find("search").expect("search");
        let engine_pos = en_text.find("engine").expect("engine");
        let en_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: en_text.to_owned(),
            body_byte_range: 0..en_text.len(),
            headings_byte_range: None,
        };
        let en_pair = select_snippet_pair(
            &[en_passage],
            &[
                MatchedTermSpan::body(search_pos..search_pos + "search".len()),
                MatchedTermSpan::body(engine_pos..engine_pos + "engine".len()),
            ],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("en marked pair");
        assert_eq!(en_pair.plain, en_text);
        assert_eq!(
            en_pair.marked,
            "Array [\\[[[search]][\\]] and [\\[[\\[raw[\\]][\\]] plus [\\[\\[\\[[\\]] match [[engine]] here."
        );
        assert_eq!(strip_snippet_markers(&en_pair.marked), en_pair.plain);

        // Literal bracket inside a matched span itself also round-trips cleanly.
        let bracketed_match = SearchPassage {
            kind: PassageKind::Paragraph,
            text: "Call foo[0] now.".to_owned(),
            body_byte_range: 0.."Call foo[0] now.".len(),
            headings_byte_range: None,
        };
        let inside_pair = select_snippet_pair(
            &[bracketed_match],
            &[MatchedTermSpan::body(5..11)],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("inside bracket match");
        assert_eq!(inside_pair.marked, "Call [[foo[\\[0[\\]]]] now.");
        assert_eq!(
            strip_snippet_markers(&inside_pair.marked),
            inside_pair.plain
        );
        assert_eq!(escape_snippet_marker_chars("a[b]c"), "a[\\[b[\\]]c");

        // 2. Japanese passage: touching token spans (`全文` + `検索`) merge cleanly into one
        //    `[[全文検索]]` without adjacent `]][[`.
        let ja_text = "日本語の全文検索エンジンで概念を検索する。";
        let zen_start = ja_text.find("全文").expect("全文");
        let ken1_start = ja_text.find("検索").expect("検索1");
        let ken2_start = ja_text.rfind("検索").expect("検索2");
        let ja_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: ja_text.to_owned(),
            body_byte_range: 0..ja_text.len(),
            headings_byte_range: None,
        };
        let ja_pair = select_snippet_pair(
            &[ja_passage],
            &[
                MatchedTermSpan::body(zen_start..zen_start + "全文".len()),
                MatchedTermSpan::body(ken1_start..ken1_start + "検索".len()),
                MatchedTermSpan::body(ken2_start..ken2_start + "検索".len()),
            ],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("ja marked pair");
        assert_eq!(ja_pair.plain, ja_text);
        assert_eq!(
            ja_pair.marked,
            "日本語の[[全文検索]]エンジンで概念を[[検索]]する。"
        );
        assert_eq!(strip_snippet_markers(&ja_pair.marked), ja_pair.plain);

        // 3. Zero-width marker counting at exact 120 columns (ASCII): 20 occurrences of `alpha`
        //    sum to 120 plain columns (200 chars with `[[` / `]]`) and must NOT truncate.
        let exact_120 = format!("{}alpha!", "alpha ".repeat(19));
        assert_eq!(display_width(&exact_120), DEFAULT_SNIPPET_MAX_COLUMNS);
        let mut exact_spans = Vec::new();
        let mut pos = 0usize;
        while let Some(found) = exact_120[pos..].find("alpha") {
            let start = pos + found;
            exact_spans.push(MatchedTermSpan::body(start..start + "alpha".len()));
            pos = start + "alpha".len();
        }
        assert_eq!(exact_spans.len(), 20);
        let exact_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: exact_120.clone(),
            body_byte_range: 0..exact_120.len(),
            headings_byte_range: None,
        };
        let exact_pair =
            select_snippet_pair(&[exact_passage], &exact_spans, DEFAULT_SNIPPET_MAX_COLUMNS)
                .expect("exact 120 cols");
        assert_eq!(exact_pair.plain, exact_120);
        assert!(!exact_pair.marked.contains("..."));
        assert_eq!(exact_pair.marked.matches("[[alpha]]").count(), 20);
        assert_eq!(display_width(&exact_pair.marked), 120 + 20 * 4);
        assert_eq!(strip_snippet_markers(&exact_pair.marked), exact_pair.plain);

        // 4. Zero-width marker counting on over-120-column Japanese passage: middle window still
        //    keeps all 57 full-width chars (114 cols) + `...` (3) + `...` (3) = 120 plain cols.
        let ja_kw = "検索";
        let ja_long = format!("{}{ja_kw}{}", "あ".repeat(75), "い".repeat(75));
        let ja_kw_start = ja_long.find(ja_kw).expect("ja_kw");
        let ja_long_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: ja_long.clone(),
            body_byte_range: 0..ja_long.len(),
            headings_byte_range: None,
        };
        let ja_long_pair = select_snippet_pair(
            &[ja_long_passage],
            &[MatchedTermSpan::body(
                ja_kw_start..ja_kw_start + ja_kw.len(),
            )],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("ja long pair");
        assert_eq!(
            display_width(&ja_long_pair.plain),
            DEFAULT_SNIPPET_MAX_COLUMNS
        );
        assert!(ja_long_pair.marked.starts_with("..."));
        assert!(ja_long_pair.marked.ends_with("..."));
        assert!(ja_long_pair.marked.contains("[[検索]]"));
        assert_eq!(
            display_width(&ja_long_pair.marked),
            DEFAULT_SNIPPET_MAX_COLUMNS + 4
        );
        assert_eq!(
            strip_snippet_markers(&ja_long_pair.marked),
            ja_long_pair.plain
        );

        // 5. Giant matched token clipped by truncation window still produces balanced `[[...]]`.
        let giant = "Q".repeat(150);
        let giant_passage = SearchPassage {
            kind: PassageKind::Paragraph,
            text: giant.clone(),
            body_byte_range: 0..giant.len(),
            headings_byte_range: None,
        };
        let giant_pair = select_snippet_pair(
            &[giant_passage],
            &[MatchedTermSpan::body(0..giant.len())],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        )
        .expect("giant clipped match");
        assert_eq!(giant_pair.plain, format!("{}...", "Q".repeat(117)));
        assert_eq!(giant_pair.marked, format!("[[{}]]...", "Q".repeat(117)));
        assert_eq!(strip_snippet_markers(&giant_pair.marked), giant_pair.plain);

        // 6. Fallback behavior: `description` escapes `[` / `]` with no match markers; `title`
        //    marks matched title spans and escapes `[` / `]`.
        let desc_doc = extract_search_document(
            "desc.md",
            "---\ntype: Concept\ntitle: Solstice\ndescription: Uses [bracket] fallback.\n---\nBody.\n",
            None,
        )
        .expect("desc doc");
        let desc_pair = select_document_snippet_pair(
            &desc_doc,
            &[SearchMatch {
                field: SearchFieldKind::Title,
                start: 0,
                end: "Solstice".len(),
                term: "Solstice".to_owned(),
            }],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        );
        assert_eq!(
            desc_pair,
            SelectedSnippet {
                plain: "Uses [bracket] fallback.".to_owned(),
                marked: "Uses [\\[bracket[\\]] fallback.".to_owned(),
            }
        );

        let title_doc = extract_search_document(
            "title.md",
            "---\ntype: Concept\ntitle: Equinox [v2] Guide\n---\nUnrelated body.\n",
            None,
        )
        .expect("title doc");
        let title_pair = select_document_snippet_pair(
            &title_doc,
            &[SearchMatch {
                field: SearchFieldKind::Title,
                start: 0,
                end: "Equinox".len(),
                term: "Equinox".to_owned(),
            }],
            DEFAULT_SNIPPET_MAX_COLUMNS,
        );
        assert_eq!(
            title_pair,
            SelectedSnippet {
                plain: "Equinox [v2] Guide".to_owned(),
                marked: "[[Equinox]] [\\[v2[\\]] Guide".to_owned(),
            }
        );
        assert_eq!(strip_snippet_markers(&title_pair.marked), title_pair.plain);

        // Empty fallback yields empty pair.
        assert_eq!(
            select_snippet_pair_with_fallback(&[], &[], &[], None, None, 120),
            SelectedSnippet {
                plain: String::new(),
                marked: String::new(),
            }
        );
    }

    #[test]
    fn query_explanation_renders_tokens_hits_and_none_for_empty_languages() {
        let both = QueryExplanation {
            japanese: vec![
                TokenHitCount {
                    token: "全文".to_owned(),
                    hits: 2,
                },
                TokenHitCount {
                    token: "検索".to_owned(),
                    hits: 5,
                },
            ],
            english: vec![TokenHitCount {
                token: "全文検索".to_owned(),
                hits: 0,
            }],
        };
        assert_eq!(
            both.render_lines(),
            "tokens(ja): 全文|検索\ntokens(en): 全文検索\nhits(ja): 全文=2|検索=5\nhits(en): 全文検索=0\n"
        );

        let empty = QueryExplanation {
            japanese: Vec::new(),
            english: Vec::new(),
        };
        assert_eq!(
            empty.render_lines(),
            "tokens(ja): (none)\ntokens(en): (none)\nhits(ja): (none)\nhits(en): (none)\n"
        );
    }
}
