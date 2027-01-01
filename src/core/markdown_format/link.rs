//! Link destinations, titles, labels, and link reference definitions: CommonMark parsing, and
//! printing in the spelling that the reference formatter (`docs/behaviors/format.md`,
//! `REQ-FMT-03`) emits.

use core::ops::Range;

use pulldown_cmark::{Event, Parser};

use super::chars::is_js_whitespace;

/// Longest label that CommonMark Section 4.7 allows, in characters.
const MAX_LABEL_CHARS: usize = 999;

/// Deepest parenthesis nesting that an unwrapped link destination may contain.
const MAX_DESTINATION_PARENS: usize = 32;

/// Deepest balanced parenthesis nesting that a definition keeps outside `<>`.
const MAX_UNWRAPPED_PARENS: usize = 3;

/// A link title after decoding of escapes and character references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Title {
    /// Decoded title text.
    pub(super) value: String,
    /// Byte range of the title in the source, including its delimiters.
    pub(super) span: Range<usize>,
}

/// Destination and optional title of an inline link, an image, or a definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Resource {
    /// Decoded destination.
    pub(super) url: String,
    /// Decoded title, when one is written.
    pub(super) title: Option<Title>,
}

/// A parsed link reference definition (`[label]: url "title"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Definition {
    /// Label as written between the brackets.
    pub(super) label: String,
    /// Destination and title.
    pub(super) resource: Resource,
}

/// Returns the byte at `pos`.
pub(super) fn byte_at(text: &str, pos: usize) -> Option<u8> {
    text.as_bytes().get(pos).copied()
}

/// Returns the number of consecutive `target` bytes that start at `pos`.
pub(super) fn run_length(text: &str, pos: usize, target: u8) -> usize {
    text.as_bytes()
        .iter()
        .skip(pos)
        .take_while(|&&byte| byte == target)
        .count()
}

/// Skips spaces, tabs, and line endings.
fn skip_whitespace(text: &str, mut pos: usize) -> usize {
    while matches!(byte_at(text, pos), Some(b' ' | b'\t' | b'\n')) {
        pos += 1;
    }
    pos
}

/// Returns the end of the line when only spaces and tabs follow `pos` on it.
fn blank_to_line_end(text: &str, mut pos: usize) -> Option<usize> {
    while matches!(byte_at(text, pos), Some(b' ' | b'\t')) {
        pos += 1;
    }
    matches!(byte_at(text, pos), None | Some(b'\n')).then_some(pos)
}

/// Parses a `[label]` that starts at `pos` and returns the byte range between the brackets.
pub(super) fn parse_label(text: &str, pos: usize) -> Option<Range<usize>> {
    if byte_at(text, pos) != Some(b'[') {
        return None;
    }
    let start = pos + 1;
    let mut chars = text.get(start..)?.char_indices();
    let mut size = 0usize;
    let mut seen = false;
    while let Some((offset, ch)) = chars.next() {
        match ch {
            ']' => return seen.then_some(start..start + offset),
            '[' => return None,
            '\\' => {
                seen = true;
                if chars
                    .clone()
                    .next()
                    .is_some_and(|(_, c)| "[]\\".contains(c))
                {
                    chars.next();
                    size += 1;
                }
            }
            ' ' | '\t' | '\n' => {}
            _ => seen = true,
        }
        size += 1;
        if size > MAX_LABEL_CHARS {
            return None;
        }
    }
    None
}

/// Parses a link destination and returns its decoded value and the offset after it.
fn parse_destination(text: &str, pos: usize) -> Option<(String, usize)> {
    if byte_at(text, pos) == Some(b'<') {
        let start = pos + 1;
        let mut end = start;
        loop {
            match byte_at(text, end)? {
                b'>' => return Some((decode(text.get(start..end)?), end + 1)),
                b'<' | b'\n' => return None,
                b'\\' if matches!(byte_at(text, end + 1), Some(b'<' | b'>' | b'\\')) => end += 2,
                _ => end += 1,
            }
        }
    }

    let mut end = pos;
    let mut depth = 0usize;
    loop {
        match byte_at(text, end) {
            None | Some(b' ' | b'\t' | b'\n') if depth == 0 => break,
            Some(b')') if depth == 0 => break,
            Some(b')') => depth -= 1,
            Some(b'(') if depth < MAX_DESTINATION_PARENS => depth += 1,
            None | Some(0..=b' ' | 0x7f | b'(') => return None,
            Some(b'\\') if matches!(byte_at(text, end + 1), Some(b'(' | b')' | b'\\')) => end += 1,
            Some(_) => {}
        }
        end += 1;
    }
    (end > pos).then(|| Some((decode(text.get(pos..end)?), end)))?
}

