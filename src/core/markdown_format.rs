//! Pure deterministic Markdown body normalization and Unicode UAX #11 East-Asian-width-aware GFM
//! table formatting for in-memory OKF v0.3 documents.
//!
//! Safe minimal normalization (`docs/behaviors/format.md`, `REQ-FMT-03`) enforces LF line
//! endings, trims trailing whitespace outside code and HTML blocks, allows at most one consecutive
//! blank line between blocks, normalizes top-level ATX headings (`# Heading`) with consistent
//! surrounding blank lines, and ensures a single trailing newline at EOF, while fenced and
//! indented code blocks (including `# Computation` blocks per `SPEC.md` Section 10.3), HTML
//! blocks, original unordered/ordered list markers (`-`, `*`, `+`, `1.`), Markdown link targets,
//! and `[^label]` footnote references and definitions are preserved verbatim.
//!
//! GFM pipe tables are aligned by monospace display width using Unicode UAX #11 standard East
//! Asian Width (`Wide (W)` and `Fullwidth (F)` = 2 columns; ASCII, half-width, and `Ambiguous (A)`
//! such as U+00A7 section sign and U+2014 em dash = 1 column), respecting alignment markers
//! (`---`, `:---`, `:---:`, `---:`), emitting valid delimiter rows matching column widths with at
//! least 3 dashes, avoiding cell splits on escaped pipes (`\|`) or pipes inside inline code spans
//! (including multi-backtick spans), and padding short rows to the header column count.

use core::iter::repeat_n;

use pulldown_cmark::{Event, Options, Parser, Tag};
use unicode_width::UnicodeWidthStr;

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

/// Applies safe minimal Markdown body normalization and UAX #11 GFM table alignment to `body` and
/// returns the formatted text (`docs/behaviors/format.md`, `REQ-FMT-03`).
///
/// - Enforces LF (`\n`) line endings, trims trailing ASCII spaces/tabs outside fenced/indented
///   code blocks and HTML blocks, collapses multiple consecutive blank lines between blocks to a
///   single blank line, strips leading/trailing blank lines, and ensures a single trailing `\n` at
///   EOF for non-empty bodies.
/// - Normalizes top-level ATX headings to `# Heading` (single space, no closing `#` sequence) with
///   consistent single blank lines before and after.
/// - Aligns GFM pipe tables by Unicode UAX #11 display width, preserving alignment markers,
///   escaped pipes (`\|`), inline code spans (including pipes inside single- and multi-backtick
///   spans), Markdown links, and `[^label]` footnotes, and padding short rows to header column
///   count.
/// - Preserves fenced and indented code blocks (including `# Computation` blocks), HTML blocks,
///   original unordered/ordered list markers (`-`, `*`, `+`, `1.`), Markdown link targets, and
///   `[^label]` footnote references and definitions verbatim.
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

    let mut emitter = Emitter::default();
    let mut line_number = 0usize;

    while let Some(&raw_line) = lines.get(line_number) {
        if structure.is_verbatim(line_number) {
            emitter.push_verbatim(raw_line);
            line_number = line_number.saturating_add(1);
            continue;
        }

        if let Some(heading) = structure.top_level_atx_heading(line_number, raw_line, &index) {
            emitter.require_blank_before();
            emitter.push_line(heading);
            emitter.require_blank_after();
            line_number = line_number.saturating_add(1);
            continue;
        }

        if let Some((formatted_rows, end_line)) =
            try_format_table(&lines, line_number, &structure, &index)
        {
            for row in formatted_rows {
                emitter.push_line(row);
            }
            line_number = end_line.saturating_add(1);
            continue;
        }

        emitter.push_line(trim_end_md_spaces(raw_line).to_owned());
        line_number = line_number.saturating_add(1);
    }

    emitter.finish()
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

