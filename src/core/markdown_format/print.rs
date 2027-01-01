//! Printer for parsed inline content: the port of the inline rules of the reference formatter
//! (`docs/behaviors/format.md`, `REQ-FMT-03`).

use core::ops::Range;

use super::chars::{is_cjk, is_hangul, is_punctuation, is_separator, is_variation_selector};
use super::inline::{InlineEvent, Opaque, Reference, Span, Target};
use super::link::{
    collapse_whitespace, normalize_label, print_label, print_title, print_url, run_length,
};

/// Block that contains the inline content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineContext {
    Paragraph,
    Heading,
    TableCell,
}

/// Spaces and tabs at the start of a source line after the prefix of its container.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Indentation {
    #[default]
    None,
    /// Less than four columns, or spaces that are also a part of the prefix: a tab reaches over the
    /// end of the prefix, or the container can have ended before the line.
    Some,
    /// At least four columns, so that the line cannot start a block inside a paragraph.
    Full,
}

/// One printed line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct PrintedLine {
    /// Text without container prefix and indentation.
    pub(super) text: String,
    /// 0-based source line that the line starts on.
    pub(super) source_line: usize,
    /// `true` when the line continues content that is copied as written, so that its indentation
    /// belongs to the content.
    pub(super) keeps_indent: bool,
}

/// How a line ending is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineEnding {
    /// Spaces and tabs before the line ending are removed.
    Trimmed,
    /// Spaces and tabs before the line ending are kept.
    Exact,
}

/// Prints `events`, which were parsed from `text`. `indented` tells for each line of `text` whether
/// the source indents it. The constructs whose event `kept` marks keep their source spelling, and
/// only the trailing spaces of their lines are normalized.
pub(super) fn print_inline(
    text: &str,
    events: &[InlineEvent],
    context: InlineContext,
    indented: &[Indentation],
    kept: &[bool],
) -> Vec<PrintedLine> {
    let printer = Printer {
        text,
        events,
        kept,
        partners: match_spans(events),
        context,
        indented,
        is_verbatim_text: context == InlineContext::Paragraph && may_form_wiki_link(text, events),
        line_ends: text.match_indices('\n').map(|(offset, _)| offset).collect(),
        lines: vec![PrintedLine::default()],
    };
    printer.print()
}

/// Returns the indexes of the events that lie outside every span.
pub(super) fn outer_events(events: &[InlineEvent]) -> Vec<usize> {
    let partners = match_spans(events);
    let mut outer = Vec::new();
    let mut index = 0;
    while index < events.len() {
        outer.push(index);
        index = partners.get(index).map_or(index, |&end| end.max(index)) + 1;
    }
    outer
}

/// Returns the index of the other end of each span, for the indexes of `Start` and `End` events.
fn match_spans(events: &[InlineEvent]) -> Vec<usize> {
    let mut partners: Vec<usize> = (0..events.len()).collect();
    let mut open = Vec::new();
    for (index, event) in events.iter().enumerate() {
        match event {
            InlineEvent::Start(..) => open.push(index),
            InlineEvent::End(_) => {
                let start = open.pop().unwrap_or(index);
                for (slot, partner) in [(start, index), (index, start)] {
                    if let Some(slot) = partners.get_mut(slot) {
                        *slot = partner;
                    }
                }
            }
            _ => {}
        }
    }
    partners
}

/// The reference copies all text of a paragraph in which joined lines could form a wiki link:
/// one that contains `[[` in text or in an address, followed by `]]` or by a wiki link.
fn may_form_wiki_link(text: &str, events: &[InlineEvent]) -> bool {
    let mut opened = false;
    events.iter().any(|event| match event {
        InlineEvent::Text(range)
        | InlineEvent::Opaque(range, Opaque::Autolink | Opaque::AutolinkLiteral) => {
            let raw = slice(text, range);
            opened |= raw.contains("[[");
            opened && raw.contains("]]")
        }
        InlineEvent::Opaque(_, Opaque::WikiLink) => opened,
        _ => false,
    })
}

fn slice<'a>(text: &'a str, range: &Range<usize>) -> &'a str {
    text.get(range.clone()).unwrap_or("")
}

