//! Offline Japanese (`vaporetto`) and English (`en_stem`) Tantivy tokenizers
//! (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
//!
//! Embeds the dual-licensed MIT / Apache-2.0 `bccwj-suw_c1.0.model.zst` Vaporetto model directly
//! into the crate so index construction and search require zero network access or external model
//! files.

use std::collections::BTreeSet;
use std::fmt;
use std::io::Read;

use tantivy::Index;
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, StopWordFilter, TextAnalyzer,
    Token, TokenStream, Tokenizer,
};
use vaporetto::Model;
use vaporetto_tantivy::VaporettoTokenizer;

use crate::core::{
    ENGLISH_TOKENIZER_NAME, JAPANESE_TOKENIZER_NAME, MatchedField, MatchedTermSpan, SearchLanguage,
};
use crate::index::error::IndexError;

/// Embedded `daac-tools/vaporetto` v0.7.0 `bccwj-suw_c1.0.model.zst` (MIT OR Apache-2.0).
const EMBEDDED_VAPORETTO_MODEL_ZST: &[u8] = include_bytes!("models/bccwj-suw_c1.0.model.zst");

/// Vaporetto `wsconst` keeping contiguous digits (`D`), grapheme clusters (`G`), and Roman
/// characters (`R`) unsplit.
const VAPORETTO_WSCONST: &str = "DGR";

/// Maximum UTF-8 byte length for a Japanese token (~42 CJK characters).
const JAPANESE_MAX_TOKEN_BYTES: usize = 128;

/// Maximum UTF-8 byte length for an English token (matching Tantivy's `en_stem` default).
const ENGLISH_MAX_TOKEN_BYTES: usize = 40;

/// Pre-built Japanese (`vaporetto`) and English (`en_stem`) Tantivy [`TextAnalyzer`] pipelines.
///
/// Cloning is inexpensive because the underlying Vaporetto predictor and stop-word set are shared
/// via `Arc`. Constructing an instance once and passing it to repeated index operations avoids
/// reloading the embedded model without using global mutable state.
#[derive(Clone)]
pub struct SearchTokenizers {
    japanese: TextAnalyzer,
    english: TextAnalyzer,
}

impl fmt::Debug for SearchTokenizers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchTokenizers")
            .field("japanese", &JAPANESE_TOKENIZER_NAME)
            .field("english", &ENGLISH_TOKENIZER_NAME)
            .finish()
    }
}

impl SearchTokenizers {
    /// Decompresses the embedded MIT/Apache-2.0 Vaporetto model offline and builds both the
    /// Japanese (`"vaporetto"`) and English (`"en_stem"`) Tantivy analyzers.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::TokenizerInit`] if decompressing or loading the embedded Vaporetto
    /// model or constructing either analyzer fails.
    pub fn new() -> Result<Self, IndexError> {
        let model = load_embedded_vaporetto_model()?;
        let vaporetto = VaporettoTokenizer::new(model, VAPORETTO_WSCONST).map_err(|err| {
            IndexError::TokenizerInit {
                tokenizer: JAPANESE_TOKENIZER_NAME,
                message: format!("failed to create VaporettoTokenizer: {err}"),
            }
        })?;

        let stop_words =
            StopWordFilter::new(Language::English).ok_or_else(|| IndexError::TokenizerInit {
                tokenizer: ENGLISH_TOKENIZER_NAME,
                message: "English stop-word list is unavailable in tantivy".to_owned(),
            })?;

        let japanese = TextAnalyzer::builder(SafeVaporettoTokenizer::new(vaporetto))
            .filter(RemoveLongFilter::limit(JAPANESE_MAX_TOKEN_BYTES))
            .filter(LowerCaser)
            .filter(stop_words.clone())
            .build();

        let english = TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(RemoveLongFilter::limit(ENGLISH_MAX_TOKEN_BYTES))
            .filter(LowerCaser)
            .filter(stop_words)
            .filter(Stemmer::new(Language::English))
            .build();

        Ok(Self { japanese, english })
    }

