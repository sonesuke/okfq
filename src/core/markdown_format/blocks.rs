//! Block structure of a Markdown body: which lines hold code, HTML, headings, paragraphs, and link
//! reference definitions, and which lines lie inside a container block.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::inline::{Labels, scan_liquid};
use super::link::{normalize_label, parse_definition, parse_label, run_length};

/// Byte-offset-to-line-number index for an LF-normalized document.
#[derive(Debug)]
pub(super) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    pub(super) fn new(source: &str) -> Self {
        let mut starts = vec![0];
        for (offset, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(offset.saturating_add(1));
            }
        }
        Self { starts }
    }

    pub(super) fn line_count(&self) -> usize {
        self.starts.len()
    }

    pub(super) fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }

    pub(super) fn line_start(&self, line: usize) -> Option<usize> {
        self.starts.get(line).copied()
    }

    /// Returns the text of `line` in `source` without its line ending.
    pub(super) fn line<'a>(&self, source: &'a str, line: usize) -> &'a str {
        let rest = self
            .line_start(line)
            .and_then(|start| source.get(start..))
            .unwrap_or("");
        match self.line_start(line.saturating_add(1)) {
            Some(_) => rest.split('\n').next().unwrap_or(rest),
            None => rest,
        }
    }
}

/// Kind of a block whose content is inline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeafKind {
    Paragraph,
    /// Text lines of a setext heading, without its underline.
    SetextHeading,
    AtxHeading,
    /// Line of a table. The formatter uses it for the rows that the table layout does not cover,
    /// such as a row without a pipe.
    TableRow,
}

/// A block whose content is inline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Leaf {
    pub(super) kind: LeafKind,
    pub(super) first: usize,
    pub(super) last: usize,
    /// Byte offset of the first character of the block, after container prefixes and indentation.
    pub(super) start: usize,
    /// `true` for the first block of a list item.
    pub(super) starts_item: bool,
}

/// Lines of a link reference definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DefinitionBlock {
    pub(super) first: usize,
    pub(super) last: usize,
    /// Byte offset of the opening `[`.
    pub(super) start: usize,
}

/// CommonMark + GFM block classification of the lines of a body.
#[derive(Debug, Default)]
pub(super) struct Structure {
    /// Lines inside fenced code blocks, indented code blocks, or HTML blocks.
    verbatim: Vec<bool>,
    /// Lines inside `$$` math blocks or Liquid blocks.
    opaque: Vec<bool>,
    /// Lines nested inside a container block (`List`, `BlockQuote`, or `FootnoteDefinition`).
    in_container: Vec<bool>,
    /// Lines of any block that the parser reports, except container blocks.
    in_block: Vec<bool>,
    /// Number of block quotes around each line.
    quote_depth: Vec<usize>,
    /// Offset of the first inline event on each line of a paragraph or heading, which follows the
    /// container prefix and the indentation. A line inside a construct that spans lines has none.
    text_starts: Vec<Option<usize>>,
    /// Innermost container block of each line, as its last line.
    container_ends: Vec<usize>,
    /// Blocks with inline content, in document order.
    leaves: Vec<Leaf>,
    /// Link reference definitions, in document order.
    definitions: Vec<DefinitionBlock>,
    labels: Labels,
}

impl Structure {
    pub(super) fn analyze(source: &str, index: &LineIndex) -> Self {
        let mut structure = Self::parse(source, index);
        let mut opaque = vec![false; index.line_count()];
        if source.contains("$$") || source.contains("{{") || source.contains("{%") {
            // The Markdown parser reads math and Liquid blocks as other blocks. An empty heading
            // on each of their lines hides them without moving the rest of the body.
            let mut masked = source.to_owned();
            while let Some((first, last)) = structure.find_opaque_block(&masked, index) {
                mark_lines(&mut opaque, first, last);
                structure.mask_lines(&mut masked, index, first, last);
                structure = Self::parse(&masked, index);
            }
        }
        structure.opaque = opaque;
        structure.collect_definitions(source, index);
        structure
    }

