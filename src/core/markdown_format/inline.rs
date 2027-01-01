//! Inline parser for one paragraph, heading, or table cell.
//!
//! It recognizes the constructs of the reference formatter (`docs/behaviors/format.md`,
//! `REQ-FMT-03`): CommonMark inlines, GFM strikethrough with two tildes, GFM autolink literals and
//! footnote references, wiki links, `$$` inline math, and Liquid tags. The result is a flat list
//! of events that keeps the source range of everything it does not interpret, so nesting depth
//! never turns into recursion depth.

use core::ops::Range;
use std::collections::{HashMap, HashSet};

use super::chars::{CharClass, classify, is_js_whitespace};
use super::link::{Resource, byte_at, normalize_label, parse_label, parse_resource, run_length};

/// Normalized labels that references in a body can resolve to.
#[derive(Debug, Default)]
pub(super) struct Labels {
    /// Labels of link reference definitions.
    pub(super) definitions: HashSet<String>,
    /// Labels of footnote definitions, without the leading `^`.
    pub(super) footnotes: HashSet<String>,
}

/// How a reference link or image names its definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reference {
    /// `[text][label]` with the byte range of the label.
    Full(Range<usize>),
    /// `[label][]`.
    Collapsed,
    /// `[label]`.
    Shortcut,
}

/// Where a link or an image points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Resource(Resource),
    Reference(Reference),
}

/// Constructs that the formatter copies without interpreting their content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Opaque {
    /// GFM autolink literal (a bare URL or email address).
    AutolinkLiteral,
    /// `<https://...>` or `<user@host>`.
    Autolink,
    /// Inline HTML, `$$` inline math, or a footnote reference.
    Source,
    /// `[[...]]`.
    WikiLink,
    /// `{{ ... }}` or `{% ... %}`.
    Liquid,
}

/// Constructs that contain other inline content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Span {
    Emphasis {
        /// Delimiter as written (`*` or `_`).
        marker: char,
    },
    Strong,
    Strikethrough,
    Link {
        /// Byte range of the text between the brackets.
        text: Range<usize>,
        target: Target,
    },
}

/// One step of the parsed inline content. Ranges are byte offsets into the parsed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum InlineEvent {
    /// Text, with its escapes, character references, and line endings as written.
    Text(Range<usize>),
    /// Hard line break: the trailing spaces or the backslash, and the line ending.
    Break(Range<usize>),
    /// Code span including its delimiters, and the length of one delimiter.
    Code(Range<usize>, usize),
    /// Content that is copied as written.
    Opaque(Range<usize>, Opaque),
    /// Image with the byte ranges of the whole image and of its description.
    Image {
        span: Range<usize>,
        alt: Range<usize>,
        target: Target,
    },
    /// Start of a span, with the range of its opening delimiter.
    Start(Span, Range<usize>),
    /// End of a span, with the range of its closing delimiter and the target after it.
    End(Range<usize>),
}

impl InlineEvent {
    pub(super) fn range(&self) -> &Range<usize> {
        match self {
            Self::Text(range)
            | Self::Break(range)
            | Self::Code(range, _)
            | Self::Opaque(range, _)
            | Self::Image { span: range, .. }
            | Self::Start(_, range)
            | Self::End(range) => range,
        }
    }
}

/// Constructs that the parser recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Syntax {
    /// The constructs of the reference.
    Reference,
    /// CommonMark with GFM footnote references, as most renderers read a body.
    CommonMark,
}

