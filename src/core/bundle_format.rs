//! Pure deterministic document- and bundle-level formatting entry points composing the canonical
//! YAML 1.2 frontmatter formatter with the Markdown body and UAX #11 GFM table formatter.

use core::fmt;

use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::core::bundle::{BundleSnapshot, has_dot_path_segment, is_markdown_path};
use crate::core::frontmatter::{FrontmatterSplit, split_frontmatter};
use crate::core::frontmatter_format::{
    FormatError, compose_document, extract_and_format_frontmatter,
};
use crate::core::markdown_format::format_markdown_body;
use crate::core::reference::LineOffsetIndex;

/// Cause of the first differing line between an unformatted in-bundle `.md` document and its
/// canonical formatted output (`docs/behaviors/format.md`, `REQ-FMT-06`, `REQ-FMT-08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormatDiffReason {
    /// GFM table column alignment, delimiter width, or row padding differs.
    TableAlignment,
    /// YAML 1.2 frontmatter formatting (spacing, quoting, indentation, flow-to-block conversion,
    /// or blank lines/comments inside frontmatter) differs.
    FrontmatterNormalization,
    /// Trailing spaces or tabs (or extra horizontal spacing on a non-table Markdown line) differ.
    TrailingWhitespace,
    /// Line ending differs (CRLF `\r\n`, bare CR `\r`, or missing trailing LF at EOF).
    LineEnding,
    /// Blank-line count or spacing around blocks, headings, closing `---`, or EOF differs.
    BlankLines,
}

