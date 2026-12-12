//! Pure extraction of CommonMark Markdown links and OKF v0.3 concept frontmatter path fields.

use core::fmt;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

use crate::core::bundle::{has_dot_path_segment, is_reserved_filename};
use crate::core::frontmatter::{
    FrontmatterSplit, YamlMapping, YamlValue, is_concept_frontmatter, parse_frontmatter_yaml,
    split_frontmatter,
};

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
}

/// Extracts CommonMark inline and reference-style Markdown links from `markdown_body`.
///
/// Enables CommonMark with GFM tables and footnotes (`SPEC.md` Section 4.2) while excluding code spans,
/// fenced and indented code blocks, email autolinks, and non-OKF syntaxes such as `[[wikilinks]]`
/// (`SPEC.md` Section 6.1).
#[must_use]
pub fn extract_markdown_links(markdown_body: &str) -> Vec<ExtractedReference> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    let parser = Parser::new_ext(markdown_body, options);
    let mut references = Vec::new();

    for event in parser {
        if let Event::Start(Tag::Link {
            link_type:
                LinkType::Inline | LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut,
            dest_url,
            ..
        }) = event
        {
            references.push(ExtractedReference {
                kind: ReferenceKind::MarkdownLink,
                target: dest_url.into_string(),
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
        references.push(ExtractedReference {
            kind: ReferenceKind::Resource,
            target: target.to_owned(),
        });
    }

    match frontmatter.get("sources") {
        Some(YamlValue::Sequence(items)) => {
            for item in items {
                if let YamlValue::Mapping(entry) = item
                    && let Some(target) = entry.get_non_empty_str("resource")
                {
                    references.push(ExtractedReference {
                        kind: ReferenceKind::SourcesResource,
                        target: target.to_owned(),
                    });
                }
            }
        }
        Some(YamlValue::Mapping(entry)) => {
            // OKF v0.3 Section 11.2: list fields accept a single item as a one-item list.
            if let Some(target) = entry.get_non_empty_str("resource") {
                references.push(ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: target.to_owned(),
                });
            }
        }
        _ => {}
    }

    if let Some(target) = frontmatter.get_non_empty_str("computation") {
        references.push(ExtractedReference {
            kind: ReferenceKind::Computation,
            target: target.to_owned(),
        });
    }

    if let Some(YamlValue::Mapping(executor)) = frontmatter.get("executor")
        && let Some(target) = executor.get_non_empty_str("resource")
    {
        references.push(ExtractedReference {
            kind: ReferenceKind::ExecutorResource,
            target: target.to_owned(),
        });
    }

    if let Some(YamlValue::Mapping(attester)) = frontmatter.get("attester")
        && let Some(target) = attester.get_non_empty_str("resource")
    {
        references.push(ExtractedReference {
            kind: ReferenceKind::AttesterResource,
            target: target.to_owned(),
        });
    }

    if let Some(target) = frontmatter.get_non_empty_str("superseded_by") {
        references.push(ExtractedReference {
            kind: ReferenceKind::SupersededBy,
            target: target.to_owned(),
        });
    }

    references
}

/// Extracts all OKF path fields (for valid concept `.md` files) and CommonMark Markdown links
/// (for every in-bundle `.md` file, including reserved `index.md` / `log.md` and non-concept `.md`
/// files) from a single UTF-8 Markdown document in deterministic order.
#[must_use]
pub fn extract_document_references(source_path: &str, content: &str) -> Vec<ExtractedReference> {
    let mut references = Vec::new();

    match split_frontmatter(content) {
        FrontmatterSplit::None { body } => {
            references.extend(extract_markdown_links(body));
        }
        FrontmatterSplit::Unclosed => {
            // Unclosed frontmatter is not valid concept frontmatter; scan content as Markdown body.
            references.extend(extract_markdown_links(content));
        }
        FrontmatterSplit::Closed { raw_yaml, body } => {
            if !is_reserved_filename(source_path) && !has_dot_path_segment(source_path) {
                match parse_frontmatter_yaml(raw_yaml) {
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
            references.extend(extract_markdown_links(body));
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
                },
                ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: "../tables/orders.md".into(),
                },
                ExtractedReference {
                    kind: ReferenceKind::SourcesResource,
                    target: "all queries in BigQuery project X".into(),
                },
                ExtractedReference {
                    kind: ReferenceKind::Computation,
                    target: "./query.sql".into(),
                },
                ExtractedReference {
                    kind: ReferenceKind::ExecutorResource,
                    target: "/runners/duckdb.md".into(),
                },
                ExtractedReference {
                    kind: ReferenceKind::AttesterResource,
                    target: "/actors/auditor.md".into(),
                },
                ExtractedReference {
                    kind: ReferenceKind::SupersededBy,
                    target: "./v2.md".into(),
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
            }]
        );
    }
}