/// Parses `text`, whose lines carry no container prefix and no indentation.
pub(super) fn parse_inline(text: &str, labels: &Labels, syntax: Syntax) -> Vec<InlineEvent> {
    let mut scanner = Scanner {
        text,
        labels,
        syntax,
        items: Vec::new(),
        brackets: Vec::new(),
        text_start: 0,
        strikethrough_first: None,
        next_wiki_link_end: 0,
        unclosed_liquid: (false, false),
    };
    scanner.scan();
    let order = if scanner.strikethrough_first == Some(true) {
        [DelimiterKind::Strikethrough, DelimiterKind::Attention]
    } else {
        [DelimiterKind::Attention, DelimiterKind::Strikethrough]
    };
    resolve_delimiters(&mut scanner.items, order);
    flatten(scanner.items)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelimiterKind {
    /// `*` and `_`.
    Attention,
    /// `~~`.
    Strikethrough,
}

/// A run of `*`, `_`, or `~` that may open or close a span.
#[derive(Debug)]
struct Delimiter {
    kind: DelimiterKind,
    marker: char,
    /// Markers that no span has used yet.
    unused: Range<usize>,
    can_open: bool,
    can_close: bool,
    /// `false` once a surrounding span has closed around the run.
    active: bool,
    /// Markers that end a span, innermost span first.
    ends: Vec<Range<usize>>,
    /// Spans that start at this run, innermost first.
    starts: Vec<(Span, Range<usize>)>,
}

#[derive(Debug)]
enum Item {
    Event(InlineEvent),
    Delimiter(Delimiter),
}

/// An unmatched `[` or `![`.
#[derive(Debug)]
struct Bracket {
    item: usize,
    start: usize,
    /// Offset after the opening `[`.
    content: usize,
    image: bool,
    /// `false` when a link has closed inside, because links cannot contain links.
    active: bool,
}

struct Scanner<'a> {
    text: &'a str,
    labels: &'a Labels,
    syntax: Syntax,
    items: Vec<Item>,
    brackets: Vec<Bracket>,
    /// Start of the text that is not emitted yet.
    text_start: usize,
    strikethrough_first: Option<bool>,
    /// First `]` or line ending after the last position that could have started a wiki link.
    next_wiki_link_end: usize,
    /// Whether no `}}` and no `%}` follow, so that they are not searched for again.
    unclosed_liquid: (bool, bool),
}

