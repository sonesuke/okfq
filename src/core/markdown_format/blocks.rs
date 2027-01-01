//! Block structure of a Markdown body: which lines hold code, HTML, headings, paragraphs, and link
//! reference definitions, and which lines lie inside a container block.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::inline::{Labels, scan_liquid};
use super::link::{normalize_label, parse_definition, parse_label, run_length};
use super::print::Indentation;
use super::rows::{find_gfm_pipes, split_cells, split_row};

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
    /// Table with its header, delimiter, and body rows.
    Table,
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

/// Lines that the Markdown parser reads differently from the reference.
#[derive(Debug)]
struct HiddenBlock {
    first: usize,
    last: usize,
    kind: HiddenKind,
}

#[derive(Debug)]
enum HiddenKind {
    /// Indented code after a table, which the parser reads as a row.
    Code,
    /// Math block or Liquid block.
    Opaque,
    /// Paragraph before a table whose header does not start with a pipe. The parser reads such a
    /// table as a part of the paragraph.
    Text(Leaf),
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
    /// Byte length of the container markers and the container indentation at the start of each line.
    marker_lens: Vec<usize>,
    /// Columns that these bytes fill, with tab stops of four.
    marker_columns: Vec<usize>,
    /// Lines with spaces that belong to the prefix of a container and can also belong to its content.
    shares_indentation: Vec<bool>,
    /// Paragraph continuation lines without the markers or the indentation of a container.
    lazy: Vec<bool>,
    /// Innermost container block of each line, as its last line.
    container_ends: Vec<usize>,
    /// Innermost container block of each line, as a number that no other container has.
    container_ids: Vec<usize>,
    container_count: usize,
    /// Offset of the last `}}` or `%}`, after which no Liquid tag starts.
    last_liquid_close: usize,
    /// Lines that end with a hard line break.
    hard_breaks: Vec<bool>,
    /// The structure that a renderer sees that reads math and Liquid blocks as text, when the body
    /// has such blocks.
    as_text: Option<Box<Structure>>,
    /// Blocks with inline content, in document order.
    leaves: Vec<Leaf>,
    /// Link reference definitions, in document order.
    definitions: Vec<DefinitionBlock>,
    labels: Labels,
}

impl Structure {
    pub(super) fn analyze(source: &str, index: &LineIndex) -> Self {
        let as_text = Self::analyze_with(source, index, false);
        let has_opaque_blocks = ["$$", "{{", "{%"].iter().any(|mark| source.contains(mark));
        if !has_opaque_blocks {
            return as_text;
        }
        let mut structure = Self::analyze_with(source, index, true);
        if structure.opaque.contains(&true) {
            structure.as_text = Some(Box::new(as_text));
        }
        structure
    }

    /// Parses the body and corrects what the Markdown parser reads differently from the reference.
    /// With `finds_opaque_blocks`, math blocks and Liquid blocks are blocks instead of text.
    fn analyze_with(source: &str, index: &LineIndex, finds_opaque_blocks: bool) -> Self {
        // An empty heading on each line of a hidden block ends the block before it, starts a new
        // one after it, and does not move the rest of the body.
        let mut masked = mask_table_lines(source, index);
        let mut structure = Self::parse(&masked, index);
        // A hidden line has no hard line break, so the breaks of every round are collected.
        let mut hard_breaks = structure.hard_breaks.clone();
        let mut hidden: Vec<HiddenBlock> = Vec::new();
        let mut is_hidden = vec![false; index.line_count()];
        loop {
            let blocks = structure.find_hidden_blocks(&masked, index, finds_opaque_blocks);
            // A hidden line is an empty heading, so each round hides more lines. The check only rules
            // out an endless loop.
            if blocks
                .first()
                .is_none_or(|block| is_hidden.get(block.first) == Some(&true))
            {
                break;
            }
            for block in &blocks {
                structure.mask_lines(&mut masked, index, block.first, block.last);
                mark_lines(&mut is_hidden, block.first, block.last);
            }
            hidden.extend(blocks);
            structure = Self::parse(&masked, index);
            for (known, found) in hard_breaks.iter_mut().zip(&structure.hard_breaks) {
                *known |= *found;
            }
        }

        structure
            .leaves
            .retain(|leaf| is_hidden.get(leaf.first) != Some(&true));
        for block in hidden {
            match block.kind {
                HiddenKind::Code => mark_lines(&mut structure.verbatim, block.first, block.last),
                HiddenKind::Opaque => mark_lines(&mut structure.opaque, block.first, block.last),
                HiddenKind::Text(leaf) => structure.leaves.push(leaf),
            }
        }
        structure.leaves.sort_by_key(|leaf| leaf.first);
        structure.hard_breaks = hard_breaks;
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
            marker_lens: vec![0; line_count],
            marker_columns: vec![0; line_count],
            lazy: vec![false; line_count],
            shares_indentation: vec![false; line_count],
            container_ends: vec![line_count.saturating_sub(1); line_count],
            container_ids: vec![0; line_count],
            hard_breaks: vec![false; line_count],
            last_liquid_close: source.rfind("}}").max(source.rfind("%}")).unwrap_or(0),
            ..Self::default()
        };