/// Parses a quoted or parenthesized title and returns it with its source range.
fn parse_title(text: &str, pos: usize) -> Option<Title> {
    let close = match byte_at(text, pos)? {
        b'(' => b')',
        quote @ (b'"' | b'\'') => quote,
        _ => return None,
    };
    let mut end = pos + 1;
    loop {
        let byte = byte_at(text, end)?;
        if byte == close {
            return Some(Title {
                value: decode(text.get(pos + 1..end)?),
                span: pos..end + 1,
            });
        }
        let escapes = byte == b'\\'
            && byte_at(text, end + 1).is_some_and(|next| next == close || next == b'\\');
        end += if escapes { 2 } else { 1 };
    }
}

/// Parses the `(url "title")` part of an inline link or image and returns the offset after it.
pub(super) fn parse_resource(text: &str, pos: usize) -> Option<(Resource, usize)> {
    if byte_at(text, pos) != Some(b'(') {
        return None;
    }
    let start = skip_whitespace(text, pos + 1);
    if byte_at(text, start) == Some(b')') {
        let empty = Resource {
            url: String::new(),
            title: None,
        };
        return Some((empty, start + 1));
    }
    let (url, after_url) = parse_destination(text, start)?;
    let mut end = skip_whitespace(text, after_url);
    let mut title = None;
    if end > after_url && matches!(byte_at(text, end), Some(b'"' | b'\'' | b'(')) {
        let parsed = parse_title(text, end)?;
        end = skip_whitespace(text, parsed.span.end);
        title = Some(parsed);
    }
    (byte_at(text, end) == Some(b')')).then_some((Resource { url, title }, end + 1))
}

/// Parses a link reference definition that starts at `pos` and returns the offset of the end of
/// its last line.
pub(super) fn parse_definition(text: &str, pos: usize) -> Option<(Definition, usize)> {
    let label = parse_label(text, pos)?;
    let marker = label.end + 1;
    if byte_at(text, marker) != Some(b':') {
        return None;
    }
    let (url, after_url) = parse_destination(text, skip_whitespace(text, marker + 1))?;

    let title_start = skip_whitespace(text, after_url);
    let titled = (title_start > after_url)
        .then(|| parse_title(text, title_start))
        .flatten()
        .and_then(|title| {
            let end = blank_to_line_end(text, title.span.end)?;
            Some((Some(title), end))
        });
    let (title, end) = match titled {
        Some(titled) => titled,
        None => (None, blank_to_line_end(text, after_url)?),
    };
    let definition = Definition {
        label: text.get(label)?.to_owned(),
        resource: Resource { url, title },
    };
    Some((definition, end))
}

/// Normalizes a label for matching (CommonMark Section 4.7).
pub(super) fn normalize_label(label: &str) -> String {
    collapse_whitespace(label)
        .trim_matches(' ')
        .to_lowercase()
        .to_uppercase()
}

/// Replaces every run of spaces, tabs, and line endings with one space.
pub(super) fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if !matches!(ch, ' ' | '\t' | '\n') {
            out.push(ch);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

/// Decodes backslash escapes and character references.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let after = rest.get(ch.len_utf8()..).unwrap_or("");
        if ch == '\\'
            && let Some(escaped) = after.chars().next().filter(char::is_ascii_punctuation)
        {
            out.push(escaped);
            rest = after.get(1..).unwrap_or("");
        } else if ch == '&'
            && let Some(name) = character_reference(after)
            && let Some(decoded) = decode_reference(name)
        {
            out.push_str(&decoded);
            rest = after.get(name.len() + 1..).unwrap_or("");
        } else {
            out.push(ch);
            rest = after;
        }
    }
    out
}

