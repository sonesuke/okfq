//! Pure deterministic document- and bundle-level formatting entry points composing the canonical
//! YAML 1.2 frontmatter formatter with the Markdown body and UAX #11 GFM table formatter.

use core::fmt;

use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::core::bundle::{BundleSnapshot, has_dot_path_segment, is_markdown_path};
use crate::core::frontmatter::{FrontmatterSplit, split_frontmatter};
use crate::core::frontmatter_format::{
    FormatError, compose_document, extract_and_format_frontmatter,
};
use crate::core::markdown_format::{
    format_markdown_body, have_same_cells, have_same_heading_content,
};
use crate::core::reference::LineOffsetIndex;

/// Cause of the first differing line between an unformatted in-bundle `.md` document and its
/// canonical formatted output (`docs/behaviors/format.md`, `REQ-FMT-06`, `REQ-FMT-08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormatDiffReason {
    /// GFM table column alignment, delimiter width, or row padding differs.
    TableAlignment,
    /// Trailing spaces or tabs (or the spacing and the closing `#` sequence of a heading) differ.
    TrailingWhitespace,
    /// Inline content or a link reference definition of the Markdown body is spelled differently
    /// (such as `*a*` as `_a_`, or a run of spaces as one space).
    InlineMarkup,
    /// Line ending differs (CRLF `\r\n`, bare CR `\r`, or missing trailing LF at EOF).
    LineEnding,
    /// Blank-line count or spacing around blocks, headings, closing `---`, or EOF differs, or a
    /// blank line inside the frontmatter is removed.
    BlankLines,
    /// A non-empty YAML flow sequence (`[...]`) value is emitted as a block sequence.
    FlowSequenceToBlockSequence,
    /// A non-empty YAML flow mapping (`{...}`) value is emitted as a block mapping.
    FlowMappingToBlockMapping,
    /// Leading whitespace of a frontmatter line, or the whitespace after its `-` item marker,
    /// differs (block collections are emitted with 2-space indentation).
    FrontmatterIndentation,
    /// Whitespace between the tokens of a frontmatter line differs (such as `type:   Concept`).
    FrontmatterSpacing,
    /// A YAML comment inside the frontmatter is removed.
    FrontmatterComments,
    /// Quote characters were added, removed, or switched on a frontmatter scalar or key.
    ScalarQuoting,
    /// An unquoted frontmatter scalar is written differently (such as `0x10` as `16`, `TRUE` as
    /// `true`, or `~` as `null`), or any other difference inside the frontmatter.
    ScalarSpelling,
}

impl FormatDiffReason {
    /// Returns the canonical human-readable reason label matching `docs/behaviors/format.md`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TableAlignment => "table alignment",
            Self::TrailingWhitespace => "trailing whitespace",
            Self::InlineMarkup => "inline markup",
            Self::LineEnding => "line ending",
            Self::BlankLines => "blank lines",
            Self::FlowSequenceToBlockSequence => "flow sequence to block sequence",
            Self::FlowMappingToBlockMapping => "flow mapping to block mapping",
            Self::FrontmatterIndentation => "frontmatter indentation",
            Self::FrontmatterSpacing => "frontmatter spacing",
            Self::FrontmatterComments => "frontmatter comments",
            Self::ScalarQuoting => "scalar quoting",
            Self::ScalarSpelling => "scalar spelling",
        }
    }
}

impl fmt::Display for FormatDiffReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Location and cause of the first formatting difference in an unformatted Markdown document
/// (`docs/behaviors/format.md`, `REQ-FMT-06`, `REQ-FMT-08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FormatDifference {
    /// 1-based line number of the first differing line from the beginning of the file
    /// (including frontmatter).
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
    /// Cause of the first differing line.
    pub reason: FormatDiffReason,
}

/// A formatting difference finding emitted in `format --check` mode (`REQ-FMT-06`, `REQ-FMT-08`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FormatCheckFinding {
    /// Bundle-relative path of the unformatted Markdown file.
    pub path: String,
    /// 1-based line number of the first differing line from the beginning of the file
    /// (including frontmatter).
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
    /// Cause of the first differing line.
    pub reason: FormatDiffReason,
}

impl fmt::Display for FormatCheckFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.reason)
    }
}

/// Result of formatting one in-bundle Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedDocument {
    /// Formatted document text.
    pub content: String,
    /// `true` when `content` differs byte-for-byte from the original document.
    pub changed: bool,
    /// First differing line location and cause when `changed` is `true`, or `None` when already
    /// formatted.
    pub first_difference: Option<FormatDifference>,
}

impl FormattedDocument {
    /// Returns `true` when this document's formatted content differs from its original content.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
    }
}

/// Result of formatting one in-bundle Markdown file inside a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedFile {
    /// Bundle-relative path of the formatted Markdown file.
    pub path: String,
    /// Formatted document text.
    pub content: String,
    /// `true` when `content` differs byte-for-byte from the original file content.
    pub changed: bool,
    /// First differing line location and cause when `changed` is `true`, or `None` when already
    /// formatted.
    pub first_difference: Option<FormatDifference>,
}

impl FormattedFile {
    /// Returns `true` when this file's formatted content differs from its original content.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
    }

    /// Converts this changed file into a [`FormatCheckFinding`], or returns `None` when already
    /// formatted.
    #[must_use]
    pub fn check_finding(&self) -> Option<FormatCheckFinding> {
        if !self.changed {
            return None;
        }
        let diff = self.first_difference.unwrap_or(FormatDifference {
            line: 1,
            column: 1,
            reason: FormatDiffReason::BlankLines,
        });
        Some(FormatCheckFinding {
            path: self.path.clone(),
            line: diff.line,
            column: diff.column,
            reason: diff.reason,
        })
    }
}

/// Result of formatting every in-bundle Markdown file of a bundle snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormattedBundle {
    /// Successfully formatted files in deterministic sorted bundle-relative path order.
    pub files: Vec<FormattedFile>,
    /// Typed formatting errors (files left unformatted) in deterministic sorted path order.
    pub errors: Vec<FormatError>,
}