    /// Registers both the Japanese (`"vaporetto"`) and English (`"en_stem"`) analyzers on `index`.
    pub fn register_on(&self, index: &Index) {
        index
            .tokenizers()
            .register(JAPANESE_TOKENIZER_NAME, self.japanese.clone());
        index
            .tokenizers()
            .register(ENGLISH_TOKENIZER_NAME, self.english.clone());
    }

    /// Returns a cloned [`TextAnalyzer`] for `language`.
    #[must_use]
    pub fn analyzer(&self, language: SearchLanguage) -> TextAnalyzer {
        match language {
            SearchLanguage::Japanese => self.japanese.clone(),
            SearchLanguage::English => self.english.clone(),
        }
    }

    /// Tokenizes `text` using the analyzer for `language`, returning deduplicated normalized
    /// terms in deterministic order of first appearance.
    #[must_use]
    pub fn tokenize_terms(&self, language: SearchLanguage, text: &str) -> Vec<String> {
        let mut analyzer = self.analyzer(language);
        let mut stream = analyzer.token_stream(text);
        let mut seen = BTreeSet::new();
        let mut terms = Vec::new();
        while stream.advance() {
            let term = stream.token().text.as_str();
            if !term.is_empty() && seen.insert(term.to_owned()) {
                terms.push(term.to_owned());
            }
        }
        terms
    }

    /// Collects all UTF-8 byte spans in `text` whose normalized tokens match `ja_terms` (under
    /// `"vaporetto"`) or `en_terms` (under `"en_stem"`), tagged with `field`.
    pub(crate) fn collect_matched_spans(
        &self,
        field: MatchedField,
        text: &str,
        ja_terms: &BTreeSet<String>,
        en_terms: &BTreeSet<String>,
        out: &mut Vec<MatchedTermSpan>,
    ) {
        if text.is_empty() {
            return;
        }
        if !ja_terms.is_empty() {
            self.collect_language_spans(SearchLanguage::Japanese, field, text, ja_terms, out);
        }
        if !en_terms.is_empty() {
            self.collect_language_spans(SearchLanguage::English, field, text, en_terms, out);
        }
    }

    fn collect_language_spans(
        &self,
        language: SearchLanguage,
        field: MatchedField,
        text: &str,
        query_terms: &BTreeSet<String>,
        out: &mut Vec<MatchedTermSpan>,
    ) {
        let mut analyzer = self.analyzer(language);
        let mut stream = analyzer.token_stream(text);
        while stream.advance() {
            let token = stream.token();
            if query_terms.contains(token.text.as_str())
                && token.offset_from < token.offset_to
                && text.get(token.offset_from..token.offset_to).is_some()
            {
                out.push(MatchedTermSpan {
                    field,
                    byte_range: token.offset_from..token.offset_to,
                });
            }
        }
    }
}

fn load_embedded_vaporetto_model() -> Result<Model, IndexError> {
    let mut decoder =
        zstd::stream::read::Decoder::new(EMBEDDED_VAPORETTO_MODEL_ZST).map_err(|err| {
            IndexError::TokenizerInit {
                tokenizer: JAPANESE_TOKENIZER_NAME,
                message: format!("failed to initialize zstd decoder for embedded model: {err}"),
            }
        })?;
    let mut decompressed = Vec::new();
    decoder
        .read_to_end(&mut decompressed)
        .map_err(|err| IndexError::TokenizerInit {
            tokenizer: JAPANESE_TOKENIZER_NAME,
            message: format!("failed to decompress embedded model: {err}"),
        })?;
    Model::read(decompressed.as_slice()).map_err(|err| IndexError::TokenizerInit {
        tokenizer: JAPANESE_TOKENIZER_NAME,
        message: format!("failed to parse embedded Vaporetto model: {err}"),
    })
}

