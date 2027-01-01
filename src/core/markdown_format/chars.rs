//! Unicode character classes that the reference formatter (`docs/behaviors/format.md`,
//! `REQ-FMT-03`) uses to delimit emphasis and to split text into words.

use std::sync::LazyLock;

use regex::Regex;

/// Character classes that decide whether a delimiter run can open or close a span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CharClass {
    Whitespace,
    Punctuation,
    Other,
}

/// A constant pattern that is matched against single characters. A pattern that does not compile
/// matches nothing; the unit tests of this module cover each pattern.
struct CharPattern(LazyLock<Result<Regex, regex::Error>>);

impl CharPattern {
    fn matches(&self, ch: char) -> bool {
        self.0
            .as_ref()
            .is_ok_and(|regex| regex.is_match(ch.encode_utf8(&mut [0; 4])))
    }
}

static PUNCTUATION: CharPattern = CharPattern(LazyLock::new(|| Regex::new(r"\p{P}")));
static SYMBOL: CharPattern = CharPattern(LazyLock::new(|| Regex::new(r"\p{S}")));
static HANGUL: CharPattern = CharPattern(LazyLock::new(|| Regex::new(r"\p{scx=Hangul}")));

/// Characters that the reference treats as one Chinese, Japanese, or Korean word each: the
/// `CJK_REGEXP` of Prettier 3.10.3, as inclusive code point ranges in ascending order.
const CJK_RANGES: &[(u32, u32)] = &[
    (0x2c7, 0x2c7),
    (0x2c9, 0x2cb),
    (0x2d9, 0x2d9),
    (0x2ea, 0x2eb),
    (0x305, 0x305),
    (0x323, 0x323),
    (0x1100, 0x11ff),
    (0x2e80, 0x2e99),
    (0x2e9b, 0x2ef3),
    (0x2f00, 0x2fd5),
    (0x2ff0, 0x303f),
    (0x3041, 0x3096),
    (0x3099, 0x30ff),
    (0x3105, 0x312f),
    (0x3131, 0x318e),
    (0x3190, 0x4dbf),
    (0x4e00, 0x9fff),
    (0xa700, 0xa707),
    (0xa960, 0xa97c),
    (0xac00, 0xd7a3),
    (0xd7b0, 0xd7c6),
    (0xd7cb, 0xd7fb),
    (0xf900, 0xfa6d),
    (0xfa70, 0xfad9),
    (0xfe10, 0xfe1f),
    (0xfe30, 0xfe6f),
    (0xff00, 0xffef),
    (0x16fe3, 0x16fe3),
    (0x16ff2, 0x16ff6),
    (0x1aff0, 0x1aff3),
    (0x1aff5, 0x1affb),
    (0x1affd, 0x1affe),
    (0x1b000, 0x1b128),
    (0x1b132, 0x1b132),
    (0x1b150, 0x1b152),
    (0x1b155, 0x1b155),
    (0x1b164, 0x1b168),
    (0x1f200, 0x1f200),
    (0x1f250, 0x1f251),
    (0x20000, 0x2a6df),
    (0x2a700, 0x2b81e),
    (0x2b820, 0x2cead),
    (0x2ceb0, 0x2ebe0),
    (0x2ebf0, 0x2ee5d),
    (0x2f800, 0x2fa1d),
    (0x30000, 0x3134a),
    (0x31350, 0x33479),
];

/// Returns `true` for the characters that ECMAScript `\s` matches.
pub(super) fn is_js_whitespace(ch: char) -> bool {
    (ch.is_whitespace() && ch != '\u{85}') || ch == '\u{feff}'
}

/// Classifies a neighbor of a delimiter run while parsing. The reference looks at UTF-16 code
/// units, so it treats every character outside the Basic Multilingual Plane as a letter.
pub(super) fn classify(ch: Option<char>) -> CharClass {
    match ch {
        None => CharClass::Whitespace,
        Some(ch) if is_js_whitespace(ch) => CharClass::Whitespace,
        Some(ch) if ch.is_ascii_punctuation() => CharClass::Punctuation,
        Some(ch) if is_non_ascii_bmp(ch) && (PUNCTUATION.matches(ch) || SYMBOL.matches(ch)) => {
            CharClass::Punctuation
        }
        Some(_) => CharClass::Other,
    }
}

/// Returns `true` for the characters that the reference counts as punctuation while printing.
/// Unlike [`classify`], this excludes symbols and includes U+3000 and U+FF5E.
pub(super) fn is_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(ch, '\u{3000}' | '\u{ff5e}')
        || (is_non_ascii_bmp(ch) && PUNCTUATION.matches(ch))
}

fn is_non_ascii_bmp(ch: char) -> bool {
    (0x80..=0xffff).contains(&u32::from(ch))
}

/// Returns `true` for a Chinese, Japanese, or Korean character.
pub(super) fn is_cjk(ch: char) -> bool {
    let code = u32::from(ch);
    let index = CJK_RANGES.partition_point(|&(_, last)| last < code);
    CJK_RANGES
        .get(index)
        .is_some_and(|&(first, _)| first <= code)
}

/// Returns `true` for a Korean character.
pub(super) fn is_hangul(ch: char) -> bool {
    HANGUL.matches(ch)
}

/// Returns `true` for a variation selector, which belongs to the CJK character before it.
pub(super) fn is_variation_selector(ch: char) -> bool {
    matches!(ch, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

/// Returns `true` for the whitespace that keeps a delimiter run from flanking a word while
/// printing.
pub(super) fn is_separator(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\u{c}' | '\r')
        || (ch.is_whitespace() && !matches!(ch, '\u{b}' | '\u{85}' | '\u{2028}' | '\u{2029}'))
}

#[cfg(test)]
mod tests {
    use super::{CharClass, classify, is_cjk, is_hangul, is_punctuation, is_separator};

    #[test]
    fn classifies_characters_as_the_reference_does() {
        assert_eq!(classify(None), CharClass::Whitespace);
        assert_eq!(classify(Some('\u{3000}')), CharClass::Whitespace);
        assert_eq!(classify(Some('\u{3002}')), CharClass::Punctuation);
        assert_eq!(classify(Some('$')), CharClass::Punctuation);
        assert_eq!(classify(Some('\u{a9}')), CharClass::Punctuation);
        assert_eq!(classify(Some('\u{1f600}')), CharClass::Other);
        assert_eq!(classify(Some('\u{3042}')), CharClass::Other);

        assert!(is_punctuation('\u{3000}') && is_punctuation('\u{3001}') && is_punctuation('_'));
        assert!(!is_punctuation('\u{a9}') && !is_punctuation('a'));
        assert!(is_cjk('\u{3042}') && is_cjk('\u{ac00}') && is_cjk('\u{ff01}'));
        assert!(!is_cjk('a') && !is_cjk('\u{e9}'));
        assert!(is_hangul('\u{ac00}') && !is_hangul('\u{3042}'));
        assert!(is_separator('\u{a0}') && !is_separator('a'));
    }
}