/// Returns the name of the character reference that `after_ampersand` continues, without `;`.
fn character_reference(after_ampersand: &str) -> Option<&str> {
    let end = after_ampersand.find(';')?;
    let name = after_ampersand.get(..end)?;
    let is_reference = if let Some(numeric) = name.strip_prefix('#') {
        match numeric.strip_prefix(['x', 'X']) {
            Some(hex) => (1..=6).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            None => (1..=7).contains(&numeric.len()) && numeric.bytes().all(|b| b.is_ascii_digit()),
        }
    } else {
        (1..=31).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    is_reference.then_some(name)
}

/// Decodes a character reference name through the entity table of the Markdown parser, or returns
/// `None` when the name is not defined.
fn decode_reference(name: &str) -> Option<String> {
    let source = format!("&{name};");
    let decoded: String = Parser::new(&source)
        .filter_map(|event| match event {
            Event::Text(text) => Some(text.into_string()),
            _ => None,
        })
        .collect();
    (!decoded.is_empty() && decoded != source).then_some(decoded)
}

/// Escapes each `&` that would start a character reference.
fn escape_character_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (offset, ch) in text.char_indices() {
        if ch == '&' && character_reference(text.get(offset + 1..).unwrap_or("")).is_some() {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Prints a destination, wrapped in `<>` only where the reference requires it. `in_definition`
/// keeps balanced parentheses unwrapped.
pub(super) fn print_url(url: &str, in_definition: bool) -> String {
    if url.is_empty() {
        return "<>".to_owned();
    }
    let mut escaped = String::with_capacity(url.len());
    let mut chars = url.chars().peekable();
    while let Some(ch) = chars.next() {
        escaped.push(ch);
        if ch == '\\' && chars.peek().is_none_or(char::is_ascii_punctuation) {
            escaped.push('\\');
        }
    }
    let escaped = escape_character_references(&escaped);

    let parens_need_wrapping = if in_definition {
        !has_shallow_balanced_parens(&escaped)
    } else {
        escaped.contains(['(', ')'])
    };
    let needs_wrapping = parens_need_wrapping
        || escaped.starts_with('<')
        || escaped.bytes().any(|b| b <= b' ' || b == 0x7f);
    if needs_wrapping {
        let inner = escaped.replace('<', "\\<").replace('>', "\\>");
        format!("<{inner}>")
    } else {
        escaped
    }
}

fn has_shallow_balanced_parens(url: &str) -> bool {
    let mut depth = 0usize;
    for byte in url.bytes() {
        match byte {
            b'(' if depth == MAX_UNWRAPPED_PARENS => return false,
            b'(' => depth += 1,
            b')' if depth == 0 => return false,
            b')' => depth -= 1,
            _ => {}
        }
    }
    depth == 0
}

/// Prints a non-empty title with the delimiter that avoids escapes, double quotes first.
pub(super) fn print_title(title: &str) -> String {
    let doubles = title.matches('"').count();
    let singles = title.matches('\'').count();
    let escaped = title.replace('\\', "\\\\");
    if doubles > 0 && singles > 0 && !title.contains(['(', ')']) {
        return format!("({})", escape_character_references(&escaped));
    }
    let quote = if doubles > singles { '\'' } else { '"' };
    let escaped = escape_character_references(&escaped.replace(quote, &format!("\\{quote}")));
    format!("{quote}{escaped}{quote}")
}

/// Prints a label. The reference decodes and re-escapes labels; where that would make the label
/// match another definition, the written spelling is kept.
pub(super) fn print_label(raw: &str) -> String {
    let mut printed = String::with_capacity(raw.len());
    let mut after_space = false;
    for ch in decode(raw).chars() {
        let is_space = is_js_whitespace(ch);
        if is_space && !after_space {
            printed.push(' ');
        } else if !is_space {
            if matches!(ch, '\\' | '[' | ']') {
                printed.push('\\');
            }
            printed.push(ch);
        }
        after_space = is_space;
    }
    if normalize_label(&printed) == normalize_label(raw) {
        printed
    } else {
        collapse_whitespace(raw)
    }
}

/// Prints a definition as `[label]: url "title"`.
pub(super) fn print_definition(definition: &Definition) -> String {
    let mut out = format!(
        "[{}]: {}",
        print_label(&definition.label),
        print_url(&definition.resource.url, true)
    );
    if let Some(title) = &definition.resource.title
        && !title.value.is_empty()
    {
        out.push(' ');
        out.push_str(&print_title(&title.value));
    }
    out
}

/// Returns `true` when both resources have the same decoded destination and title.
pub(super) fn same_resource(left: &Resource, right: &Resource) -> bool {
    let title = |resource: &Resource| {
        resource
            .title
            .as_ref()
            .map(|title| title.value.clone())
            .unwrap_or_default()
    };
    left.url == right.url && title(left) == title(right)
}
