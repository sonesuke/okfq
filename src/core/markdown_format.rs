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
mod rows;

use core::iter::repeat_n;
use core::ops::Range;

use unicode_width::UnicodeWidthStr;

use blocks::{
    AtxHeading, Leaf, LeafKind, LineIndex, Structure, is_blank_line, is_delimiter_row,
    is_table_head, parse_atx_heading,
};
use inline::{Labels, Syntax, parse_inline};
use link::{Definition, normalize_label, parse_definition, print_definition, same_resource};
use print::{Indentation, InlineContext, PrintedLine, meaning, outer_events, print_inline};
use rows::{find_gfm_pipes, has_separator, split_gfm_row, split_row};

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

    let is_unsafe = document.unsafe_paragraphs();
    let mut emitter = Emitter::default();
    let mut line_number = 0usize;

    while let Some(&raw_line) = lines.get(line_number) {
        if structure.is_opaque(line_number)
            && is_unsafe.get(line_number) != Some(&true)
            && !structure.is_verbatim_as_text(line_number)
        {
            let line = trim_end_md_spaces(raw_line);
            emitter.push_verbatim(&format!("{line}{}", document.line_end(line_number)));
            line_number = line_number.saturating_add(1);
            continue;
        }

        if structure.is_copied(line_number)
            || structure.is_verbatim_as_text(line_number)
            || document.is_different_as_text(line_number)
            || is_unsafe.get(line_number) == Some(&true)
        {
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
    let have_same = |split: fn(&str) -> Vec<Range<usize>>| {
        let cells = |line| {
            let mut cells = texts_of(line, &split(line));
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
    };
    have_same(split_gfm_row) || have_same(|line| split_row(line, None).0)
}

/// Returns the texts of `cells` in `row`.
fn texts_of<'b>(row: &'b str, cells: &[Range<usize>]) -> Vec<&'b str> {
    cells
        .iter()
        .map(|cell| row.get(cell.clone()).unwrap_or(""))
        .collect()
}

/// Returns `true` when two lines are ATX headings with the same content, so that they differ only
/// in the spacing and in the closing `#` sequence.
pub(crate) fn have_same_heading_content(left: &str, right: &str) -> bool {
    let content = |line: &'_ str| {
        parse_atx_heading(line.trim_start_matches(' ')).map(|heading| heading.content.to_owned())
    };
    content(left).is_some_and(|heading| content(right).as_ref() == Some(&heading))
}

/// Inline content to format.
#[derive(Clone, Copy)]
struct InlineSource<'a> {
    /// Lines joined with `\n`, without container prefixes and indentation.
    text: &'a str,
    labels: &'a Labels,
    /// Labels for a renderer that reads math and Liquid blocks as text.
    labels_as_text: &'a Labels,
    context: InlineContext,
    /// Whether the source indents each line further than the block.
    indented: &'a [Indentation],
    /// Whether the lines are emitted with their indentation in any case, as part of a container
    /// prefix.
    keeps_indentation: bool,
}

/// Largest row whose cells are formatted when they depend on each other, because a cell contains a
/// pipe that ends a cell for GFM, or because the output would be read in another way. Each cell is
/// checked together with the whole row.
const MAX_JOINED_CELLS: usize = 16;

/// Number of attempts to format parts of a content whose complete output is not faithful.
const MAX_PARTIAL_ATTEMPTS: usize = 64;

impl InlineSource<'_> {
    /// Formats the content. Where the reference changes the rendered content or its own output
    /// (such as an indented `***` line inside a paragraph, which it turns into a thematic break),
    /// the smallest part that a bounded search finds keeps its source spelling.
    ///
    /// `is_stable` tells whether a text is the same block as the source.
    fn format(&self, is_stable: &impl Fn(&str) -> bool) -> Vec<PrintedLine> {
        let (printed, is_complete) = self.format_once(is_stable);
        if is_complete {
            return printed;
        }
        // Another run may find other parts in the output. Then, everything keeps its spelling.
        let output = join_lines(&printed);
        let indented = self.indentation_of(&printed);
        let again = InlineSource {
            text: &output,
            indented: &indented,
            ..*self
        };
        let printed_again = again.format_once(is_stable).0;
        if join_lines(&printed_again) == output && again.indentation_of(&printed_again) == indented
        {
            return printed;
        }
        let events = parse_inline(self.text, self.labels, Syntax::Reference);
        self.print(&vec![true; events.len()])
    }

    /// Returns the printed lines, and whether no part had to keep its source spelling.
    fn format_once(&self, is_stable: &impl Fn(&str) -> bool) -> (Vec<PrintedLine>, bool) {
        let printed = self.print(&[]);
        let output = join_lines(&printed);
        if output == self.text && !self.has_indentation() {
            return (printed, true);
        }
        let expected = self.meanings(self.text);
        let is_faithful = |lines: &[PrintedLine]| {
            self.meanings(&join_lines(lines)) == expected
                && is_stable(&self.join_indented_lines(lines))
        };
        let indented = self.indentation_of(&printed);
        let again = InlineSource {
            text: &output,
            indented: &indented,
            ..*self
        };
        if is_faithful(&printed) && join_lines(&again.print(&[])) == output {
            return (printed, true);
        }

        // Keep everything, and then format each part that stays faithful, halving the others.
        let events = parse_inline(self.text, self.labels, Syntax::Reference);
        let outer = outer_events(&events);
        let mut kept = vec![true; events.len()];
        let mut best = self.print(&kept);
        let mut parts = vec![outer.as_slice()];
        for _ in 0..MAX_PARTIAL_ATTEMPTS {
            let Some(part) = parts.pop() else {
                break;
            };
            set_all(&mut kept, part, false);
            let candidate = self.print(&kept);
            if is_faithful(&candidate) {
                best = candidate;
                continue;
            }
            set_all(&mut kept, part, true);
            if part.len() > 1 {
                let (left, right) = part.split_at(part.len() / 2);
                parts.extend([right, left]);
            }
        }
        (best, false)
    }

    fn print(&self, kept: &[bool]) -> Vec<PrintedLine> {
        let events = parse_inline(self.text, self.labels, Syntax::Reference);
        print_inline(self.text, &events, self.context, self.indented, kept)
    }

    /// Describes the content as the reference reads it and as a CommonMark renderer reads it.
    fn meanings(&self, text: &str) -> [String; 2] {
        [
            (Syntax::Reference, self.labels),
            (Syntax::CommonMark, self.labels_as_text),
        ]
        .map(|(syntax, labels)| meaning(text, &parse_inline(text, labels, syntax)))
    }

    fn has_indentation(&self) -> bool {
        self.indented
            .iter()
            .any(|&indentation| indentation != Indentation::None)
    }

    fn indentation_of(&self, lines: &[PrintedLine]) -> Vec<Indentation> {
        lines
            .iter()
            .map(|line| {
                let is_kept = line.keeps_indent || self.keeps_indentation;
                let indentation = self.indented.get(line.source_line).copied();
                indentation.filter(|_| is_kept).unwrap_or_default()
            })
            .collect()
    }

    /// Joins the lines with an indentation that cannot start a block where the source has one.
    fn join_indented_lines(&self, lines: &[PrintedLine]) -> String {
        let indented = self.indentation_of(lines);
        let texts: Vec<String> = lines
            .iter()
            .zip(indented)
            .map(|(line, indented)| {
                let indentation = if indented == Indentation::Full {
                    "    "
                } else {
                    ""
                };
                format!("{indentation}{}", line.text)
            })
            .collect();
        texts.join("\n")
    }
}