impl Scanner<'_> {
    fn scan(&mut self) {
        let mut pos = 0;
        while let Some(ch) = self.char_at(pos) {
            pos = self.scan_at(pos, ch);
        }
        self.flush_text(self.text.len());
    }

    /// Consumes the construct or the text that starts at `pos` and returns the offset after it.
    fn scan_at(&mut self, pos: usize, ch: char) -> usize {
        match ch {
            '\\' => match byte_at(self.text, pos + 1) {
                Some(b'\n') => self.push_leaf(pos, InlineEvent::Break(pos..pos + 2), pos + 2),
                Some(next) if next.is_ascii_punctuation() => pos + 2,
                _ => pos + 1,
            },
            '\n' => self.scan_line_ending(pos),
            '$' if self.syntax == Syntax::CommonMark => pos + 1,
            '`' | '$' => self.scan_fenced(pos, ch),
            '*' | '_' | '~' => self.scan_delimiter(pos, ch),
            '<' => {
                if let Some(end) = scan_html(self.text, pos) {
                    self.push_opaque(pos..end, Opaque::Source)
                } else if let Some(end) = scan_autolink(self.text, pos) {
                    self.push_opaque(pos..end, Opaque::Autolink)
                } else {
                    pos + 1
                }
            }
            '{' if self.syntax == Syntax::Reference => match self.scan_liquid(pos) {
                Some(end) => self.push_opaque(pos..end, Opaque::Liquid),
                None => pos + 1,
            },
            '[' => self.scan_open_bracket(pos),
            '!' if byte_at(self.text, pos + 1) == Some(b'[') => {
                self.open_bracket(pos, true);
                pos + 2
            }
            ']' => self.scan_close_bracket(pos),
            _ => self
                .scan_autolink_literal(pos, ch)
                .unwrap_or(pos + ch.len_utf8()),
        }
    }

    fn char_at(&self, pos: usize) -> Option<char> {
        self.text.get(pos..)?.chars().next()
    }

    fn char_before(&self, pos: usize) -> Option<char> {
        self.text.get(..pos)?.chars().next_back()
    }

    /// Emits the text up to `end`.
    fn flush_text(&mut self, end: usize) {
        if self.text_start < end {
            let range = self.text_start..end;
            self.items.push(Item::Event(InlineEvent::Text(range)));
        }
        self.text_start = end;
    }

    /// Emits the text before `start` and then `event`, which ends at `end`.
    fn push_leaf(&mut self, start: usize, event: InlineEvent, end: usize) -> usize {
        self.flush_text(start);
        self.items.push(Item::Event(event));
        self.text_start = end;
        end
    }

    fn push_opaque(&mut self, range: Range<usize>, kind: Opaque) -> usize {
        let (start, end) = (range.start, range.end);
        self.push_leaf(start, InlineEvent::Opaque(range, kind), end)
    }

    /// Two or more spaces (without tabs) before a line ending form a hard line break.
    fn scan_line_ending(&mut self, pos: usize) -> usize {
        let before = self.text.get(self.text_start..pos).unwrap_or("");
        let spaces = before.len() - before.trim_end_matches([' ', '\t']).len();
        let start = pos - spaces;
        let has_tab = before
            .get(before.len() - spaces..)
            .is_some_and(|suffix| suffix.contains('\t'));
        if spaces >= 2 && !has_tab {
            self.push_leaf(start, InlineEvent::Break(start..pos + 1), pos + 1)
        } else {
            pos + 1
        }
    }

    /// Code spans and `$$` inline math: a run of markers closed by a run of the same length.
    fn scan_fenced(&mut self, pos: usize, marker: char) -> usize {
        let byte = if marker == '`' { b'`' } else { b'$' };
        let size = run_length(self.text, pos, byte);
        let open_end = pos + size;
        if byte == b'$' && size < 2 {
            return open_end;
        }
        let mut close = open_end;
        while let Some(offset) = self.text.get(close..).and_then(|rest| rest.find(marker)) {
            close += offset;
            let run = run_length(self.text, close, byte);
            close += run;
            if run == size {
                return if byte == b'`' {
                    self.push_leaf(pos, InlineEvent::Code(pos..close, size), close)
                } else {
                    self.push_opaque(pos..close, Opaque::Source)
                };
            }
        }
        open_end
    }

    fn scan_delimiter(&mut self, pos: usize, marker: char) -> usize {
        if marker == '_'
            && let Some(end) = self.scan_autolink_literal(pos, marker)
        {
            return end;
        }
        let byte = u8::try_from(marker).unwrap_or(b'*');
        let end = pos + run_length(self.text, pos, byte);
        if marker == '~' && (end - pos != 2 || self.syntax == Syntax::CommonMark) {
            return end;
        }

        let previous = self.char_before(pos);
        let next = self.char_at(end);
        let before = classify(previous);
        let after = classify(next);
        let mut open = after == CharClass::Other
            || (after == CharClass::Punctuation && before != CharClass::Other);
        let mut close = before == CharClass::Other
            || (before == CharClass::Punctuation && after != CharClass::Other);
        let kind = if marker == '~' {
            DelimiterKind::Strikethrough
        } else {
            if self.syntax == Syntax::Reference {
                open |= next == Some('~');
                close |= previous == Some('~');
            }
            DelimiterKind::Attention
        };
        let (can_open, can_close) = if marker == '_' {
            (
                open && (before != CharClass::Other || !close),
                close && (after != CharClass::Other || !open),
            )
        } else {
            (open, close)
        };

        self.strikethrough_first
            .get_or_insert(kind == DelimiterKind::Strikethrough);
        self.flush_text(pos);
        self.items.push(Item::Delimiter(Delimiter {
            kind,
            marker,
            unused: pos..end,
            can_open,
            can_close,
            active: true,
            ends: Vec::new(),
            starts: Vec::new(),
        }));
        self.text_start = end;
        end
    }

    fn scan_open_bracket(&mut self, pos: usize) -> usize {
        if let Some(end) = self.scan_wiki_link(pos) {
            return self.push_opaque(pos..end, Opaque::WikiLink);
        }
        if let Some(end) = self.scan_footnote_reference(pos) {
            return self.push_opaque(pos..end, Opaque::Source);
        }
        self.open_bracket(pos, false);
        pos + 1
    }

    /// `[[target]]` on one line, with at least one character that is not a space.
    fn scan_wiki_link(&mut self, pos: usize) -> Option<usize> {
        let start = pos + 2;
        if self.syntax == Syntax::CommonMark || !self.text.get(pos..)?.starts_with("[[") {
            return None;
        }
        if self.next_wiki_link_end < start {
            let offset = self.text.get(start..)?.find([']', '\n']);
            self.next_wiki_link_end = offset.map_or(self.text.len(), |offset| start + offset);
        }
        let end = self.next_wiki_link_end;
        let target = self.text.get(start..end)?;
        let is_closed = self.text.get(end..)?.starts_with("]]");
        (is_closed && !target.trim_matches([' ', '\t']).is_empty()).then_some(end + 2)
    }

    fn scan_liquid(&mut self, pos: usize) -> Option<usize> {
        let unclosed = match byte_at(self.text, pos + 1)? {
            b'{' => &mut self.unclosed_liquid.0,
            b'%' => &mut self.unclosed_liquid.1,
            _ => return None,
        };
        if *unclosed {
            return None;
        }
        let end = scan_liquid(self.text, pos);
        *unclosed = end.is_none();
        end
    }

    fn open_bracket(&mut self, start: usize, image: bool) {
        self.flush_text(start);
        let content = start + if image { 2 } else { 1 };
        self.brackets.push(Bracket {
            item: self.items.len(),
            start,
            content,
            image,
            active: true,
        });
        // The marker becomes a separate item, so that a match can replace it.
        self.items
            .push(Item::Event(InlineEvent::Text(start..content)));
        self.text_start = content;
    }

    /// `[^label]` where a footnote definition has the label.
    fn scan_footnote_reference(&self, pos: usize) -> Option<usize> {
        let label = parse_label(self.text, pos)?;
        let name = self.text.get(label.clone())?.strip_prefix('^')?;
        let known = !name.contains([' ', '\t', '\n'])
            && self.labels.footnotes.contains(&normalize_label(name));
        known.then_some(label.end + 1)
    }

    fn scan_close_bracket(&mut self, pos: usize) -> usize {
        let after = pos + 1;
        let Some(bracket) = self.brackets.pop() else {
            return after;
        };
        if !bracket.active {
            return after;
        }
        let Some((target, end)) = self.scan_target(&bracket, pos) else {
            if bracket.image
                && let Some(end) = self.scan_footnote_reference(bracket.content - 1)
                && end == after
            {
                // `![^label]` is an exclamation mark and a footnote reference.
                self.items.truncate(bracket.item);
                self.text_start = bracket.start;
                return self.push_opaque(bracket.content - 1..after, Opaque::Source);
            }
            return after;
        };

        self.flush_text(pos);
        let text = bracket.content..pos;
        if bracket.image {
            self.items.truncate(bracket.item);
            self.items.push(Item::Event(InlineEvent::Image {
                span: bracket.start..end,
                alt: text,
                target,
            }));
        } else {
            for outer in self.brackets.iter_mut().filter(|outer| !outer.image) {
                outer.active = false;
            }
            if let Some(inner) = self.items.get_mut(bracket.item + 1..) {
                resolve_delimiters(
                    inner,
                    [DelimiterKind::Strikethrough, DelimiterKind::Attention],
                );
            }
            if let Some(slot) = self.items.get_mut(bracket.item) {
                *slot = Item::Event(InlineEvent::Start(
                    Span::Link { text, target },
                    bracket.start..bracket.content,
                ));
            }
            self.items.push(Item::Event(InlineEvent::End(pos..end)));
        }
        self.text_start = end;
        end
    }

    /// Parses what follows the `]` at `pos`: a resource, a reference, or nothing.
    fn scan_target(&self, bracket: &Bracket, pos: usize) -> Option<(Target, usize)> {
        let after = pos + 1;
        let is_defined = |label: &str| {
            self.labels
                .definitions
                .contains(normalize_label(label).as_str())
        };
        let reference = |form, end| Some((Target::Reference(form), end));

        match byte_at(self.text, after) {
            Some(b'(') => {
                if let Some((resource, end)) = parse_resource(self.text, after) {
                    return Some((Target::Resource(resource), end));
                }
            }
            Some(b'[') => {
                if let Some(label) = parse_label(self.text, after)
                    && self.text.get(label.clone()).is_some_and(is_defined)
                {
                    let end = label.end + 1;
                    return reference(Reference::Full(label), end);
                }
                if byte_at(self.text, after + 1) != Some(b']') {
                    return None;
                }
                if self.text.get(bracket.content..pos).is_some_and(is_defined) {
                    return reference(Reference::Collapsed, after + 2);
                }
                return None;
            }
            _ => {}
        }
        if self.text.get(bracket.content..pos).is_some_and(is_defined) {
            return reference(Reference::Shortcut, after);
        }
        None
    }

    /// GFM autolink literal at `pos`. None starts inside an unclosed bracket.
    fn scan_autolink_literal(&mut self, pos: usize, ch: char) -> Option<usize> {
        if self.syntax == Syntax::CommonMark || !is_email_char(ch) || !self.brackets.is_empty() {
            return None;
        }
        let previous = self.char_before(pos);
        let end = scan_email(self.text, pos, previous)
            .or_else(|| scan_web_address(self.text, pos, previous))?;
        Some(self.push_opaque(pos..end, Opaque::AutolinkLiteral))
    }
}

