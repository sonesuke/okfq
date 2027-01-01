//! Cells of GFM table rows.
//!
//! GFM ends a cell at every pipe that no backslash escapes. okfq also lays out tables whose cells
//! contain such a pipe inside a code span, so a row can have two readings.

use core::ops::Range;

/// Returns the cells of a row of a table with `columns` columns, as byte ranges without the
/// whitespace around them, and whether the reading of GFM decides them.
///
/// The reading of GFM decides, unless it finds more cells than the table has columns. Then, a pipe
/// inside a code span does not end a cell. `columns` is `None` for a table that GFM does not read as
/// one.
pub(super) fn split_row(row: &str, columns: Option<usize>) -> (Vec<Range<usize>>, bool) {
    let gfm_cells = split_cells(row, &find_gfm_pipes(row));
    if columns.is_some_and(|columns| gfm_cells.len() <= columns) {
        return (gfm_cells, true);
    }
    (split_cells(row, &find_separator_pipes(row)), false)
}

/// Returns the cells of a row as GFM reads them.
pub(super) fn split_gfm_row(row: &str) -> Vec<Range<usize>> {
    split_cells(row, &find_gfm_pipes(row))
}

/// Returns `true` when a pipe that could end a cell is in `row`.
pub(super) fn has_separator(row: &str) -> bool {
    !find_separator_pipes(row).is_empty()
}

/// Splits a row at `pipes`, without the optional pipes at its ends.
pub(super) fn split_cells(row: &str, pipes: &[usize]) -> Vec<Range<usize>> {
    let is_space = [' ', '\t'];
    let content_end = row.trim_end_matches(is_space).len();
    let content_start = row.len() - row.trim_start_matches(is_space).len();
    let mut pipes = pipes;
    let mut start = content_start;
    let mut end = content_end;
    if let [first, rest @ ..] = pipes
        && *first == content_start
    {
        pipes = rest;
        start = first.saturating_add(1);
    }
    if let [rest @ .., last] = pipes
        && last.saturating_add(1) == content_end
    {
        pipes = rest;
        end = *last;
    }

    let mut cells = Vec::with_capacity(pipes.len().saturating_add(1));
    for &pipe in pipes.iter().chain([&end]) {
        let cell = row.get(start..pipe).unwrap_or("");
        let trimmed_end = start.saturating_add(cell.trim_end_matches(is_space).len());
        let leading = cell.len() - cell.trim_start_matches(is_space).len();
        cells.push(start.saturating_add(leading).min(trimmed_end)..trimmed_end);
        start = pipe.saturating_add(1);
    }
    cells
}

/// Finds the pipes that no backslash escapes.
pub(super) fn find_gfm_pipes(row: &str) -> Vec<usize> {
    let mut pipes = Vec::new();
    let mut is_escaped = false;
    for (offset, byte) in row.bytes().enumerate() {
        if byte == b'|' && !is_escaped {
            pipes.push(offset);
        }
        is_escaped = byte == b'\\' && !is_escaped;
    }
    pipes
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
