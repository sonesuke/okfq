//! Pure deterministic Markdown body normalization and Unicode UAX #11 East-Asian-width-aware GFM
//! table formatting for in-memory OKF v0.3 documents.
//!
//! Body normalization (`docs/behaviors/format.md`, `REQ-FMT-03`) emits inline content and link
//! reference definitions as the reference formatter Prettier 3.10.3 emits them, enforces LF line
//! endings, allows at most one consecutive blank line between blocks, normalizes top-level ATX
//! headings (`# Heading`) with consistent surrounding blank lines, and ensures a single trailing
//! newline at EOF. Fenced and indented code blocks (including `# Computation` blocks per `SPEC.md`
//! Section 10.3), HTML blocks, original unordered/ordered list markers (`-`, `*`, `+`, `1.`), and
//! container prefixes are preserved verbatim.
//!
//! The body is processed in two layers. `blocks` finds the lines that hold each construct, and
//! this module emits the blocks line by line. For each paragraph, heading, table cell, and
//! definition it calls `format_inline`, which parses the content (`inline`), prints it
//! (`print`), and keeps the source spelling where the printed one would read differently.
//!
//! GFM pipe tables are aligned by monospace display width using Unicode UAX #11 standard East
//! Asian Width (`Wide (W)` and `Fullwidth (F)` = 2 columns; ASCII, half-width, and `Ambiguous (A)`
//! such as U+00A7 section sign and U+2014 em dash = 1 column), respecting alignment markers
//! (`---`, `:---`, `:---:`, `---:`), emitting valid delimiter rows matching column widths with at
//! least 3 dashes, avoiding cell splits on escaped pipes (`\|`) or pipes inside inline code spans
//! (including multi-backtick spans), and padding short rows to the header column count.

mod blocks;
mod chars;
mod inline;
mod link;
mod print;

use core::iter::repeat_n;

use unicode_width::UnicodeWidthStr;

use blocks::{AtxHeading, Leaf, LeafKind, LineIndex, Structure, is_blank_line, parse_atx_heading};
use inline::{InlineEvent, Labels, parse_inline};
use link::{normalize_label, parse_definition, print_definition, same_resource};
use print::{InlineContext, PrintedLine, meaning, print_inline};

/// Minimum number of `-` characters emitted in any formatted GFM table delimiter cell.
const MIN_DELIMITER_DASHES: usize = 3;

/// Column alignment declared by a GFM table delimiter row cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColumnAlignment {
    /// `---` (no colons; left-aligned text).
    Default,
    /// `:---` (left-aligned text).
    Left,
    /// `---:` (right-aligned text).
    Right,
    /// `:---:` (center-aligned text).
    Center,
}

impl ColumnAlignment {
    /// Parses a trimmed delimiter cell (`-`+, optionally wrapped with leading/trailing `:`).
    fn parse(cell: &str) -> Option<Self> {
        let text = trim_md_spaces(cell);
        let left = text.starts_with(':');
        let without_left = text.strip_prefix(':').unwrap_or(text);
        let right = without_left.ends_with(':');
        let dashes = without_left.strip_suffix(':').unwrap_or(without_left);
        if dashes.is_empty() || !dashes.bytes().all(|byte| byte == b'-') {
            return None;
        }
        Some(match (left, right) {
            (false, false) => Self::Default,
            (true, false) => Self::Left,
            (false, true) => Self::Right,
            (true, true) => Self::Center,
        })
    }

    /// Minimum display width keeping at least [`MIN_DELIMITER_DASHES`] dashes plus any colons.
    const fn min_width(self) -> usize {
        match self {
            Self::Default => MIN_DELIMITER_DASHES,
            Self::Left | Self::Right => MIN_DELIMITER_DASHES + 1,
            Self::Center => MIN_DELIMITER_DASHES + 2,
        }
    }

    /// Renders a delimiter cell whose display width equals `width` (with at least 3 dashes).
    fn render_delimiter(self, width: usize) -> String {
        let clamped = width.max(self.min_width());
        match self {
            Self::Default => "-".repeat(clamped),
            Self::Left => format!(":{}", "-".repeat(clamped.saturating_sub(1))),
            Self::Right => format!("{}:", "-".repeat(clamped.saturating_sub(1))),
            Self::Center => format!(":{}:", "-".repeat(clamped.saturating_sub(2))),
        }
    }

    /// Pads `content` with ASCII spaces to `width` columns according to this alignment.
    fn pad(self, content: &str, width: usize) -> String {
        let padding = width.saturating_sub(display_width(content));
        let (left, right) = match self {
            Self::Default | Self::Left => (0, padding),
            Self::Right => (padding, 0),
            Self::Center => {
                let left = padding / 2;
                (left, padding.saturating_sub(left))
            }
        };
        let mut out = String::with_capacity(content.len().saturating_add(padding));
        out.extend(repeat_n(' ', left));
        out.push_str(content);
        out.extend(repeat_n(' ', right));
        out
    }
}

/// Returns the display width of `text` in monospace columns using Unicode UAX #11 standard East
/// Asian Width: `Wide (W)` and `Fullwidth (F)` characters count as 2 columns; ASCII printable
/// characters, half-width characters, and `Ambiguous (A)` characters (such as U+00A7 section sign
/// and U+2014 em dash) count as 1 column.
#[must_use]
pub fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Applies Markdown body normalization and UAX #11 GFM table alignment to `body` and returns the
/// formatted text (`docs/behaviors/format.md`, `REQ-FMT-03`).
///
/// - Emits inline content (emphasis, code spans, links, images, hard line breaks, and whitespace)
///   and link reference definitions in the spelling of the reference formatter.
/// - Enforces LF (`\n`) line endings, trims trailing ASCII spaces/tabs that do not form a hard line
///   break outside fenced/indented code blocks and HTML blocks, collapses multiple consecutive
///   blank lines between blocks to a single blank line, strips leading/trailing blank lines, and
///   ensures a single trailing `\n` at EOF for non-empty bodies.
/// - Normalizes top-level ATX headings to `# Heading` (single space, no closing `#` sequence) with
///   consistent single blank lines before and after.
/// - Aligns GFM pipe tables by Unicode UAX #11 display width, preserving alignment markers,
///   escaped pipes (`\|`) and pipes inside single- and multi-backtick code spans, and padding short
///   rows to header column count.
/// - Preserves fenced and indented code blocks (including `# Computation` blocks), HTML blocks,
///   math and Liquid blocks, and original unordered/ordered list markers (`-`, `*`, `+`, `1.`).
///
/// Strictly deterministic and idempotent:
/// `format_markdown_body(&format_markdown_body(body)) == format_markdown_body(body)`.
#[must_use]
pub fn format_markdown_body(body: &str) -> String {
    if body.is_empty() {
        return String::new();
    }

    let normalized = normalize_line_endings(body);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let index = LineIndex::new(&normalized);
    let structure = Structure::analyze(&normalized, &index);
    let document = Document {
        lines: &lines,
        index: &index,
        structure: &structure,
    };

    let mut emitter = Emitter::default();
    let mut line_number = 0usize;

    while let Some(&raw_line) = lines.get(line_number) {
        if structure.is_opaque(line_number) {
            emitter.push_verbatim(trim_end_md_spaces(raw_line));
            line_number = line_number.saturating_add(1);
            continue;
        }

        if structure.is_verbatim(line_number) {
            emitter.push_verbatim(raw_line);
            line_number = line_number.saturating_add(1);
            continue;
        }

        if let Some((formatted_lines, end_line)) = document.format_definition(line_number) {
            for line in formatted_lines {
                emitter.push_line(line);
            }
            line_number = end_line.saturating_add(1);
            continue;
        }

        let leaf = structure.leaf_at(line_number);
        if let Some(leaf) = leaf
            && leaf.kind == LeafKind::AtxHeading
            && let Some(heading) = document.format_atx_heading(leaf)
        {
            if structure.is_in_container(line_number) {
                emitter.push_line(heading);
            } else {
                emitter.require_blank_before();
                emitter.push_line(heading);
                emitter.require_blank_after();
            }
            line_number = line_number.saturating_add(1);
            continue;
        }

        if let Some((formatted_rows, end_line)) = document.try_format_table(line_number) {
            for row in formatted_rows {
                emitter.push_line(row);
            }
            line_number = end_line.saturating_add(1);
            continue;
        }

        if let Some(leaf) = leaf {
            let (formatted_lines, end_line) = document.format_leaf(leaf, line_number);
            for line in formatted_lines {
                emitter.push_line(line);
            }
            line_number = end_line.saturating_add(1);
            continue;
        }

        emitter.push_line(trim_end_md_spaces(raw_line).to_owned());
        line_number = line_number.saturating_add(1);
    }

    emitter.finish()
}