/// Matches the delimiters of `items` into spans, one kind after the other.
fn resolve_delimiters(items: &mut [Item], order: [DelimiterKind; 2]) {
    let active: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, Item::Delimiter(delimiter) if delimiter.active))
        .map(|(index, _)| index)
        .collect();
    for kind in order {
        match_delimiters(items, &active, kind, true);
    }
    deactivate(items, &active);
}

fn delimiter_mut(items: &mut [Item], index: usize) -> Option<&mut Delimiter> {
    match items.get_mut(index) {
        Some(Item::Delimiter(delimiter)) => Some(delimiter),
        _ => None,
    }
}

fn delimiter_at(items: &[Item], index: usize) -> Option<&Delimiter> {
    match items.get(index) {
        Some(Item::Delimiter(delimiter)) => Some(delimiter),
        _ => None,
    }
}

fn deactivate(items: &mut [Item], indexes: &[usize]) {
    for &index in indexes {
        if let Some(delimiter) = delimiter_mut(items, index) {
            delimiter.active = false;
        }
    }
}

/// Pairs closing runs of `kind` with the nearest opening run. The runs between a pair can only
/// match each other, so with `resolve_inner` the other kind is matched there, and then they are
/// deactivated.
fn match_delimiters(
    items: &mut [Item],
    indexes: &[usize],
    kind: DelimiterKind,
    resolve_inner: bool,
) {
    let mut openers: Vec<usize> = Vec::new();
    // For each kind of closing run, the number of openers that are known not to match it.
    let mut unmatched: HashMap<(char, bool, usize), usize> = HashMap::new();
    for &index in indexes {
        while let Some(close) = delimiter_at(items, index)
            && close.active
            && close.can_close
            && close.kind == kind
            && !close.unused.is_empty()
        {
            let key = (close.marker, close.can_open, close.unused.len() % 3);
            let bottom = unmatched.get(&key).copied().unwrap_or(0);
            let Some(found) = (bottom..openers.len()).rev().find(|&position| {
                openers
                    .get(position)
                    .is_some_and(|&opener| can_pair(items, opener, index))
            }) else {
                unmatched.insert(key, openers.len());
                break;
            };

            let inner = openers.split_off(found + 1);
            if resolve_inner {
                let other = match kind {
                    DelimiterKind::Attention => DelimiterKind::Strikethrough,
                    DelimiterKind::Strikethrough => DelimiterKind::Attention,
                };
                match_delimiters(items, &inner, other, false);
            }
            deactivate(items, &inner);
            let Some(&opener) = openers.last() else {
                break;
            };
            if pair(items, opener, index) {
                openers.pop();
            }
            // The opener that stays is shorter now, so it is checked again.
            for bottom in unmatched.values_mut() {
                *bottom = (*bottom).min(found);
            }
        }
        if delimiter_at(items, index).is_some_and(|run| run.active && !run.unused.is_empty()) {
            openers.push(index);
        }
    }
}

