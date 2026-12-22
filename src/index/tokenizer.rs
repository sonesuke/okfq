//! Offline context-independent Japanese CJK character-bigram/unigram and English (`en_stem`)
//! Tantivy tokenizers (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
//!
//! Japanese fields use a context-independent tokenizer registered under
//! [`JAPANESE_TOKENIZER_NAME`] (`"vaporetto"`): contiguous Japanese CJK alphanumeric runs
//! (alphanumeric characters in CJK Symbols and Punctuation `U+3005..=U+303F`, Hiragana
//! `U+3040..=U+309F`, Katakana `U+30A0..=U+30FF`, Kanbun `U+3190..=U+319F`, Katakana Phonetic
//! Extensions `U+31F0..=U+31FF`, CJK Unified Ideographs Extension A `U+3400..=U+4DBF`, CJK
//! Unified Ideographs `U+4E00..=U+9FFF`, CJK Compatibility Ideographs `U+F900..=U+FAFF`,
//! Halfwidth Katakana `U+FF66..=U+FF9F`, Kana Extended-B `U+1AFF0..=U+1AFFF`, Kana Supplement /
//! Extended-A / Small Kana Extension `U+1B000..=U+1B16F`, and the Supplementary and Tertiary
//! Ideographic Planes `U+20000..=U+3FFFF`, covering CJK Unified Ideographs Extensions B–J and
//! CJK Compatibility Ideographs Supplement) emit overlapping character bigrams and
//! single-character unigrams at index time, and overlapping character bigrams for runs of
//! length `>= 2` (or a single unigram for length `1`) at query time, while contiguous non-CJK
//! alphanumeric runs are emitted as lowercased whole words with English stop-word filtering.
//! Because Japanese CJK token boundaries depend only on each character's class and never on
//! surrounding context, every emitted Japanese CJK query token matches whenever the query string
//! occurs verbatim in an indexed field (and non-CJK alphanumeric tokens match when aligned with
//! complete non-CJK runs in the indexed field).

use std::collections::BTreeSet;
use std::fmt;

use tantivy::Index;
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, StopWordFilter, TextAnalyzer,
    Token, TokenStream, Tokenizer,
};

use crate::core::{
    ENGLISH_TOKENIZER_NAME, JAPANESE_TOKENIZER_NAME, MatchedField, MatchedTermSpan, SearchLanguage,
};
use crate::index::error::IndexError;

/// Maximum UTF-8 byte length for a Japanese-pipeline token (applies to non-CJK runs; CJK bigrams
/// are at most 8 UTF-8 bytes).
const JAPANESE_MAX_TOKEN_BYTES: usize = 128;

/// Maximum UTF-8 byte length for an English token (matching Tantivy's `en_stem` default).
const ENGLISH_MAX_TOKEN_BYTES: usize = 40;

/// Pre-built Japanese (context-independent CJK character-bigram/unigram, registered under
/// [`JAPANESE_TOKENIZER_NAME`]) and English (`en_stem`) Tantivy [`TextAnalyzer`] pipelines.
///
/// Cloning is inexpensive because the underlying stop-word filter is shared via `Arc`.
#[derive(Clone)]
pub struct SearchTokenizers {
    japanese_index: TextAnalyzer,
    japanese_query: TextAnalyzer,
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
    /// Builds both the Japanese (context-independent CJK bigram/unigram, registered under
    /// [`JAPANESE_TOKENIZER_NAME`]) and English (`"en_stem"`) Tantivy analyzers completely offline.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::TokenizerInit`] if constructing either analyzer fails.
    pub fn new() -> Result<Self, IndexError> {
        let stop_words =
            StopWordFilter::new(Language::English).ok_or_else(|| IndexError::TokenizerInit {
                tokenizer: ENGLISH_TOKENIZER_NAME,
                message: "English stop-word list is unavailable in tantivy".to_owned(),
            })?;

        let japanese_index = TextAnalyzer::builder(JapaneseBigramTokenizer::for_indexing())
            .filter(RemoveLongFilter::limit(JAPANESE_MAX_TOKEN_BYTES))
            .filter(LowerCaser)
            .filter(stop_words.clone())
            .build();

        let japanese_query = TextAnalyzer::builder(JapaneseBigramTokenizer::for_query())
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

        Ok(Self {
            japanese_index,
            japanese_query,
            english,
        })
    }