impl FormattedBundle {
    /// Returns `true` when at least one successfully formatted file changed.
    #[must_use]
    pub fn has_changes(&self) -> bool {
        self.files.iter().any(FormattedFile::changed)
    }

    /// Returns `true` when at least one file has a formatting error.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// Returns all successfully formatted files whose content changed, in sorted path order.
    pub fn changed_files(&self) -> impl Iterator<Item = &FormattedFile> {
        self.files.iter().filter(|file| file.changed)
    }

    /// Returns typed [`FormatCheckFinding`] values for all unformatted files in sorted path order.
    #[must_use]
    pub fn check_findings(&self) -> Vec<FormatCheckFinding> {
        self.files
            .iter()
            .filter_map(FormattedFile::check_finding)
            .collect()
    }
}

/// Formats one in-bundle `.md` document: canonically re-emits its YAML 1.2 frontmatter (never
/// inventing frontmatter), applies Markdown body normalization and UAX #11 GFM table alignment to
/// its body, and separates a non-empty body from the closing `---` with a single
/// blank line (`docs/behaviors/format.md`, `REQ-FMT-02`, `REQ-FMT-03`, `REQ-FMT-04`, `REQ-FMT-08`).
///
/// Strictly deterministic and idempotent:
/// `format_document(path, &format_document(path, doc)?.content)? == format_document(path, doc)?`.
///
/// # Errors
///
/// Returns [`FormatError`] retaining `path`, 1-based `(line, column)`, and cause when frontmatter
/// is forbidden on a reserved file, unclosed, invalid YAML 1.2, not a mapping, or contains
/// duplicate keys.
pub fn format_document(path: &str, content: &str) -> Result<FormattedDocument, FormatError> {
    let extracted = extract_and_format_frontmatter(path, content)?;
    let body = format_markdown_body(extracted.body);
    let formatted = match extracted.frontmatter {
        Some(frontmatter) => compose_document(Some(frontmatter), &body),
        None if body == "---" || body.starts_with("---\n") => format!("\n{body}"),
        None => body,
    };
    let first_difference = compute_first_difference(content, &formatted);
    Ok(FormattedDocument {
        changed: first_difference.is_some(),
        content: formatted,
        first_difference,
    })
}

/// Formats every in-bundle `.md` file of `snapshot` (concepts, reserved `index.md` / `log.md`, and
/// non-concept `.md` files) in deterministic sorted path order, skipping dot-paths and non-`.md`
/// files (`SPEC.md` Section 3.2, `REQ-FMT-02`, `REQ-FMT-07`).
///
/// Each file either yields a [`FormattedFile`] with its formatted content, change flag, and first
/// difference location/reason, or a typed [`FormatError`] in `errors`; files with errors are never
/// reformatted. Callers decide whether to write `changed` files (`write` mode) or only report them
/// (`check` mode).
#[must_use]
pub fn format_bundle(snapshot: &BundleSnapshot) -> FormattedBundle {
    let mut files = Vec::new();
    let mut errors = Vec::new();

    for (path, content) in snapshot.markdown_files() {
        if !is_markdown_path(path) || has_dot_path_segment(path) {
            continue;
        }
        match format_document(path, content) {
            Ok(document) => files.push(FormattedFile {
                path: path.clone(),
                content: document.content,
                changed: document.changed,
                first_difference: document.first_difference,
            }),
            Err(error) => errors.push(error),
        }
    }

    FormattedBundle { files, errors }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineEnding {
    Lf,
    Crlf,
    Cr,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PhysicalLine<'a> {
    text: &'a str,
    ending: LineEnding,
}

fn split_lines_with_endings(text: &str) -> Vec<PhysicalLine<'_>> {
    if text.is_empty() {
        return Vec::new();
    }

    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut pos = 0usize;

    while let Some(&byte) = bytes.get(pos) {
        if byte == b'\n' {
            let line_text = text.get(start..pos).unwrap_or("");
            lines.push(PhysicalLine {
                text: line_text,
                ending: LineEnding::Lf,
            });
            pos = pos.saturating_add(1);
            start = pos;
        } else if byte == b'\r' {
            let line_text = text.get(start..pos).unwrap_or("");
            if bytes.get(pos.saturating_add(1)) == Some(&b'\n') {
                lines.push(PhysicalLine {
                    text: line_text,
                    ending: LineEnding::Crlf,
                });
                pos = pos.saturating_add(2);
            } else {
                lines.push(PhysicalLine {
                    text: line_text,
                    ending: LineEnding::Cr,
                });
                pos = pos.saturating_add(1);
            }
            start = pos;
        } else {
            pos = pos.saturating_add(1);
        }
    }

    if start < text.len() {
        let line_text = text.get(start..).unwrap_or("");
        lines.push(PhysicalLine {
            text: line_text,
            ending: LineEnding::None,
        });
    }

    lines
}