fn can_pair(items: &[Item], opener: usize, closer: usize) -> bool {
    let (Some(open), Some(close)) = (delimiter_at(items, opener), delimiter_at(items, closer))
    else {
        return false;
    };
    let (open_len, close_len) = (open.unused.len(), close.unused.len());
    if !open.can_open || open.marker != close.marker || close_len == 0 {
        return false;
    }
    // CommonMark Section 6.2, rules 9 and 10.
    !((open.can_close || close.can_open)
        && !close_len.is_multiple_of(3)
        && (open_len + close_len).is_multiple_of(3))
        || open.kind == DelimiterKind::Strikethrough
}

/// Joins two runs with one span and returns `true` when the opening run is used up.
fn pair(items: &mut [Item], opener: usize, closer: usize) -> bool {
    let (Some(open), Some(close)) = (delimiter_at(items, opener), delimiter_at(items, closer))
    else {
        return true;
    };
    let is_double = open.unused.len() > 1 && close.unused.len() > 1;
    let used = if is_double { 2 } else { 1 };
    let span = match (open.kind, is_double) {
        (DelimiterKind::Strikethrough, _) => Span::Strikethrough,
        (DelimiterKind::Attention, true) => Span::Strong,
        (DelimiterKind::Attention, false) => Span::Emphasis {
            marker: open.marker,
        },
    };
    if let Some(close) = delimiter_mut(items, closer) {
        let start = close.unused.start;
        close.unused.start += used;
        close.ends.push(start..close.unused.start);
    }
    delimiter_mut(items, opener).is_none_or(|open| {
        let end = open.unused.end;
        open.unused.end -= used;
        open.starts.push((span, open.unused.end..end));
        open.unused.is_empty()
    })
}

