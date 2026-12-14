//! Pure extraction of CommonMark Markdown links and OKF v0.3 concept frontmatter path fields.

use core::fmt;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

use crate::core::bundle::{has_dot_path_segment, is_reserved_filename};
use crate::core::frontmatter::{
    FrontmatterSplit, SourcePosition, YamlMapping, YamlValue, is_concept_frontmatter,
    parse_frontmatter_yaml_with_line_offset, split_frontmatter,
};

/// Maps UTF-8 byte offsets in a text slice to 1-based `(line, column)` positions, where both LF
/// (`\n`) and CRLF (`\r\n`) end one line and `column` counts Unicode scalar values from the start
/// of the line.
pub(crate) struct LineOffsetIndex<'a> {
    source: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> LineOffsetIndex<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (idx, byte) in source.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(idx.saturating_add(1));
            }
        }
        Self {
            source,
            line_starts,
        }
    }

    pub(crate) fn position_of(&self, byte_offset: usize, line_offset: usize) -> SourcePosition {
        let clamped = byte_offset.min(self.source.len());
        let line_idx = self
            .line_starts
            .partition_point(|&start| start <= clamped)
            .saturating_sub(1);
        let line_start = self.line_starts.get(line_idx).copied().unwrap_or(0);
        let prefix = self.source.get(line_start..clamped).unwrap_or("");
        SourcePosition::new(
            line_idx.saturating_add(1).saturating_add(line_offset),
            prefix.chars().count().saturating_add(1),
        )
    }
}

/// Kind of reference extracted from an in-bundle OKF Markdown document (`SPEC.md` Section 6.1, Section 6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    /// CommonMark inline (`[text](target)`) or reference-style Markdown link.
    MarkdownLink,
    /// Concept frontmatter `resource` path field.
    Resource,
    /// Concept frontmatter `sources[].resource` path field.
    SourcesResource,
    /// Concept frontmatter `computation` path field.
    Computation,
    /// Concept frontmatter `executor.resource` path field.
    ExecutorResource,
    /// Concept frontmatter `attester.resource` path field.
    AttesterResource,
    /// Concept frontmatter `superseded_by` path field.
    SupersededBy,
}

impl ReferenceKind {
    /// Returns the canonical human-readable label for this reference kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MarkdownLink => "markdown link",
            Self::Resource => "resource",
            Self::SourcesResource => "sources[].resource",
            Self::Computation => "computation",
            Self::ExecutorResource => "executor.resource",
            Self::AttesterResource => "attester.resource",
            Self::SupersededBy => "superseded_by",
        }
    }
}

impl fmt::Display for ReferenceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A raw reference extracted from an OKF document prior to URI resolution.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExtractedReference {
    /// Kind of reference (Markdown link or specific OKF path field).
    pub kind: ReferenceKind,
    /// Unmodified target value as written in the Markdown link or frontmatter field.
    pub target: String,
    /// 1-based line number from the beginning of the file (including frontmatter).
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
}

/// Extracts CommonMark inline and reference-style Markdown links from `markdown_body`.
///
/// Enables CommonMark with GFM tables and footnotes (`SPEC.md` Section 4.2) while excluding code spans,
/// fenced and indented code blocks, email autolinks, and non-OKF syntaxes such as `[[wikilinks]]`
/// (`SPEC.md` Section 6.1). Returned `line` and `column` values are 1-based relative to
/// `markdown_body`.
#[must_use]
pub fn extract_markdown_links(markdown_body: &str) -> Vec<ExtractedReference> {
    extract_markdown_links_with_line_offset(markdown_body, 0)
}

fn extract_markdown_links_with_line_offset(
    markdown_body: &str,
    line_offset: usize,
) -> Vec<ExtractedReference> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    let index = LineOffsetIndex::new(markdown_body);
    let parser = Parser::new_ext(markdown_body, options).into_offset_iter();
    let mut references = Vec::new();

    for (event, range) in parser {
        if let Event::Start(Tag::Link {
            link_type:
                LinkType::Inline | LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut,
            dest_url,
            ..
        }) = event
        {
            let pos = index.position_of(range.start, line_offset);
            references.push(ExtractedReference {
                kind: ReferenceKind::MarkdownLink,
                target: dest_url.into_string(),
                line: pos.line,
                column: pos.column,
            });
        }
    }

    references
}