    /// Registers both the Japanese (indexing bigram+unigram analyzer under
    /// [`JAPANESE_TOKENIZER_NAME`]) and English (`"en_stem"`) analyzers on `index`.
    pub fn register_on(&self, index: &Index) {
        index
            .tokenizers()
            .register(JAPANESE_TOKENIZER_NAME, self.japanese_index.clone());
        index
            .tokenizers()
            .register(ENGLISH_TOKENIZER_NAME, self.english.clone());
    }

    /// Returns a cloned indexing [`TextAnalyzer`] for `language` (used for document indexing and
    /// matching document spans against query terms).
    #[must_use]
    pub fn analyzer(&self, language: SearchLanguage) -> TextAnalyzer {
        match language {
            SearchLanguage::Japanese => self.japanese_index.clone(),
            SearchLanguage::English => self.english.clone(),
        }
    }

    /// Tokenizes query `text` using the query analyzer for `language`, returning deduplicated
    /// normalized terms in deterministic order of first appearance.
    #[must_use]
    pub fn tokenize_terms(&self, language: SearchLanguage, text: &str) -> Vec<String> {
        let mut analyzer = match language {
            SearchLanguage::Japanese => self.japanese_query.clone(),
            SearchLanguage::English => self.english.clone(),
        };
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

    /// Collects all UTF-8 byte spans in `text` whose indexed tokens match `ja_terms` (under the
    /// Japanese bigram/unigram analyzer) or `en_terms` (under `"en_stem"`), tagged with `field`.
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

/// Context-independent Japanese tokenizer that splits text into maximal contiguous runs of:
/// 1. Japanese CJK characters (Kanji/Han, Hiragana, Katakana, prolonged sound mark `ー`, and
///    Japanese iteration marks):
///    - At index time (`emit_unigrams == true`): emits every overlapping 2-character bigram
///      together with every single-character unigram (at monotonically non-decreasing positions).
///    - At query time (`emit_unigrams == false`): emits every overlapping 2-character bigram for
///      runs of length `>= 2`, and the single unigram for runs of length `1`.
/// 2. Non-CJK Unicode alphanumeric characters: emitted as single contiguous whole-word tokens.
///
/// All non-alphanumeric characters (whitespace, punctuation, symbols, and NUL `'\0'`) act as
/// run boundaries without panicking and while preserving exact UTF-8 byte offsets into the input.
#[derive(Clone, Copy)]
struct JapaneseBigramTokenizer {
    emit_unigrams: bool,
}

impl JapaneseBigramTokenizer {
    const fn for_indexing() -> Self {
        Self {
            emit_unigrams: true,
        }
    }

    const fn for_query() -> Self {
        Self {
            emit_unigrams: false,
        }
    }
}

struct JapaneseBigramTokenStream {
    tokens: std::vec::IntoIter<Token>,
    current: Token,
}

enum ActiveRun {
    Japanese(Vec<(usize, usize)>),
    NonCjk { start: usize, end: usize },
}

impl Tokenizer for JapaneseBigramTokenizer {
    type TokenStream<'a> = JapaneseBigramTokenStream;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        let mut tokens = Vec::new();
        let mut next_position: usize = 0;
        let mut active: Option<ActiveRun> = None;

        for (start, ch) in text.char_indices() {
            let end = start.saturating_add(ch.len_utf8());
            if !ch.is_alphanumeric() {
                if let Some(run) = active.take() {
                    flush_run(
                        text,
                        run,
                        self.emit_unigrams,
                        &mut tokens,
                        &mut next_position,
                    );
                }
                continue;
            }

            if is_japanese_cjk_char(ch) {
                match &mut active {
                    Some(ActiveRun::Japanese(chars)) => chars.push((start, end)),
                    Some(ActiveRun::NonCjk { .. }) => {
                        if let Some(run) = active.take() {
                            flush_run(
                                text,
                                run,
                                self.emit_unigrams,
                                &mut tokens,
                                &mut next_position,
                            );
                        }
                        active = Some(ActiveRun::Japanese(vec![(start, end)]));
                    }
                    None => {
                        active = Some(ActiveRun::Japanese(vec![(start, end)]));
                    }
                }
            } else {
                match &mut active {
                    Some(ActiveRun::NonCjk { end: run_end, .. }) => {
                        *run_end = end;
                    }
                    Some(ActiveRun::Japanese(_)) => {
                        if let Some(run) = active.take() {
                            flush_run(
                                text,
                                run,
                                self.emit_unigrams,
                                &mut tokens,
                                &mut next_position,
                            );
                        }
                        active = Some(ActiveRun::NonCjk { start, end });
                    }
                    None => {
                        active = Some(ActiveRun::NonCjk { start, end });
                    }
                }
            }
        }

        if let Some(run) = active {
            flush_run(
                text,
                run,
                self.emit_unigrams,
                &mut tokens,
                &mut next_position,
            );
        }

        JapaneseBigramTokenStream {
            tokens: tokens.into_iter(),
            current: Token::default(),
        }
    }
}

impl TokenStream for JapaneseBigramTokenStream {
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

fn flush_run(
    text: &str,
    run: ActiveRun,
    emit_unigrams: bool,
    tokens: &mut Vec<Token>,
    next_position: &mut usize,
) {
    match run {
        ActiveRun::NonCjk { start, end } => {
            if start < end
                && let Some(slice) = text.get(start..end)
            {
                tokens.push(Token {
                    offset_from: start,
                    offset_to: end,
                    position: *next_position,
                    text: slice.to_owned(),
                    position_length: 1,
                });
                *next_position = next_position.saturating_add(1);
            }
        }
        ActiveRun::Japanese(chars) => {
            if chars.len() == 1 {
                if let Some(&(start, end)) = chars.first()
                    && start < end
                    && let Some(slice) = text.get(start..end)
                {
                    tokens.push(Token {
                        offset_from: start,
                        offset_to: end,
                        position: *next_position,
                        text: slice.to_owned(),
                        position_length: 1,
                    });
                    *next_position = next_position.saturating_add(1);
                }
            } else if emit_unigrams {
                for (idx, &(start, end)) in chars.iter().enumerate() {
                    if let Some(&(_, next_end)) = chars.get(idx.saturating_add(1))
                        && start < next_end
                        && let Some(bigram) = text.get(start..next_end)
                    {
                        tokens.push(Token {
                            offset_from: start,
                            offset_to: next_end,
                            position: *next_position,
                            text: bigram.to_owned(),
                            position_length: 2,
                        });
                    }
                    if start < end
                        && let Some(unigram) = text.get(start..end)
                    {
                        tokens.push(Token {
                            offset_from: start,
                            offset_to: end,
                            position: *next_position,
                            text: unigram.to_owned(),
                            position_length: 1,
                        });
                    }
                    *next_position = next_position.saturating_add(1);
                }
            } else {
                for pair in chars.windows(2) {
                    if let (Some(&(start, _)), Some(&(_, end))) = (pair.first(), pair.get(1))
                        && start < end
                        && let Some(bigram) = text.get(start..end)
                    {
                        tokens.push(Token {
                            offset_from: start,
                            offset_to: end,
                            position: *next_position,
                            text: bigram.to_owned(),
                            position_length: 1,
                        });
                        *next_position = next_position.saturating_add(1);
                    }
                }
            }
        }
    }
}

/// Returns `true` when `ch` is an alphanumeric Japanese/CJK character covered by the Japanese
/// CJK bigram/unigram specification (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`):
///
/// - Alphanumeric CJK Symbols and Punctuation (`U+3005..=U+303F`: `々`, `〆`, `〇`, `〱`–`〵`,
///   `〻`, `〼`, and Hangzhou numerals)
/// - Hiragana (`U+3040..=U+309F`), Katakana (`U+30A0..=U+30FF`), Kanbun (`U+3190..=U+319F`),
///   Katakana Phonetic Extensions (`U+31F0..=U+31FF`), and Halfwidth Katakana (`U+FF66..=U+FF9F`)
/// - Kana Extended-B (`U+1AFF0..=U+1AFFF`) and Kana Supplement / Extended-A / Small Kana
///   Extension (`U+1B000..=U+1B16F`)
/// - CJK Unified Ideographs (`U+4E00..=U+9FFF`), Extension A (`U+3400..=U+4DBF`), Compatibility
///   Ideographs (`U+F900..=U+FAFF`), and Supplementary/Tertiary Ideographic Planes
///   (`U+20000..=U+3FFFF`: Extensions B–J including Extension J `U+323B0..=U+3347F`, plus CJK
///   Compatibility Ideographs Supplement `U+2F800..=U+2FA1F`)
fn is_japanese_cjk_char(ch: char) -> bool {
    if !ch.is_alphanumeric() {
        return false;
    }
    matches!(
        ch as u32,
        0x3005..=0x303F
            | 0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0x3190..=0x319F
            | 0x31F0..=0x31FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF66..=0xFF9F
            | 0x1AFF0..=0x1AFFF
            | 0x1B000..=0x1B16F
            | 0x20000..=0x3FFFF
    )
}