/// Turns the items into events and joins adjacent text.
fn flatten(items: Vec<Item>) -> Vec<InlineEvent> {
    let mut events = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Event(InlineEvent::Text(range)) => push_text(&mut events, range),
            Item::Event(event) => events.push(event),
            Item::Delimiter(delimiter) => {
                events.extend(delimiter.ends.into_iter().map(InlineEvent::End));
                push_text(&mut events, delimiter.unused);
                let starts = delimiter.starts.into_iter().rev();
                events.extend(starts.map(|(span, range)| InlineEvent::Start(span, range)));
            }
        }
    }
    events
}

fn push_text(events: &mut Vec<InlineEvent>, range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    if let Some(InlineEvent::Text(last)) = events.last_mut()
        && last.end == range.start
    {
        last.end = range.end;
    } else {
        events.push(InlineEvent::Text(range));
    }
}

/// `{{ ... }}` or `{% ... %}`, which may span lines.
pub(super) fn scan_liquid(text: &str, pos: usize) -> Option<usize> {
    let rest = text.get(pos..)?;
    let close = if rest.starts_with("{{") {
        "}}"
    } else if rest.starts_with("{%") {
        "%}"
    } else {
        return None;
    };
    Some(pos + 2 + rest.get(2..)?.find(close)? + 2)
}