/// Extracts all defined OKF v0.3 path fields from a concept's frontmatter mapping (`SPEC.md` Section 6.2).
///
/// Extracts `resource`, `sources[].resource` (including a single-item bare mapping per
/// `SPEC.md` Section 11.2), `computation`, `executor.resource`, `attester.resource`, and `superseded_by`
/// in deterministic canonical field order. Null values, empty strings, empty sequences, and
/// non-string entries are ignored without panicking (`SPEC.md` Section 11.2).
#[must_use]
pub fn extract_okf_path_fields(frontmatter: &YamlMapping) -> Vec<ExtractedReference> {
    let mut references = Vec::new();

    if let Some(target) = frontmatter.get_non_empty_str("resource") {
        let pos = frontmatter
            .key_position("resource")
            .unwrap_or(SourcePosition::START);
        references.push(ExtractedReference {
            kind: ReferenceKind::Resource,
            target: target.to_owned(),
            line: pos.line,
            column: pos.column,
        });
    }

    match frontmatter.get("sources") {
        Some(YamlValue::Sequence(items)) => {
            for item in items {
                if let YamlValue::Mapping(entry) = item
                    && let Some(target) = entry.get_non_empty_str("resource")
                {
                    let pos = entry
                        .key_position("resource")
                        .unwrap_or(SourcePosition::START);
                    references.push(ExtractedReference {
                        kind: ReferenceKind::SourcesResource,
                        target: target.to_owned(),
                        line: pos.line,
                        column: pos.column,
                    });
                }
            }
        }
        Some(YamlValue::Mapping(entry)) => {
            // OKF v0.3 Section 11.2: list fields accept a single item as a one-item list.
            if let Some(target) = entry.get_non_empty_str("resource") {
                let pos = entry
                    .key_position("resource")
                    .unwrap_or(SourcePosition::START);
                references.push(ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: target.to_owned(),
                    line: pos.line,
                    column: pos.column,
                });
            }
        }
        _ => {}
    }

    if let Some(target) = frontmatter.get_non_empty_str("computation") {
        let pos = frontmatter
            .key_position("computation")
            .unwrap_or(SourcePosition::START);
        references.push(ExtractedReference {
            kind: ReferenceKind::Computation,
            target: target.to_owned(),
            line: pos.line,
            column: pos.column,
        });
    }

    if let Some(YamlValue::Mapping(executor)) = frontmatter.get("executor")
        && let Some(target) = executor.get_non_empty_str("resource")
    {
        let pos = executor
            .key_position("resource")
            .unwrap_or(SourcePosition::START);
        references.push(ExtractedReference {
            kind: ReferenceKind::ExecutorResource,
            target: target.to_owned(),
            line: pos.line,
            column: pos.column,
        });
    }

    if let Some(YamlValue::Mapping(attester)) = frontmatter.get("attester")
        && let Some(target) = attester.get_non_empty_str("resource")
    {
        let pos = attester
            .key_position("resource")
            .unwrap_or(SourcePosition::START);
        references.push(ExtractedReference {
            kind: ReferenceKind::AttesterResource,
            target: target.to_owned(),
            line: pos.line,
            column: pos.column,
        });
    }

    if let Some(target) = frontmatter.get_non_empty_str("superseded_by") {
        let pos = frontmatter
            .key_position("superseded_by")
            .unwrap_or(SourcePosition::START);
        references.push(ExtractedReference {
            kind: ReferenceKind::SupersededBy,
            target: target.to_owned(),
            line: pos.line,
            column: pos.column,
        });
    }

    references
}