struct Printer<'a> {
    text: &'a str,
    events: &'a [InlineEvent],
    kept: &'a [bool],
    partners: Vec<usize>,
    context: InlineContext,
    indented: &'a [Indentation],
    is_verbatim_text: bool,
    /// Offsets of the line endings in `text`.
    line_ends: Vec<usize>,
    lines: Vec<PrintedLine>,
}

/// An open span while printing.
struct Frame<'a> {
    span: &'a Span,
    /// Index of its `Start` event.
    start: usize,
    /// Text that closes the span.
    close: &'static str,
    /// Whether the span is emphasis or lies inside emphasis.
    in_emphasis: bool,
    /// The same for emphasis and strong emphasis together.
    in_emphasis_or_strong: bool,
}

impl<'a> Frame<'a> {
    fn new(span: &'a Span, start: usize, close: &'static str, parent: Option<&Self>) -> Self {
        let is_emphasis = matches!(span, Span::Emphasis { .. });
        let is_strong = *span == Span::Strong;
        Self {
            span,
            start,
            close,
            in_emphasis: is_emphasis || parent.is_some_and(|frame| frame.in_emphasis),
            in_emphasis_or_strong: is_emphasis
                || is_strong
                || parent.is_some_and(|frame| frame.in_emphasis_or_strong),
        }
    }
}

impl<'a> Printer<'a> {
    fn print(mut self) -> Vec<PrintedLine> {
        let events = self.events;
        let mut frames: Vec<Frame<'a>> = Vec::new();
        let mut skipped = 0;
        for (index, event) in events.iter().enumerate() {
            if index < skipped {
                continue;
            }
            if frames.is_empty() && self.kept.get(index) == Some(&true) {
                skipped = self.partner(index) + 1;
                for event in events.iter().take(skipped).skip(index) {
                    self.print_kept(event);
                }
                continue;
            }
            match event {
                InlineEvent::Text(range) => self.print_text(index, range, &frames),
                InlineEvent::Break(range) => {
                    if slice(self.text, range).starts_with('\\') {
                        self.push("\\");
                    } else {
                        self.push("  ");
                    }
                    self.push_line_ending(range.end - 1, LineEnding::Exact, false);
                }
                InlineEvent::Code(range, size) => self.print_code(range, *size),
                InlineEvent::Opaque(range, kind) => {
                    let ending = if *kind == Opaque::Liquid {
                        LineEnding::Trimmed
                    } else {
                        LineEnding::Exact
                    };
                    self.push_source(range, ending);
                }
                InlineEvent::Image { alt, target, .. } => self.print_image(alt, target),
                InlineEvent::Start(span, _) => {
                    if let Span::Link {
                        text,
                        target: Target::Reference(Reference::Collapsed | Reference::Shortcut),
                    } = span
                    {
                        // The text is the label, so only its whitespace is normalized.
                        self.push("[");
                        self.print_label_text(text);
                        frames.push(Frame::new(span, index, "]", frames.last()));
                        skipped = self.partner(index);
                        continue;
                    }
                    let close = self.print_start(index, span, &frames);
                    frames.push(Frame::new(span, index, close, frames.last()));
                }
                InlineEvent::End(_) => {
                    if let Some(frame) = frames.pop() {
                        self.print_end(&frame);
                    }
                }
            }
        }
        self.lines
    }

    /// Prints an event as the source spells it: no trailing spaces in text, two in a hard line
    /// break, and any other construct unchanged.
    fn print_kept(&mut self, event: &InlineEvent) {
        let range = event.range();
        let InlineEvent::Text(_) = event else {
            let source = slice(self.text, range);
            if let InlineEvent::Break(_) = event {
                self.push(if source.starts_with('\\') { "\\" } else { "  " });
                self.push_line_ending(range.end - 1, LineEnding::Exact, true);
            } else {
                self.push_source(range, LineEnding::Exact);
            }
            return;
        };
        let mut offset = range.start;
        for (index, part) in slice(self.text, range).split('\n').enumerate() {
            if index > 0 {
                // Without the space after it, a backslash would become a hard line break.
                let ends_with_backslash = self.lines.last().is_some_and(|line| {
                    let text = line.text.trim_end_matches([' ', '\t']);
                    !(text.len() - text.trim_end_matches('\\').len()).is_multiple_of(2)
                });
                let ending = if ends_with_backslash {
                    LineEnding::Exact
                } else {
                    LineEnding::Trimmed
                };
                self.push_line_ending(offset - 1, ending, true);
            }
            self.push(part);
            offset += part.len() + 1;
        }
    }