/// Returns `true` when `line` contains only ASCII spaces and tabs (or is empty).
fn is_blank_line(line: &str) -> bool {
    line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

/// Byte-offset-to-line-number index for an LF-normalized document.
#[derive(Debug)]
struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(source: &str) -> Self {
        let mut starts = vec![0];
        for (offset, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(offset.saturating_add(1));
            }
        }
        Self { starts }
    }

    fn line_count(&self) -> usize {
        self.starts.len()
    }

    fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }

    fn line_start(&self, line: usize) -> Option<usize> {
        self.starts.get(line).copied()
    }
}

/// CommonMark + GFM block classification for verbatim code/HTML protection, container nesting,
/// and top-level ATX heading detection.
#[derive(Debug)]
struct Structure {
    /// Lines inside fenced code blocks, indented code blocks, or HTML blocks.
    verbatim: Vec<bool>,
    /// Lines nested inside a container block (`List`, `BlockQuote`, or `FootnoteDefinition`).
    in_container: Vec<bool>,
    /// Parser byte-start offset of a top-level heading starting on each line.
    top_level_headings: Vec<Option<usize>>,
}

impl Structure {
    fn analyze(source: &str, index: &LineIndex) -> Self {
        let line_count = index.line_count();
        let mut verbatim = vec![false; line_count];
        let mut in_container = vec![false; line_count];
        let mut top_level_headings = vec![None; line_count];

        let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
        let mut depth = 0usize;

        for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
            match event {
                Event::Start(tag) => {
                    if !range.is_empty() {
                        let first = index.line_of(range.start);
                        let last = index.line_of(range.end.saturating_sub(1));
                        match tag {
                            Tag::CodeBlock(_) | Tag::HtmlBlock => {
                                mark_lines(&mut verbatim, first, last);
                            }
                            Tag::List(_) | Tag::BlockQuote(_) | Tag::FootnoteDefinition(_) => {
                                mark_lines(&mut in_container, first, last);
                            }
                            Tag::Heading { .. } if depth == 0 => {
                                if let Some(slot) = top_level_headings.get_mut(first) {
                                    *slot = Some(range.start);
                                }
                            }
                            _ => {}
                        }
                    }
                    depth = depth.saturating_add(1);
                }
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
        }

        Self {
            verbatim,
            in_container,
            top_level_headings,
        }
    }

    fn is_verbatim(&self, line: usize) -> bool {
        self.verbatim.get(line).copied().unwrap_or(false)
    }

    fn is_in_container(&self, line: usize) -> bool {
        self.in_container.get(line).copied().unwrap_or(false)
    }

    /// Returns the normalized ATX heading string if `line_number` is a top-level ATX heading.
    fn top_level_atx_heading(
        &self,
        line_number: usize,
        raw_line: &str,
        index: &LineIndex,
    ) -> Option<String> {
        let heading_start = self
            .top_level_headings
            .get(line_number)
            .copied()
            .flatten()?;
        let trimmed_start = raw_line.trim_start_matches(' ');
        let leading_spaces = raw_line.len().saturating_sub(trimmed_start.len());
        if leading_spaces > 3 {
            return None;
        }
        let line_start = index.line_start(line_number)?;
        if line_start.saturating_add(leading_spaces) != heading_start {
            return None;
        }
        normalize_atx_heading(trimmed_start)
    }
}

fn mark_lines(flags: &mut [bool], first: usize, last: usize) {
    for line in first..=last {
        if let Some(flag) = flags.get_mut(line) {
            *flag = true;
        }
    }
}