    fn parse(source: &str, index: &LineIndex) -> Self {
        let line_count = index.line_count();
        let mut structure = Self {
            verbatim: vec![false; line_count],
            opaque: vec![false; line_count],
            in_container: vec![false; line_count],
            in_block: vec![false; line_count],
            quote_depth: vec![0; line_count],
            text_starts: vec![None; line_count],
            container_ends: vec![line_count.saturating_sub(1); line_count],
            ..Self::default()
        };

        let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
        // Nesting depth inside a block that is not a container, where the inner events are skipped.
        let mut skipped_depth = 0usize;
        let mut in_text = false;
        let mut starts_item = false;
        // Paragraph of a tight list item, which the parser reports as bare inline events.
        let mut tight: Option<Leaf> = None;

        for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
            if skipped_depth > 0 {
                if in_text && matches!(event, Event::Start(_) | Event::Text(_) | Event::Code(_)) {
                    structure.record_text_start(source, index, range.start);
                }
                match event {
                    Event::Start(_) => skipped_depth = skipped_depth.saturating_add(1),
                    Event::End(_) => skipped_depth = skipped_depth.saturating_sub(1),
                    _ => {}
                }
                continue;
            }

            in_text = !matches!(
                event,
                Event::Start(Tag::Table(_) | Tag::CodeBlock(_) | Tag::HtmlBlock)
            );
            let first = index.line_of(range.start);
            let last = index.line_of(range.end.saturating_sub(1).max(range.start));
            let mut leaf = |kind, last| Leaf {
                kind,
                first,
                last,
                start: range.start,
                starts_item: core::mem::take(&mut starts_item),
            };
            match event {
                Event::Start(Tag::Item) => {
                    structure.leaves.extend(tight.take());
                    starts_item = true;
                    structure.mark_container(first, last);
                }
                Event::Start(Tag::List(_) | Tag::BlockQuote(_) | Tag::FootnoteDefinition(_)) => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                    structure.mark_container(first, last);
                    if let Event::Start(Tag::BlockQuote(_)) = event {
                        for depth in structure.quote_depth.iter_mut().take(last + 1).skip(first) {
                            *depth = depth.saturating_add(1);
                        }
                    }
                    if let Event::Start(Tag::FootnoteDefinition(_)) = event
                        && let Some(label) = parse_label(source, range.start)
                        && let Some(name) = source.get(label).and_then(|l| l.strip_prefix('^'))
                    {
                        structure.labels.footnotes.insert(normalize_label(name));
                    }
                }
                Event::End(
                    TagEnd::Item
                    | TagEnd::List(_)
                    | TagEnd::BlockQuote(_)
                    | TagEnd::FootnoteDefinition,
                ) => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                }
                Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                    mark_lines(&mut structure.verbatim, first, last);
                    mark_lines(&mut structure.in_block, first, last);
                    skipped_depth = 1;
                }
                Event::Start(Tag::Paragraph) => {
                    let leaf = leaf(LeafKind::Paragraph, last);
                    structure.leaves.extend(tight.take());
                    structure.push_leaf(leaf);
                    skipped_depth = 1;
                }
                Event::Start(Tag::Heading { .. }) => {
                    let is_atx = source
                        .get(range.start..)
                        .is_some_and(|rest| rest.starts_with('#'));
                    let leaf = if is_atx {
                        leaf(LeafKind::AtxHeading, first)
                    } else {
                        leaf(LeafKind::SetextHeading, last.saturating_sub(1))
                    };
                    structure.leaves.extend(tight.take());
                    structure.push_leaf(leaf);
                    mark_lines(&mut structure.in_block, first, last);
                    skipped_depth = 1;
                }
                Event::Start(Tag::Table(_)) => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                    for line in first..=last {
                        structure.push_leaf(Leaf {
                            kind: LeafKind::TableRow,
                            first: line,
                            last: line,
                            start: if line == first {
                                range.start
                            } else {
                                index.line_start(line).unwrap_or(0).saturating_add(
                                    structure.prefix_len(index, index.line(source, line), line),
                                )
                            },
                            starts_item: false,
                        });
                    }
                    skipped_depth = 1;
                }
                Event::Rule => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                    mark_lines(&mut structure.in_block, first, last);
                }
                event => {
                    if let Event::Start(_) = event {
                        skipped_depth = 1;
                    }
                    if range.is_empty() {
                        continue;
                    }
                    structure.record_text_start(source, index, range.start);
                    match &mut tight {
                        Some(paragraph) => paragraph.last = paragraph.last.max(last),
                        None => {
                            let mut paragraph = leaf(LeafKind::Paragraph, last);
                            paragraph.start = include_escape(source, range.start);
                            tight = Some(paragraph);
                        }
                    }
                    mark_lines(&mut structure.in_block, first, last);
                }
            }
        }
        structure.leaves.extend(tight.take());
        structure
    }

    fn push_leaf(&mut self, leaf: Leaf) {
        mark_lines(&mut self.in_block, leaf.first, leaf.last);
        self.leaves.push(leaf);
    }

    fn record_text_start(&mut self, source: &str, index: &LineIndex, offset: usize) {
        let line = index.line_of(offset);
        let start = include_escape(source, offset);
        let before = index
            .line_start(line)
            .and_then(|line_start| source.get(line_start..start));
        // Text after anything else belongs to a line that starts inside another construct.
        if before.is_some_and(|before| before.chars().all(|ch| " \t>".contains(ch)))
            && let Some(slot) = self.text_starts.get_mut(line)
        {
            slot.get_or_insert(start);
        }
    }

    fn mark_container(&mut self, first: usize, last: usize) {
        mark_lines(&mut self.in_container, first, last);
        for line in first..=last {
            if let Some(end) = self.container_ends.get_mut(line) {
                *end = last;
            }
        }
    }

    /// Finds the first `$$` math block or Liquid block among the paragraphs.
    fn find_opaque_block(&self, source: &str, index: &LineIndex) -> Option<(usize, usize)> {
        self.leaves
            .iter()
            .filter(|leaf| leaf.kind != LeafKind::AtxHeading)
            .flat_map(|leaf| (leaf.first..=leaf.last).map(move |line| (leaf, line)))
            .find_map(|(leaf, line)| {
                let start = if line == leaf.first {
                    leaf.start
                } else {
                    let text = index.line(source, line);
                    let indent = self.prefix_len(index, text, line);
                    if !self.is_in_container(line) && (indent > 3 || text.starts_with('\t')) {
                        return None;
                    }
                    index.line_start(line)?.saturating_add(indent)
                };
                let limit = self.container_ends.get(line).copied()?;
                let last = find_math_end(self, source, index, line, start, limit)
                    .or_else(|| find_liquid_end(source, index, start, limit))?;
                Some((line, last))
            })
    }

    fn mask_lines(&self, source: &mut String, index: &LineIndex, first: usize, last: usize) {
        for line_number in first..=last {
            let Some(line_start) = index.line_start(line_number) else {
                continue;
            };
            let line = index.line(source, line_number).to_owned();
            let prefix = if line_number == first {
                self.leaves
                    .iter()
                    .find(|leaf| leaf.first == first)
                    .map_or_else(
                        || self.prefix_len(index, &line, line_number),
                        |leaf| leaf.start.saturating_sub(line_start),
                    )
            } else if self.is_in_container(line_number) {
                self.prefix_len(index, &line, line_number)
            } else {
                0
            };
            let Some(content_len) = line.len().checked_sub(prefix).filter(|&len| len > 0) else {
                continue;
            };
            if line.get(prefix..).is_none_or(is_blank_line) {
                continue;
            }
            let start = line_start.saturating_add(prefix);
            let mask = format!("#{}", " ".repeat(content_len.saturating_sub(1)));
            source.replace_range(start..start.saturating_add(content_len), &mask);
        }
    }

    /// Finds the definitions on the lines that the parser reports no block for.
    fn collect_definitions(&mut self, source: &str, index: &LineIndex) {
        let mut line_number = 0usize;
        while line_number < index.line_count() {
            let Some((block, label)) = self.definition_from(source, index, line_number) else {
                line_number = line_number.saturating_add(1);
                continue;
            };
            line_number = block.last.saturating_add(1);
            self.labels.definitions.insert(label);
            self.definitions.push(block);
        }
    }

    fn definition_from(
        &self,
        source: &str,
        index: &LineIndex,
        first: usize,
    ) -> Option<(DefinitionBlock, String)> {
        let is_free = |line: usize| {
            !self.in_block.get(line).copied().unwrap_or(true)
                && !self.is_copied(line)
                && !is_blank_line(index.line(source, line))
        };
        if !is_free(first) {
            return None;
        }
        let line = index.line(source, first);
        let bracket = line.find('[')?;
        let is_prefix = line
            .get(..bracket)?
            .chars()
            .all(|ch| ch.is_ascii_digit() || " \t>*+-.)".contains(ch));
        if !is_prefix {
            return None;
        }

        // A definition spans at most the lines up to the next block or blank line.
        let mut text = line.get(bracket..)?.to_owned();
        let mut last = first;
        loop {
            // Later lines can only extend the definition with a title.
            let next = last.saturating_add(1);
            if next >= index.line_count() || !is_free(next) {
                break;
            }
            let line = index.line(source, next);
            text.push('\n');
            text.push_str(line.get(self.prefix_len(index, line, next)..).unwrap_or(""));
            last = next;
        }
        let (definition, end) = parse_definition(&text, 0)?;
        let lines = text.get(..end)?.matches('\n').count();
        let block = DefinitionBlock {
            first,
            last: first.saturating_add(lines),
            start: index.line_start(first)?.saturating_add(bracket),
        };
        Some((block, normalize_label(&definition.label)))
    }

    /// Returns `true` for a line of a code block or an HTML block.
    pub(super) fn is_verbatim(&self, line: usize) -> bool {
        self.verbatim.get(line).copied().unwrap_or(false)
    }

    /// Returns `true` for a line of a math block or a Liquid block.
    pub(super) fn is_opaque(&self, line: usize) -> bool {
        self.opaque.get(line).copied().unwrap_or(false)
    }

    /// Returns `true` for a line whose content is not Markdown text.
    pub(super) fn is_copied(&self, line: usize) -> bool {
        self.is_verbatim(line) || self.is_opaque(line)
    }

    pub(super) fn is_in_container(&self, line: usize) -> bool {
        self.in_container.get(line).copied().unwrap_or(false)
    }

    /// Computes the byte length of the block quote markers and the indentation at the start of
    /// `line`, which has the number `line_number`. A lazy continuation line has fewer markers than
    /// the block quotes around it.
    pub(super) fn prefix_len(&self, index: &LineIndex, line: &str, line_number: usize) -> usize {
        if let Some(start) = self.text_starts.get(line_number).copied().flatten()
            && let Some(line_start) = index.line_start(line_number)
        {
            return start.saturating_sub(line_start);
        }
        let is_space = [' ', '\t'];
        let mut rest = line.trim_start_matches(is_space);
        for _ in 0..self.quote_depth.get(line_number).copied().unwrap_or(0) {
            let Some(after_marker) = rest.strip_prefix('>') else {
                break;
            };
            rest = after_marker.trim_start_matches(is_space);
        }
        line.len().saturating_sub(rest.len())
    }

    /// Returns the block with inline content that contains `line`.
    pub(super) fn leaf_at(&self, line: usize) -> Option<&Leaf> {
        let index = self.leaves.partition_point(|leaf| leaf.last < line);
        self.leaves.get(index).filter(|leaf| leaf.first <= line)
    }

    /// Returns the definition that starts on `line`.
    pub(super) fn definition_at(&self, line: usize) -> Option<&DefinitionBlock> {
        let index = self
            .definitions
            .binary_search_by_key(&line, |block| block.first)
            .ok()?;
        self.definitions.get(index)
    }

    pub(super) fn labels(&self) -> &Labels {
        &self.labels
    }
}