/// Extracts all OKF path fields (for valid concept `.md` files) and CommonMark Markdown links
/// (for every in-bundle `.md` file, including reserved `index.md` / `log.md` and non-concept `.md`
/// files) from a single UTF-8 Markdown document in deterministic order, with 1-based file line and
/// Unicode-scalar column positions.
#[must_use]
pub fn extract_document_references(source_path: &str, content: &str) -> Vec<ExtractedReference> {
    let mut references = Vec::new();
    let split = split_frontmatter(content);
    let body_line_offset = split.body_start_line().saturating_sub(1);

    match split {
        FrontmatterSplit::None { body } => {
            references.extend(extract_markdown_links_with_line_offset(body, 0));
        }
        FrontmatterSplit::Unclosed => {
            // Unclosed frontmatter is not valid concept frontmatter; scan content as Markdown body.
            references.extend(extract_markdown_links_with_line_offset(content, 0));
        }
        FrontmatterSplit::Closed { raw_yaml, body } => {
            if !is_reserved_filename(source_path) && !has_dot_path_segment(source_path) {
                match parse_frontmatter_yaml_with_line_offset(raw_yaml, 1) {
                    Ok(mapping) => {
                        if is_concept_frontmatter(&mapping) {
                            references.extend(extract_okf_path_fields(&mapping));
                        }
                    }
                    Err(_) => {
                        // Malformed frontmatter or duplicate keys are conformance errors handled by
                        // `validate`; no OKF path fields are extracted from invalid frontmatter.
                    }
                }
            }
            references.extend(extract_markdown_links_with_line_offset(
                body,
                body_line_offset,
            ));
        }
    }

    references
}

#[cfg(test)]
mod tests {
    use super::{
        ExtractedReference, ReferenceKind, extract_document_references, extract_markdown_links,
        extract_okf_path_fields,
    };
    use crate::core::frontmatter::parse_frontmatter_yaml;

    #[test]
    fn reference_kind_display_matches_spec_names() {
        assert_eq!(ReferenceKind::MarkdownLink.to_string(), "markdown link");
        assert_eq!(ReferenceKind::Resource.to_string(), "resource");
        assert_eq!(
            ReferenceKind::SourcesResource.to_string(),
            "sources[].resource"
        );
        assert_eq!(ReferenceKind::Computation.to_string(), "computation");
        assert_eq!(
            ReferenceKind::ExecutorResource.to_string(),
            "executor.resource"
        );
        assert_eq!(
            ReferenceKind::AttesterResource.to_string(),
            "attester.resource"
        );
        assert_eq!(ReferenceKind::SupersededBy.to_string(), "superseded_by");
    }

    #[test]
    fn extracts_commonmark_inline_and_reference_links_and_excludes_non_links() {
        let md = "\
See [inline](a.md), [code `text`](b.md#frag), [full][ref1], [ref2][], and [ref3].

| Col | Link |
| --- | --- |
| 1 | [table-link](table.md) |

Footnote[^1].

[^1]: See [footnote-link](foot.md).

Inline code `[not-a-link](ignored1.md)` and wikilinks [[ignored2.md]] and [[ignored3|label]].

Email <alice@example.com> and autolink <https://example.com>.

```markdown
[fenced](ignored4.md)
```

    [indented](ignored5.md)

[ref1]: ref1.md \"Ref 1\"
[ref2]: ref2.md
[ref3]: ref3.md
";
        let links = extract_markdown_links(md);
        let targets: Vec<&str> = links.iter().map(|r| r.target.as_str()).collect();
        assert_eq!(
            targets,
            vec![
                "a.md",
                "b.md#frag",
                "ref1.md",
                "ref2.md",
                "ref3.md",
                "table.md",
                "foot.md",
            ]
        );
        assert!(links.iter().all(|r| r.kind == ReferenceKind::MarkdownLink));
    }

    #[test]
    fn extracts_all_okf_path_fields_including_bare_mapping_sources() {
        let yaml = "\
type: Attested Computation
resource: /assets/schema.sql
sources:
  - resource: ../tables/orders.md
  - resource: \"\"
  - title: missing resource key
  - resource: all queries in BigQuery project X
computation: ./query.sql
executor:
  resource: /runners/duckdb.md
attester:
  resource: /actors/auditor.md
superseded_by: ./v2.md
";
        let mapping = parse_frontmatter_yaml(yaml).expect("valid concept frontmatter");
        let refs = extract_okf_path_fields(&mapping);
        assert_eq!(
            refs,
            vec![
                ExtractedReference {
                    kind: ReferenceKind::Resource,
                    target: "/assets/schema.sql".into(),
                    line: 2,
                    column: 1,
                },
                ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: "../tables/orders.md".into(),
                    line: 4,
                    column: 5,
                },
                ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: "all queries in BigQuery project X".into(),
                    line: 7,
                    column: 5,
                },
                ExtractedReference {
                    kind: ReferenceKind::Computation,
                    target: "./query.sql".into(),
                    line: 8,
                    column: 1,
                },
                ExtractedReference {
                    kind: ReferenceKind::ExecutorResource,
                    target: "/runners/duckdb.md".into(),
                    line: 10,
                    column: 3,
                },
                ExtractedReference {
                    kind: ReferenceKind::AttesterResource,
                    target: "/actors/auditor.md".into(),
                    line: 12,
                    column: 3,
                },
                ExtractedReference {
                    kind: ReferenceKind::SupersededBy,
                    target: "./v2.md".into(),
                    line: 13,
                    column: 1,
                },
            ]
        );

        let bare_sources_yaml = "\
type: Metric
sources:
  resource: ./single-source.md
  title: Single Source