/// `<scheme:...>` or `<user@host>`.
fn scan_autolink(text: &str, pos: usize) -> Option<usize> {
    let start = pos + 1;
    let rest = text.get(start..)?;
    let end = rest.find(|ch: char| matches!(ch, '>' | '<' | ' ') || ch.is_ascii_control())?;
    if byte_at(rest, end) != Some(b'>') {
        return None;
    }
    let content = rest.get(..end)?;
    let is_uri = content.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    });
    let is_email = content.split_once('@').is_some_and(|(user, host)| {
        !user.is_empty()
            && user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"#$%&'*+-/=?^_`{|}~.!".contains(&b))
            && host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
    });
    (is_uri || is_email).then_some(start + end + 1)
}

/// Inline HTML (CommonMark Section 6.6): a tag, comment, instruction, declaration, or CDATA.
fn scan_html(text: &str, pos: usize) -> Option<usize> {
    let rest = text.get(pos..)?;
    let until = |from: usize, close: &str| {
        let offset = rest.get(from..)?.find(close)?;
        Some(pos + from + offset + close.len())
    };
    if rest.starts_with("<!--") {
        // `<!-->` and `<!--->` are complete comments.
        return until(2, "-->");
    }
    if rest.starts_with("<![CDATA[") {
        return until(9, "]]>");
    }
    if rest.starts_with("<?") {
        return until(2, "?>");
    }
    match byte_at(text, pos + 1)? {
        b'!' if byte_at(text, pos + 2)?.is_ascii_alphabetic() => until(3, ">"),
        b'/' if byte_at(text, pos + 2)?.is_ascii_alphabetic() => {
            let end = skip_html_space(text, skip_tag_name(text, pos + 2));
            (byte_at(text, end) == Some(b'>')).then_some(end + 1)
        }
        first if first.is_ascii_alphabetic() => {
            scan_html_attributes(text, skip_tag_name(text, pos + 1))
        }
        _ => None,
    }
}

fn skip_while(text: &str, mut pos: usize, accept: impl Fn(u8) -> bool) -> usize {
    while byte_at(text, pos).is_some_and(&accept) {
        pos += 1;
    }
    pos
}

fn skip_tag_name(text: &str, pos: usize) -> usize {
    skip_while(text, pos, |b| b.is_ascii_alphanumeric() || b == b'-')
}

fn skip_html_space(text: &str, pos: usize) -> usize {
    skip_while(text, pos, |b| matches!(b, b' ' | b'\t' | b'\n'))
}

/// Attributes and the end of an opening tag, from the offset after the tag name.
fn scan_html_attributes(text: &str, mut pos: usize) -> Option<usize> {
    loop {
        let next = skip_html_space(text, pos);
        match byte_at(text, next)? {
            b'>' => return Some(next + 1),
            b'/' => return (byte_at(text, next + 1) == Some(b'>')).then_some(next + 2),
            b if next > pos && (b.is_ascii_alphabetic() || matches!(b, b':' | b'_')) => {}
            _ => return None,
        }
        pos = skip_while(text, next, |b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':' | b'_')
        });

        let equals = skip_html_space(text, pos);
        if byte_at(text, equals) != Some(b'=') {
            continue;
        }
        let value = skip_html_space(text, equals + 1);
        pos = match byte_at(text, value)? {
            quote @ (b'"' | b'\'') => {
                let end = skip_while(text, value + 1, |b| b != quote);
                byte_at(text, end)?;
                end + 1
            }
            _ => {
                let end = skip_while(text, value, |b| {
                    !matches!(
                        b,
                        b' ' | b'\t' | b'\n' | b'"' | b'\'' | b'<' | b'=' | b'>' | b'`'
                    )
                });
                if end == value {
                    return None;
                }
                end
            }
        };
    }
}

fn is_email_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.' | '_')
}