impl FormatDiffReason {
    /// Returns the canonical human-readable reason label matching `docs/behaviors/format.md`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TableAlignment => "table alignment",
            Self::FrontmatterNormalization => "frontmatter normalization",
            Self::TrailingWhitespace => "trailing whitespace",
            Self::LineEnding => "line ending",
            Self::BlankLines => "blank lines",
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
/// inventing frontmatter), applies safe minimal Markdown body normalization and UAX #11 GFM table
/// alignment to its body, and separates a non-empty body from the closing `---` with a single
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
                        reason: FormatDiffReason::FrontmatterNormalization,
                    });
                }
                if is_blank_line(o.text) != is_blank_line(f.text) {
                    return Some(FormatDifference {
                        line: line_num,
                        column: 1,
                        reason: FormatDiffReason::BlankLines,
                    });
                }
                if table_lines.get(i).copied().unwrap_or(false) {
                    return Some(FormatDifference {
                        line: line_num,
                        column: first_diff_column(o.text, f.text),
                        reason: FormatDiffReason::TableAlignment,
                    });
                }
                return Some(FormatDifference {
                    line: line_num,
                    column: first_diff_column(o.text, f.text),
                    reason: FormatDiffReason::TrailingWhitespace,
                });
            }
            (Some(o), None) => {
                let reason = if o.text.is_empty() {
                    FormatDiffReason::BlankLines
                } else if is_blank_line(o.text) {
                    FormatDiffReason::TrailingWhitespace
                } else if orig_frontmatter_end_idx.is_some_and(|end_idx| i <= end_idx) {
                    FormatDiffReason::FrontmatterNormalization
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
    fn classifies_all_five_first_difference_reasons_with_exact_line_and_column() {
        use super::{FormatCheckFinding, FormatDiffReason, FormatDifference};

        // 1. `table alignment` (including full-width CJK characters before the differing column).
        let table_doc = "\
---
type: Concept
---

# Table

| \u{9805}\u{76ee} | \u{5024} |
| --- | --- |
| \u{65e5}\u{672c}\u{8a9e} | 100 |
";
        let table_res = format_document("concepts/table.md", table_doc).expect("valid");
        // Line 7: "| 項目 | 値 |" vs "| 項目   | 値  |"
        // "| 項目 " = 5 chars -> column 6 ('|' vs ' ').
        assert_eq!(
            table_res.first_difference,
            Some(FormatDifference {
                line: 7,
                column: 6,
                reason: FormatDiffReason::TableAlignment,
            })
        );

        // 2. `frontmatter normalization`
        let fm_doc = "\
---
type: Concept
tags: [a, b]
---

# Title
";
        let fm_res = format_document("concepts/fm.md", fm_doc).expect("valid");
        // Line 3: "tags: [a, b]" vs "tags:" -> column 6.
        assert_eq!(
            fm_res.first_difference,
            Some(FormatDifference {
                line: 3,
                column: 6,
                reason: FormatDiffReason::FrontmatterNormalization,
            })
        );

        // 3. `trailing whitespace` (with full-width CJK text before trailing spaces).
        let ws_doc = concat!(
            "---\ntype: Concept\n---\n\n# Title\n\n",
            "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6587}\u{7ae0}   \n"
        );
        let ws_res = format_document("concepts/ws.md", ws_doc).expect("valid");
        // Line 7: 6 CJK chars before spaces -> column 7.
        assert_eq!(
            ws_res.first_difference,
            Some(FormatDifference {
                line: 7,
                column: 7,
                reason: FormatDiffReason::TrailingWhitespace,
            })
        );

        // 4. `line ending` (CRLF on body line, and missing trailing newline at EOF).
        let crlf_doc = "---\ntype: Concept\n---\n\n# Title\r\n";
        let crlf_res = format_document("concepts/crlf.md", crlf_doc).expect("valid");
        assert_eq!(
            crlf_res.first_difference,
            Some(FormatDifference {
                line: 5,
                column: 8,
                reason: FormatDiffReason::LineEnding,
            })
        );

        let no_eof_nl = "---\ntype: Concept\n---\n\n# Title";
        let no_eof_res = format_document("concepts/no-nl.md", no_eof_nl).expect("valid");
        assert_eq!(
            no_eof_res.first_difference,
            Some(FormatDifference {
                line: 5,
                column: 8,
                reason: FormatDiffReason::LineEnding,
            })
        );

        // 5. `blank lines` (missing blank line after closing `---` and extra consecutive blank line).
        let missing_blank = "---\ntype: Concept\n---\n# Title\n";
        let missing_blank_res =
            format_document("concepts/missing-blank.md", missing_blank).expect("valid");
        assert_eq!(
            missing_blank_res.first_difference,
            Some(FormatDifference {
                line: 4,
                column: 1,
                reason: FormatDiffReason::BlankLines,
            })
        );

        let extra_blank = "---\ntype: Concept\n---\n\n# Title\n\n\nBody.\n";
        let extra_blank_res =
            format_document("concepts/extra-blank.md", extra_blank).expect("valid");
        assert_eq!(
            extra_blank_res.first_difference,
            Some(FormatDifference {
                line: 7,
                column: 1,
                reason: FormatDiffReason::BlankLines,
            })
        );

        // Bundle-level `check_findings()` renders `<path>:<line>: <reason>` without column.
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("a-table.md", table_doc);
        bundle.insert_markdown("b-fm.md", fm_doc);
        bundle.insert_markdown("c-ws.md", ws_doc);
        bundle.insert_markdown("d-crlf.md", crlf_doc);
        bundle.insert_markdown("e-blank.md", extra_blank);
        bundle.insert_markdown("f-clean.md", "---\ntype: Concept\n---\n\n# Clean\n");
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
                    path: "b-fm.md".into(),
                    line: 3,
                    column: 6,
                    reason: FormatDiffReason::FrontmatterNormalization,
                },
                FormatCheckFinding {
                    path: "c-ws.md".into(),
                    line: 7,
                    column: 7,
                    reason: FormatDiffReason::TrailingWhitespace,
                },
                FormatCheckFinding {
                    path: "d-crlf.md".into(),
                    line: 5,
                    column: 8,
                    reason: FormatDiffReason::LineEnding,
                },
                FormatCheckFinding {
                    path: "e-blank.md".into(),
                    line: 7,
                    column: 1,
                    reason: FormatDiffReason::BlankLines,
                },
            ]
        );
        assert_eq!(findings[0].to_string(), "a-table.md:7: table alignment");
        assert_eq!(
            findings[1].to_string(),
            "b-fm.md:3: frontmatter normalization"
        );
        assert_eq!(findings[2].to_string(), "c-ws.md:7: trailing whitespace");
        assert_eq!(findings[3].to_string(), "d-crlf.md:5: line ending");
        assert_eq!(findings[4].to_string(), "e-blank.md:7: blank lines");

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