        let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
        // Nesting depth inside a block that is not a container, where the inner events are skipped.
        let mut skipped_depth = 0usize;
        let mut starts_item = false;
        // Paragraph of a tight list item, which the parser reports as bare inline events.
        let mut tight: Option<Leaf> = None;

        for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
            if event == Event::HardBreak {
                let line = index.line_of(range.start);
                mark_lines(&mut structure.hard_breaks, line, line);
            }
            if skipped_depth > 0 {
                match event {
                    Event::Start(_) => skipped_depth = skipped_depth.saturating_add(1),
                    Event::End(_) => skipped_depth = skipped_depth.saturating_sub(1),
                    _ => {}
                }
                continue;
            }

            let first = index.line_of(range.start);
            let mut last = index.line_of(range.end.saturating_sub(1).max(range.start));
            // The range of a list can end inside the indentation of the line after it.
            let last_start = index.line_start(last).unwrap_or(0);
            if last > first
                && range.end < last_start.saturating_add(index.line(source, last).len())
                && source.get(last_start..range.end).is_some_and(is_blank_line)
            {
                last = last.saturating_sub(1);
            }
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
                    structure.enter_item(source, index, first, last);
                }
                Event::Start(Tag::List(_) | Tag::BlockQuote(_) | Tag::FootnoteDefinition(_)) => {
                    structure.leaves.extend(tight.take());
                    starts_item = false;
                    structure.mark_container(first, last);
                    if let Event::Start(Tag::BlockQuote(_)) = event {
                        structure.enter_quote(source, index, first, last);
                    }
                    if let Event::Start(Tag::FootnoteDefinition(_)) = event
                        && let Some(label) = parse_label(source, range.start)
                        && let Some(name) = source.get(label).and_then(|l| l.strip_prefix('^'))
                    {
                        structure.labels.footnotes.insert(normalize_label(name));
                        structure.enter_footnote(source, index, first, last);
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
                    let leaf = leaf(LeafKind::Table, last);
                    structure.leaves.extend(tight.take());
                    structure.push_leaf(leaf);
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
        structure.correct_tables(source, index);
        structure
    }

    /// Reads each table of the parser as a paragraph whose header and delimiter row do not match for
    /// [`is_table_head`]. The parser does not see that the pipe in `\\\\|` ends a cell.
    fn correct_tables(&mut self, source: &str, index: &LineIndex) {
        for leaf_index in 0..self.leaves.len() {
            let is_wrong = self.leaves.get(leaf_index).is_some_and(|leaf| {
                let content = |line: usize| {
                    let text = index.line(source, line);
                    text.get(self.prefix_len(text, line)..).unwrap_or("")
                };
                leaf.kind == LeafKind::Table
                    && !is_table_head(content(leaf.first), content(leaf.first.saturating_add(1)))
            });
            if is_wrong && let Some(leaf) = self.leaves.get_mut(leaf_index) {
                leaf.kind = LeafKind::Paragraph;
            }
        }
    }

    fn push_leaf(&mut self, leaf: Leaf) {
        mark_lines(&mut self.in_block, leaf.first, leaf.last);
        self.leaves.push(leaf);
    }

    fn mark_container(&mut self, first: usize, last: usize) {
        mark_lines(&mut self.in_container, first, last);
        self.container_count = self.container_count.saturating_add(1);
        for line in first..=last {
            if let Some(end) = self.container_ends.get_mut(line) {
                *end = last;
            }
            if let Some(id) = self.container_ids.get_mut(line) {
                *id = self.container_count;
            }
        }
    }

    /// Consumes the markers of a block quote on its lines.
    fn enter_quote(&mut self, source: &str, index: &LineIndex, first: usize, last: usize) {
        for line in first..=last {
            self.consume(source, index, line, |rest| {
                let marker = rest.trim_start_matches(' ');
                let after_marker = (rest.len() - marker.len() <= 3)
                    .then(|| marker.strip_prefix('>'))
                    .flatten()?;
                Some(after_marker.strip_prefix(' ').unwrap_or(after_marker))
            });
        }
    }

    /// Consumes the marker of a list item, and its indentation on the lines after it.
    fn enter_item(&mut self, source: &str, index: &LineIndex, first: usize, last: usize) {
        let start = self.marker_columns.get(first).copied().unwrap_or(0);
        let mut width = 0;
        self.consume(source, index, first, |rest| {
            let width_of = |after: &str| {
                let consumed = rest.get(..rest.len().saturating_sub(after.len()));
                advance(start, consumed.unwrap_or("")).saturating_sub(start)
            };
            let marker = rest.trim_start_matches([' ', '\t']);
            let after_digits = marker.trim_start_matches(|ch: char| ch.is_ascii_digit());
            let after_marker = after_digits.strip_prefix(['-', '+', '*', '.', ')'])?;
            let marker_width = width_of(after_marker);
            let content = after_marker.trim_start_matches([' ', '\t']);
            // More than four columns belong to indented code, and an empty item needs one column.
            if content.is_empty() || width_of(content) > marker_width + 4 {
                width = marker_width + 1;
                return Some(
                    after_marker
                        .strip_prefix([' ', '\t'])
                        .unwrap_or(after_marker),
                );
            }
            width = width_of(content);
            Some(content)
        });
        for line in first.saturating_add(1)..=last {
            self.consume_indentation(source, index, line, width);
        }
    }

    /// Consumes the label of a footnote definition, and its indentation on the lines after it.
    fn enter_footnote(&mut self, source: &str, index: &LineIndex, first: usize, last: usize) {
        self.consume(source, index, first, |rest| {
            let (_, content) = rest.split_once("]:")?;
            Some(content.trim_start_matches([' ', '\t']))
        });
        for line in first.saturating_add(1)..=last {
            self.consume_indentation(source, index, line, 4);
        }
    }

    /// Consumes the indentation of a container that is `width` columns wide.
    fn consume_indentation(&mut self, source: &str, index: &LineIndex, line: usize, width: usize) {
        let start = self.marker_columns.get(line).copied().unwrap_or(0);
        let target = start.saturating_add(width);
        self.consume(source, index, line, |rest| {
            let mut column = start;
            let mut content = rest;
            while column < target {
                let after_space = content.strip_prefix([' ', '\t'])?;
                let space = content.get(..content.len() - after_space.len())?;
                column = advance(column, space);
                content = after_space;
            }
            Some(content)
        });
        if self.marker_columns.get(line) > Some(&target) {
            mark_lines(&mut self.shares_indentation, line, line);
        }
    }

    /// Extends the markers of `line` with what `strip` removes from the rest of the line. A line
    /// where it removes nothing is a lazy continuation line.
    fn consume<'a>(
        &mut self,
        source: &'a str,
        index: &LineIndex,
        line: usize,
        strip: impl FnOnce(&'a str) -> Option<&'a str>,
    ) {
        if self.is_lazy(line) {
            return;
        }
        let text = index.line(source, line);
        let (Some(marker_len), Some(column)) = (
            self.marker_lens.get_mut(line),
            self.marker_columns.get_mut(line),
        ) else {
            return;
        };
        let rest = text.get(*marker_len..).unwrap_or("");
        if is_blank_line(rest) {
            return;
        }
        match strip(rest) {
            Some(content) => {
                let consumed = rest.len().saturating_sub(content.len());
                *column = advance(*column, rest.get(..consumed).unwrap_or(""));
                *marker_len = marker_len.saturating_add(consumed);
            }
            None => mark_lines(&mut self.lazy, line, line),
        }
    }

    /// Finds the lines to hide, in document order. The search stops after a block whose content or
    /// end may change how the lines after it are parsed. Then, the caller hides the blocks found so
    /// far and parses again.
    fn find_hidden_blocks(
        &self,
        source: &str,
        index: &LineIndex,
        finds_opaque_blocks: bool,
    ) -> Vec<HiddenBlock> {
        let mut blocks: Vec<HiddenBlock> = Vec::new();
        let mut next = 0usize;
        for leaf in &self.leaves {
            let mut line = next.max(leaf.first);
            // The first line of the text at the end of the leaf, which is looked for only once.
            let mut text_start = None;
            let mut is_split_table = false;
            while line <= leaf.last {
                next = line.saturating_add(1);
                if is_split_table && !self.is_certainly_text(source, index, line, &['|', '{', '$'])
                {
                    return blocks;
                }
                if let Some(block) =
                    self.find_hidden_block(source, index, leaf, line, finds_opaque_blocks)
                {
                    let mut is_text_after = |line: usize| {
                        line >= *text_start
                            .get_or_insert_with(|| self.find_text_start(source, index, leaf))
                    };
                    let is_isolated = match block.kind {
                        // The rest of the paragraph consists of table rows.
                        HiddenKind::Text(_) => {
                            // A block hidden in the same paragraph moves the start of the text.
                            if blocks
                                .last()
                                .is_some_and(|previous| previous.last >= block.first)
                            {
                                return blocks;
                            }
                            next = leaf.last.saturating_add(1);
                            leaf.kind == LeafKind::Paragraph
                                && is_text_after(line.saturating_add(3))
                        }
                        HiddenKind::Code => {
                            next = block.last.saturating_add(1);
                            !is_split_table && is_text_after(next)
                        }
                        // The rows after the block are text or another table. Either way, the
                        // blocks to hide among them are the same.
                        HiddenKind::Opaque if leaf.kind == LeafKind::Table => {
                            next = block.last.saturating_add(1);
                            is_split_table = true;
                            block.last <= leaf.last
                        }
                        HiddenKind::Opaque => {
                            next = block.last.saturating_add(1);
                            self.is_isolated(source, index, block.first, block.last)
                        }
                    };
                    blocks.push(block);
                    if !is_isolated {
                        return blocks;
                    }
                }
                line = next;
            }
            let after = leaf.last.saturating_add(1);
            if is_split_table
                && after < index.line_count()
                && !is_blank_line(index.line(source, after))
            {
                // A block that ends a table does not always end a paragraph.
                return blocks;
            }
        }
        blocks
    }

    /// Returns the block to hide that is found on `line` of `leaf`.
    fn find_hidden_block(
        &self,
        source: &str,
        index: &LineIndex,
        leaf: &Leaf,
        line: usize,
        finds_opaque_blocks: bool,
    ) -> Option<HiddenBlock> {
        if leaf.kind == LeafKind::AtxHeading {
            return None;
        }
        if leaf.kind == LeafKind::Table
            && line > leaf.first.saturating_add(1)
            && self.is_indented_code(index.line(source, line), line)
        {
            return Some(HiddenBlock {
                first: line,
                last: line,
                kind: HiddenKind::Code,
            });
        }
        if finds_opaque_blocks
            && let Some(last) = self.find_opaque_block_end(source, index, leaf, line)
        {
            return Some(HiddenBlock {
                first: line,
                last,
                kind: HiddenKind::Opaque,
            });
        }
        // The parser can read the delimiter row as the header of a table after the paragraph.
        let after = leaf.last.saturating_add(1);
        let is_before_table = self
            .leaf_at(after)
            .is_some_and(|next| next.kind == LeafKind::Table);
        let limit = if is_before_table { after } else { leaf.last };
        if matches!(leaf.kind, LeafKind::Paragraph | LeafKind::SetextHeading)
            && line < leaf.last
            && self.is_table_start(source, index, line.saturating_add(1), limit)
            && !self.is_table_start(source, index, line, limit)
            // An empty heading on a lazy line would end its container.
            && !(leaf.first..=line).any(|line| self.is_lazy(line))
        {
            let mut text = leaf.clone();
            text.kind = LeafKind::Paragraph;
            text.last = line;
            return Some(HiddenBlock {
                first: leaf.first,
                last: line,
                kind: HiddenKind::Text(text),
            });
        }
        None
    }

    /// Returns the first line from which on the lines of `leaf` are paragraphs or table rows
    /// whichever block is before them, except for indented code.
    fn find_text_start(&self, source: &str, index: &LineIndex, leaf: &Leaf) -> usize {
        (leaf.first..=leaf.last)
            .rev()
            .take_while(|&line| {
                self.is_indented_code(index.line(source, line), line)
                    || (self.is_certainly_text(source, index, line, &['|'])
                        && !self.is_table_start(source, index, line, leaf.last))
            })
            .last()
            .unwrap_or_else(|| leaf.last.saturating_add(1))
    }

    /// Returns `true` when a table header is on `line` and its delimiter row on the next line.
    fn is_table_start(&self, source: &str, index: &LineIndex, line: usize, last: usize) -> bool {
        let next = line.saturating_add(1);
        if next > last
            || [line, next].into_iter().any(|line| {
                self.is_lazy(line) || self.is_indented_code(index.line(source, line), line)
            })
        {
            return false;
        }
        let content = |line: usize| {
            let text = index.line(source, line);
            text.get(self.prefix_len(text, line)..).unwrap_or("")
        };
        // The Markdown parser needs a pipe in both rows.
        content(line).contains('|') && is_table_head(content(line), content(next))
    }

    /// Returns `true` for a line that continues a paragraph and would also start one: it starts with
    /// a letter, with a number that is no list marker, or with one of `others`.
    fn is_certainly_text(
        &self,
        source: &str,
        index: &LineIndex,
        line: usize,
        others: &[char],
    ) -> bool {
        let text = index.line(source, line);
        !self.is_lazy(line)
            && !self.is_indented_code(index.line(source, line), line)
            && text
                .get(self.prefix_len(text, line)..)
                .is_some_and(|content| {
                    let after_digits = content.trim_start_matches(|ch: char| ch.is_ascii_digit());
                    let is_number =
                        after_digits.len() < content.len() && !after_digits.starts_with(['.', ')']);
                    is_number
                        || content.starts_with(|ch: char| {
                            ch.is_ascii_alphabetic() || !ch.is_ascii() || others.contains(&ch)
                        })
                })
    }

    /// Returns `true` when a line that is not a paragraph continuation would be indented code.
    pub(super) fn is_indented_code(&self, line: &str, line_number: usize) -> bool {
        let markers = self.marker_lens.get(line_number).copied().unwrap_or(0);
        let column = self.marker_columns.get(line_number).copied().unwrap_or(0);
        let indentation = line.get(markers..self.prefix_len(line, line_number));
        advance(column, indentation.unwrap_or("")).saturating_sub(column) >= 4
    }

    /// Returns the last line of the math or Liquid block that starts on `line` of `leaf`.
    fn find_opaque_block_end(
        &self,
        source: &str,
        index: &LineIndex,
        leaf: &Leaf,
        line: usize,
    ) -> Option<usize> {
        let start = if line == leaf.first {
            leaf.start
        } else if self.is_indented_code(index.line(source, line), line) {
            return None;
        } else {
            let text = index.line(source, line);
            index
                .line_start(line)?
                .saturating_add(self.prefix_len(text, line))
        };
        let limit = if self.is_lazy(line) && self.marker_lens.get(line) == Some(&0) {
            // A block on a line without any container marker lies outside the containers.
            index.line_count().saturating_sub(1)
        } else {
            self.container_ends.get(line).copied()?
        };
        find_math_end(self, source, index, line, start, limit).or_else(|| {
            (start < self.last_liquid_close)
                .then(|| find_liquid_end(source, index, start, limit))
                .flatten()
        })
    }

    /// Returns `true` when hiding the block `first..=last` does not change how the lines after it
    /// are parsed: the block ends inside a paragraph of the container it starts in, and the next
    /// line is blank, starts another block, or certainly starts a paragraph.
    fn is_isolated(&self, source: &str, index: &LineIndex, first: usize, last: usize) -> bool {
        let Some(end) = self
            .leaf_at(last)
            .filter(|leaf| leaf.kind == LeafKind::Paragraph)
        else {
            return false;
        };
        if self.container_ids.get(first) != self.container_ids.get(last) {
            return false;
        }
        if last == end.last {
            return true;
        }
        self.is_certainly_text(source, index, last.saturating_add(1), &['{', '$'])
    }

    fn mask_lines(&self, source: &mut String, index: &LineIndex, first: usize, last: usize) {
        for line_number in first..=last {
            let Some(line_start) = index.line_start(line_number) else {
                continue;
            };
            let line = index.line(source, line_number).to_owned();
            let prefix = self.marker_lens.get(line_number).copied().unwrap_or(0);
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

    /// Marks indented lines without a block after a container as a part of it. The range that the
    /// parser reports for a container does not include definitions at its end.
    fn extend_containers_over_definitions(&mut self, source: &str, index: &LineIndex) {
        let mut follows_container = false;
        for line in 0..index.line_count() {
            let text = index.line(source, line);
            if self.is_free(source, index, line) {
                if follows_container && text.starts_with([' ', '\t']) {
                    mark_lines(&mut self.in_container, line, line);
                }
            } else if !is_blank_line(text) {
                follows_container = false;
            }
            follows_container |= self.is_in_container(line);
        }
    }

    /// Finds the definitions on the lines that the parser reports no block for.
    fn collect_definitions(&mut self, source: &str, index: &LineIndex) {
        self.extend_containers_over_definitions(source, index);
        let mut line_number = 0usize;
        while line_number < index.line_count() {
            let first = line_number;
            // Text of consecutive lines without a block, and the offset of each line in it.
            let mut text = String::new();
            let mut starts = Vec::new();
            while self.is_free(source, index, line_number) {
                let line = index.line(source, line_number);
                starts.push(text.len());
                let prefix_len = self.prefix_len(line, line_number);
                text.push_str(line.get(prefix_len..).unwrap_or(""));
                text.push('\n');
                line_number = line_number.saturating_add(1);
            }
            line_number = line_number.saturating_add(1);

            let mut position = 0usize;
            while let Some(&start) = starts.get(position) {
                let line = first.saturating_add(position);
                position = position.saturating_add(1);
                let Some((definition, end)) = parse_definition(&text, start) else {
                    continue;
                };
                let extra_lines = text
                    .get(start..end)
                    .map_or(0, |text| text.matches('\n').count());
                position = position.saturating_add(extra_lines);
                let label = normalize_label(&definition.label);
                self.labels.definitions.insert(label);
                let text_len = index.line(source, line).len();
                let content_len = text
                    .get(start..)
                    .and_then(|rest| rest.split('\n').next())
                    .map_or(0, str::len);
                self.definitions.push(DefinitionBlock {
                    first: line,
                    last: line.saturating_add(extra_lines),
                    start: index
                        .line_start(line)
                        .unwrap_or(0)
                        .saturating_add(text_len.saturating_sub(content_len)),
                });
            }
        }
    }

    /// Returns `true` for a line that is not blank and belongs to no block except containers.
    fn is_free(&self, source: &str, index: &LineIndex, line: usize) -> bool {
        !self.in_block.get(line).copied().unwrap_or(true)
            && !self.is_copied(line)
            && !is_blank_line(index.line(source, line))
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

    /// Returns `true` when a renderer that reads math and Liquid blocks as text ends the line with a
    /// hard line break.
    pub(super) fn has_hard_break_as_text(&self, line: usize) -> bool {
        self.continues_as_text(line)
            && self
                .as_text
                .as_ref()
                .is_some_and(|structure| structure.hard_breaks.get(line) == Some(&true))
    }

    /// Returns `true` when a renderer that reads math and Liquid blocks as text reads the line and the
    /// next one as text of one paragraph or heading.
    pub(super) fn continues_as_text(&self, line: usize) -> bool {
        self.as_text.as_ref().is_some_and(|structure| {
            structure.leaf_at(line).is_some_and(|leaf| match leaf.kind {
                LeafKind::Paragraph | LeafKind::SetextHeading => line < leaf.last,
                LeafKind::AtxHeading | LeafKind::Table => false,
            })
        })
    }

    /// Returns `true` when a renderer that reads math and Liquid blocks as text reads the lines
    /// `first..=last` of a block with inline content as a part of one block of that kind.
    pub(super) fn is_same_as_text(&self, kind: LeafKind, first: usize, last: usize) -> bool {
        self.as_text.as_ref().is_none_or(|structure| {
            // The reference ends a container before a math or Liquid block without its marker.
            let is_same_container = (first..=last)
                .all(|line| structure.marker_lens.get(line) == self.marker_lens.get(line));
            is_same_container
                && structure.leaf_at(first).is_some_and(|leaf| {
                    let is_text =
                        |kind| matches!(kind, LeafKind::Paragraph | LeafKind::SetextHeading);
                    match kind {
                        LeafKind::Table => leaf.kind == kind && leaf.first == first,
                        LeafKind::AtxHeading => leaf.kind == kind,
                        LeafKind::Paragraph | LeafKind::SetextHeading => {
                            is_text(leaf.kind) && last <= leaf.last
                        }
                    }
                })
        })
    }

    /// Returns the paragraphs and headings of a renderer that reads math and Liquid blocks as text in
    /// which such a block lies.
    pub(super) fn split_paragraphs(&self) -> impl Iterator<Item = &Leaf> {
        self.as_text
            .iter()
            .flat_map(|structure| &structure.leaves)
            .filter(|leaf| {
                matches!(leaf.kind, LeafKind::Paragraph | LeafKind::SetextHeading)
                    && (leaf.first..=leaf.last).any(|line| self.is_opaque(line))
            })
    }

    /// Returns `true` when a renderer that reads math and Liquid blocks as text reads the line as
    /// code or HTML.
    pub(super) fn is_verbatim_as_text(&self, line: usize) -> bool {
        self.as_text
            .as_ref()
            .is_some_and(|structure| structure.is_verbatim(line))
    }

    /// Returns `true` when a definition starts on `line` in the same container also for a renderer
    /// that reads math and Liquid blocks as text.
    pub(super) fn is_definition_as_text(&self, line: usize) -> bool {
        self.as_text.as_ref().is_none_or(|structure| {
            structure.definition_at(line).is_some()
                && structure.marker_lens.get(line) == self.marker_lens.get(line)
        })
    }

    /// Labels for a renderer that reads math and Liquid blocks as text.
    pub(super) fn labels_as_text(&self) -> &Labels {
        self.as_text
            .as_ref()
            .map_or(&self.labels, |structure| &structure.labels)
    }

    /// Returns `true` for a paragraph continuation line that lacks a marker or the indentation of a
    /// container.
    pub(super) fn is_lazy(&self, line: usize) -> bool {
        self.lazy.get(line).copied().unwrap_or(false)
    }

    pub(super) fn is_in_container(&self, line: usize) -> bool {
        self.in_container.get(line).copied().unwrap_or(false)
    }

    /// Returns the byte length of the container markers and the indentation at the start of `line`,
    /// which has the number `line_number`.
    pub(super) fn prefix_len(&self, line: &str, line_number: usize) -> usize {
        let markers = self.marker_lens.get(line_number).copied().unwrap_or(0);
        let rest = line.get(markers..).unwrap_or("");
        line.len()
            .saturating_sub(rest.trim_start_matches([' ', '\t']).len())
    }

    /// Returns how `line` is indented further than the content of its container.
    pub(super) fn indentation(&self, line: &str, line_number: usize) -> Indentation {
        let markers = self.marker_lens.get(line_number).copied().unwrap_or(0);
        if self.is_indented_code(line, line_number) {
            Indentation::Full
        } else if self.prefix_len(line, line_number) > markers
            || self.shares_indentation.get(line_number) == Some(&true)
        {
            Indentation::Some
        } else {
            Indentation::None
        }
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

/// Returns the column after `text`, which starts at `column`, with tab stops of four.
fn advance(column: usize, text: &str) -> usize {
    text.bytes().fold(column, |column, byte| match byte {
        b'\t' => column - column % 4 + 4,
        _ => column + 1,
    })
}

/// Replaces a character with a letter on lines that the Markdown parser reads differently:
///
/// - the pipe of a line that holds only one pipe, which is an empty row for GFM,
/// - the backslash at the end of a header row, which escapes nothing,
/// - the last pipe of a delimiter row such as `- | -` that starts a list item.
fn mask_table_lines(source: &str, index: &LineIndex) -> String {
    let content = |line: usize| {
        let text = index.line(source, line);
        text.trim_start_matches([' ', '\t', '>'])
            .trim_end_matches([' ', '\t'])
    };
    let mut masked = source.to_owned();
    for line in 0..index.line_count() {
        let text = content(line);
        let next = content(line.saturating_add(1));
        let previous = line.checked_sub(1).map_or("", content);
        let is_row = line > 0 && text == "|" && !is_delimiter_row(next);
        let is_header = text.ends_with('\\') && is_table_head(text, next);
        let is_list_item = text.starts_with("- ")
            && is_delimiter_row(text)
            && count_gfm_cells(previous) == count_gfm_cells(text)
            && !is_table_head(previous, text);
        let offset = if is_row || is_list_item {
            index.line(source, line).rfind('|')
        } else if is_header {
            index.line(source, line).rfind('\\')
        } else {
            None
        };
        if let Some(offset) = offset
            && let Some(start) = index.line_start(line)
        {
            let start = start.saturating_add(offset);
            masked.replace_range(start..start.saturating_add(1), "x");
        }
    }
    masked
}

/// Returns `true` when GFM reads two lines without indentation as the header and the delimiter row
/// of a table. One of them can lack a pipe when the table has one column.
///
/// A delimiter row such as `- | -` starts a list item for GFM. It makes a table only for okfq, so the
/// cells that okfq reads in the header have to match too.
pub(super) fn is_table_head(header: &str, delimiter: &str) -> bool {
    let columns = count_gfm_cells(delimiter);
    is_delimiter_row(delimiter)
        && count_gfm_cells(header) == columns
        && (!delimiter.starts_with("- ") || split_row(header, None).0.len() == columns)
}

/// Returns `true` for a line that could be the delimiter row of a table, unless it is a thematic break
/// or the underline of a heading.
pub(super) fn is_delimiter_row(line: &str) -> bool {
    line.contains(['|', ':'])
        && split_cells(line, &find_gfm_pipes(line))
            .into_iter()
            .all(|cell| {
                let cell = line.get(cell).unwrap_or("");
                let cell = cell.strip_prefix(':').unwrap_or(cell);
                let dashes = cell.strip_suffix(':').unwrap_or(cell);
                !dashes.is_empty() && dashes.bytes().all(|byte| byte == b'-')
            })
}

/// Counts the cells of a table row as GFM does: also a pipe inside a code span ends a cell.
fn count_gfm_cells(row: &str) -> usize {
    split_cells(row, &find_gfm_pipes(row)).len()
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
            .get(structure.prefix_len(text, line)..)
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
    let limit_end = index.line_start(limit)? + index.line(source, limit).len();
    let end = scan_liquid(source.get(..limit_end)?, start)?;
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