/// Wrapper around [`VaporettoTokenizer`] that:
/// 1. Splits input on Unicode whitespace and NUL (`'\0'`) characters so `VaporettoTokenizer`
///    never panics on NUL bytes and never glues spaces onto adjacent Latin tokens.
/// 2. Trims leading and trailing non-alphanumeric punctuation from each segmented token while
///    preserving exact UTF-8 byte offsets into the original input text.
/// 3. Assigns sequential token positions with `position_length = 1`.
#[derive(Clone)]
struct SafeVaporettoTokenizer {
    inner: VaporettoTokenizer,
}

impl SafeVaporettoTokenizer {
    const fn new(inner: VaporettoTokenizer) -> Self {
        Self { inner }
    }
}

struct SafeVaporettoTokenStream {
    tokens: std::vec::IntoIter<Token>,
    current: Token,
}

impl Tokenizer for SafeVaporettoTokenizer {
    type TokenStream<'a> = SafeVaporettoTokenStream;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        let mut tokens = Vec::new();
        let mut next_position: usize = 0;

        for (chunk_start, chunk) in non_whitespace_non_nul_chunks(text) {
            let mut stream = self.inner.token_stream(chunk);
            while stream.advance() {
                let raw = stream.token();
                let Some((trim_start, trim_end)) = trim_non_alnum_byte_bounds(&raw.text) else {
                    continue;
                };
                let Some(trimmed_text) = raw.text.get(trim_start..trim_end) else {
                    continue;
                };
                let offset_from = chunk_start
                    .saturating_add(raw.offset_from)
                    .saturating_add(trim_start);
                let offset_to = chunk_start
                    .saturating_add(raw.offset_from)
                    .saturating_add(trim_end);
                if offset_from >= offset_to || text.get(offset_from..offset_to).is_none() {
                    continue;
                }
                tokens.push(Token {
                    offset_from,
                    offset_to,
                    position: next_position,
                    text: trimmed_text.to_owned(),
                    position_length: 1,
                });
                next_position = next_position.saturating_add(1);
            }
        }

        SafeVaporettoTokenStream {
            tokens: tokens.into_iter(),
            current: Token::default(),
        }
    }
}

impl TokenStream for SafeVaporettoTokenStream {
    fn advance(&mut self) -> bool {
        match self.tokens.next() {
            Some(token) => {
                self.current = token;
                true
            }
            None => false,
        }
    }

    fn token(&self) -> &Token {
        &self.current
    }

    fn token_mut(&mut self) -> &mut Token {
        &mut self.current
    }
}

/// Splits `text` into contiguous slices containing neither Unicode whitespace nor NUL (`'\0'`),
/// yielding `(byte_offset, slice)` pairs using checked slicing only.
fn non_whitespace_non_nul_chunks(text: &str) -> Vec<(usize, &str)> {
    let mut chunks = Vec::new();
    let mut chunk_start: Option<usize> = None;

    for (idx, ch) in text.char_indices() {
        let is_delim = ch.is_whitespace() || ch == '\0';
        if is_delim {
            if let Some(start) = chunk_start.take()
                && let Some(slice) = text.get(start..idx)
                && !slice.is_empty()
            {
                chunks.push((start, slice));
            }
        } else if chunk_start.is_none() {
            chunk_start = Some(idx);
        }
    }

    if let Some(start) = chunk_start
        && let Some(slice) = text.get(start..text.len())
        && !slice.is_empty()
    {
        chunks.push((start, slice));
    }

    chunks
}

/// Returns the `(start, end)` UTF-8 byte offsets of the maximal substring of `text` bounded by
/// Unicode alphanumeric characters, or `None` when `text` contains no alphanumeric character.
fn trim_non_alnum_byte_bounds(text: &str) -> Option<(usize, usize)> {
    let mut first_start: Option<usize> = None;
    let mut last_end: usize = 0;

    for (idx, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if first_start.is_none() {
                first_start = Some(idx);
            }
            last_end = idx.saturating_add(ch.len_utf8());
        }
    }

    let start = first_start?;
    (start < last_end).then_some((start, last_end))
}