    fn push(&mut self, text: &str) {
        if let Some(line) = self.lines.last_mut() {
            line.text.push_str(text);
        }
    }

    /// Starts a new line for the source line ending at `offset`.
    fn push_line_ending(&mut self, offset: usize, ending: LineEnding, keeps_indent: bool) {
        if ending == LineEnding::Trimmed
            && let Some(line) = self.lines.last_mut()
        {
            let trimmed = line.text.trim_end_matches([' ', '\t']).len();
            line.text.truncate(trimmed);
        }
        self.lines.push(PrintedLine {
            text: String::new(),
            source_line: self.line_ends.partition_point(|&end| end < offset) + 1,
            keeps_indent,
        });
    }

    /// Returns the indentation of the source line that contains `offset`.
    fn indentation_at(&self, offset: usize) -> Indentation {
        let line = self.line_ends.partition_point(|&end| end < offset);
        self.indented.get(line).copied().unwrap_or_default()
    }

    /// Copies a source range, including the indentation of its continuation lines.
    fn push_source(&mut self, range: &Range<usize>, ending: LineEnding) {
        let mut offset = range.start;
        for (index, part) in slice(self.text, range).split('\n').enumerate() {
            if index > 0 {
                let is_break = self.lines.last().is_some_and(|line| {
                    let text = line.text.trim_end_matches([' ', '\t']);
                    let space = line.text.get(text.len()..).unwrap_or("");
                    space.len() >= 2 && !space.contains('\t')
                });
                self.push_line_ending(offset - 1, ending, true);
                // A renderer that does not know the construct reads a hard line break here.
                if is_break
                    && ending == LineEnding::Trimmed
                    && let Some(line) = self.lines.iter_mut().rev().nth(1)
                {
                    line.text.push_str("  ");
                }
            }
            self.push(part);
            offset += part.len() + 1;
        }
    }