/// Returns `true` when two table lines hold the same cells, so that they differ only in the table
/// layout. Empty cells at the end are ignored, because the layout pads short rows with them.
pub(crate) fn have_same_cells(left: &str, right: &str) -> bool {
    let cells = |line| {
        let mut cells = split_table_row(line).cells;
        while cells.last().is_some_and(|cell| cell.is_empty()) {
            cells.pop();
        }
        cells
    };
    let (left, right) = (cells(left), cells(right));
    left.len() == right.len()
        && left.iter().zip(&right).all(|(left, right)| {
            let alignment = ColumnAlignment::parse(left);
            left == right || (alignment.is_some() && alignment == ColumnAlignment::parse(right))
        })
}

/// Returns `true` when two lines are ATX headings with the same content, so that they differ only
/// in the spacing and in the closing `#` sequence.
pub(crate) fn have_same_heading_content(left: &str, right: &str) -> bool {
    let content = |line: &'_ str| {
        parse_atx_heading(line.trim_start_matches(' ')).map(|heading| heading.content.to_owned())
    };
    content(left).is_some_and(|heading| content(right).as_ref() == Some(&heading))
}

/// Formats inline content whose lines are joined with `\n` and carry no indentation. `indented`
/// tells for each line whether the source indents it.
///
/// The printed text is used only when it parses to the same content, prints to itself, and
/// `is_stable` accepts it as the same block. The reference breaks one of these conditions for a few
/// inputs (such as an indented `***` line inside a paragraph, which it turns into a thematic
/// break); there, the source spelling is kept and only trailing spaces are normalized.
fn format_inline(
    text: &str,
    labels: &Labels,
    context: InlineContext,
    indented: &[bool],
    is_stable: impl Fn(&str) -> bool,
) -> Vec<PrintedLine> {
    let events = parse_inline(text, labels);
    let printed = print_inline(text, &events, context, indented);
    let output = join_lines(&printed);
    if output == text && !indented.contains(&true) {
        return printed;
    }

    let reparsed = parse_inline(&output, labels);
    let still_indented: Vec<bool> = printed
        .iter()
        .map(|line| line.keeps_indent && indented.get(line.source_line) == Some(&true))
        .collect();
    let reprinted = print_inline(&output, &reparsed, context, &still_indented);
    let is_faithful = meaning(&output, &reparsed) == meaning(text, &events)
        && join_lines(&reprinted) == output
        && is_stable(&output);
    if is_faithful {
        printed
    } else {
        keep_source_spelling(text, &events)
    }
}

fn join_lines(lines: &[PrintedLine]) -> String {
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    texts.join("\n")
}

/// Normalizes only the trailing spaces of each line: none in text, two in a hard line break, and
/// as written inside other constructs.
fn keep_source_spelling(text: &str, events: &[InlineEvent]) -> Vec<PrintedLine> {
    let line_count = text.matches('\n').count().saturating_add(1);
    let mut events = events.iter().peekable();
    let mut offset = 0usize;
    text.split('\n')
        .enumerate()
        .map(|(source_line, line)| {
            let line_end = offset.saturating_add(line.len());
            offset = line_end.saturating_add(1);
            let range_of = |event: &InlineEvent| match event {
                InlineEvent::Text(range)
                | InlineEvent::Break(range)
                | InlineEvent::Code(range, _)
                | InlineEvent::Opaque(range, _) => Some(range.clone()),
                InlineEvent::Image { span, .. } => Some(span.clone()),
                InlineEvent::Start(_) | InlineEvent::End => None,
            };
            while events
                .next_if(|event| range_of(event).is_none_or(|range| range.end <= line_end))
                .is_some()
            {}
            let covering = events
                .peek()
                .filter(|event| range_of(event).is_some_and(|range| range.start <= line_end));
            let trimmed = trim_end_md_spaces(line);
            let text = match covering {
                _ if source_line.saturating_add(1) == line_count => trimmed.to_owned(),
                Some(InlineEvent::Break(range)) if range.len() > 2 => format!("{trimmed}  "),
                Some(InlineEvent::Text(_)) if is_open_escape(trimmed) => line.to_owned(),
                Some(InlineEvent::Text(_)) => trimmed.to_owned(),
                _ => line.to_owned(),
            };
            PrintedLine {
                text,
                source_line,
                keeps_indent: true,
            }
        })
        .collect()
}

/// Returns `true` when `line` ends with a backslash that would escape the line ending.
fn is_open_escape(line: &str) -> bool {
    let backslashes = line.len() - line.trim_end_matches('\\').len();
    !backslashes.is_multiple_of(2)
}

/// Returns `true` when `text` parses as one block of `kind` that contains every line, except for
/// the underline of a setext heading.
fn is_single_block(text: &str, kind: LeafKind) -> bool {
    let index = LineIndex::new(text);
    let structure = Structure::analyze(text, &index);
    let lines: Vec<&str> = text.split('\n').collect();
    let document = Document {
        lines: &lines,
        index: &index,
        structure: &structure,
    };
    let underline = usize::from(kind == LeafKind::SetextHeading);
    let last = lines.len().saturating_sub(1).saturating_sub(underline);
    structure.leaf_at(0).is_some_and(|leaf| {
        leaf.kind == kind
            && leaf.last == last
            && leaf.start == 0
            && !structure.is_in_container(0)
            && (0..=last)
                .all(|line| !structure.is_opaque(line) && document.try_format_table(line).is_none())
    })
}

/// A body with its block structure.
struct Document<'a> {
    lines: &'a [&'a str],
    index: &'a LineIndex,
    structure: &'a Structure,
}

/// Content of consecutive lines, separated from their container prefixes and indentation.
struct Content<'a> {
    /// Lines joined with `\n`.
    text: String,
    /// Container prefix that each line is emitted with.
    prefixes: Vec<&'a str>,
    /// Indentation of each line, which is emitted only inside constructs copied as written.
    indents: Vec<&'a str>,
    /// Whether each line is indented further than the block: outside containers, whether it has
    /// any indentation, and inside, whether its prefix is longer than that of the first line.
    indented: Vec<bool>,
}