fn is_blank_line(line: &str) -> bool {
    line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

fn first_diff_column(left: &str, right: &str) -> usize {
    let mut col = 1usize;
    let mut left_chars = left.chars();
    let mut right_chars = right.chars();
    loop {
        match (left_chars.next(), right_chars.next()) {
            (Some(l), Some(r)) if l == r => col = col.saturating_add(1),
            _ => return col,
        }
    }
}

/// Classifies the first differing line that lies inside the original frontmatter
/// (`docs/behaviors/format.md`, `REQ-FMT-08`): `original` is the line of the unformatted document
/// and `formatted` the line at the same position in the formatted output (`None` when the
/// formatted document has no line there).
///
/// The rules are tried in the order the behavior document lists them, so the first that holds
/// names the kind of normalization.
fn classify_frontmatter_line(original: &str, formatted: Option<&str>) -> FormatDiffReason {
    let Some(formatted) = formatted else {
        return if is_comment_line(original) {
            FormatDiffReason::FrontmatterComments
        } else {
            FormatDiffReason::ScalarSpelling
        };
    };

    if is_blank_line(original) != is_blank_line(formatted) {
        return FormatDiffReason::BlankLines;
    }
    if let Some(kind) = flow_collection_start(original)
        && flow_collection_start(formatted).is_none()
    {
        return kind;
    }
    if original.trim() == "-" || indentation_skeleton(original) == indentation_skeleton(formatted) {
        return FormatDiffReason::FrontmatterIndentation;
    }
    if original.split_whitespace().eq(formatted.split_whitespace()) {
        return FormatDiffReason::FrontmatterSpacing;
    }
    if is_comment_line(original)
        || original
            .split_once(" #")
            .is_some_and(|(before, _)| before.trim_end() == formatted.trim_end())
    {
        return FormatDiffReason::FrontmatterComments;
    }
    if original.contains(['\'', '"']) || formatted.contains(['\'', '"']) {
        return FormatDiffReason::ScalarQuoting;
    }
    FormatDiffReason::ScalarSpelling
}

/// Returns `true` when `line` is a YAML comment line (its first non-whitespace character is `#`).
fn is_comment_line(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// Returns the value of a frontmatter line: the text after the leading whitespace, an optional
/// `- ` item marker (a lone `-` yields an empty value), an optional `key:` (a colon followed by a
/// space or the end of the line), and an optional tag (a `!` token and the following whitespace).
fn frontmatter_line_value(line: &str) -> &str {
    let mut rest = line.trim_start();
    if let Some(after_dash) = rest.strip_prefix('-') {
        if after_dash.starts_with(char::is_whitespace) {
            rest = after_dash.trim_start();
        } else if after_dash.is_empty() {
            return "";
        }
    }

    let colon = rest.char_indices().find(|&(idx, ch)| {
        ch == ':' && (idx + 1 == rest.len() || rest[idx + 1..].starts_with(char::is_whitespace))
    });
    let mut value = match colon {
        Some((idx, _)) => rest[idx + 1..].trim_start(),
        None => rest,
    };

    if let Some(tag) = value.strip_prefix('!') {
        value = match tag.find(char::is_whitespace) {
            Some(end) => tag[end..].trim_start(),
            None => "",
        };
    }
    value
}

/// Returns the flow-to-block reason when the value of a frontmatter line starts a flow
/// collection (`[` for a sequence, `{` for a mapping), or `None` when it starts with anything else.
fn flow_collection_start(line: &str) -> Option<FormatDiffReason> {
    match frontmatter_line_value(line).chars().next()? {
        '[' => Some(FormatDiffReason::FlowSequenceToBlockSequence),
        '{' => Some(FormatDiffReason::FlowMappingToBlockMapping),
        _ => None,
    }
}

/// Returns `line` without its leading whitespace and without the `- ` item marker that may follow
/// it, so that two lines differing only in indentation compare equal.
fn indentation_skeleton(line: &str) -> &str {
    let rest = line.trim_start();
    match rest.strip_prefix('-') {
        Some(after_dash) if after_dash.starts_with(char::is_whitespace) => after_dash.trim_start(),
        _ => rest,
    }
}

fn mark_formatted_table_lines(formatted: &str, total_lines: usize) -> Vec<bool> {
    let mut flags = vec![false; total_lines];
    let split = split_frontmatter(formatted);
    let (body, body_start_idx) = match split {
        FrontmatterSplit::Closed { body, .. } => (body, split.body_start_line().saturating_sub(1)),
        FrontmatterSplit::None { body } => (body, 0),
        FrontmatterSplit::Unclosed => (formatted, 0),
    };

    if body.is_empty() {
        return flags;
    }

    let line_index = LineOffsetIndex::new(body);
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        if let Event::Start(Tag::Table(_)) = event
            && !range.is_empty()
        {
            let first = line_index
                .position_of(range.start, body_start_idx)
                .line
                .saturating_sub(1);
            let last = line_index
                .position_of(range.end.saturating_sub(1), body_start_idx)
                .line
                .saturating_sub(1);
            for idx in first..=last {
                if let Some(slot) = flags.get_mut(idx) {
                    *slot = true;
                }
            }
        }
    }

    flags
}

fn compute_first_difference(original: &str, formatted: &str) -> Option<FormatDifference> {
    if original == formatted {
        return None;
    }

    let orig_lines = split_lines_with_endings(original);
    let fmt_lines = split_lines_with_endings(formatted);
    let orig_frontmatter_end_idx = match split_frontmatter(original) {
        FrontmatterSplit::Closed { raw_yaml, .. } => {
            let yaml_newlines = raw_yaml.bytes().filter(|&byte| byte == b'\n').count();
            Some(yaml_newlines.saturating_add(1))
        }
        FrontmatterSplit::None { .. } | FrontmatterSplit::Unclosed => None,
    };
    let table_lines = mark_formatted_table_lines(formatted, fmt_lines.len());

    let total = orig_lines.len().max(fmt_lines.len());
    for i in 0..total {
        let line_num = i.saturating_add(1);
        match (orig_lines.get(i), fmt_lines.get(i)) {
            (Some(o), Some(f)) if o == f => {}
            (Some(o), Some(f)) => {
                if o.text == f.text {
                    return Some(FormatDifference {
                        line: line_num,
                        column: o.text.chars().count().saturating_add(1),
                        reason: FormatDiffReason::LineEnding,
                    });
                }
                if o.text.trim_end_matches([' ', '\t']) == f.text {
                    return Some(FormatDifference {
                        line: line_num,
                        column: f.text.chars().count().saturating_add(1),
                        reason: FormatDiffReason::TrailingWhitespace,
                    });
                }
                if orig_frontmatter_end_idx.is_some_and(|end_idx| i <= end_idx) {
                    return Some(FormatDifference {
                        line: line_num,
                        column: first_diff_column(o.text, f.text),
                        reason: classify_frontmatter_line(o.text, Some(f.text)),
                    });
                }
                if is_blank_line(o.text) != is_blank_line(f.text) {
                    return Some(FormatDifference {
                        line: line_num,
                        column: 1,
                        reason: FormatDiffReason::BlankLines,
                    });
                }
                let is_table_line = table_lines.get(i).copied().unwrap_or(false);
                let is_same_text = o.text.trim_end_matches([' ', '\t'])
                    == f.text.trim_end_matches([' ', '\t'])
                    || have_same_heading_content(o.text, f.text);
                let reason = if is_table_line && have_same_cells(o.text, f.text) {
                    FormatDiffReason::TableAlignment
                } else if is_same_text {
                    FormatDiffReason::TrailingWhitespace
                } else {
                    FormatDiffReason::InlineMarkup
                };
                return Some(FormatDifference {
                    line: line_num,
                    column: first_diff_column(o.text, f.text),
                    reason,
                });
            }
            (Some(o), None) => {
                let reason = if o.text.is_empty() {
                    FormatDiffReason::BlankLines
                } else if is_blank_line(o.text) {
                    FormatDiffReason::TrailingWhitespace
                } else if orig_frontmatter_end_idx.is_some_and(|end_idx| i <= end_idx) {
                    classify_frontmatter_line(o.text, None)
                } else {
                    FormatDiffReason::BlankLines
                };
                return Some(FormatDifference {
                    line: line_num,
                    column: 1,
                    reason,
                });
            }
            (None, Some(_)) => {
                return Some(FormatDifference {
                    line: orig_lines.len().max(1),
                    column: 1,
                    reason: FormatDiffReason::BlankLines,
                });
            }
            (None, None) => {}
        }
    }

    Some(FormatDifference {
        line: 1,
        column: 1,
        reason: FormatDiffReason::BlankLines,
    })
}

#[cfg(test)]
mod tests {
    use core::error::Error;

    use super::{FormattedDocument, format_bundle, format_document};
    use crate::core::bundle::BundleSnapshot;
    use crate::core::frontmatter_format::FormatErrorCause;
    use crate::core::validate::validate_bundle;

    fn assert_idempotent(path: &str, input: &str) -> FormattedDocument {
        let once = format_document(path, input).expect("first format_document should pass");
        let twice =
            format_document(path, &once.content).expect("second format_document should pass");
        assert_eq!(
            twice.content, once.content,
            "format_document must be idempotent:\n{once:?}\n{twice:?}"
        );
        assert!(!twice.changed, "second pass must report no change");
        once
    }

    #[test]
    fn composes_yaml_frontmatter_with_markdown_body_and_gfm_table() {
        let input = "\
---\r\ntype:    Concept\r\ntitle: 'Revenue'\r\nokf_version: '0.3'\r\ntags: [finance, kpi]\r\n---\r\n#   Revenue  ##\r\n\r\n\r\nSome text.  \r\n\r\n| \u{9805}\u{76ee} | \u{5024} | \u{5099}\u{8003} |\r\n| --- | --- | --- |\r\n| \u{58f2}\u{4e0a} | 100 | \u{2014} |\r\n| \u{5229}\u{76ca} | 50 |\r\n\r\n\r\n-   item\r\n";
        let expected = "\
---
type: Concept
title: Revenue
okf_version: \"0.3\"
tags:
  - finance
  - kpi
---

# Revenue

Some text.

| \u{9805}\u{76ee} | \u{5024}  | \u{5099}\u{8003} |
| ---- | --- | ---- |
| \u{58f2}\u{4e0a} | 100 | \u{2014}    |
| \u{5229}\u{76ca} | 50  |      |

-   item
";

        let formatted = assert_idempotent_doc("concepts/revenue.md", input);
        assert_eq!(formatted, expected);
    }

    fn assert_idempotent_doc(path: &str, input: &str) -> String {
        let document = assert_idempotent(path, input);
        assert!(document.changed, "unformatted input must report changed");
        document.content
    }

    #[test]
    fn formats_frontmatter_less_documents_body_only_without_inventing_frontmatter() {
        let readme = assert_idempotent_doc(
            "README.md",
            "#   Readme\r\n\r\n\r\n\r\n| a | b |\r\n|---|---|\r\n| 1 | 2 |\r\n",
        );
        assert_eq!(
            readme,
            "# Readme\n\n| a   | b   |\n| --- | --- |\n| 1   | 2   |\n"
        );
        assert!(!readme.starts_with("---"));

        // Frontmatter-less files whose first content line is a `---` thematic break never
        // turn into frontmatter on re-formatting and remain strictly idempotent.
        assert_eq!(
            assert_idempotent("sub/index.md", "\n---\n\nSection.\n").content,
            "\n---\n\nSection.\n"
        );
        assert_eq!(
            assert_idempotent_doc("notes.md", "--- \ntype: Concept\n---\n"),
            "\n---\ntype: Concept\n---\n"
        );

        let sub_index = assert_idempotent_doc("sub/index.md", "## Sub   ##\ntext\n\n\n\n");
        assert_eq!(sub_index, "## Sub\n\ntext\n");

        let log = assert_idempotent_doc("log.md", "# Log\r\n\r\n## 2026-12-12\r\n- Entry.  \r\n");
        assert_eq!(log, "# Log\n\n## 2026-12-12\n\n- Entry.\n");

        // Already-formatted documents are returned unchanged.
        let clean = "---\ntype: Concept\n---\n\n# Title\n\nBody.\n";
        let document = format_document("concepts/clean.md", clean).expect("must pass");
        assert_eq!(document.content, clean);
        assert!(!document.changed);

        // Empty and frontmatter-only documents stay as they are (plus canonical YAML).
        assert_eq!(
            assert_idempotent_doc("concepts/fm-only.md", "---\ntype: Concept\n---\n\n\n"),
            "---\ntype: Concept\n---\n"
        );
        assert_eq!(assert_idempotent_doc("empty.md", "  \n\t\n\r\n"), "");
        let empty = format_document("empty.md", "").expect("must pass");
        assert_eq!(empty.content, "");
        assert!(!empty.changed);
    }

    #[test]
    fn separates_closing_delimiter_from_body_with_exactly_one_blank_line() {
        assert_eq!(
            assert_idempotent_doc("concepts/a.md", "---\ntype: Concept\n---\nBody.\n"),
            "---\ntype: Concept\n---\n\nBody.\n"
        );
        assert_eq!(
            assert_idempotent_doc(
                "concepts/b.md",
                "---\ntype: Concept\n---\n\n\n\n   \n# Title\n"
            ),
            "---\ntype: Concept\n---\n\n# Title\n"
        );
        // Indented code block as first body block keeps its indentation.
        assert_eq!(
            assert_idempotent_doc("concepts/c.md", "---\ntype: Concept\n---\n    code\n"),
            "---\ntype: Concept\n---\n\n    code\n"
        );
    }

    #[test]
    fn propagates_typed_format_errors_with_bundle_relative_path() {
        let cases: [(&str, &str, FormatErrorCause); 6] = [
            (
                "concepts/unclosed.md",
                "---\ntype: Concept\n# Body\n",
                FormatErrorCause::UnclosedDelimiter,
            ),
            (
                "concepts/bad.md",
                "---\ntype: [unclosed\n---\n# Body\n",
                FormatErrorCause::InvalidYaml {
                    message: String::new(),
                },
            ),
            (
                "concepts/seq.md",
                "---\n- not a mapping\n---\n# Body\n",
                FormatErrorCause::NotAMapping,
            ),
            (
                "concepts/dup.md",
                "---\ntype: A\ntype: B\n---\n# Body\n",
                FormatErrorCause::DuplicateKey {
                    message: String::new(),
                },
            ),
            (
                "sub/index.md",
                "---\ntitle: X\n---\n# Body\n",
                FormatErrorCause::IllegalSubdirectoryIndexFrontmatter,
            ),
            (
                "log.md",
                "---\ntitle: X\n---\n# Body\n",
                FormatErrorCause::IllegalLogFrontmatter,
            ),
        ];

        for (path, content, expected_cause) in cases {
            let error = format_document(path, content).expect_err("must fail");
            assert_eq!(error.path, path);
            match (&error.cause, &expected_cause) {
                (FormatErrorCause::InvalidYaml { .. }, FormatErrorCause::InvalidYaml { .. }) => {}
                (FormatErrorCause::DuplicateKey { .. }, FormatErrorCause::DuplicateKey { .. }) => {}
                (actual, expected) => assert_eq!(actual, expected, "{path}"),
            }
            assert!(error.source().is_some());
            assert!(error.to_string().contains(path));
            assert!(!error.to_string().contains('\n'));
        }
    }

    #[test]
    fn formats_bundle_with_changed_flags_and_typed_errors_in_sorted_order() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: '0.3'\n---\n# Spec\n\n| a | b |\n| - | - |\n| 1 | 2 |\n",
        );
        bundle.insert_markdown("log.md", "# Log\r\n\r\n\r\n## 2026-12-12\n");
        bundle.insert_markdown("README.md", "#   Readme\n");
        bundle.insert_markdown(
            "concepts/clean.md",
            "---\ntype: Concept\n---\n\n# Clean\n\nBody.\n",
        );
        bundle.insert_markdown("concepts/broken.md", "---\ntype: [unclosed\n---\n# x\n");
        bundle.insert_markdown("concepts/dup.md", "---\ntype: A\ntype: B\n---\n# x\n");
        bundle.insert_markdown("sub/index.md", "---\ntitle: X\n---\n# x\n");
        bundle.insert_markdown("notes.md", "---\ntitle: Notes\n---\nBody.  \n");
        // Excluded entries: dot-path and non-Markdown asset.
        bundle.insert_markdown(".hidden/unformatted.md", "#   hidden\n\n\n");
        bundle.insert_markdown("assets/raw.txt", "#   not markdown\n");
        bundle.insert_file("assets/diagram.svg");

        let result = format_bundle(&bundle);

        let paths: Vec<&str> = result.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "README.md",
                "concepts/clean.md",
                "index.md",
                "log.md",
                "notes.md"
            ]
        );

        let changed: Vec<&str> = result
            .changed_files()
            .map(|file| file.path.as_str())
            .collect();
        assert_eq!(changed, vec!["README.md", "index.md", "log.md", "notes.md"]);
        assert!(result.has_changes());

        let readme = result.files.iter().find(|file| file.path == "README.md");
        assert_eq!(readme.map(|file| file.content.as_str()), Some("# Readme\n"));
        let index = result.files.iter().find(|file| file.path == "index.md");
        assert_eq!(
            index.map(|file| file.content.as_str()),
            Some(
                "---\nokf_version: \"0.3\"\n---\n\n# Spec\n\n| a   | b   |\n| --- | --- |\n| 1   | 2   |\n"
            )
        );
        let clean = result
            .files
            .iter()
            .find(|file| file.path == "concepts/clean.md");
        assert_eq!(
            clean.map(|file| (file.content.as_str(), file.changed)),
            Some(("---\ntype: Concept\n---\n\n# Clean\n\nBody.\n", false))
        );

        assert_eq!(
            result
                .errors
                .iter()
                .map(|error| error.path.as_str())
                .collect::<Vec<_>>(),
            vec!["concepts/broken.md", "concepts/dup.md", "sub/index.md"]
        );
        assert!(result.has_errors());
        assert_eq!(
            result
                .errors
                .iter()
                .map(|error| error.cause.label())
                .collect::<Vec<_>>(),
            vec![
                "invalid YAML 1.2 syntax",
                "duplicate frontmatter key",
                "illegal frontmatter on subdirectory index.md"
            ]
        );

        // Bundle-level idempotency: re-formatting the formatted files changes nothing.
        let mut reformatted = BundleSnapshot::new();
        for file in &result.files {
            reformatted.insert_markdown(file.path.clone(), file.content.clone());
        }
        let second = format_bundle(&reformatted);
        assert!(!second.has_changes());
        assert!(second.errors.is_empty());
        assert_eq!(
            second
                .files
                .iter()
                .map(|file| (&file.path, &file.content))
                .collect::<Vec<_>>(),
            result
                .files
                .iter()
                .map(|file| (&file.path, &file.content))
                .collect::<Vec<_>>()
        );

        // Insertion-order independence: reversed snapshot yields identical deterministic output.
        let mut reversed = BundleSnapshot::new();
        for (path, content) in bundle.markdown_files().iter().rev() {
            reversed.insert_markdown(path, content);
        }
        assert_eq!(format_bundle(&reversed), result);
    }

    #[test]
    fn formatted_bundle_stays_conformant_under_validate_bundle() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: '0.3'\ntitle: Spec\n---\n# Spec\n\n* [Actors](actors/) - Actors.\n",
        );
        bundle.insert_markdown(
            "actors/index.md",
            "# Actors\n\n* [Developer](developer.md)\n",
        );
        bundle.insert_markdown(
            "actors/developer.md",
            "---\ntype: Actor\ntitle: Developer\n---\n# Developer\r\n\r\n- Writes.  \r\n",
        );
        bundle.insert_markdown(
            "concepts/table.md",
            "\
---
type: Concept
---
# Table

| \u{540d}\u{524d} | \u{8aac}\u{660e} | \u{00a7} |
| :--- | ---: | :---: |
| \u{65e5}\u{672c}\u{8a9e} | Full-width | x |
| ab | `a|b` | [link](../actors/developer.md) |
",
        );

        let result = format_bundle(&bundle);
        assert!(result.errors.is_empty());
        assert!(result.has_changes());

        let mut formatted = BundleSnapshot::new();
        for file in &result.files {
            formatted.insert_markdown(file.path.clone(), file.content.clone());
        }
        assert!(validate_bundle(&formatted).is_empty());
        assert!(crate::core::check_deadlinks(&formatted).is_empty());
        assert!(!format_bundle(&formatted).has_changes());

        let table = result
            .files
            .iter()
            .find(|file| file.path == "concepts/table.md");
        assert_eq!(
            table.map(|file| file.content.as_str()),
            Some(concat!(
                "---\ntype: Concept\n---\n\n# Table\n\n",
                "| \u{540d}\u{524d}   |       \u{8aac}\u{660e} |               \u{00a7}                |\n",
                "| :----- | ---------: | :----------------------------: |\n",
                "| \u{65e5}\u{672c}\u{8a9e} | Full-width |               x                |\n",
                "| ab     |      `a|b` | [link](../actors/developer.md) |\n",
            ))
        );
        let developer = result
            .files
            .iter()
            .find(|file| file.path == "actors/developer.md");
        assert_eq!(
            developer.map(|file| file.content.as_str()),
            Some("---\ntype: Actor\ntitle: Developer\n---\n\n# Developer\n\n- Writes.\n")
        );
    }

    #[test]
    fn empty_bundle_yields_empty_result() {
        let result = format_bundle(&BundleSnapshot::new());
        assert!(result.files.is_empty());
        assert!(result.errors.is_empty());
        assert!(!result.has_changes());
        assert!(!result.has_errors());
        assert_eq!(result.changed_files().count(), 0);
        assert_eq!(
            result,
            super::FormattedBundle {
                files: Vec::new(),
                errors: Vec::new(),
            }
        );
    }

    #[test]
    fn classifies_every_first_difference_reason_with_exact_line_and_column() {
        use super::{FormatCheckFinding, FormatDiffReason, FormatDifference};

        let difference = |path: &str, doc: &str| {
            format_document(path, doc)
                .expect("valid document")
                .first_difference
                .expect("unformatted input must differ")
        };

        // Body reasons.
        // `table alignment` (including full-width CJK characters before the differing column).
        let table_doc = "\
---
type: Concept
---

# Table

| \u{9805}\u{76ee} | \u{5024} |
| --- | --- |
| \u{65e5}\u{672c}\u{8a9e} | 100 |
";
        // Line 7: "| 項目 | 値 |" vs "| 項目   | 値  |"
        // "| 項目 " = 5 chars -> column 6 ('|' vs ' ').
        assert_eq!(
            difference("concepts/table.md", table_doc),
            FormatDifference {
                line: 7,
                column: 6,
                reason: FormatDiffReason::TableAlignment,
            }
        );

        // `trailing whitespace` (with full-width CJK text before trailing spaces).
        let ws_doc = concat!(
            "---\ntype: Concept\n---\n\n# Title\n\n",
            "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6587}\u{7ae0}   \n"
        );
        // Line 7: 6 CJK chars before spaces -> column 7.
        assert_eq!(
            difference("concepts/ws.md", ws_doc),
            FormatDifference {
                line: 7,
                column: 7,
                reason: FormatDiffReason::TrailingWhitespace,
            }
        );

        // `inline markup`: any other difference of the text, also inside a table cell. A line that
        // differs only in its spacing keeps the reason of that spacing.
        for (body, line, column, reason) in [
            ("Some *emphasis*.", 1, 6, FormatDiffReason::InlineMarkup),
            ("a  b", 1, 3, FormatDiffReason::InlineMarkup),
            ("[a]:  /u", 1, 6, FormatDiffReason::InlineMarkup),
            ("# A *b*", 1, 5, FormatDiffReason::InlineMarkup),
            ("#  A  #", 1, 3, FormatDiffReason::TrailingWhitespace),
            ("a    \nb", 1, 4, FormatDiffReason::TrailingWhitespace),
            (
                "| a   | b   |\n| --- | --- |\n| *c* | d   |",
                3,
                3,
                FormatDiffReason::InlineMarkup,
            ),
            (
                "| a | b |\n| - | - |\n| *c* | d |",
                1,
                5,
                FormatDiffReason::TableAlignment,
            ),
        ] {
            assert_eq!(
                difference("note.md", &format!("{body}\n")),
                FormatDifference {
                    line,
                    column,
                    reason,
                },
                "{body}"
            );
        }

        // `line ending` (CRLF on body line, and missing trailing newline at EOF).
        let crlf_doc = "---\ntype: Concept\n---\n\n# Title\r\n";
        assert_eq!(
            difference("concepts/crlf.md", crlf_doc),
            FormatDifference {
                line: 5,
                column: 8,
                reason: FormatDiffReason::LineEnding,
            }
        );

        let no_eof_nl = "---\ntype: Concept\n---\n\n# Title";
        assert_eq!(
            difference("concepts/no-nl.md", no_eof_nl),
            FormatDifference {
                line: 5,
                column: 8,
                reason: FormatDiffReason::LineEnding,
            }
        );

        // `blank lines` (missing blank line after closing `---` and extra consecutive blank line).
        let missing_blank = "---\ntype: Concept\n---\n# Title\n";
        assert_eq!(
            difference("concepts/missing-blank.md", missing_blank),
            FormatDifference {
                line: 4,
                column: 1,
                reason: FormatDiffReason::BlankLines,
            }
        );

        let extra_blank = "---\ntype: Concept\n---\n\n# Title\n\n\nBody.\n";
        assert_eq!(
            difference("concepts/extra-blank.md", extra_blank),
            FormatDifference {
                line: 7,
                column: 1,
                reason: FormatDiffReason::BlankLines,
            }
        );

        // `blank lines` also names a blank line removed from inside the frontmatter.
        let fm_blank_doc = "---\ntype: Concept\n\ntitle: X\n---\n\n# Title\n";
        // Line 3: "" vs "title: X".
        assert_eq!(
            difference("concepts/fm-blank.md", fm_blank_doc),
            FormatDifference {
                line: 3,
                column: 1,
                reason: FormatDiffReason::BlankLines,
            }
        );

        // `line ending` and `trailing whitespace` win inside the frontmatter too.
        let crlf_fm_doc = "---\r\ntype: Concept\r\n---\r\n\r\n# Title\r\n";
        assert_eq!(
            difference("concepts/crlf-fm.md", crlf_fm_doc).reason,
            FormatDiffReason::LineEnding
        );
        // Line 2: "type: Concept" has 13 chars, so the first removed space is column 14.
        let ws_fm_doc = "---\ntype: Concept   \n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/ws-fm.md", ws_fm_doc),
            FormatDifference {
                line: 2,
                column: 14,
                reason: FormatDiffReason::TrailingWhitespace,
            }
        );

        // Frontmatter reasons, each on the line of its first difference.
        // `flow sequence to block sequence`: "tags: [a, b]" vs "tags:" -> column 6.
        let flow_seq_doc = "---\ntype: Concept\ntags: [a, b]\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/flow-seq.md", flow_seq_doc),
            FormatDifference {
                line: 3,
                column: 6,
                reason: FormatDiffReason::FlowSequenceToBlockSequence,
            }
        );

        // A flow sequence of mappings, a tagged flow sequence, and a flow sequence as a
        // block item are all named the same way.
        for (path, doc, column) in [
            (
                "concepts/flow-seq-map.md",
                "---\ntype: Concept\nverified: [{by: human:alice, at: 2026-06-30}]\n---\n\n# Title\n",
                10,
            ),
            // The tag stays on the key line, so the flow sequence starts at column 18.
            (
                "concepts/flow-seq-tagged.md",
                "---\ntype: Concept\nx-tagged: !custom [x, y]\n---\n\n# Title\n",
                18,
            ),
            (
                "concepts/flow-seq-item.md",
                "---\ntype: Concept\nmatrix:\n  - [1, 2]\n---\n\n# Title\n",
                5,
            ),
        ] {
            assert_eq!(
                difference(path, doc),
                FormatDifference {
                    line: if doc.contains("matrix") { 4 } else { 3 },
                    column,
                    reason: FormatDiffReason::FlowSequenceToBlockSequence,
                },
                "{path}"
            );
        }

        // `flow mapping to block mapping`: "executor: {resource: /x.md}" vs "executor:" -> column 10.
        let flow_map_doc = "---\ntype: Concept\nexecutor: {resource: /x.md}\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/flow-map.md", flow_map_doc),
            FormatDifference {
                line: 3,
                column: 10,
                reason: FormatDiffReason::FlowMappingToBlockMapping,
            }
        );

        // `frontmatter indentation`: "- resource: ./a.md" vs "  - resource: ./a.md" -> column 1.
        let indent_doc = "---\ntype: Concept\nsources:\n- resource: ./a.md\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/indent.md", indent_doc),
            FormatDifference {
                line: 4,
                column: 1,
                reason: FormatDiffReason::FrontmatterIndentation,
            }
        );

        // Extra spaces after the `-` marker and a lone `-` marker are indentation too.
        let dash_spaces_doc =
            "---\ntype: Concept\nsources:\n  -   resource: ./a.md\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/dash-spaces.md", dash_spaces_doc).reason,
            FormatDiffReason::FrontmatterIndentation
        );
        let lone_dash_doc =
            "---\ntype: Concept\nsources:\n  -\n    resource: ./a.md\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/lone-dash.md", lone_dash_doc),
            FormatDifference {
                line: 4,
                column: 4,
                reason: FormatDiffReason::FrontmatterIndentation,
            }
        );

        // `frontmatter spacing`: "type:   Concept" vs "type: Concept" -> column 7.
        let spacing_doc = "---\ntype:   Concept\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/spacing.md", spacing_doc),
            FormatDifference {
                line: 2,
                column: 7,
                reason: FormatDiffReason::FrontmatterSpacing,
            }
        );

        // `frontmatter comments`: a trailing comment (after the 13 chars of "type: Concept") and a
        // whole comment line.
        let comment_doc = "---\ntype: Concept # the type\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/comment.md", comment_doc),
            FormatDifference {
                line: 2,
                column: 14,
                reason: FormatDiffReason::FrontmatterComments,
            }
        );
        let comment_line_doc = "---\n# the type\ntype: Concept\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/comment-line.md", comment_line_doc),
            FormatDifference {
                line: 2,
                column: 1,
                reason: FormatDiffReason::FrontmatterComments,
            }
        );

        // `scalar quoting`: "okf_version: '0.3'" vs "okf_version: \"0.3\"" -> column 14.
        let quoting_doc = "---\ntype: Concept\nokf_version: '0.3'\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/quoting.md", quoting_doc),
            FormatDifference {
                line: 3,
                column: 14,
                reason: FormatDiffReason::ScalarQuoting,
            }
        );
        let unquote_doc = "---\ntype: Concept\ntitle: 'Revenue'\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/unquote.md", unquote_doc).reason,
            FormatDiffReason::ScalarQuoting
        );

        // `scalar spelling`: "x-hex: 0x10" vs "x-hex: 16" -> column 8.
        let spelling_doc = "---\ntype: Concept\nx-hex: 0x10\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/spelling.md", spelling_doc),
            FormatDifference {
                line: 3,
                column: 8,
                reason: FormatDiffReason::ScalarSpelling,
            }
        );
        let null_doc = "---\ntype: Concept\nx-empty:\n---\n\n# Title\n";
        assert_eq!(
            difference("concepts/null.md", null_doc).reason,
            FormatDiffReason::ScalarSpelling
        );

        // Bundle-level `check_findings()` renders `<path>:<line>: <reason>` without column.
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("a-table.md", table_doc);
        bundle.insert_markdown("b-flow-seq.md", flow_seq_doc);
        bundle.insert_markdown("c-flow-map.md", flow_map_doc);
        bundle.insert_markdown("d-indent.md", indent_doc);
        bundle.insert_markdown("e-spacing.md", spacing_doc);
        bundle.insert_markdown("f-comment.md", comment_doc);
        bundle.insert_markdown("g-quoting.md", quoting_doc);
        bundle.insert_markdown("h-spelling.md", spelling_doc);
        bundle.insert_markdown("i-ws.md", ws_doc);
        bundle.insert_markdown("j-crlf.md", crlf_doc);
        bundle.insert_markdown("k-blank.md", extra_blank);
        bundle.insert_markdown("l-clean.md", "---\ntype: Concept\n---\n\n# Clean\n");
        let formatted_bundle = format_bundle(&bundle);
        let findings = formatted_bundle.check_findings();
        assert_eq!(
            findings,
            vec![
                FormatCheckFinding {
                    path: "a-table.md".into(),
                    line: 7,
                    column: 6,
                    reason: FormatDiffReason::TableAlignment,
                },
                FormatCheckFinding {
                    path: "b-flow-seq.md".into(),
                    line: 3,
                    column: 6,
                    reason: FormatDiffReason::FlowSequenceToBlockSequence,
                },
                FormatCheckFinding {
                    path: "c-flow-map.md".into(),
                    line: 3,
                    column: 10,
                    reason: FormatDiffReason::FlowMappingToBlockMapping,
                },
                FormatCheckFinding {
                    path: "d-indent.md".into(),
                    line: 4,
                    column: 1,
                    reason: FormatDiffReason::FrontmatterIndentation,
                },
                FormatCheckFinding {
                    path: "e-spacing.md".into(),
                    line: 2,
                    column: 7,
                    reason: FormatDiffReason::FrontmatterSpacing,
                },
                FormatCheckFinding {
                    path: "f-comment.md".into(),
                    line: 2,
                    column: 14,
                    reason: FormatDiffReason::FrontmatterComments,
                },
                FormatCheckFinding {
                    path: "g-quoting.md".into(),
                    line: 3,
                    column: 14,
                    reason: FormatDiffReason::ScalarQuoting,
                },
                FormatCheckFinding {
                    path: "h-spelling.md".into(),
                    line: 3,
                    column: 8,
                    reason: FormatDiffReason::ScalarSpelling,
                },
                FormatCheckFinding {
                    path: "i-ws.md".into(),
                    line: 7,
                    column: 7,
                    reason: FormatDiffReason::TrailingWhitespace,
                },
                FormatCheckFinding {
                    path: "j-crlf.md".into(),
                    line: 5,
                    column: 8,
                    reason: FormatDiffReason::LineEnding,
                },
                FormatCheckFinding {
                    path: "k-blank.md".into(),
                    line: 7,
                    column: 1,
                    reason: FormatDiffReason::BlankLines,
                },
            ]
        );
        let lines: Vec<String> = findings.iter().map(|f| f.to_string()).collect();
        assert_eq!(
            lines,
            vec![
                "a-table.md:7: table alignment",
                "b-flow-seq.md:3: flow sequence to block sequence",
                "c-flow-map.md:3: flow mapping to block mapping",
                "d-indent.md:4: frontmatter indentation",
                "e-spacing.md:2: frontmatter spacing",
                "f-comment.md:2: frontmatter comments",
                "g-quoting.md:3: scalar quoting",
                "h-spelling.md:3: scalar spelling",
                "i-ws.md:7: trailing whitespace",
                "j-crlf.md:5: line ending",
                "k-blank.md:7: blank lines",
            ]
        );
        for reason in [
            FormatDiffReason::TableAlignment,
            FormatDiffReason::TrailingWhitespace,
            FormatDiffReason::InlineMarkup,
            FormatDiffReason::LineEnding,
            FormatDiffReason::BlankLines,
            FormatDiffReason::FlowSequenceToBlockSequence,
            FormatDiffReason::FlowMappingToBlockMapping,
            FormatDiffReason::FrontmatterIndentation,
            FormatDiffReason::FrontmatterSpacing,
            FormatDiffReason::FrontmatterComments,
            FormatDiffReason::ScalarQuoting,
            FormatDiffReason::ScalarSpelling,
        ] {
            assert_eq!(reason.to_string(), reason.as_str());
        }

        // Duplicate key error in format_document reports second line and mentions first line.
        let dup_err = format_document(
            "dup.md",
            "---\ntype: Concept\ntitle: First\ntype: Second\n---\n",
        )
        .expect_err("duplicate key must fail");
        assert_eq!(dup_err.line, 4);
        assert_eq!(dup_err.column, 1);
        assert!(
            dup_err
                .to_string()
                .starts_with("dup.md:4: duplicate key in YAML frontmatter:")
        );
        assert!(dup_err.to_string().contains("line 2"));
    }
}