    fn print_start(&mut self, index: usize, span: &Span, frames: &[Frame<'_>]) -> &'static str {
        let (open, close) = match span {
            Span::Emphasis { marker } => {
                let style = self.emphasis_style(index, *marker, frames);
                (style, style)
            }
            Span::Strong => ("**", "**"),
            Span::Strikethrough => ("~~", "~~"),
            Span::Link { .. } => ("[", "]"),
        };
        self.push(open);
        close
    }

    fn print_end(&mut self, frame: &Frame<'_>) {
        self.push(frame.close);
        if let Span::Link { target, .. } = frame.span {
            self.print_target(target);
        }
    }

    /// `*` next to a word or inside another emphasis, and `_` elsewhere.
    fn emphasis_style(&self, index: usize, marker: char, frames: &[Frame<'_>]) -> &'static str {
        if let Some(InlineEvent::Opaque(_, Opaque::AutolinkLiteral)) = self.events.get(index + 1) {
            // A delimiter that touches a bare URL decides where the URL ends.
            return if marker == '*' { "*" } else { "_" };
        }
        let in_strong_next_to_word = frames
            .last()
            .is_some_and(|frame| *frame.span == Span::Strong && self.touches_word(frame.start));
        let in_emphasis = frames.last().is_some_and(|frame| frame.in_emphasis);
        if self.touches_word(index) || in_strong_next_to_word || in_emphasis {
            "*"
        } else {
            "_"
        }
    }

    fn partner(&self, index: usize) -> usize {
        self.partners.get(index).copied().unwrap_or(index)
    }

    /// Returns `true` when a word touches the span that starts at `start` from outside.
    fn touches_word(&self, start: usize) -> bool {
        if self.is_verbatim_text {
            return false;
        }
        let word_before = start
            .checked_sub(1)
            .and_then(|previous| self.sentence(previous))
            .and_then(|raw| split_words(raw).pop())
            .is_some_and(|token| token.is_word_at_end());
        let word_after = self
            .sentence(self.partner(start) + 1)
            .and_then(|raw| split_words(raw).into_iter().next())
            .is_some_and(|token| token.is_word_at_start());
        word_before || word_after
    }

    /// Returns the source of the text event at `index`, trimmed as the printer trims it.
    fn sentence(&self, index: usize) -> Option<&'a str> {
        let Some(InlineEvent::Text(range)) = self.events.get(index) else {
            return None;
        };
        let mut raw = slice(self.text, range);
        if self.context == InlineContext::Paragraph {
            let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{c}');
            if index == 0 {
                raw = raw.trim_start_matches(is_space);
            }
            if index + 1 == self.events.len() {
                raw = raw.trim_end_matches(is_space);
            }
        }
        Some(raw)
    }

    fn print_text(&mut self, index: usize, range: &Range<usize>, frames: &[Frame<'_>]) {
        let Some(raw) = self.sentence(index) else {
            return;
        };
        let start = range.start + slice(self.text, range).find(raw).unwrap_or(0);
        if self.is_verbatim_text {
            self.push_source(&(start..start + raw.len()), LineEnding::Trimmed);
            return;
        }

        let in_emphasis = frames
            .last()
            .is_some_and(|frame| frame.in_emphasis_or_strong);
        let opens_emphasis = frames
            .last()
            .is_some_and(|frame| matches!(frame.span, Span::Emphasis { .. } | Span::Strong))
            && matches!(
                index.checked_sub(1).and_then(|i| self.events.get(i)),
                Some(InlineEvent::Start(..))
            );

        let tokens = split_words(raw);
        for (position, token) in tokens.iter().enumerate() {
            let previous = position.checked_sub(1).and_then(|i| tokens.get(i));
            let next = tokens.get(position + 1);
            match token.kind {
                TokenKind::Joint => {}
                TokenKind::Space => self.push(" "),
                TokenKind::Newline => {
                    if joins_lines(previous, next, tokens.get(position + 2)) {
                        self.push(" ");
                    } else {
                        let offset = start + token.offset + token.text.find('\n').unwrap_or(0);
                        self.push_line_ending(offset, LineEnding::Trimmed, false);
                    }
                }
                TokenKind::Word(_) if in_emphasis => {
                    let word = escape_delimiters(
                        token.text,
                        previous.and_then(|token| token.text_for_neighbor().chars().next_back()),
                        next.and_then(|token| token.text_for_neighbor().chars().next()),
                        opens_emphasis && position == 0,
                    );
                    self.push(&word);
                }
                TokenKind::Word(_) => {
                    if is_setext_underline(token.text)
                        && self.indentation_at(start + token.offset) == Indentation::Full
                        && previous.is_some_and(Token::is_newline)
                        && next.is_none_or(Token::is_newline)
                    {
                        // Without its indentation, the line would make the paragraph a heading.
                        self.push("\\");
                    }
                    self.push(token.text);
                }
            }
        }
    }

    fn print_label_text(&mut self, range: &Range<usize>) {
        for token in split_words(slice(self.text, range)) {
            match token.kind {
                TokenKind::Joint => {}
                TokenKind::Space => self.push(" "),
                TokenKind::Newline => {
                    let offset = token.text.find('\n').unwrap_or(0);
                    let offset = range.start + token.offset + offset;
                    self.push_line_ending(offset, LineEnding::Trimmed, false);
                }
                TokenKind::Word(_) => self.push(token.text),
            }
        }
    }

    fn print_code(&mut self, range: &Range<usize>, size: usize) {
        let mut content = range.start + size..range.end - size;
        let raw = slice(self.text, &content);
        let is_edge = |ch: char| matches!(ch, ' ' | '\n');
        let is_padded = raw.len() > 1
            && raw.starts_with(is_edge)
            && raw.ends_with(is_edge)
            && raw.contains(|ch| !is_edge(ch));
        // The indentation of a line belongs to the code. Where it would become an edge of the code,
        // the padding stays, so that the edge does not move.
        let is_edge_indented = (raw.starts_with('\n')
            && self.indentation_at(content.start + 1) != Indentation::None)
            || (raw.ends_with('\n') && self.indentation_at(content.end) != Indentation::None);
        if is_padded && is_edge_indented {
            self.push_source(range, LineEnding::Exact);
            return;
        }
        if is_padded {
            content = content.start + 1..content.end - 1;
        }
        let code = slice(self.text, &content);

        let delimiter = "`".repeat(unused_backtick_run(code));
        let needs_padding = code.starts_with('`')
            || code.ends_with('`')
            || (code.starts_with(is_edge)
                && code.ends_with(is_edge)
                && code.contains(|ch| !is_edge(ch)));
        let padding = if needs_padding { " " } else { "" };
        self.push(&delimiter);
        self.push(padding);
        self.push_source(&content, LineEnding::Exact);
        self.push(padding);
        self.push(&delimiter);
    }

    fn print_image(&mut self, alt: &Range<usize>, target: &Target) {
        self.push("![");
        if let Target::Reference(Reference::Collapsed | Reference::Shortcut) = target {
            self.push(&print_label(slice(self.text, alt)));
        } else {
            self.push_source(alt, LineEnding::Exact);
        }
        self.push("]");
        self.print_target(target);
    }

    fn print_target(&mut self, target: &Target) {
        match target {
            Target::Resource(resource) => {
                self.push("(");
                self.push(&print_url(&resource.url, false));
                if let Some(title) = resource
                    .title
                    .as_ref()
                    .filter(|title| !title.value.is_empty())
                {
                    self.push(" ");
                    self.push_title(&title.value, &title.span);
                }
                self.push(")");
            }
            Target::Reference(Reference::Full(label)) => {
                let label = print_label(slice(self.text, label));
                self.push(&format!("[{label}]"));
            }
            Target::Reference(Reference::Collapsed) => self.push("[]"),
            Target::Reference(Reference::Shortcut) => {}
        }
    }

    /// Prints a title, whose lines correspond to the lines of its source range.
    fn push_title(&mut self, title: &str, span: &Range<usize>) {
        let mut offset = span.start;
        for (index, part) in print_title(title).split('\n').enumerate() {
            if index > 0 {
                let rest = slice(self.text, &(offset..span.end));
                offset += rest.find('\n').unwrap_or(0);
                self.push_line_ending(offset, LineEnding::Exact, false);
                offset += 1;
            }
            self.push(part);
        }
    }
}

/// Returns the shortest backtick run length that does not occur in `code`.
fn unused_backtick_run(code: &str) -> usize {
    let mut used = std::collections::HashSet::new();
    let mut pos = 0;
    while let Some(offset) = code.get(pos..).and_then(|rest| rest.find('`')) {
        let run = run_length(code, pos + offset, b'`');
        used.insert(run);
        pos += offset + run;
    }
    (1..).find(|run| !used.contains(run)).unwrap_or(1)
}

fn is_setext_underline(word: &str) -> bool {
    !word.is_empty() && (word.bytes().all(|b| b == b'=') || word.bytes().all(|b| b == b'-'))
}

/// Returns `true` when the reference joins two lines with a space, because the word after the
/// line ending would start a block at the beginning of a line.
fn joins_lines(
    previous: Option<&Token<'_>>,
    next: Option<&Token<'_>>,
    after: Option<&Token<'_>>,
) -> bool {
    let Some(next) = next else {
        return false;
    };
    let word = next.text;
    let is_block_marker = word.starts_with('>')
        || matches!(word, "*" | "+" | "-")
        || ((1..=6).contains(&word.len()) && word.bytes().all(|b| b == b'#'))
        || word
            .strip_suffix(['.', ')'])
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
    let is_escaped_underline = word == "-" && after.is_none_or(Token::is_newline);
    is_block_marker
        && !is_escaped_underline
        && after.is_none_or(|token| token.kind != TokenKind::Joint)
        && !next.is_chinese_or_japanese()
        && !previous.is_some_and(Token::is_chinese_or_japanese)
}

/// Escapes the runs of `*` and `_` in a word that could open or close emphasis.
fn escape_delimiters(
    word: &str,
    before: Option<char>,
    after: Option<char>,
    opens_emphasis: bool,
) -> String {
    let escaped_start;
    let word = if opens_emphasis && word.starts_with(['*', '_']) {
        escaped_start = format!("\\{word}");
        escaped_start.as_str()
    } else {
        word
    };

    let is_marker = |ch: char| matches!(ch, '*' | '_');
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(ch) = rest.chars().next() {
        // One preceding character (or a run of backslashes), the delimiter run, and one following
        // character are consumed together, as the reference does.
        let preceding_len = if ch == '\\' {
            run_length(rest, 0, b'\\')
        } else if out.is_empty() && is_marker(ch) {
            0
        } else {
            ch.len_utf8()
        };
        let (preceding, tail) = rest.split_at_checked(preceding_len).unwrap_or((rest, ""));
        let Some(marker) = tail.chars().next().filter(|&next| is_marker(next)) else {
            out.push(ch);
            rest = rest.get(ch.len_utf8()..).unwrap_or("");
            continue;
        };
        let run_len = tail.len() - tail.trim_start_matches(marker).len();
        let (run, tail) = tail.split_at_checked(run_len).unwrap_or((tail, ""));
        let following = tail.chars().next();

        let is_escaped = preceding.starts_with('\\') && preceding.len() % 2 == 1;
        out.push_str(preceding);
        if !is_escaped
            && can_open_or_close(
                preceding.chars().next_back().or(before),
                marker,
                following.or(after),
            )
        {
            out.push('\\');
        }
        out.push_str(run);
        out.extend(following);
        rest = tail
            .get(following.map_or(0, char::len_utf8)..)
            .unwrap_or("");
    }
    out
}

/// Applies the flanking rules of CommonMark Section 6.2 with the character classes of the
/// reference. An unknown neighbor means that the run cannot be judged, so it stays as written.
fn can_open_or_close(before: Option<char>, marker: char, after: Option<char>) -> bool {
    let (Some(before), Some(after)) = (before, after) else {
        return false;
    };
    let (space_before, space_after) = (is_separator(before), is_separator(after));
    let (punct_before, punct_after) = (is_punctuation(before), is_punctuation(after));
    let left = !space_after && (!punct_after || space_before || punct_before);
    let right = !space_before && (!punct_before || space_after || punct_after);
    if marker == '*' {
        left || right
    } else if left {
        !right || punct_before
    } else {
        right
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Word(WordKind),
    /// Spaces and tabs.
    Space,
    /// Whitespace that contains a line ending.
    Newline,
    /// Boundary between two words that no whitespace separates.
    Joint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordKind {
    Other,
    /// Chinese or Japanese letter.
    ChineseOrJapanese,
    Korean,
    CjkPunctuation,
}

/// A word or a separator of a text, as the reference splits it.
#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    kind: TokenKind,
    text: &'a str,
    /// Byte offset in the split text.
    offset: usize,
}

impl<'a> Token<'a> {
    fn is_newline(&self) -> bool {
        self.kind == TokenKind::Newline
    }

    fn is_chinese_or_japanese(&self) -> bool {
        matches!(
            self.kind,
            TokenKind::Word(WordKind::ChineseOrJapanese | WordKind::CjkPunctuation)
        )
    }

    /// Text that a neighboring delimiter run sees: whitespace counts as one character.
    fn text_for_neighbor(&self) -> &'a str {
        match self.kind {
            TokenKind::Space => " ",
            TokenKind::Newline => "\n",
            TokenKind::Joint => "",
            TokenKind::Word(_) => self.text,
        }
    }

    fn is_word_at_end(&self) -> bool {
        let TokenKind::Word(kind) = self.kind else {
            return false;
        };
        kind != WordKind::CjkPunctuation
            && self
                .text
                .chars()
                .next_back()
                .is_some_and(|ch| !is_punctuation(ch) && !is_separator(ch))
    }

    fn is_word_at_start(&self) -> bool {
        matches!(self.kind, TokenKind::Word(_))
            && self
                .text
                .chars()
                .next()
                .is_some_and(|ch| !is_punctuation(ch) && !is_separator(ch))
    }
}

/// Splits text into words and separators. Each CJK character is a word of its own.
fn split_words(text: &str) -> Vec<Token<'_>> {
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut offset = 0;
    while let Some(ch) = text.get(offset..).and_then(|rest| rest.chars().next()) {
        let rest = text.get(offset..).unwrap_or("");
        let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n');
        let (kind, len) = if is_space(ch) {
            let len = rest.len() - rest.trim_start_matches(is_space).len();
            let has_newline = rest.get(..len).is_some_and(|space| space.contains('\n'));
            let kind = if has_newline {
                TokenKind::Newline
            } else {
                TokenKind::Space
            };
            (kind, len)
        } else if is_cjk(ch) {
            let kind = if is_punctuation(ch) {
                WordKind::CjkPunctuation
            } else if is_hangul(ch) {
                WordKind::Korean
            } else {
                WordKind::ChineseOrJapanese
            };
            let selector = rest
                .chars()
                .nth(1)
                .filter(|&next| is_variation_selector(next));
            let len = ch.len_utf8() + selector.map_or(0, char::len_utf8);
            (TokenKind::Word(kind), len)
        } else {
            let end = rest.find(|ch| is_space(ch) || is_cjk(ch));
            (TokenKind::Word(WordKind::Other), end.unwrap_or(rest.len()))
        };

        let word = rest.get(..len).unwrap_or(rest);
        if let Some(last) = tokens.last()
            && needs_joint(last, kind, word)
        {
            tokens.push(Token {
                kind: TokenKind::Joint,
                text: "",
                offset,
            });
        }
        tokens.push(Token {
            kind,
            text: word,
            offset,
        });
        offset += len.max(1);
    }
    tokens
}

fn needs_joint(last: &Token<'_>, kind: TokenKind, word: &str) -> bool {
    let (TokenKind::Word(left), TokenKind::Word(right)) = (last.kind, kind) else {
        return false;
    };
    !matches!(
        (left, right),
        (WordKind::Other, WordKind::CjkPunctuation) | (WordKind::CjkPunctuation, WordKind::Other)
    ) && !last.text.contains('\u{3000}')
        && !word.contains('\u{3000}')
}

/// Returns a description of the rendered content that does not depend on its spelling, to check
/// that printing keeps the meaning.
pub(super) fn meaning(text: &str, events: &[InlineEvent]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut targets = Vec::new();
    for event in events {
        match event {
            InlineEvent::Text(range) => push_unescaped(&mut out, slice(text, range)),
            InlineEvent::Break(_) => out.push_str("\u{1}break\u{2}"),
            InlineEvent::Code(range, size) => {
                let raw = slice(text, &(range.start + size..range.end - size)).replace('\n', " ");
                let is_padded = raw.len() > 1
                    && raw.starts_with(' ')
                    && raw.ends_with(' ')
                    && raw.contains(|ch| ch != ' ');
                let code = if is_padded {
                    raw.get(1..raw.len() - 1).unwrap_or("")
                } else {
                    &raw
                };
                out.push_str(&format!("\u{1}code {code}\u{2}"));
            }
            InlineEvent::Opaque(range, _) => {
                let raw = slice(text, range);
                let lines: Vec<&str> = raw.lines().map(str::trim_end).collect();
                out.push_str(&format!("\u{1}source {}\u{2}", lines.join("\n")));
            }
            InlineEvent::Image { alt, target, .. } => {
                let alt = slice(text, alt);
                let target = describe_target(text, alt, target);
                let alt = collapse_whitespace(alt);
                out.push_str(&format!("\u{1}image {alt}\u{1}{target}\u{2}"));
            }
            InlineEvent::Start(span, _) => {
                let (name, target) = match span {
                    Span::Emphasis { .. } => ("em", String::new()),
                    Span::Strong => ("strong", String::new()),
                    Span::Strikethrough => ("del", String::new()),
                    Span::Link {
                        text: label,
                        target,
                    } => ("link", describe_target(text, slice(text, label), target)),
                };
                targets.push(target);
                out.push_str(&format!("\u{1}{name}\u{2}"));
            }
            InlineEvent::End(_) => {
                let target = targets.pop().unwrap_or_default();
                out.push_str(&format!("\u{1}end {target}\u{2}"));
            }
        }
    }
    out
}

fn push_unescaped(out: &mut String, raw: &str) {
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next_if(char::is_ascii_punctuation) {
                Some(escaped) => out.push(escaped),
                None => out.push(ch),
            },
            ' ' | '\t' | '\n' if out.ends_with(' ') => {}
            ' ' | '\t' | '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
}

fn describe_target(text: &str, content: &str, target: &Target) -> String {
    match target {
        Target::Resource(resource) => {
            let title = resource.title.as_ref().map_or("", |title| &title.value);
            format!("{}\u{1}{title}", resource.url)
        }
        Target::Reference(Reference::Full(label)) => normalize_label(slice(text, label)),
        Target::Reference(Reference::Collapsed | Reference::Shortcut) => normalize_label(content),
    }
}