";
        let bare_mapping = parse_frontmatter_yaml(bare_sources_yaml).expect("valid bare sources");
        assert_eq!(
            extract_okf_path_fields(&bare_mapping),
            vec![ExtractedReference {
                kind: ReferenceKind::SourcesResource,
                target: "./single-source.md".into(),
                line: 3,
                column: 3,
            }]
        );
    }

    #[test]
    fn excludes_okf_path_fields_from_reserved_and_non_concept_files_but_keeps_markdown_links() {
        let doc_with_type = "\
---
type: Concept
resource: /missing-resource.md
---
See [body link](body.md).
";
        // Reserved files never extract OKF path fields even if they contain `type`.
        for reserved in ["index.md", "sub/index.md", "log.md", "sub/log.md"] {
            assert_eq!(
                extract_document_references(reserved, doc_with_type),
                vec![ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "body.md".into(),
                    line: 5,
                    column: 5,
                }]
            );
        }

        // Non-concept `.md` file without `type` skips OKF path fields but keeps Markdown links.
        let non_concept = "\
---
title: Notes
resource: /missing-resource.md
---
See [note link](note.md).
";
        assert_eq!(
            extract_document_references("notes.md", non_concept),
            vec![ExtractedReference {
                kind: ReferenceKind::MarkdownLink,
                target: "note.md".into(),
                line: 5,
                column: 5,
            }]
        );

        // Invalid frontmatter (duplicate key) skips OKF path fields but still checks body links.
        let duplicate_key_doc = "\
---
type: Concept
type: Duplicate
resource: /missing-resource.md
---
See [after bad fm](after.md).
";
        assert_eq!(
            extract_document_references("bad.md", duplicate_key_doc),
            vec![ExtractedReference {
                kind: ReferenceKind::MarkdownLink,
                target: "after.md".into(),
                line: 6,
                column: 5,
            }]
        );
    }

    #[test]
    fn records_positions_for_two_links_on_same_line_multiline_frontmatter_crlf_and_fullwidth_text()
    {
        // Two links on the same line plus full-width CJK text before a link.
        let doc = "\
---
type: Concept
title: Positions
sources:
  - resource: ./missing-src.md
---

See [first](one.md) and [second](two.md).
\u{65e5}\u{672c}\u{8a9e} [cjk](three.md)
";
        assert_eq!(
            extract_document_references("concepts/pos.md", doc),
            vec![
                ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: "./missing-src.md".into(),
                    line: 5,
                    column: 5,
                },
                ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "one.md".into(),
                    line: 8,
                    column: 5,
                },
                ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "two.md".into(),
                    line: 8,
                    column: 25,
                },
                ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "three.md".into(),
                    line: 9,
                    column: 5,
                },
            ]
        );

        // CRLF file with multi-line frontmatter and full-width text before link.
        let crlf_doc = "---\r\ntype: Concept\r\nresource: /missing.sql\r\n---\r\n\r\n\u{65e5}\u{672c}\u{8a9e} [a](a.md) and [b](b.md)\r\n";
        assert_eq!(
            extract_document_references("concepts/crlf.md", crlf_doc),
            vec![
                ExtractedReference {
                    kind: ReferenceKind::Resource,
                    target: "/missing.sql".into(),
                    line: 3,
                    column: 1,
                },
                ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "a.md".into(),
                    line: 6,
                    column: 5,
                },
                ExtractedReference {
                    kind: ReferenceKind::MarkdownLink,
                    target: "b.md".into(),
                    line: 6,
                    column: 19,
                },
            ]
        );
    }
}