fn set_all(flags: &mut [bool], indexes: &[usize], value: bool) {
    for &index in indexes {
        if let Some(flag) = flags.get_mut(index) {
            *flag = value;
        }
    }
}

fn join_lines(lines: &[PrintedLine]) -> String {
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    texts.join("\n")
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
            && !lines
                .iter()
                .zip(lines.iter().skip(1))
                .any(|(header, delimiter)| is_table_head(header, delimiter))
            && (0..=last)
                .all(|line| !structure.is_opaque(line) && document.try_format_table(line).is_none())
    })
}

/// Returns `true` when `text` parses as one link reference definition that contains every line.
fn is_single_definition(text: &str) -> bool {
    // A definition on one line starts with `[` and cannot become another block.
    let index = LineIndex::new(text);
    index.line_count() == 1
        || Structure::analyze(text, &index)
            .definition_at(0)
            .is_some_and(|block| block.last + 1 == index.line_count())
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
    /// Whether each line after the first is indented further than the content of its container.
    indented: Vec<Indentation>,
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

    /// Prepares a heading or a table cell for formatting.
    fn single_line<'b>(&'b self, text: &'b str, context: InlineContext) -> InlineSource<'b> {
        InlineSource {
            text,
            labels: self.labels(),
            labels_as_text: self.structure.labels_as_text(),
            context,
            indented: &[],
            keeps_indentation: false,
        }
    }

    /// Returns `true` for a line of a block with inline content that a renderer that reads math and
    /// Liquid blocks as text reads as a part of another block, such as the indented line after
    /// `{{ a }}` and `===`. Such a line is copied.
    fn is_different_as_text(&self, line_number: usize) -> bool {
        self.structure.leaf_at(line_number).is_some_and(|leaf| {
            !self
                .structure
                .is_same_as_text(leaf.kind, leaf.first, leaf.last)
        })
    }

    /// Returns the trailing spaces that stay on a line that the reference reads as the end of a
    /// block, for a renderer that reads math and Liquid blocks as text: two spaces of a hard line
    /// break, or any that keep a backslash from becoming one.
    fn line_end(&self, line_number: usize) -> &'a str {
        let line = self.lines.get(line_number).copied().unwrap_or("");
        let trimmed = trim_end_md_spaces(line);
        let spaces = line.get(trimmed.len()..).unwrap_or("");
        let backslashes = trimmed.len() - trimmed.trim_end_matches('\\').len();
        if self.structure.has_hard_break_as_text(line_number) && !spaces.contains('\t') {
            spaces.get(..2).unwrap_or("")
        } else if !backslashes.is_multiple_of(2) && self.structure.continues_as_text(line_number) {
            spaces
        } else {
            ""
        }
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
                _ => self.structure.prefix_len(line, line_number),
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
            content.indented.push(if line_number > first {
                self.structure.indentation(line, line_number)
            } else {
                Indentation::None
            });
            // Text after a definition or after a table inside a paragraph can start with an
            // indented line that would become another block or a row without its indentation.
            let keeps_indent =
                line_number == first && self.structure.is_indented_code(line, line_number);
            let prefix = if keeps_indent { before } else { prefix };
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
        let line_count = content.prefixes.len();
        let lines = if is_same
            && self.structure.is_definition_as_text(block.first)
            && is_single_definition(&printed)
            && !self.hides_next_title(&definition, block.last)
            && !(block.first..=block.last).any(|line| self.is_before_delimiter_row(line))
        {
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
                        line_count.saturating_sub(1).saturating_sub(count - index)
                    },
                    keeps_indent: false,
                })
                .collect()
        } else {
            let text = trim_end_md_spaces(&content.text);
            let text = format!("{text}{}", self.line_end(block.last));
            text.split('\n')
                .enumerate()
                .map(|(source_line, text)| PrintedLine {
                    text: text.to_owned(),
                    source_line,
                    keeps_indent: true,
                })
                .collect()
        };
        Some((content.compose(lines), block.last))
    }

    /// Returns `true` when GFM reads `line_number` as the header of a table.
    fn is_before_delimiter_row(&self, line_number: usize) -> bool {
        self.gfm_columns(line_number).is_some()
    }

    /// Returns `true` when the definition has an empty title, which is not printed, and the text on
    /// the next line would become its title.
    fn hides_next_title(&self, definition: &Definition, last: usize) -> bool {
        let has_empty_title = definition
            .resource
            .title
            .as_ref()
            .is_some_and(|title| title.value.is_empty());
        let next = last.saturating_add(1);
        let line = self.lines.get(next).copied().unwrap_or("");
        let content = line.get(self.structure.prefix_len(line, next)..);
        has_empty_title && content.is_some_and(|content| content.starts_with(['"', '\'', '(']))
    }

    /// Formats an ATX heading: `# Heading` at the top level. Inside a container, only its inline
    /// content changes.
    fn format_atx_heading(&self, leaf: &Leaf) -> Option<String> {
        let line = self.lines.get(leaf.first)?;
        let line_start = self.index.line_start(leaf.first)?;
        let (before, source) = line.split_at_checked(leaf.start.saturating_sub(line_start))?;
        let heading = parse_atx_heading(source)?;
        let source = self.single_line(heading.content, InlineContext::Heading);
        let printed = join_lines(&source.format(&|output| {
            let source = format!("# {output}");
            is_single_block(&source, LeafKind::AtxHeading)
                && parse_atx_heading(&source).is_some_and(|heading| heading.content == output)
        }));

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
        if leaf.kind == LeafKind::Table {
            let start = (line_number == leaf.first).then_some(leaf.start);
            let content = self.content(line_number, line_number, start);
            let row = self.format_row_in_place(&content.text, self.gfm_columns(leaf.first));
            let prefix = content.prefixes.first().copied().unwrap_or("");
            return (vec![format!("{prefix}{row}")], line_number);
        }
        let (content, printed, last) = self.format_text(leaf, line_number);
        (content.compose(printed), last)
    }

    /// Formats the text of a paragraph or a setext heading like [`Self::format_leaf`], and returns the
    /// source and the printed lines.
    fn format_text(
        &self,
        leaf: &Leaf,
        line_number: usize,
    ) -> (Content<'a>, Vec<PrintedLine>, usize) {
        let start = (line_number == leaf.first).then_some(leaf.start);
        let mut last = line_number;
        while last < leaf.last && self.try_format_table(last.saturating_add(1)).is_none() {
            last = last.saturating_add(1);
        }
        let content = self.content(line_number, last, start);
        let (marker_len, marker) = match leaf.kind {
            LeafKind::Paragraph if leaf.starts_item && start.is_some() => {
                split_task_marker(&content.text)
            }
            _ => (0, ""),
        };
        let source = InlineSource {
            text: trim_end_md_spaces(content.text.get(marker_len..).unwrap_or("")),
            labels: self.labels(),
            labels_as_text: self.structure.labels_as_text(),
            context: if leaf.kind == LeafKind::SetextHeading {
                InlineContext::Heading
            } else {
                InlineContext::Paragraph
            },
            indented: &content.indented,
            keeps_indentation: self.structure.is_in_container(line_number),
        };
        // Joined lines must not extend a delimiter row, or create the header of one on the next line.
        let count_delimiter_rows = |text: &str| {
            text.split('\n')
                .filter(|line| is_delimiter_row(line))
                .count()
        };
        let delimiter_rows = count_delimiter_rows(source.text);
        let next = last.saturating_add(1);
        let next_line = self.lines.get(next).copied().unwrap_or("");
        // The dash of `- | -` is a list marker until the line above has as many cells.
        let next_contents = [
            next_line.get(self.structure.prefix_len(next_line, next)..),
            Some(next_line.trim_start_matches([' ', '\t', '>'])),
        ];
        let is_header = |text: &str| {
            let header = text.rsplit('\n').next().unwrap_or("");
            next_contents
                .iter()
                .flatten()
                .any(|delimiter| is_table_head(header, delimiter))
        };
        let mut printed = source.format(&|output| match leaf.kind {
            _ if is_header(output) || count_delimiter_rows(output) < delimiter_rows => false,
            LeafKind::SetextHeading => {
                is_single_block(&format!("{output}\n==="), LeafKind::SetextHeading)
            }
            _ => {
                let first = output.split('\n').next().unwrap_or("");
                // Text after a table inside a paragraph must not become a row of it.
                let is_row = line_number > leaf.first
                    && first.contains('|')
                    && !starts_non_table_block(first);
                !is_row && is_single_block(&format!("{marker}{output}"), LeafKind::Paragraph)
            }
        });
        if let Some(first) = printed.first_mut() {
            first.text.insert_str(0, marker);
        }
        // The text can end before a table or a Liquid line in the middle of a paragraph.
        if let Some(line) = printed.last_mut() {
            line.text.push_str(self.line_end(last));
        }
        (content, printed, last)
    }

    /// Finds the paragraphs that a renderer that reads math and Liquid blocks as text reads
    /// differently after formatting, and returns their lines. Their parts are formatted one by one,
    /// but such a renderer pairs delimiters across the blocks between them.
    fn unsafe_paragraphs(&self) -> Vec<bool> {
        let mut is_unsafe = vec![false; self.lines.len()];
        for paragraph in self.structure.split_paragraphs() {
            let source = self.content(paragraph.first, paragraph.last, Some(paragraph.start));
            let source_lines: Vec<&str> = source.text.split('\n').collect();
            let mut output = String::new();
            let mut line_number = paragraph.first;
            while line_number <= paragraph.last {
                if line_number > paragraph.first {
                    output.push('\n');
                }
                let leaf = self.structure.leaf_at(line_number).filter(|leaf| {
                    leaf.kind != LeafKind::Table && !self.is_different_as_text(line_number)
                });
                if let Some(leaf) = leaf {
                    let (_, printed, last) = self.format_text(leaf, line_number);
                    output.push_str(&join_lines(&printed));
                    line_number = last;
                } else {
                    let offset = line_number.saturating_sub(paragraph.first);
                    let line = source_lines.get(offset).copied().unwrap_or("");
                    output.push_str(line);
                }
                line_number = line_number.saturating_add(1);
            }
            let labels = self.structure.labels_as_text();
            let meaning_of =
                |text: &str| meaning(text, &parse_inline(text, labels, Syntax::CommonMark));
            // Spaces at the end of a paragraph are not rendered.
            if meaning_of(trim_end_md_spaces(&output))
                != meaning_of(trim_end_md_spaces(&source.text))
                && let Some(flags) = is_unsafe.get_mut(paragraph.first..=paragraph.last)
            {
                flags.fill(true);
            }
        }
        is_unsafe
    }

    /// Returns the content of a line after the container markers and the indentation.
    fn line_content(&self, line_number: usize) -> &'a str {
        let line = self.lines.get(line_number).copied().unwrap_or("");
        line.get(self.structure.prefix_len(line, line_number)..)
            .unwrap_or("")
    }

    /// Returns the number of columns when GFM reads a table whose header is on `header_line`.
    fn gfm_columns(&self, header_line: usize) -> Option<usize> {
        let header = self.line_content(header_line);
        let delimiter = self.line_content(header_line.saturating_add(1));
        is_table_head(header, delimiter).then(|| split_gfm_row(delimiter).len())
    }

    /// Formats the cells of a table row that the table layout does not apply to, and keeps the
    /// spacing between them.
    fn format_row_in_place(&self, row: &str, columns: Option<usize>) -> String {
        let row = trim_md_spaces(row);
        let cells = split_row(row, columns).0;
        let mut out = String::with_capacity(row.len());
        let mut end = 0usize;
        for (cell, printed) in cells.iter().zip(self.format_row(row, columns)) {
            out.push_str(row.get(end..cell.start).unwrap_or(""));
            out.push_str(&printed);
            end = cell.end;
        }
        out.push_str(row.get(end..).unwrap_or(""));
        // A row that gets a separator for okfq would belong to the laid out table in the next run.
        if has_separator(&out) == has_separator(row) {
            out
        } else {
            row.to_owned()
        }
    }

    /// Formats the cells of a table row, as [`split_row`] reads them for `columns`.
    fn format_row(&self, row: &str, columns: Option<usize>) -> Vec<String> {
        let (cells, is_gfm) = split_row(row, columns);
        let cells: Vec<String> = texts_of(row, &cells)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let (printed, is_complete) = self.format_cells(&cells, columns, is_gfm);
        // Cells that kept their spelling depend on the others, so another run could print them.
        if is_complete || self.format_cells(&printed, columns, is_gfm).0 == printed {
            printed
        } else {
            cells
        }
    }

    /// Formats each cell of a row as far as the whole row is still read in the same way and has the
    /// same content, also for GFM. Returns the cells, and whether all of them are formatted.
    fn format_cells(
        &self,
        cells: &[String],
        columns: Option<usize>,
        is_gfm: bool,
    ) -> (Vec<String>, bool) {
        if !is_gfm && cells.len() > MAX_JOINED_CELLS {
            return (cells.to_vec(), true);
        }
        let join = |cells: &[String]| format!("| {} |", cells.join(" | "));
        let gfm_meanings = |cells: &[String]| -> Vec<[String; 2]> {
            let row = join(cells);
            texts_of(&row, &split_gfm_row(&row))
                .into_iter()
                .map(|cell| {
                    self.single_line(cell, InlineContext::TableCell)
                        .meanings(cell)
                })
                .collect()
        };
        // The cells of GFM keep their content one by one. Other cells contain pipes that end a cell
        // for GFM, so their content is compared for the whole row.
        let expected = (!is_gfm).then(|| gfm_meanings(cells));
        let keeps_row = |row_cells: &[String]| {
            let row = join(row_cells);
            let (split, is_still_gfm) = split_row(&row, columns);
            is_still_gfm == is_gfm
                && texts_of(&row, &split) == row_cells
                && expected
                    .as_ref()
                    .is_none_or(|expected| gfm_meanings(row_cells) == *expected)
        };
        let formatted: Vec<String> = cells
            .iter()
            .map(|cell| {
                self.format_cell(cell, &|output| {
                    !output.is_empty() && !(is_gfm && !find_gfm_pipes(output).is_empty())
                })
            })
            .collect();
        if keeps_row(&formatted) {
            return (formatted, true);
        }
        let mut printed = cells.to_vec();
        if cells.len() > MAX_JOINED_CELLS {
            return (printed, false);
        }
        for (position, output) in formatted.into_iter().enumerate() {
            if let Some(slot) = printed.get_mut(position) {
                let source = core::mem::replace(slot, output);
                if !keeps_row(&printed)
                    && let Some(slot) = printed.get_mut(position)
                {
                    *slot = source;
                }
            }
        }
        (printed, false)
    }

    /// Formats the inline content of a table cell.
    fn format_cell(&self, cell: &str, is_stable: &impl Fn(&str) -> bool) -> String {
        let source = self.single_line(cell, InlineContext::TableCell);
        join_lines(&source.format(is_stable))
    }

    /// Extracts the emitted line prefix and remaining row content for a candidate table line.
    ///
    /// Top-level tables allow `0..=3` leading spaces and normalize them to `""`. Tables inside
    /// containers (lists, blockquotes, footnotes) preserve their leading container prefix.
    fn split_table_line_prefix(&self, line_number: usize) -> Option<(&'a str, &'a str)> {
        let line = trim_end_md_spaces(self.lines.get(line_number)?);
        // A table row cannot be a lazy continuation line.
        if self.structure.is_lazy(line_number) {
            return None;
        }
        if self.structure.is_in_container(line_number) {
            return line.split_at_checked(self.structure.prefix_len(line, line_number));
        }
        let without_spaces = line.trim_start_matches(' ');
        let leading_spaces = line.len().saturating_sub(without_spaces.len());
        (leading_spaces <= 3).then_some(("", without_spaces))
    }

    /// Attempts to format a GFM pipe table whose header is on `header_line`, and returns its lines
    /// and its last line.
    ///
    /// The block structure owns the extent of a table: the table cannot leave the block that
    /// contains its header. The Markdown parser reports most tables. It reads a table with an
    /// unescaped pipe inside a code span as a paragraph, so tables are also looked for there.
    fn try_format_table(&self, header_line: usize) -> Option<(Vec<String>, usize)> {
        let delimiter_line = header_line.saturating_add(1);
        let block = self.structure.leaf_at(header_line)?;
        let can_start_here = match block.kind {
            LeafKind::Table => block.first == header_line,
            LeafKind::Paragraph => delimiter_line <= block.last,
            LeafKind::SetextHeading | LeafKind::AtxHeading => false,
        };
        if !can_start_here {
            return None;
        }

        let (prefix, header_body) = self.split_table_line_prefix(header_line)?;
        let (delim_prefix, delimiter_body) = self.split_table_line_prefix(delimiter_line)?;

        if !prefixes_compatible(prefix, delim_prefix) {
            return None;
        }

        if is_blank_line(header_body)
            || is_blank_line(delimiter_body)
            || starts_non_table_block(header_body)
        {
            return None;
        }

        let columns = self.gfm_columns(header_line);
        let delimiter = texts_of(delimiter_body, &split_gfm_row(delimiter_body));
        if !has_separator(header_body)
            || !delimiter_body.contains('|')
            || split_row(header_body, columns).0.len() != delimiter.len()
        {
            return None;
        }

        let alignments: Vec<ColumnAlignment> = delimiter
            .iter()
            .map(|cell| ColumnAlignment::parse(cell))
            .collect::<Option<Vec<_>>>()?;

        let mut rows = vec![header_body];
        let mut last_line = delimiter_line;
        let mut next_line = delimiter_line.saturating_add(1);

        while next_line <= block.last {
            let Some((row_prefix, row_body)) = self.split_table_line_prefix(next_line) else {
                break;
            };

            if !prefixes_compatible(prefix, row_prefix) {
                break;
            }

            if is_blank_line(row_body) || starts_non_table_block(row_body) {
                break;
            }

            if !has_separator(row_body) {
                break;
            }

            rows.push(row_body);
            last_line = next_line;
            next_line = next_line.saturating_add(1);
        }

        let mut cells: Vec<Vec<String>> = rows
            .iter()
            .map(|row| self.format_row(row, columns))
            .collect();
        if columns.is_none() {
            // For GFM, the rows are text of one paragraph, in which code spans can cross them.
            let source: Vec<Vec<&str>> = rows
                .iter()
                .map(|row| texts_of(row, &split_row(row, None).0))
                .collect();
            let text_of = |rows: Vec<String>| rows.join("\n");
            let source_text = text_of(source.iter().map(|row| row.join(" | ")).collect());
            let printed_text = text_of(cells.iter().map(|row| row.join(" | ")).collect());
            let whole = self.single_line(&source_text, InlineContext::Paragraph);
            if whole.meanings(&printed_text) != whole.meanings(&source_text) {
                cells = source
                    .into_iter()
                    .map(|row| row.into_iter().map(str::to_owned).collect())
                    .collect();
            }
        }
        let (header_cells, body_rows) = cells.split_first()?;
        let formatted = render_table(prefix, header_cells, &alignments, body_rows);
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
            "Text\n    ***\nmore text\n",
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
            // Joined, the last two markers would start a list.
            (
                "- \u{8a9e}\n    +\n      +  \n  b\n",
                "- \u{8a9e}\n    +\n      +  \n  b\n",
            ),
            ("- [ ]   *a*\n", "- [ ] _a_\n"),
            // The tab stop after the quote marker makes the first line of the item code.
            (
                "> - \tcode\n>   > *a*\n>   > *b*\n",
                "> - \tcode\n>   > _a_\n>   > _b_\n",
            ),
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
            (
                "- >\n[a]: /u\nb `\n  c ` d\n",
                "- >\n[a]: /u\nb `\n  c ` d\n",
            ),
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

        // On a line without the marker, the block lies outside the quote and contains the fence.
        // Without math blocks, the fence starts code that reaches up to the end of the body.
        let after_quote = "> q\n$$ m\n*x*\n~~~\n\n\n";
        assert_eq!(assert_idempotent(after_quote), after_quote);
    }

    #[test]
    fn keeps_blocks_directly_after_a_table_out_of_the_table() {
        let table = "| a   | b   |\n| --- | --- |\n| 1   | 2   |\n";
        for (after, expected) in [
            (
                "> | c | d |\n> | - | - |\n> | 3 | 4 |\n",
                "> | c   | d   |\n> | --- | --- |\n> | 3   | 4   |\n",
            ),
            (
                "> \u{6ce8} | \u{88dc}\u{8db3}\u{3067}\u{3059}\n",
                "> \u{6ce8} | \u{88dc}\u{8db3}\u{3067}\u{3059}\n",
            ),
            ("- c | d\n", "- c | d\n"),
            ("1. c | d\n", "1. c | d\n"),
            ("[^1]: c | d\n", "[^1]: c | d\n"),
            ("***\n", "***\n"),
            ("```\n| c | d |\n```\n", "```\n| c | d |\n```\n"),
            ("<div>| c | d |</div>\n", "<div>| c | d |</div>\n"),
            // Indented code, which is no row.
            ("    c  | d\n", "    c  | d\n"),
            ("\tc  | d\n", "\tc  | d\n"),
            ("    c  | d\n*e*\n", "    c  | d\n_e_\n"),
        ] {
            assert_eq!(
                assert_idempotent(&format!("{table}{after}")),
                format!("{table}{expected}")
            );
        }
        assert_eq!(
            assert_idempotent("x | y\n> | - | - |\n"),
            "x | y\n> | - | - |\n"
        );
        assert_eq!(
            assert_idempotent("- | a | b |\n  | - | - |\n      c  | d\n"),
            "- | a | b |\n  | - | - |\n      c  | d\n"
        );
        assert_eq!(
            assert_idempotent("> | a | b |\n> | - | - |\n>     c  | d\n"),
            "> | a   | b   |\n> | --- | --- |\n>     c  | d\n"
        );
    }

    #[test]
    fn reads_the_extent_of_a_table_the_same_way_in_every_run() {
        for (input, expected) in [
            // The second line of `- | -` starts a list item inside a paragraph.
            (
                "p\nx | y\n- | -\ncont  \na\n",
                "p\nx | y\n- | -\ncont  \na\n",
            ),
            // A table whose header starts without a pipe ends the paragraph before it.
            (
                "p  \nx | y\n--- | ---\n1 | 2\n2) *b*\n",
                "p\n| x   | y   |\n| --- | --- |\n| 1   | 2   |\n2) _b_\n",
            ),
            // The lines of a lazy paragraph are no table.
            ("> p\nx | y\n--- | ---\n", "> p\nx | y\n--- | ---\n"),
            // A line of one pipe is an empty row, and the lines after it are rows.
            (
                "a | b\n--- | ---\n|\nc | d\n2) *b*\n",
                "| a   | b   |\n| --- | --- |\n|     |     |\n| c   | d   |\n2) _b_\n",
            ),
            // Without its indentation, the second line would be a delimiter row.
            ("x\n    -|\n", "x\n    -|\n"),
            // The list ends before the definition, which starts a new paragraph at the top level.
            (
                "1.\n\n   [a]: /u\n   c  \n     - *d*\n",
                "1.\n\n   [a]: /u\nc  \n     - _d_\n",
            ),
            // The text after a table inside a paragraph does not become a row.
            (
                "| `a|b` |\n| --- |\n    c | d\n",
                "| `a|b` |\n| ----- |\n    c | d\n",
            ),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_definitions_whose_printed_form_would_change_the_lines_after_them() {
        for unchanged in [
            // Without the empty title, the paragraph would become the title.
            "[a]: /u \"\"\n\"Quoted paragraph\"\n",
            "[a]: /u ''\n(quoted)\n",
            // The reference removes the backslash that keeps a title line from starting a block.
            "[a]: /u \"x\n\\# y\"\n\n[a]\n",
            "[a]: /u \"x\n\\> y\"\n\n[a]\n",
            "[a]: /u \"x\n\\- y\"\n\n[a]\n",
            "[a]: /u \"x\n1\\. y\"\n\n[a]\n",
            // Without its indentation, the text after the definition would become another block.
            "[a]: /u\n    ---\n    text\n",
            // For a renderer without Liquid tags, the definition is text of the paragraph.
            "{{ a }}\n[a]: /u   'b'\n",
        ] {
            assert_eq!(assert_idempotent(unchanged), unchanged);
        }
        assert_eq!(assert_idempotent("[a]: /u ''\ntext\n"), "[a]: /u\ntext\n");
        assert_eq!(
            assert_idempotent("- a\n\n  [b]: /u   'x\n  y'\n"),
            "- a\n\n  [b]: /u \"x\n  y\"\n"
        );
    }

    #[test]
    fn keeps_hard_line_breaks_next_to_liquid_lines() {
        for (input, expected) in [
            (
                "{{ site.name }}  \n{{ site.street }}  \n{{ site.city }}\n",
                "{{ site.name }}  \n{{ site.street }}  \n{{ site.city }}\n",
            ),
            (
                "*a*    \n{{ b }}   \n*c*  \n\n{{ d }}  \n",
                "_a_  \n{{ b }}  \n_c_\n\n{{ d }}\n",
            ),
            (
                "a\\\n{{ b }}\nc \\ \n{{ d }}\n",
                "a\\\n{{ b }}\nc \\ \n{{ d }}\n",
            ),
            ("- {{ a }}   \n  *b*\n", "- {{ a }}  \n  _b_\n"),
            ("x {{ a   \n  b }} *c*\n", "x {{ a  \n  b }} _c_\n"),
            // The last line belongs to the list item, because the Liquid line continues its text.
            ("- a\n{{ b }}\n\n   c  *d*\n", "- a\n{{ b }}\n\n   c  *d*\n"),
            // The code span reaches over the Liquid line.
            ("a ` *b*\n{{ c }}\nd ` *e*\n", "a ` *b*\n{{ c }}\nd ` *e*\n"),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_only_the_unsafe_part_of_a_paragraph() {
        for (input, expected) in [
            (
                "*a*  b *__c__*d and *e*   f\n",
                "_a_ b *__c__*d and _e_ f\n",
            ),
            (
                "Text\n    ***\nmore\n``code`` and   *text*\n",
                "Text\n    ***\nmore\n`code` and _text_\n",
            ),
            (
                "| *a* [b](x\\|y) __c__ |\n| --- |\n",
                "| _a_ [b](x\\|y) **c** |\n| ------------------- |\n",
            ),
            ("*a* ![b `c]` d](e) __f__\n", "_a_ ![b `c]` d](e) **f**\n"),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_the_cells_and_the_content_of_table_rows_with_backticks() {
        for (input, expected) in [
            // GFM ends a cell at the pipe, whatever the backticks around it would pair with.
            (
                "| a | b |\n| - | - |\n| it` | use `x` now |\n",
                "| a   | b           |\n| --- | ----------- |\n| it` | use `x` now |\n",
            ),
            (
                "| a | b |\n| - | - |\n| it` | use ``x`` now |\n",
                "| a   | b           |\n| --- | ----------- |\n| it` | use `x` now |\n",
            ),
            (
                "| a` | ``b`` |\n| - | - |\n",
                "| a`  | `b` |\n| --- | --- |\n",
            ),
            (
                "- p\n\n  | a | b |\n  | - | - |\n  | ` | ``x`` *y* |\n",
                "- p\n\n  | a   | b       |\n  | --- | ------- |\n  | `   | `x` _y_ |\n",
            ),
            (
                "- | a | b |\n  | - | - |\n  | ` | ``x``  *y* |\n",
                "- | a | b |\n  | - | - |\n  | ` | `x` _y_ |\n",
            ),
            // A pipe inside a code span adds a column for GFM. The text that GFM shows stays.
            (
                "| x |\n| - |\n| ``a|b`` |\n",
                "| x       |\n| ------- |\n| ``a|b`` |\n",
            ),
            (
                "| x | y |\n| - | - |\n| ``a|b`` | *c* |\n",
                "| x       | y   |\n| ------- | --- |\n| ``a|b`` | _c_ |\n",
            ),
            // More cells than columns: shorter delimiters would pair with the stray backtick.
            (
                "| a | b |\n| - | - |\n| \\` ` | ``x`` | c |\n",
                "| a    | b     |\n| ---- | ----- |\n| \\` ` | ``x`` | c   |\n",
            ),
            // Without the backticks of the last cell, the others would read as a code span.
            (
                "| a | b | c |\n| - | - | - |\n| ` *e* | \\` b`` | w ``x`` |\n",
                "| a     | b      | c       |\n| ----- | ------ | ------- |\n| ` _e_ | \\` b`` | w ``x`` |\n",
            ),
            // For GFM, this is no table but a paragraph with code spans across its lines.
            (
                "| `a|b` |\n| --- |\n| ` |\n| ``c`` |\n",
                "| `a|b` |\n| ----- |\n| `     |\n| ``c`` |\n",
            ),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_definitions_and_text_of_a_list_item_after_a_liquid_line() {
        for (input, expected) in [
            (
                "- p\n{{ x }}\n  # h\n  [a]: /u\n\n  *e* q\n",
                "- p\n{{ x }}\n  # h\n  [a]: /u\n\n  *e* q\n",
            ),
            (
                "- p\n{{ x }}\n  ---\n  [a]: /u\n\n  *e* q\n",
                "- p\n{{ x }}\n  ---\n  [a]: /u\n\n  *e* q\n",
            ),
            (
                "- {{ x }}\nz\n  # h\n  [a]: /u\n\n  *e* q\n",
                "- {{ x }}\nz\n  # h\n  [a]: /u\n\n  *e* q\n",
            ),
            (
                "- {% if %}\nz\n  [a]: /u\n\n  *e* q\n",
                "- {% if %}\nz\n  [a]: /u\n\n  *e* q\n",
            ),
            (
                "- p\n{{ x }}\n  # h\n\n      code  \n",
                "- p\n{{ x }}\n  # h\n\n      code  \n",
            ),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn keeps_lines_that_would_become_the_header_of_a_table() {
        for unchanged in [
            "p | q\n10. c\n- | -\n",
            "p | q\n+\n- | -\n",
            "> p | q\n> 2) c\n> - | -\n",
            "--- | ---\n+\n- | -\n",
            "a | b\n\tc\n  | - |\n",
        ] {
            assert_eq!(assert_idempotent(unchanged), unchanged);
        }
    }

    #[test]
    fn copies_tables_that_only_gfm_reads() {
        for unchanged in [
            "Name\n| --- |\n2. x\n",
            "Name\n| --- |\n+\n",
            "Name\n| --- |\none\n+ two\n",
            "*a*\n:-:\n*x\ny*\n",
            "[d]: /u 't'\n| - |\n",
            "[d]: /u 't'\n| - |\n2. x\n",
            "> Name\n> | --- |\n> 2. x\n",
            "p | q\n| - |\n+\n",
        ] {
            assert_eq!(assert_idempotent(unchanged), unchanged);
        }
        assert_eq!(
            assert_idempotent("Name\n| --- |\n2. x\n\n*a*  b\n"),
            "Name\n| --- |\n2. x\n\n_a_ b\n"
        );
        // The paragraph before the header ends on a lazy line of the list item.
        assert_eq!(
            assert_idempotent("1. a\nb\n   x | y\n   --- | ---\n"),
            "1. a\nb\n   | x   | y   |\n   | --- | --- |\n"
        );
    }

    #[test]
    fn reads_the_cells_below_a_delimiter_row_with_list_markers_the_same_way_in_every_run() {
        let header = "| Option | Type   |\n| ------ | ------ |\n| `x`    | string |\n";
        for note in [
            "`a|b` is also accepted",
            "Use \\| to separate them.",
            "`git log | tail`",
        ] {
            let input = format!("Option | Type\n- | -\n`x` | string\n{note}\n");
            assert_eq!(assert_idempotent(&input), format!("{header}{note}\n"));
            let quote = |text: &str| text.replace('\n', "\n> ");
            assert_eq!(
                assert_idempotent(&format!("> {}", quote(input.trim_end()))),
                format!("> {}\n", quote(&format!("{header}{note}")))
            );
        }
        for (row, expected) in [
            (
                "it` | use ``x`` now",
                "| a   | b           |\n| --- | ----------- |\n| it` | use `x` now |\n",
            ),
            (
                "` | the *backtick*",
                "| a   | b              |\n| --- | -------------- |\n| `   | the _backtick_ |\n",
            ),
            (
                "' | the *quote*, as in `x`",
                "| a   | b                      |\n| --- | ---------------------- |\n| '   | the _quote_, as in `x` |\n",
            ),
        ] {
            let input = format!("a | b\n- | -\n{row}\n");
            assert_eq!(assert_idempotent(&input), expected);
        }
    }

    #[test]
    fn reads_rows_that_the_parser_misreads_the_same_way_in_every_run() {
        for (input, expected) in [
            (
                "a | C:\\\n--- | ---\n`a\\|b`  *c*\n",
                "| a   | C:\\ |\n| --- | --- |\n`a\\|b` _c_\n",
            ),
            (
                "a | C:\\\n--- | ---\n3. `x`  y\n",
                "| a   | C:\\ |\n| --- | --- |\n3. `x` y\n",
            ),
            (
                "| a | b | c |\n| - | - | - |\n5`  ``a|b``  ``a|b``  x\n",
                "| a   | b   | c   |\n| --- | --- | --- |\n5`  ``a|b``  ``a|b``  x\n",
            ),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
        // The cells that okfq reads do not match, so the delimiter row stays a list item.
        for list in [
            "the | don`t | `a`\n- | - | -\n",
            "the | don`t | `a`\n- | - | -\n| `a` b | `x` c |\n",
        ] {
            assert_eq!(assert_idempotent(list), list);
        }
    }

    #[test]
    fn finds_no_table_where_the_only_pipe_of_the_header_is_inside_a_code_span() {
        for unchanged in [
            "Use `a|b`\n| --- |\n| x |\n",
            "> Use `a|b`\n> | --- |\n> | x |\n",
        ] {
            assert_eq!(assert_idempotent(unchanged), unchanged);
        }
    }

    #[test]
    fn formats_what_follows_lines_that_only_look_like_a_delimiter_row() {
        let rest = "# Next #\n| x | yyyy |\n| - | - |\n| 1 | *2* |\n";
        let formatted = "\n# Next\n\n| x   | yyyy |\n| --- | ---- |\n| 1   | _2_  |\n";
        for block in [
            "```md\n| a | b |\n| - | - |\n```\n",
            "```\nid | name\n---|---\n```\n",
            "<!--\n| a | b |\n| - | - |\n-->\n",
        ] {
            assert_eq!(
                assert_idempotent(&format!("{block}{rest}")),
                format!("{block}{formatted}")
            );
        }
        for (input, expected) in [
            (
                "- item\n| a | b |\n|---|---|\n- *item2*  x\n",
                "- item\n| a | b |\n|---|---|\n- _item2_ x\n",
            ),
            (
                "text *a*\n| a | b |\n|---|---|---|\n",
                "text _a_\n| a | b |\n|---|---|---|\n",
            ),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    #[test]
    fn normalizes_indented_headings_and_text_after_a_container() {
        for container in ["- a", "1. a", "> a", "[^1]: a"] {
            assert_eq!(
                assert_idempotent(&format!("{container}\n\n ## Notes ##\nText here.\n")),
                format!("{container}\n\n## Notes\n\nText here.\n")
            );
        }
        assert_eq!(
            assert_idempotent("> a\n\n *b*\n\n  *c*\n"),
            "> a\n\n_b_\n\n_c_\n"
        );
    }

    #[test]
    fn escapes_a_lazy_heading_underline_and_formats_its_paragraph() {
        for (input, expected) in [
            (
                "- Fix *a*\n- Fix *b*\nVersion 0.9\n===========\n- Old *c*\n",
                "- Fix _a_\n- Fix _b_\nVersion 0.9\n\\===========\n- Old _c_\n",
            ),
            ("> *a*\n===\n", "> _a_\n\\===\n"),
        ] {
            assert_eq!(assert_idempotent(input), expected);
        }
    }

    /// Describes what a body renders, without the spelling of its text. Comparing the input with the
    /// output of the formatter shows content that moved into another block or was lost.
    fn rendered_events(body: &str) -> Vec<String> {
        use pulldown_cmark::{Event, Options, Parser};
        let mut events: Vec<String> = Vec::new();
        let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
        for event in Parser::new_ext(body, options) {
            let text = match &event {
                Event::Text(text) => Some(text.as_ref()),
                Event::SoftBreak => Some(" "),
                _ => None,
            };
            match (text, events.last_mut()) {
                (Some(text), Some(last)) if last.starts_with("text ") => last.push_str(text),
                (Some(text), _) => events.push(format!("text {text}")),
                (None, _) => events.push(format!("{event:?}")),
            }
        }
        events
            .iter()
            .map(|event| event.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|event| event != "text")
            .collect()
    }

    /// Every kind of block directly before and after every kind of table, at the top level and in
    /// every kind of container: the blocks stay the same, and a second run changes nothing.
    #[test]
    fn keeps_every_block_next_to_a_table_in_every_container() {
        let tables = [
            "| a | b |\n| - | - |\n| 1 | *2*  x |",
            "| a | b |\n| - | - |",
            "| `a\\|b` | c |\n| :- | -: |\n| 1 | 2 | 3 |\n| 4 |",
        ];
        let blocks = [
            "",
            "text  *t*",
            "text  \nmore  ",
            "text | t",
            "| x | y |",
            "> q  *q*",
            "> q | r",
            "> | c | d |\n> | - | - |\n> | 3 | 4 |",
            "> > q",
            "- i  *i*",
            "- i | j",
            "1. o",
            "2. o",
            "2) o | p",
            "- [ ] t",
            "# h  *h*",
            "# h | i",
            "s\n===",
            "***",
            "    c  | d",
            "\tc  | d",
            "```\n| c | d |\n```",
            "~~~\nc",
            "<div>\n| c | d |",
            "<!-- c | d -->",
            "[r]: /u  't'",
            "[r]: /u ''",
            "\"q\"",
            "[^1]: n  *n*",
            "[^1]: n | m",
            "{{ l }}  ",
            "{% l %} | m",
            "$$\na  *b*\n$$",
            "text\n\n| x | y |\n| - | - |",
        ];
        let containers: [(&str, &str); 6] = [
            ("", ""),
            ("> ", "> "),
            ("- ", "  "),
            ("1. ", "   "),
            ("- > ", "  > "),
            ("[^2]: ", "    "),
        ];
        for table in tables {
            for before in blocks {
                for after in blocks {
                    for (first, rest) in containers {
                        // Blocks on both sides are combined at the top level and in a quote only.
                        let is_deep = !matches!(first, "" | "> ");
                        if is_deep && !before.is_empty() && !after.is_empty() {
                            continue;
                        }
                        let content = [before, table, after].join("\n");
                        // The first line of the container is a paragraph of its own.
                        let lines: Vec<String> = ["p", "", content.as_str(), ""]
                            .join("\n")
                            .split('\n')
                            .enumerate()
                            .map(|(index, line)| {
                                format!("{}{line}", if index == 0 { first } else { rest })
                            })
                            .collect();
                        let input = lines.join("\n");
                        let output = assert_idempotent(&input);
                        assert_eq!(
                            rendered_events(&output),
                            rendered_events(&input),
                            "input:\n{input}\noutput:\n{output}"
                        );
                    }
                }
            }
        }
    }
}