/// Bare email address (GFM autolink extension).
fn scan_email(text: &str, pos: usize, previous: Option<char>) -> Option<usize> {
    if previous.is_some_and(|ch| ch == '/' || is_email_char(ch)) {
        return None;
    }
    let at = skip_while(text, pos, |b| is_email_char(char::from(b)));
    if byte_at(text, at) != Some(b'@') {
        return None;
    }
    let mut end = at + 1;
    let mut has_dot = false;
    loop {
        match byte_at(text, end) {
            Some(b'.')
                if byte_at(text, end + 1).is_some_and(|next| next.is_ascii_alphanumeric()) =>
            {
                has_dot = true;
            }
            Some(b) if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') => {}
            _ => break,
        }
        end += 1;
    }
    (has_dot && byte_at(text, end - 1)?.is_ascii_alphabetic()).then_some(end)
}

/// Bare `http://`, `https://`, or `www.` address (GFM autolink extension).
fn scan_web_address(text: &str, pos: usize, previous: Option<char>) -> Option<usize> {
    let has_prefix = |prefix: &str| {
        text.get(pos..pos + prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    if has_prefix("www.") {
        let allowed = previous.is_none_or(|ch| " \t\n(*_[]~".contains(ch));
        return if allowed && pos + 4 < text.len() {
            Some(scan_url_path(text, scan_domain(text, pos)?))
        } else {
            None
        };
    }
    let domain = pos
        + ["http://", "https://"]
            .into_iter()
            .find(|scheme| has_prefix(scheme))?
            .len();
    let first = text.get(domain..)?.chars().next()?;
    if previous.is_some_and(|ch| ch.is_ascii_alphabetic())
        || first.is_ascii_control()
        || classify(Some(first)) != CharClass::Other
    {
        return None;
    }
    Some(scan_url_path(text, scan_domain(text, domain)?))
}

fn scan_domain(text: &str, start: usize) -> Option<usize> {
    let mut end = start;
    let mut seen = false;
    // Whether the last and the second last segment of the domain contain an underscore.
    let mut underscores = (false, false);
    for ch in text.get(start..)?.chars() {
        match ch {
            '.' | '_' if is_url_trail(text, end) => break,
            '_' => underscores.0 = true,
            '.' => underscores = (false, underscores.0),
            '-' => seen = true,
            _ if classify(Some(ch)) != CharClass::Other => break,
            _ => seen = true,
        }
        end += ch.len_utf8();
    }
    (seen && underscores == (false, false)).then_some(end)
}

fn scan_url_path(text: &str, start: usize) -> usize {
    let mut end = start;
    let mut depth = 0usize;
    for ch in text.get(start..).unwrap_or("").chars() {
        match ch {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            '!' | '"' | '&' | '\'' | ')' | '*' | ',' | '.' | ':' | ';' | '<' | '?' | ']' | '_'
            | '~'
                if is_url_trail(text, end) =>
            {
                break;
            }
            _ if is_js_whitespace(ch) => break,
            _ => {}
        }
        end += ch.len_utf8();
    }
    end
}

/// Returns `true` when only trailing punctuation separates `pos` from the end of the address.
fn is_url_trail(text: &str, mut pos: usize) -> bool {
    loop {
        let Some(ch) = text.get(pos..).and_then(|rest| rest.chars().next()) else {
            return true;
        };
        match ch {
            '!' | '"' | '\'' | ')' | '*' | ',' | '.' | ':' | ';' | '?' | '_' | '~' => pos += 1,
            '&' => {
                let end = skip_while(text, pos + 1, |b| b.is_ascii_alphabetic());
                if end == pos + 1 || byte_at(text, end) != Some(b';') {
                    return false;
                }
                pos = end + 1;
            }
            ']' => {
                pos += 1;
                if matches!(byte_at(text, pos), Some(b'(' | b'[')) {
                    return true;
                }
            }
            '<' => return true,
            _ => return is_js_whitespace(ch),
        }
    }
}