impl Content<'_> {
    /// Joins printed lines with the prefixes of the source lines they come from.
    fn compose(&self, printed: Vec<PrintedLine>) -> Vec<String> {
        printed
            .into_iter()
            .map(|line| {
                let part = |parts: &[&str]| -> String {
                    parts
                        .get(line.source_line)
                        .copied()
                        .unwrap_or("")
                        .to_owned()
                };
                let mut out = part(&self.prefixes);
                if line.keeps_indent {
                    out.push_str(&part(&self.indents));
                }
                out.push_str(&line.text);
                out
            })
            .collect()
    }
}

impl<'a> Document<'a> {
    fn labels(&self) -> &'a Labels {
        self.structure.labels()
    }

    /// Collects the content of the lines `first..=last`. `start` is the offset of the content in
    /// the first line, when a block starts there.
    fn content(&self, first: usize, last: usize, start: Option<usize>) -> Content<'a> {
        let mut content = Content {
            text: String::new(),
            prefixes: Vec::new(),
            indents: Vec::new(),
            indented: Vec::new(),
        };
        for line_number in first..=last {
            let line = self.lines.get(line_number).copied().unwrap_or("");
            let line_start = self.index.line_start(line_number).unwrap_or(0);
            let split = match start {
                Some(start) if line_number == first => start.saturating_sub(line_start),
                _ => self.structure.prefix_len(self.index, line, line_number),
            };
            let (before, text) = line.split_at_checked(split).unwrap_or(("", line));
            let text_start = text.trim_start_matches([' ', '\t']);
            let (prefix, indent) = if self.structure.is_in_container(line_number) {
                (before, "")
            } else {
                ("", before)
            };
            if line_number > first {
                content.text.push('\n');
            }
            content.text.push_str(text_start);
            let block_prefix = content.prefixes.first().copied().unwrap_or(prefix);
            content
                .indented
                .push(prefix.len() > block_prefix.len() || !indent.is_empty());
            content.prefixes.push(prefix);
            content.indents.push(indent);
        }
        content
    }

    /// Formats the link reference definition that starts on `line_number` and returns its lines and
    /// its last source line.
    fn format_definition(&self, line_number: usize) -> Option<(Vec<String>, usize)> {
        let block = self.structure.definition_at(line_number)?;
        let content = self.content(block.first, block.last, Some(block.start));
        let (definition, _) = parse_definition(&content.text, 0)?;
        let printed = print_definition(&definition);

        let is_same = parse_definition(&printed, 0).is_some_and(|(reparsed, end)| {
            end == printed.len()
                && normalize_label(&reparsed.label) == normalize_label(&definition.label)
                && same_resource(&reparsed.resource, &definition.resource)
                && print_definition(&reparsed) == printed
        });
        let lines = if is_same {
            // Only a title can span lines, and it ends on the last source line.
            let count = printed.matches('\n').count();
            printed
                .split('\n')
                .enumerate()
                .map(|(index, text)| PrintedLine {
                    text: text.to_owned(),
                    source_line: if index == 0 {
                        0
                    } else {
                        (block.last - block.first).saturating_sub(count - index)
                    },
                    keeps_indent: false,
                })
                .collect()
        } else {
            keep_source_spelling(&content.text, &[])
        };
        Some((content.compose(lines), block.last))
    }

    /// Formats an ATX heading: `# Heading` at the top level. Inside a container, only its inline
    /// content changes.
    fn format_atx_heading(&self, leaf: &Leaf) -> Option<String> {
        let line = self.lines.get(leaf.first)?;
        let line_start = self.index.line_start(leaf.first)?;
        let (before, source) = line.split_at_checked(leaf.start.saturating_sub(line_start))?;
        let heading = parse_atx_heading(source)?;
        let printed = join_lines(&format_inline(
            heading.content,
            self.labels(),
            InlineContext::Heading,
            &[],
            |output| {
                let source = format!("# {output}");
                is_single_block(&source, LeafKind::AtxHeading)
                    && parse_atx_heading(&source).is_some_and(|heading| heading.content == output)
            },
        ));

        if self.structure.is_in_container(leaf.first) {
            let AtxHeading {
                opening, closing, ..
            } = heading;
            let out = format!("{before}{opening}{printed}{closing}");
            return Some(trim_end_md_spaces(&out).to_owned());
        }
        let mut out = "#".repeat(heading.level);
        if !printed.is_empty() {
            out.push(' ');
            out.push_str(&printed);
        }
        if parse_atx_heading(&out).is_none_or(|reparsed| reparsed.content != printed) {
            // The content ends with a `#` run that reads as a closing sequence.
            out.push_str(" #");
        }
        Some(out)
    }

    /// Formats the lines of `leaf` from `line_number` up to the end of the leaf or the next table,
    /// and returns them with the last source line that they cover.
    fn format_leaf(&self, leaf: &Leaf, line_number: usize) -> (Vec<String>, usize) {
        let mut last = line_number;
        while last < leaf.last && self.try_format_table(last.saturating_add(1)).is_none() {
            last = last.saturating_add(1);
        }
        let start = (line_number == leaf.first).then_some(leaf.start);
        let content = self.content(line_number, last, start);

        if leaf.kind == LeafKind::TableRow {
            let row = format_row_in_place(trim_md_spaces(&content.text), self.labels());
            let prefix = content.prefixes.first().copied().unwrap_or("");
            return (vec![format!("{prefix}{row}")], last);
        }

        let (marker_len, marker) = match leaf.kind {
            LeafKind::Paragraph if leaf.starts_item && start.is_some() => {
                split_task_marker(&content.text)
            }
            _ => (0, ""),
        };
        let text = trim_end_md_spaces(content.text.get(marker_len..).unwrap_or(""));
        let context = if leaf.kind == LeafKind::SetextHeading {
            InlineContext::Heading
        } else {
            InlineContext::Paragraph
        };
        let mut printed = format_inline(
            text,
            self.labels(),
            context,
            &content.indented,
            |output| match leaf.kind {
                LeafKind::SetextHeading => {
                    is_single_block(&format!("{output}\n==="), LeafKind::SetextHeading)
                }
                _ => is_single_block(&format!("{marker}{output}"), LeafKind::Paragraph),
            },
        );
        if let Some(first) = printed.first_mut() {
            first.text.insert_str(0, marker);
        }
        (content.compose(printed), last)
    }

    /// Extracts the emitted line prefix and remaining row content for a candidate table line.
    ///
    /// Top-level tables allow `0..=3` leading spaces and normalize them to `""`. Tables inside
    /// containers (lists, blockquotes, footnotes) preserve their leading container prefix.
    fn split_table_line_prefix(&self, line_number: usize) -> Option<(&'a str, &'a str)> {
        let line = trim_end_md_spaces(self.lines.get(line_number)?);
        if self.structure.is_in_container(line_number) {
            return line.split_at_checked(self.structure.prefix_len(self.index, line, line_number));
        }
        let without_spaces = line.trim_start_matches(' ');
        let leading_spaces = line.len().saturating_sub(without_spaces.len());
        (leading_spaces <= 3).then_some(("", without_spaces))
    }

    /// Attempts to parse and format a GFM pipe table starting at `header_line`.
    ///
    /// Returns `Some((formatted_lines, last_line_inclusive))` when `header_line` and
    /// `header_line + 1` form a valid GFM pipe table header + delimiter pair.
    fn try_format_table(&self, header_line: usize) -> Option<(Vec<String>, usize)> {
        let structure = self.structure;
        let delimiter_line = header_line.saturating_add(1);

        if structure.is_copied(header_line) || structure.is_copied(delimiter_line) {
            return None;
        }

        let in_container = structure.is_in_container(header_line);
        let (prefix, header_body) = self.split_table_line_prefix(header_line)?;
        let (delim_prefix, delimiter_body) = self.split_table_line_prefix(delimiter_line)?;

        if in_container && !prefixes_compatible(prefix, delim_prefix) {
            return None;
        }

        if is_blank_line(header_body)
            || is_blank_line(delimiter_body)
            || starts_non_table_block(header_body)
        {
            return None;
        }

        let header = split_table_row(header_body);
        let delimiter = split_table_row(delimiter_body);

        if !header.has_pipe
            || !delimiter.has_pipe
            || header.cells.is_empty()
            || header.cells.len() != delimiter.cells.len()
        {
            return None;
        }

        let alignments: Vec<ColumnAlignment> = delimiter
            .cells
            .iter()
            .map(|cell| ColumnAlignment::parse(cell))
            .collect::<Option<Vec<_>>>()?;

        let mut body_rows: Vec<Vec<&str>> = Vec::new();
        let mut last_line = delimiter_line;
        let mut next_line = delimiter_line.saturating_add(1);

        while next_line < self.lines.len() {
            if structure.is_copied(next_line)
                || structure
                    .leaf_at(next_line)
                    .is_some_and(|leaf| leaf.kind == LeafKind::AtxHeading)
            {
                break;
            }

            let Some((row_prefix, row_body)) = self.split_table_line_prefix(next_line) else {
                break;
            };

            if in_container && !prefixes_compatible(prefix, row_prefix) {
                break;
            }

            if is_blank_line(row_body) || starts_non_table_block(row_body) {
                break;
            }

            let parsed = split_table_row(row_body);
            if !parsed.has_pipe {
                break;
            }

            body_rows.push(parsed.cells);
            last_line = next_line;
            next_line = next_line.saturating_add(1);
        }

        let format_cells = |cells: &[&str]| -> Vec<String> {
            cells
                .iter()
                .map(|cell| format_cell(cell, self.labels()))
                .collect()
        };
        let header_cells = format_cells(&header.cells);
        let body_rows: Vec<Vec<String>> = body_rows.iter().map(|row| format_cells(row)).collect();
        let formatted = render_table(prefix, &header_cells, &alignments, &body_rows);
        Some((formatted, last_line))
    }
}