/// Moves `offset` before the backslash that escapes the character there, because the parser
/// excludes the backslash from the range of an escaped character.
fn include_escape(source: &str, offset: usize) -> usize {
    let is_escaped = source
        .get(..offset)
        .is_some_and(|before| before.ends_with('\\'));
    offset.saturating_sub(usize::from(is_escaped))
}

fn mark_lines(flags: &mut [bool], first: usize, last: usize) {
    for line in first..=last {
        if let Some(flag) = flags.get_mut(line) {
            *flag = true;
        }
    }
}

/// Returns `true` when `line` contains only ASCII spaces and tabs (or is empty).
pub(super) fn is_blank_line(line: &str) -> bool {
    line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

/// Returns the last line of the `$$` math block whose opening fence starts at `start`.
fn find_math_end(
    structure: &Structure,
    source: &str,
    index: &LineIndex,
    line: usize,
    start: usize,
    limit: usize,
) -> Option<usize> {
    let size = run_length(source, start, b'$');
    let line_end = index.line_start(line)? + index.line(source, line).len();
    if size < 2 || source.get(start + size..line_end)?.contains('$') {
        return None;
    }
    let is_closing_fence = |&line: &usize| {
        let text = index.line(source, line);
        let fence = text
            .get(structure.prefix_len(index, text, line)..)
            .unwrap_or("")
            .trim_end_matches([' ', '\t']);
        fence.len() >= size && fence.bytes().all(|byte| byte == b'$')
    };
    (line + 1..=limit).find(is_closing_fence).or_else(|| {
        // An unclosed block ends with its container.
        (line..=limit).rfind(|&line| !is_blank_line(index.line(source, line)))
    })
}

/// Returns the last line of the Liquid block that starts at `start`: a tag that ends its line.
fn find_liquid_end(source: &str, index: &LineIndex, start: usize, limit: usize) -> Option<usize> {
    let end = scan_liquid(source, start)?;
    let last = index.line_of(end - 1);
    let line_end = index.line_start(last)? + index.line(source, last).len();
    (last <= limit && is_blank_line(source.get(end..line_end)?)).then_some(last)
}

/// Parts of an ATX heading line (CommonMark Section 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AtxHeading<'a> {
    pub(super) level: usize,
    /// Opening `#` sequence with the whitespace after it.
    pub(super) opening: &'a str,
    pub(super) content: &'a str,
    /// Optional closing `#` sequence with the whitespace around it.
    pub(super) closing: &'a str,
}

/// Splits an ATX heading (`1..=6` `#` followed by space/tab/EOL) that starts at the beginning of
/// `line`.
pub(super) fn parse_atx_heading(line: &str) -> Option<AtxHeading<'_>> {
    let is_space = [' ', '\t'];
    let after_hashes = line.trim_start_matches('#');
    let level = line.len().saturating_sub(after_hashes.len());
    if !(1..=6).contains(&level) || !(after_hashes.is_empty() || after_hashes.starts_with(is_space))
    {
        return None;
    }

    let rest = after_hashes.trim_start_matches(is_space);
    let trimmed = rest.trim_end_matches(is_space);
    let without_closing = trimmed.trim_end_matches('#');
    let content = if without_closing.is_empty() || without_closing.ends_with(is_space) {
        without_closing.trim_end_matches(is_space)
    } else {
        trimmed
    };
    Some(AtxHeading {
        level,
        opening: line.get(..line.len().saturating_sub(rest.len()))?,
        content,
        closing: rest.get(content.len()..)?,
    })
}