/// Normalizes a CommonMark Section 4.2 ATX heading (`1..=6` `#` followed by space/tab/EOL) to
/// `# Heading` with a single space and without any optional closing `#` sequence.
fn normalize_atx_heading(trimmed_start: &str) -> Option<String> {
    let level = trimmed_start
        .bytes()
        .take_while(|&byte| byte == b'#')
        .count();
    if level == 0 || level > 6 {
        return None;
    }

    let after_hashes = trimmed_start.get(level..)?;
    if !after_hashes.is_empty() && !after_hashes.starts_with([' ', '\t']) {
        return None;
    }

    let trimmed = trim_md_spaces(after_hashes);
    let without_closing = trimmed.trim_end_matches('#');
    let content = if without_closing.len() < trimmed.len() {
        if without_closing.is_empty() {
            ""
        } else if without_closing.ends_with([' ', '\t']) {
            trim_end_md_spaces(without_closing)
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let mut out = String::with_capacity(level.saturating_add(content.len()).saturating_add(1));
    out.extend(repeat_n('#', level));
    if !content.is_empty() {
        out.push(' ');
        out.push_str(content);
    }
    Some(out)
}

/// A parsed GFM pipe table row split at unescaped pipes outside inline code spans.
#[derive(Debug)]
struct ParsedRow<'a> {
    cells: Vec<&'a str>,
    has_pipe: bool,
}

/// Attempts to parse and format a GFM pipe table starting at `header_line`.
///
/// Returns `Some((formatted_lines, last_line_inclusive))` when `header_line` and
/// `header_line + 1` form a valid GFM pipe table header + delimiter pair.
fn try_format_table(
    lines: &[&str],
    header_line: usize,
    structure: &Structure,
    index: &LineIndex,
) -> Option<(Vec<String>, usize)> {
    let delimiter_line = header_line.saturating_add(1);
    let raw_header = *lines.get(header_line)?;
    let raw_delimiter = *lines.get(delimiter_line)?;

    if structure.is_verbatim(header_line) || structure.is_verbatim(delimiter_line) {
        return None;
    }

    let in_container = structure.is_in_container(header_line);
    let (prefix, header_body) = split_table_line_prefix(raw_header, in_container)?;
    let (delim_prefix, delimiter_body) = split_table_line_prefix(raw_delimiter, in_container)?;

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

    while let Some(&raw_row) = lines.get(next_line) {
        if structure.is_verbatim(next_line)
            || structure
                .top_level_atx_heading(next_line, raw_row, index)
                .is_some()
        {
            break;
        }

        let Some((row_prefix, row_body)) = split_table_line_prefix(raw_row, in_container) else {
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

    let formatted = render_table(prefix, &header.cells, &alignments, &body_rows);
    Some((formatted, last_line))
}

/// Extracts the emitted line prefix and remaining row content for a candidate table line.
///
/// Top-level tables allow `0..=3` leading spaces and normalize them to `""`. Tables inside
/// containers (lists, blockquotes, footnotes) preserve their leading container prefix.
fn split_table_line_prefix(line: &str, in_container: bool) -> Option<(&str, &str)> {
    let trimmed_end = trim_end_md_spaces(line);
    if !in_container {
        let without_spaces = trimmed_end.trim_start_matches(' ');
        let leading_spaces = trimmed_end.len().saturating_sub(without_spaces.len());
        if leading_spaces > 3 {
            return None;
        }
        return Some(("", without_spaces));
    }

    let prefix_len = container_prefix_len(trimmed_end);
    let prefix = trimmed_end.get(..prefix_len)?;
    let rest = trimmed_end.get(prefix_len..)?;
    Some((prefix, rest))
}

/// Computes the byte length of leading blockquote markers (`>` with optional spaces) and
/// indentation spaces/tabs on a line inside a container block.
fn container_prefix_len(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut pos = 0usize;

    loop {
        let mut scan = pos;
        let mut spaces = 0usize;
        while spaces < 3 && bytes.get(scan) == Some(&b' ') {
            scan = scan.saturating_add(1);
            spaces = spaces.saturating_add(1);
        }
        if bytes.get(scan) == Some(&b'>') {
            scan = scan.saturating_add(1);
            if bytes.get(scan) == Some(&b' ') {
                scan = scan.saturating_add(1);
            }
            pos = scan;
        } else {
            break;
        }
    }

    while matches!(bytes.get(pos), Some(b' ' | b'\t')) {
        pos = pos.saturating_add(1);
    }
    pos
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

    if normalize_atx_heading(trimmed).is_some() {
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
    header_cells: &[&str],
    alignments: &[ColumnAlignment],
    body_rows: &[Vec<&str>],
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
        let mut cells: Vec<&str> = row.clone();
        if cells.len() < header_cols {
            cells.resize(header_cols, "");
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
}