/// Splits a task list marker (`[ ] ` or `[x] `) from the text of a list item and returns the length
/// of its source and its normalized spacing.
fn split_task_marker(text: &str) -> (usize, &'static str) {
    for (source, printed) in [("[ ]", "[ ] "), ("[x]", "[x] "), ("[X]", "[X] ")] {
        if let Some(rest) = text.strip_prefix(source) {
            let content = trim_md_spaces(rest);
            if rest.starts_with([' ', '\t']) && !content.is_empty() && !content.starts_with('\n') {
                let content_start = rest.trim_start_matches([' ', '\t']);
                return (text.len().saturating_sub(content_start.len()), printed);
            }
        }
    }
    (0, "")
}

/// Formats the cells of a table row that the table layout does not apply to, and keeps the
/// spacing between them.
fn format_row_in_place(row: &str, labels: &Labels) -> String {
    let mut out = String::with_capacity(row.len());
    let mut start = 0usize;
    for end in find_separator_pipes(row).into_iter().chain([row.len()]) {
        let source = row.get(start..end).unwrap_or("");
        let cell = trim_md_spaces(source);
        if start > 0 {
            out.push('|');
        }
        if cell.is_empty() {
            out.push_str(source);
        } else {
            out.push_str(&source.replacen(cell, &format_cell(cell, labels), 1));
        }
        start = end.saturating_add(1);
    }
    out
}

/// Formats the inline content of a table cell and keeps it one cell.
fn format_cell(cell: &str, labels: &Labels) -> String {
    join_lines(&format_inline(
        cell,
        labels,
        InlineContext::TableCell,
        &[],
        |output| split_table_row(&format!("| {output} |")).cells == [output],
    ))
}

/// Normalizes CRLF (`\r\n`) and lone CR (`\r`) line endings to LF (`\n`).
fn normalize_line_endings(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Trims leading and trailing CommonMark horizontal whitespace (`' '` and `'\t'`) without
/// stripping Unicode non-ASCII whitespace such as U+3000 IDEOGRAPHIC SPACE.
fn trim_md_spaces(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

/// Trims trailing CommonMark horizontal whitespace (`' '` and `'\t'`) without stripping U+3000.
fn trim_end_md_spaces(text: &str) -> &str {
    text.trim_end_matches([' ', '\t'])
}

/// A parsed GFM pipe table row split at unescaped pipes outside inline code spans.
#[derive(Debug)]
struct ParsedRow<'a> {
    cells: Vec<&'a str>,
    has_pipe: bool,
}

/// Returns `true` when two container prefixes match at the same nesting level, allowing only the
/// optional single space after a trailing `>` marker to vary within a blockquote.
fn prefixes_compatible(header_prefix: &str, row_prefix: &str) -> bool {
    if header_prefix == row_prefix {
        return true;
    }
    let h = strip_trailing_blockquote_space(header_prefix);
    let r = strip_trailing_blockquote_space(row_prefix);
    h.ends_with('>') && h == r
}

fn strip_trailing_blockquote_space(prefix: &str) -> &str {
    prefix
        .strip_suffix(' ')
        .filter(|rest| rest.ends_with('>'))
        .unwrap_or(prefix)
}

/// Returns `true` when `line` (already stripped of container prefix) starts a non-table
/// CommonMark block construct (ATX heading, blockquote, thematic break, list item, or footnote
/// definition) that cannot serve as a GFM pipe table header or body row.
fn starts_non_table_block(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let leading_spaces = line.len().saturating_sub(trimmed.len());
    if leading_spaces > 3 {
        return true;
    }

    if trimmed.starts_with('>') {
        return true;
    }

    if parse_atx_heading(trimmed).is_some() {
        return true;
    }

    if is_thematic_break(trimmed) {
        return true;
    }

    if is_list_item_start(trimmed) {
        return true;
    }

    is_footnote_definition_start(trimmed)
}

fn is_thematic_break(trimmed: &str) -> bool {
    let Some(marker) = trimmed.bytes().next() else {
        return false;
    };
    if !matches!(marker, b'-' | b'*' | b'_') {
        return false;
    }
    let mut count = 0usize;
    for byte in trimmed.bytes() {
        if byte == marker {
            count = count.saturating_add(1);
        } else if !matches!(byte, b' ' | b'\t') {
            return false;
        }
    }
    count >= 3
}

fn is_list_item_start(trimmed: &str) -> bool {
    if let Some(after) = trimmed
        .strip_prefix('-')
        .or_else(|| trimmed.strip_prefix('*'))
        .or_else(|| trimmed.strip_prefix('+'))
    {
        return after.is_empty() || after.starts_with([' ', '\t']);
    }

    let digit_len = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digit_len == 0 || digit_len > 9 {
        return false;
    }
    let Some(after_digits) = trimmed.get(digit_len..) else {
        return false;
    };
    if let Some(after_marker) = after_digits
        .strip_prefix('.')
        .or_else(|| after_digits.strip_prefix(')'))
    {
        return after_marker.is_empty() || after_marker.starts_with([' ', '\t']);
    }
    false
}

fn is_footnote_definition_start(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("[^") else {
        return false;
    };
    let Some((label, _after)) = rest.split_once("]:") else {
        return false;
    };
    !label.is_empty()
        && !label
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '[' || ch == ']')
}

/// Splits a GFM pipe table row on unescaped `|` characters outside inline code spans (both single-
/// and multi-backtick spans per CommonMark Section 6.1), stripping optional outer leading/trailing
/// pipes and trimming ASCII horizontal whitespace from each cell.
fn split_table_row(row: &str) -> ParsedRow<'_> {
    let trimmed = trim_md_spaces(row);
    let pipes = find_separator_pipes(trimmed);
    if pipes.is_empty() {
        return ParsedRow {
            cells: Vec::new(),
            has_pipe: false,
        };
    }

    let has_leading_pipe = pipes.first() == Some(&0);
    let last_index = trimmed.len().saturating_sub(1);
    let has_trailing_pipe =
        pipes.last() == Some(&last_index) && !(has_leading_pipe && pipes.len() == 1);

    let slice_start = usize::from(has_leading_pipe);
    let slice_end = if has_trailing_pipe {
        last_index
    } else {
        trimmed.len()
    };

    let internal_start = usize::from(has_leading_pipe);
    let internal_end = if has_trailing_pipe {
        pipes.len().saturating_sub(1)
    } else {
        pipes.len()
    };
    let internal_pipes = pipes.get(internal_start..internal_end).unwrap_or(&[]);

    let mut cells = Vec::with_capacity(internal_pipes.len().saturating_add(1));
    let mut seg_start = slice_start;
    for &pipe_pos in internal_pipes {
        let cell = trimmed.get(seg_start..pipe_pos).unwrap_or("");
        cells.push(trim_md_spaces(cell));
        seg_start = pipe_pos.saturating_add(1);
    }
    let last_cell = trimmed.get(seg_start..slice_end).unwrap_or("");
    cells.push(trim_md_spaces(last_cell));

    ParsedRow {
        cells,
        has_pipe: true,
    }
}

/// Finds byte offsets of all unescaped `|` characters outside matched backtick inline code spans.
fn find_separator_pipes(line: &str) -> Vec<usize> {
    let bytes = line.as_bytes();
    let mut pipes = Vec::new();
    let mut pos = 0usize;

    while let Some(&byte) = bytes.get(pos) {
        match byte {
            b'\\' => {
                // Outside inline code spans, a backslash escapes the following ASCII punctuation
                // character (`|`, `` ` ``, `\`, etc.) per CommonMark Section 2.4.
                if bytes
                    .get(pos.saturating_add(1))
                    .is_some_and(u8::is_ascii_punctuation)
                {
                    pos = pos.saturating_add(2);
                } else {
                    pos = pos.saturating_add(1);
                }
            }
            b'`' => {
                let tick_len = count_run(bytes, pos, b'`');
                let after_open = pos.saturating_add(tick_len);
                if let Some(close_end) = find_closing_backticks(bytes, after_open, tick_len) {
                    pos = close_end;
                } else {
                    // Unclosed backtick run is literal text per CommonMark Section 6.1.
                    pos = after_open;
                }
            }
            b'|' => {
                pipes.push(pos);
                pos = pos.saturating_add(1);
            }
            _ => {
                pos = pos.saturating_add(1);
            }
        }
    }

    pipes
}

fn count_run(bytes: &[u8], start: usize, target: u8) -> usize {
    let mut len = 0usize;
    while bytes.get(start.saturating_add(len)) == Some(&target) {
        len = len.saturating_add(1);
    }
    len
}

/// Searches `bytes[from..]` for a run of exact length `tick_len` of `` ` `` characters, returning
/// the byte offset immediately after that closing run. Backslashes are literal inside code spans.
fn find_closing_backticks(bytes: &[u8], from: usize, tick_len: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(&byte) = bytes.get(pos) {
        if byte == b'`' {
            let run = count_run(bytes, pos, b'`');
            let end = pos.saturating_add(run);
            if run == tick_len {
                return Some(end);
            }
            pos = end;
        } else {
            pos = pos.saturating_add(1);
        }
    }
    None
}

/// Formats a GFM table with UAX #11 display-width column alignment.
fn render_table(
    prefix: &str,
    header_cells: &[String],
    alignments: &[ColumnAlignment],
    body_rows: &[Vec<String>],
) -> Vec<String> {
    let header_cols = header_cells.len();
    let max_cols = body_rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(header_cols)
        .max(header_cols);

    let mut widths = vec![0usize; max_cols];

    for (col, cell) in header_cells.iter().enumerate() {
        if let Some(width) = widths.get_mut(col) {
            *width = (*width).max(display_width(cell));
        }
    }
    for row in body_rows {
        for (col, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(col) {
                *width = (*width).max(display_width(cell));
            }
        }
    }
    for (col, width) in widths.iter_mut().enumerate() {
        let min_width = alignments
            .get(col)
            .copied()
            .unwrap_or(ColumnAlignment::Default)
            .min_width();
        *width = (*width).max(min_width);
    }

    let mut out = Vec::with_capacity(body_rows.len().saturating_add(2));
    out.push(render_row(prefix, header_cells, &widths, alignments));

    let delimiter_cells: Vec<String> = alignments
        .iter()
        .enumerate()
        .map(|(col, alignment)| {
            let width = widths.get(col).copied().unwrap_or(alignment.min_width());
            alignment.render_delimiter(width)
        })
        .collect();
    out.push(render_row(prefix, &delimiter_cells, &widths, alignments));

    for row in body_rows {
        let mut cells = row.clone();
        if cells.len() < header_cols {
            cells.resize(header_cols, String::new());
        }
        out.push(render_row(prefix, &cells, &widths, alignments));
    }

    out
}

fn render_row(
    prefix: &str,
    cells: &[impl AsRef<str>],
    widths: &[usize],
    alignments: &[ColumnAlignment],
) -> String {
    let mut line = String::from(prefix);
    line.push_str("| ");
    for (col, cell) in cells.iter().enumerate() {
        if col > 0 {
            line.push_str(" | ");
        }
        let alignment = alignments
            .get(col)
            .copied()
            .unwrap_or(ColumnAlignment::Default);
        let width = widths.get(col).copied().unwrap_or(0);
        line.push_str(&alignment.pad(cell.as_ref(), width));
    }
    line.push_str(" |");
    line
}

/// Line accumulator enforcing minimal blank-line normalization outside verbatim blocks.
#[derive(Debug, Default)]
struct Emitter {
    lines: Vec<(String, bool)>,
    pending_blank: bool,
    seen_content: bool,
}

impl Emitter {
    fn last_is_blank(&self) -> bool {
        self.lines
            .last()
            .is_some_and(|(line, _)| is_blank_line(line))
    }

    fn require_blank_before(&mut self) {
        if self.seen_content && !self.last_is_blank() {
            self.lines.push((String::new(), false));
        }
        self.pending_blank = false;
    }

    fn require_blank_after(&mut self) {
        self.pending_blank = true;
    }

    fn push_verbatim(&mut self, line: &str) {
        let blank = is_blank_line(line);
        if self.pending_blank && !blank && self.seen_content && !self.last_is_blank() {
            self.lines.push((String::new(), false));
        }
        self.pending_blank = false;
        if !blank {
            self.seen_content = true;
        }
        self.lines.push((line.to_owned(), true));
    }

    fn push_line(&mut self, line: String) {
        let blank = is_blank_line(&line);
        if blank {
            if !self.seen_content || self.last_is_blank() {
                return;
            }
            self.pending_blank = false;
            self.lines.push((String::new(), false));
            return;
        }

        if self.pending_blank && self.seen_content && !self.last_is_blank() {
            self.lines.push((String::new(), false));
        }
        self.pending_blank = false;
        self.seen_content = true;
        self.lines.push((line, false));
    }

    fn finish(mut self) -> String {
        while self
            .lines
            .last()
            .is_some_and(|(line, verbatim)| !*verbatim && is_blank_line(line))
        {
            self.lines.pop();
        }
        if self.lines.is_empty() {
            return String::new();
        }

        let total_len: usize = self
            .lines
            .iter()
            .map(|(line, _)| line.len().saturating_add(1))
            .sum();
        let mut out = String::with_capacity(total_len);
        for (line, _) in self.lines {
            out.push_str(&line);
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{display_width, format_markdown_body};

    fn assert_idempotent(input: &str) -> String {
        let once = format_markdown_body(input);
        let twice = format_markdown_body(&once);
        assert_eq!(
            twice, once,
            "format_markdown_body must be strictly idempotent:\nonce:\n{once}\ntwice:\n{twice}"
        );
        once
    }

    #[test]
    fn uax11_standard_display_width_counts_wide_fullwidth_as_two_and_ambiguous_as_one() {
        // ASCII printable characters = 1 each.
        assert_eq!(display_width("hello"), 5);
        assert_eq!(display_width(""), 0);

        // Wide (W) CJK characters = 2 each ("Nihongo", "Kanji Tesuto").
        assert_eq!(display_width("\u{65e5}\u{672c}\u{8a9e}"), 6);
        assert_eq!(
            display_width("\u{6f22}\u{5b57}\u{30c6}\u{30b9}\u{30c8}"),
            10
        );

        // Fullwidth (F) Latin, punctuation, and ideographic space U+3000 = 2 each.
        assert_eq!(display_width("\u{ff21}\u{ff22}\u{ff23}"), 6);
        assert_eq!(display_width("\u{ff01}"), 2);
        assert_eq!(display_width("\u{3000}"), 2);

        // Halfwidth (H) katakana = 1 each.
        assert_eq!(display_width("\u{ff71}\u{ff72}\u{ff73}"), 3);

        // Ambiguous (A) symbols such as U+00A7 (section) and U+2014 (em dash) MUST count as 1.
        assert_eq!(display_width("\u{00a7}"), 1);
        assert_eq!(display_width("\u{2014}"), 1);
        assert_eq!(display_width("\u{00a7}4.2 \u{2014} OKF"), 10);
        assert_eq!(display_width("\u{2026}"), 1);
        assert_eq!(display_width("\u{2192}"), 1);

        // Combining diacritical mark adds 0 width.
        assert_eq!(display_width("e\u{0301}"), 1);

        // Mixed ASCII + Wide + Ambiguous.
        assert_eq!(
            display_width("\u{65e5}\u{672c}\u{8a9e} \u{00a7}4 \u{2014} OK"),
            14
        );
    }

    #[test]
    fn formats_ascii_gfm_tables_including_no_outer_pipes_single_column_and_header_only() {
        let input = "\
|Name|Role|Note|
|---|---|---|
|Alice|Developer|Writes docs|
|Bob|QA|Tests|
";
        let expected = "\
| Name  | Role      | Note        |
| ----- | --------- | ----------- |
| Alice | Developer | Writes docs |
| Bob   | QA        | Tests       |
";
        assert_eq!(assert_idempotent(input), expected);

        // Table without outer pipes and with 1-dash input delimiters.
        let no_outer = "\
a | bb | ccc
- | - | -
1 | 2222 | 3
";
        let expected_no_outer = "\
| a   | bb   | ccc |
| --- | ---- | --- |
| 1   | 2222 | 3   |
";
        assert_eq!(assert_idempotent(no_outer), expected_no_outer);

        // Single-column table and header-only table (zero body rows).
        let single_col = "| A |\n| - |\n| long |\n";
        assert_eq!(
            assert_idempotent(single_col),
            "| A    |\n| ---- |\n| long |\n"
        );
        let header_only = "| X | Y |\n| --- | --- |\n";
        assert_eq!(
            assert_idempotent(header_only),
            "| X   | Y   |\n| --- | --- |\n"
        );

        // Leading 1..=3 spaces on top-level table normalize to column 0.
        let slightly_indented = "  | a | b |\n  | --- | --- |\n  | 1 | 2 |\n";
        assert_eq!(
            assert_idempotent(slightly_indented),
            "| a   | b   |\n| --- | --- |\n| 1   | 2   |\n"
        );
    }

    #[test]
    fn formats_fullwidth_japanese_cjk_and_mixed_ambiguous_tables_by_uax11_width() {
        // Japanese headers and cells (Wide = 2 per character).
        let japanese = "\
| \u{9805}\u{76ee} | \u{8aac}\u{660e} | \u{72b6}\u{614b} |
| --- | --- | --- |
| \u{65e5}\u{672c}\u{8a9e} | \u{4ed5}\u{69d8}\u{66f8}\u{3092}\u{78ba}\u{8a8d}\u{3059}\u{308b} | \u{5b8c}\u{4e86} |
| OKF | \u{77e5}\u{8b58}\u{30d5}\u{30a9}\u{30fc}\u{30de}\u{30c3}\u{30c8} | \u{9032}\u{884c}\u{4e2d} |
";
        let expected_japanese = "\
| \u{9805}\u{76ee}   | \u{8aac}\u{660e}             | \u{72b6}\u{614b}   |
| ------ | ---------------- | ------ |
| \u{65e5}\u{672c}\u{8a9e} | \u{4ed5}\u{69d8}\u{66f8}\u{3092}\u{78ba}\u{8a8d}\u{3059}\u{308b} | \u{5b8c}\u{4e86}   |
| OKF    | \u{77e5}\u{8b58}\u{30d5}\u{30a9}\u{30fc}\u{30de}\u{30c3}\u{30c8} | \u{9032}\u{884c}\u{4e2d} |
";
        assert_eq!(assert_idempotent(japanese), expected_japanese);

        // Mixed fullwidth (Kanji, fullwidth Latin, U+3000), halfwidth katakana, ASCII, and
        // Ambiguous U+00A7 (section) / U+2014 (em dash).
        let mixed = "\
| \u{9805}\u{76ee} | Symbol | \u{5024} |
| :--- | :---: | ---: |
| \u{65e5}\u{672c}\u{8a9e} | \u{00a7}4 \u{2014} OK | 10 |
| \u{ff21}\u{ff22} | \u{ff71}\u{ff72} | 1000 |
| a\u{3000}b | a | 5 |
";
        let expected_mixed = "\
| \u{9805}\u{76ee}   | Symbol  |   \u{5024} |
| :----- | :-----: | ---: |
| \u{65e5}\u{672c}\u{8a9e} | \u{00a7}4 \u{2014} OK |   10 |
| \u{ff21}\u{ff22}   |   \u{ff71}\u{ff72}    | 1000 |
| a\u{3000}b   |    a    |    5 |
";
        assert_eq!(assert_idempotent(mixed), expected_mixed);
    }

    #[test]
    fn preserves_all_four_alignment_markers_with_at_least_three_dashes_matching_widths() {
        // Short cells exercise the minimum delimiter widths:
        // `---` (3), `:---` (4), `:---:` (5), `---:` (4).
        let short = "\
| a | b | c | d |
| - | :- | :-: | -: |
| 1 | 2 | 3 | 4 |
";
        let expected_short = "\
| a   | b    |   c   |    d |
| --- | :--- | :---: | ---: |
| 1   | 2    |   3   |    4 |
";
        assert_eq!(assert_idempotent(short), expected_short);

        // Wider columns expand every delimiter cell to match exact display width.
        let wide = "\
| Default | LeftCol | CenterCol | RightCol |
| --- | :--- | :---: | ---: |
| x | y | ok | 42 |
| 12345678 | ab | mid | 99999999 |
";
        let expected_wide = "\
| Default  | LeftCol | CenterCol | RightCol |
| -------- | :------ | :-------: | -------: |
| x        | y       |    ok     |       42 |
| 12345678 | ab      |    mid    | 99999999 |
";
        assert_eq!(assert_idempotent(wide), expected_wide);
    }

    #[test]
    fn does_not_split_cells_on_escaped_pipes_or_pipes_inside_inline_code_spans() {
        let input = "\
| Expression | Pattern | Note |
| --- | --- | --- |
| `a|b` | x\\|y | single backtick |
| ``a`b|c`` | p\\\\\\|q | multi backtick |
| `a\\` | \\|lead | code ends with backslash |
| `unclosed | b | unclosed backtick splits |
| \\`a | b\\` | escaped backtick splits |
| a\\\\| b | escaped backslash before pipe |
";
        let expected = "\
| Expression | Pattern | Note                          |
| ---------- | ------- | ----------------------------- |
| `a|b`      | x\\|y    | single backtick               |
| ``a`b|c``  | p\\\\\\|q  | multi backtick                |
| `a\\`       | \\|lead  | code ends with backslash      |
| `unclosed  | b       | unclosed backtick splits      |
| \\`a        | b\\`     | escaped backtick splits       |
| a\\\\        | b       | escaped backslash before pipe |
";
        assert_eq!(assert_idempotent(input), expected);

        // Pipe inside inline code span in the HEADER row itself, even right after a paragraph.
        let header_code_pipe = "\
Intro paragraph.
| `a|b` | `c||d` |
| --- | --- |
| 1 | 2 |
";
        let expected_header_code_pipe = "\
Intro paragraph.
| `a|b` | `c||d` |
| ----- | ------ |
| 1     | 2      |
";
        assert_eq!(
            assert_idempotent(header_code_pipe),
            expected_header_code_pipe
        );

        // Trailing escaped pipe without closing outer pipe stays inside cell.
        let trailing_escaped = "| a | b\\|\n| --- | --- |\n| 1 | 2 |\n";
        assert_eq!(
            assert_idempotent(trailing_escaped),
            "| a   | b\\| |\n| --- | --- |\n| 1   | 2   |\n"
        );
    }

    #[test]
    fn preserves_links_and_footnotes_in_cells_and_pads_short_rows_to_header_count() {
        let input = "\
| Actor | Reference | Note |
| --- | --- | --- |
| `alice` | [`Developer`](../actors/developer.md#role) | See[^1] |
| `bob` | [Spec](https://example.com/SPEC.md) |
| `carol` |
| `dave` | [A](a.md) | Extra[^2] | Bonus |
";
        let expected = "\
| Actor   | Reference                                  | Note      |
| ------- | ------------------------------------------ | --------- |
| `alice` | [`Developer`](../actors/developer.md#role) | See[^1]   |
| `bob`   | [Spec](https://example.com/SPEC.md)        |           |
| `carol` |                                            |           |
| `dave`  | [A](a.md)                                  | Extra[^2] | Bonus |
";
        assert_eq!(assert_idempotent(input), expected);
    }

    #[test]
    fn preserves_fenced_and_indented_code_blocks_verbatim_including_computation_blocks() {
        let input = "\
# Computation

```sql
--   trailing spaces preserved   
| not | a | table |
| --- | --- | --- |


# not a heading
SELECT 1;
```

~~~markdown
| also | not | formatted |
| --- | --- | --- |
   trailing   
~~~

Indented code block:

    | indented | table |
    | --- | --- |


    # indented comment   

Normal paragraph after code.   
";
        let expected = "\
# Computation

```sql
--   trailing spaces preserved   
| not | a | table |
| --- | --- | --- |


# not a heading
SELECT 1;
```

~~~markdown
| also | not | formatted |
| --- | --- | --- |
   trailing   
~~~

Indented code block:

    | indented | table |
    | --- | --- |


    # indented comment   

Normal paragraph after code.
";
        assert_eq!(assert_idempotent(input), expected);

        // Unclosed fenced code block at EOF stays verbatim (including internal blank lines).
        let unclosed_fence = "```txt\n| a | b |\n| --- | --- |\nline  \n\n";
        assert_eq!(assert_idempotent(unclosed_fence), unclosed_fence);
    }

    #[test]
    fn preserves_list_markers_link_targets_footnotes_and_html_blocks_verbatim() {
        let input = "\
# Guide

* Star item with [inline link](../actors/developer.md#top) and [ref][spec].  
  * Nested star item.  
    * Four-space nested star item (not an indented code block).  
- Dash item with `code` and footnote[^okf].  
  - Nested dash item.  
+ Plus item.  
1. Ordered item one.  
2) Ordered item two with paren.  

<!--
| commented | out |
| --- | --- |
# not a heading
-->

Paragraph referencing[^note].

[^okf]: Footnote definition with [target](/assets/my%20spec.pdf).  

    Continuation paragraph in footnote.  

[spec]: https://example.com/SPEC.md \"OKF Spec\"  
";
        let expected = "\
# Guide

* Star item with [inline link](../actors/developer.md#top) and [ref][spec].
  * Nested star item.
    * Four-space nested star item (not an indented code block).
- Dash item with `code` and footnote[^okf].
  - Nested dash item.
+ Plus item.
1. Ordered item one.
2) Ordered item two with paren.

<!--
| commented | out |
| --- | --- |
# not a heading
-->

Paragraph referencing[^note].

[^okf]: Footnote definition with [target](/assets/my%20spec.pdf).

    Continuation paragraph in footnote.

[spec]: https://example.com/SPEC.md \"OKF Spec\"
";
        assert_eq!(assert_idempotent(input), expected);
    }

    #[test]
    fn normalizes_crlf_trailing_ws_blank_lines_and_atx_headings() {
        let input = concat!(
            "\r\n\r\n",
            "  #   Main Title   ###  \r\n",
            "##\tSub Section ##\r\n",
            "First line.  \t \r\n",
            "\r\n\r\n\r\n",
            "###   C# and \\##  \r\n",
            "Paragraph with #hashtag and #56.\r\n",
            "####### Seven hashes is not a heading\r\n",
            "#NoSpaceIsNotAHeading\r\n",
            "##   \r\n",
            "Final paragraph.\r\n\r\n\r\n",
        );
        let expected = concat!(
            "# Main Title\n",
            "\n",
            "## Sub Section\n",
            "\n",
            "First line.\n",
            "\n",
            "### C# and \\##\n",
            "\n",
            "Paragraph with #hashtag and #56.\n",
            "####### Seven hashes is not a heading\n",
            "#NoSpaceIsNotAHeading\n",
            "\n",
            "##\n",
            "\n",
            "Final paragraph.\n",
        );
        assert_eq!(assert_idempotent(input), expected);

        // Lone CR (`\r`) normalizes to LF, and trailing ATX heading gets no trailing blank line.
        assert_eq!(
            assert_idempotent("Para\r##   Ending  ##"),
            "Para\n\n## Ending\n"
        );

        // Setext heading is NOT mistaken for a table or rewritten.
        assert_eq!(assert_idempotent("Setext\n---\n"), "Setext\n---\n");

        // Empty and whitespace-only bodies normalize to empty string.
        assert_eq!(assert_idempotent(""), "");
        assert_eq!(assert_idempotent("   \r\n\t\n  "), "");
    }

    #[test]
    fn formats_tables_inside_lists_and_blockquotes_and_stops_at_other_blocks() {
        let in_list_and_bq = "\
- Item:

  | a | b |
  | --- | --- |
  | 1 | 22 |

> | col1 | col2 |
> | :--- | ---: |
> | \u{65e5}\u{672c}\u{8a9e} | 7 |

| k | v |
| --- | --- |
| x | y |
- list item with | pipe must not join table
";
        let expected = "\
- Item:

  | a   | b   |
  | --- | --- |
  | 1   | 22  |

> | col1   | col2 |
> | :----- | ---: |
> | \u{65e5}\u{672c}\u{8a9e} |    7 |

| k   | v   |
| --- | --- |
| x   | y   |
- list item with | pipe must not join table
";
        assert_eq!(assert_idempotent(in_list_and_bq), expected);

        // Table inside a footnote definition keeps its 4-space continuation indent.
        let in_footnote = "\
[^1]:

    | a | b |
    | --- | --- |
    | 1 | 22 |
";
        let expected_footnote = "\
[^1]:

    | a   | b   |
    | --- | --- |
    | 1   | 22  |
";
        assert_eq!(assert_idempotent(in_footnote), expected_footnote);
    }

    #[test]
    fn handles_boundary_tables_headings_backslashes_and_non_table_pipes() {
        // ATX headings immediately before and after tables and fenced code blocks.
        let adjacent_blocks = "\
## Table
| a | b |
| --- | --- |
| 1 | 2 |
## Code
```sql
SELECT 1;
```
## End
";
        let expected_adjacent = "\
## Table

| a   | b   |
| --- | --- |
| 1   | 2   |

## Code

```sql
SELECT 1;
```

## End
";
        assert_eq!(assert_idempotent(adjacent_blocks), expected_adjacent);

        // Empty header cells, single-pipe short row, and cells ending with a lone backslash.
        let boundary_table = "\
| | |
| --- | --- |
|
| a | b\\ |
| c | d\\
";
        let expected_boundary = "\
|     |     |
| --- | --- |
|     |     |
| a   | b\\  |
| c   | d\\  |
";
        assert_eq!(assert_idempotent(boundary_table), expected_boundary);

        // Non-table constructs containing pipes remain untouched.
        let non_tables = "\
Prose with a | b on one line.
Another line.

Title | Subtitle
---

# | a | b |
| --- | --- |
";
        let expected_non_tables = "\
Prose with a | b on one line.
Another line.

Title | Subtitle
---

# | a | b |

| --- | --- |
";
        assert_eq!(assert_idempotent(non_tables), expected_non_tables);
    }

    #[test]
    fn keeps_the_source_spelling_where_the_reference_changes_the_content() {
        for unchanged in [
            // Without its indentation, the second line would start another block.
            "Text\n    ***\nmore *text*\n",
            "Text\n    ```\n",
            // The delimiters would pair differently, or not at all.
            "*__a__*b\n",
            "x \\*\u{3001}_](u)*.*![__\n",
            // A definition would no longer match its shortcut reference.
            "[foo\\!]: /u\n\n[foo\\!]\n",
            "[a\u{3000}b]: /u\n\n[a\u{3000}b]\n",
            "[^a\\*b]: note\n\n[^a\\*b]\n",
            // An unescaped pipe would split the cell, and a closing bracket would end the text.
            "| [a](x\\|y) |\n| --------- |\n",
            "![a `c]` d](e)\n",
            // Without the trailing space, the backslash would become a hard line break.
            "Text \\ \nmore\n",
            // Without the closing sequence, `#` would become one.
            "# # #\n",
        ] {
            assert_eq!(assert_idempotent(unchanged), unchanged);
        }

        // Only the trailing spaces of such a paragraph are normalized.
        assert_eq!(
            assert_idempotent("*__a__*b    \nx \nz\\\nw `c \nd` \n"),
            "*__a__*b  \nx\nz\\\nw `c \nd`\n"
        );
    }

    #[test]
    fn formats_inline_content_inside_containers_and_keeps_their_prefixes() {
        for (input, expected) in [
            (
                "-   *a*   b\n    *c*  \n    d\n",
                "-   _a_ b\n    _c_  \n    d\n",
            ),
            ("+ \\*a*  b\n", "+ \\*a* b\n"),
            ("- [ ]   *a*\n", "- [ ] _a_\n"),
            (
                "1.  > *a*\n    > *b*\n    lazy  *c*\n",
                "1.  > _a_\n    > _b_\n    lazy _c_\n",
            ),
            (">  ##  *a*   b  ##\n", ">  ##  _a_ b  ##\n"),
            (
                "> [a]:  /u\n>   'b'\n> [c]:   /v\n",
                "> [a]: /u \"b\"\n> [c]: /v\n",
            ),
            ("> `a\n>   b`   *c*\n", "> `a\n>   b` _c_\n"),
            // The text of the lazy line starts with `>`, so it does not become a quote.
            ("> a\n    > b\n", "> a > b\n"),
            // Rows that the table layout does not cover.
            (
                "- | *a*  b | c |\n  |---|---|\n",
                "- | _a_ b | c |\n  |---|---|\n",
            ),
            ("| a |\n| --- |\n*b*   c\n", "| a   |\n| --- |\n_b_ c\n"),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_the_edges_of_a_code_span_that_are_indented_lines() {
        // The padding of a code span is removed, unless the indentation of a line is part of it.
        for (input, expected) in [
            ("a `\nb\n` c\n", "a `b` c\n"),
            ("a `\n b\n` c\n", "a `\n b\n` c\n"),
            ("a `\nb\n ` c\n", "a `\nb\n ` c\n"),
            ("> a `\n> b\n> ` c\n", "> a `b` c\n"),
            ("> a `\n>  b\n> ` c\n", "> a `\n>  b\n> ` c\n"),
            ("- a `\n  b\n  ` c\n", "- a `b` c\n"),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn copies_math_and_liquid_blocks_without_reading_them_as_markdown() {
        let input = "\
Text
$$
a  *b*

# c

```
$$
*d*
{% raw
  *e*

%}
{{ f  *g* }}
- $$
  *h*
  $$
- *i*
- $$ *j*
";
        let expected = "\
Text
$$
a  *b*

# c

```
$$
_d_
{% raw
  *e*

%}
{{ f  *g* }}
- $$
  *h*
  $$
- _i_
- $$ *j*
";
        assert_eq!(assert_idempotent(input), expected);
    }
}
