//! Pure deterministic dead-link checker for in-memory OKF v0.3 bundle snapshots.

use core::fmt;

use crate::core::bundle::{BundleSnapshot, has_dot_path_segment, is_markdown_path};
use crate::core::reference::{ReferenceKind, extract_document_references};
use crate::core::uri::{ResolvedReference, resolve_uri_reference};

/// A broken in-bundle Markdown link or OKF path field finding (`REQ-DL-05`, `REQ-DL-08`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeadLinkFinding {
    /// Bundle-relative path of the Markdown file containing the broken reference.
    pub source_path: String,
    /// 1-based line number from the beginning of the file (including frontmatter).
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
    /// Kind of reference (Markdown link or specific OKF path field name).
    pub kind: ReferenceKind,
    /// Original unresolved target value as written in the source file.
    pub target: String,
}

impl fmt::Display for DeadLinkFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}: {}",
            self.source_path, self.line, self.kind, self.target
        )
    }
}

/// A broken in-bundle target together with the diagnostic the CLI prints for it (`REQ-DL-05`,
/// `REQ-DL-11`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeadLinkDiagnostic {
    /// The broken in-bundle target.
    pub finding: DeadLinkFinding,
    /// Bundle-relative path of the existing in-bundle file or directory entry whose path differs
    /// from the resolved target only in letter case (the case mismatch hint), or `None` when the
    /// target has no such entry.
    pub case_mismatch: Option<String>,
}

impl DeadLinkDiagnostic {
    /// Returns the human-readable summary carried as `"message"` in the `--format json` report:
    /// `unresolved <kind> target '<target>'`, followed by ` (case mismatch: <entry>)` when the
    /// case mismatch hint is present.
    #[must_use]
    pub fn message(&self) -> String {
        match &self.case_mismatch {
            Some(entry) => format!(
                "unresolved {} target '{}' (case mismatch: {entry})",
                self.finding.kind, self.finding.target
            ),
            None => format!(
                "unresolved {} target '{}'",
                self.finding.kind, self.finding.target
            ),
        }
    }
}

impl fmt::Display for DeadLinkDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.finding)?;
        if let Some(entry) = &self.case_mismatch {
            write!(f, " (case mismatch: {entry})")?;
        }
        Ok(())
    }
}

/// Checks all in-bundle Markdown links and concept OKF path fields in `snapshot` and returns all
/// broken in-bundle targets in deterministic order (`REQ-DL-02`, `REQ-DL-03`, `REQ-DL-04`,
/// `REQ-DL-05`, `REQ-DL-06`, `REQ-DL-07`).
///
/// Valid in-bundle targets (concepts, non-concept `.md` files, assets, and directories), external
/// URLs with URI schemes, non-followable `sources[].resource` scope descriptors, and paths
/// resolving outside the bundle root (lexically via `..` or through a recorded external-target
/// symbolic link path) are omitted.
#[must_use]
pub fn check_deadlinks(snapshot: &BundleSnapshot) -> Vec<DeadLinkFinding> {
    let mut findings = Vec::new();

    for (source_path, content) in snapshot.markdown_files() {
        // OKF v0.3 Section 3.2: only non-dot-path `.md` files participate in Markdown/concept checks.
        if !is_markdown_path(source_path) || has_dot_path_segment(source_path) {
            continue;
        }

        for reference in extract_document_references(source_path, content) {
            let is_broken =
                match resolve_uri_reference(source_path, reference.kind, &reference.target) {
                    ResolvedReference::ExternalUrl
                    | ResolvedReference::ScopeDescriptor
                    | ResolvedReference::ExternalPath => false,
                    ResolvedReference::DotPath { normalized_path } => {
                        !snapshot.resolves_through_external_symlink(&normalized_path)
                    }
                    ResolvedReference::InvalidPercentEncoding | ResolvedReference::InvalidPath => {
                        true
                    }
                    ResolvedReference::InBundle {
                        path,
                        require_directory,
                    } => {
                        !snapshot.resolves_through_external_symlink(&path)
                            && !snapshot.has_target(&path, require_directory)
                    }
                };

            if is_broken {
                findings.push(DeadLinkFinding {
                    source_path: source_path.clone(),
                    line: reference.line,
                    column: reference.column,
                    kind: reference.kind,
                    target: reference.target,
                });
            }
        }
    }

    findings
}

/// Checks all in-bundle references in `snapshot` exactly like [`check_deadlinks`] and resolves the
/// case mismatch hint of every finding against `snapshot` (`REQ-DL-11`).
///
/// A finding carries the hint when the resolved path of its target matches no entry
/// case-sensitively but equals an existing in-bundle file or directory entry under Unicode
/// lowercase mapping, honoring the directory requirement of a trailing `/` (or trailing `.` or
/// `..`); the hint names the first such entry in sorted bundle-relative path order. External-target
/// symbolic links and dot-paths are not entries and never produce the hint.
#[must_use]
pub fn diagnose_deadlinks(snapshot: &BundleSnapshot) -> Vec<DeadLinkDiagnostic> {
    check_deadlinks(snapshot)
        .into_iter()
        .map(|finding| {
            let case_mismatch =
                match resolve_uri_reference(&finding.source_path, finding.kind, &finding.target) {
                    ResolvedReference::InBundle {
                        path,
                        require_directory,
                    } => {
                        case_mismatched_entry(snapshot, &path, require_directory).map(str::to_owned)
                    }
                    _ => None,
                };
            DeadLinkDiagnostic {
                finding,
                case_mismatch,
            }
        })
        .collect()
}

/// Returns the first entry in sorted bundle-relative path order among the recorded in-bundle
/// directories (and files, unless `require_directory` is `true`) whose path equals `path` under
/// Unicode lowercase mapping, or `None` when no entry does.
fn case_mismatched_entry<'a>(
    snapshot: &'a BundleSnapshot,
    path: &str,
    require_directory: bool,
) -> Option<&'a str> {
    if path.is_empty() {
        return None;
    }

    let lowered = path.to_lowercase();
    let files = snapshot.files().iter().filter(|_| !require_directory);
    let mut first: Option<&str> = None;
    for candidate in files.chain(snapshot.directories()) {
        if candidate.to_lowercase() == lowered
            && first.is_none_or(|current| candidate.as_str() < current)
        {
            first = Some(candidate);
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::{DeadLinkFinding, check_deadlinks, diagnose_deadlinks};
    use crate::core::bundle::BundleSnapshot;
    use crate::core::reference::ReferenceKind;

    #[test]
    fn no_references_yields_no_findings() {
        let empty = BundleSnapshot::new();
        assert!(check_deadlinks(&empty).is_empty());

        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("index.md", "# Bundle\n\nPlain text only.\n");
        bundle.insert_markdown(
            "concepts/metric.md",
            "---\ntype: Metric\ntitle: Revenue\n---\n\n# Revenue\n",
        );
        bundle.insert_markdown("notes.md", "Non-concept markdown with no links.\n");
        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn valid_root_relative_targets_yield_no_findings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_directory("empty-dir");
        bundle.insert_file("assets/diagram.png");
        bundle.insert_markdown("README.md", "# Non-concept readme\n");
        bundle.insert_markdown(
            "actors/developer.md",
            "---\ntype: Actor\ntitle: Developer\n---\n\n# Developer\n",
        );
        bundle.insert_markdown(
            "use-cases/check.md",
            "\
---
type: Use Case
resource: /assets/diagram.png
sources:
  - resource: /actors/developer.md
  - resource: /README.md
computation: /assets/diagram.png
executor:
  resource: /actors/developer.md
attester:
  resource: /actors/
superseded_by: /use-cases/check.md#section
---

See [home](/), [developer](/actors/developer.md#actor), [readme](/README.md),
[asset](/assets/diagram.png), [dir-slash](/actors/), [dir-no-slash](/empty-dir).
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn valid_file_relative_targets_and_fragment_only_links_yield_no_findings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_directory("tables/archive");
        bundle.insert_file("tables/schema.sql");
        bundle.insert_markdown(
            "tables/orders.md",
            "---\ntype: Table\n---\n\n# Orders\n\nSee [self](#orders) and [dir](archive/).\n",
        );
        bundle.insert_markdown(
            "metrics/gmv.md",
            "\
---
type: Metric
resource: ../tables/schema.sql
sources:
  - resource: ../tables/orders.md
  - resource: ./gmv.md#definition
computation: ../tables/schema.sql
executor:
  resource: ../tables/
attester:
  resource: ../tables/orders.md
superseded_by: ./gmv.md
---

See [orders](../tables/orders.md), [self-frag](#details), [current-dir](./),
[parent-dir](../), [subdir](../tables/archive/), and [schema](../tables/schema.sql).
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn valid_percent_encoded_targets_yield_no_findings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("my concept.md", "---\ntype: Concept\n---\n\n# My Concept\n");
        bundle.insert_file("assets/caf\u{00e9} spec.pdf");
        bundle.insert_markdown(
            "guides/intro.md",
            "\
---
type: Guide
resource: /assets/caf%C3%A9%20spec.pdf
sources:
  - resource: ../my%20concept.md
---

See [my concept](../my%20concept.md#top) and [pdf](/assets/caf%C3%A9%20spec.pdf).
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn external_urls_are_omitted_from_findings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "spec.md",
            "\
---
type: Constraint
resource: https://example.com/resource
sources:
  - resource: https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md
  - resource: mailto:maintainer@example.com
computation: s3://bucket/query.sql
executor:
  resource: urn:okf:executor:duckdb
attester:
  resource: http://localhost:8080/attester
superseded_by: https://example.com/v2
---

Read [OKF](https://example.com/spec#links) or email [us](mailto:alice@example.com).
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn scope_descriptors_in_sources_resource_are_omitted() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "metrics/queries.md",
            "\
---
type: Metric
sources:
  - resource: all queries in BigQuery project X
  - resource: production Postgres <orders> table (Q1 2026)
  - resource: 100% of analytics traffic
---

# Queries
",
        );
        bundle.insert_markdown(
            "metrics/single.md",
            "\
---
type: Metric
sources:
  resource: all queries in BigQuery project X
---

# Single
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn paths_resolving_outside_bundle_root_are_omitted() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "See [repo readme](../README.md) and [root escape](/../Cargo.toml).\n",
        );
        bundle.insert_markdown(
            "a/b/concept.md",
            "\
---
type: Concept
resource: ../../../outside/schema.sql
sources:
  - resource: ../../../outside/source.md
computation: /../outside/query.sql
executor:
  resource: ../../../../runner
attester:
  resource: ../../../attester.md
superseded_by: ../../../v2.md
---

See [outside](../../../Cargo.toml#package) and [encoded](../../../%2e%2e/outside.md).
",
        );

        assert!(check_deadlinks(&bundle).is_empty());
    }

    #[test]
    fn reports_broken_markdown_link_targets() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("existing.md", "# Existing\n");
        bundle.insert_markdown(
            "doc.md",
            "\
See [rel-broken](missing.md), [root-broken](/sub/missing.md#sec),
and [file-as-dir](existing.md/).
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 1,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing.md".into(),
                },
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 1,
                    column: 31,
                    kind: ReferenceKind::MarkdownLink,
                    target: "/sub/missing.md#sec".into(),
                },
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 2,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "existing.md/".into(),
                },
            ]
        );
    }

    #[test]
    fn reports_broken_okf_path_field_targets_across_all_six_fields_and_bare_sources() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/calc.md",
            "\
---
type: Attested Computation
resource: /missing/resource.sql
sources:
  - resource: ../missing/source.md
computation: ./missing.sql
executor:
  resource: /missing/executor.md
attester:
  resource: /missing/attester.md
superseded_by: ./missing-v2.md
---

# Calc
",
        );
        bundle.insert_markdown(
            "concepts/bare.md",
            "\
---
type: Concept
sources:
  resource: ./missing-bare-source.md
---

# Bare
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "concepts/bare.md".into(),
                    line: 4,
                    column: 3,
                    kind: ReferenceKind::SourcesResource,
                    target: "./missing-bare-source.md".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 3,
                    column: 1,
                    kind: ReferenceKind::Resource,
                    target: "/missing/resource.sql".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 5,
                    column: 5,
                    kind: ReferenceKind::SourcesResource,
                    target: "../missing/source.md".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 6,
                    column: 1,
                    kind: ReferenceKind::Computation,
                    target: "./missing.sql".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 8,
                    column: 3,
                    kind: ReferenceKind::ExecutorResource,
                    target: "/missing/executor.md".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 10,
                    column: 3,
                    kind: ReferenceKind::AttesterResource,
                    target: "/missing/attester.md".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/calc.md".into(),
                    line: 11,
                    column: 1,
                    kind: ReferenceKind::SupersededBy,
                    target: "./missing-v2.md".into(),
                },
            ]
        );
    }

    #[test]
    fn reports_case_mismatched_targets_case_sensitively() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("actors/developer.md", "---\ntype: Actor\n---\n# Dev\n");
        bundle.insert_markdown(
            "use-cases/check.md",
            "\
---
type: Use Case
resource: /Actors/developer.md
---

See [Dev](../actors/Developer.md).
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "use-cases/check.md".into(),
                    line: 3,
                    column: 1,
                    kind: ReferenceKind::Resource,
                    target: "/Actors/developer.md".into(),
                },
                DeadLinkFinding {
                    source_path: "use-cases/check.md".into(),
                    line: 6,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "../actors/Developer.md".into(),
                },
            ]
        );
    }

    #[test]
    fn reports_percent_decoded_missing_targets() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "See [missing spaced](my%20missing%20concept.md).\n",
        );
        bundle.insert_markdown(
            "concept.md",
            "\
---
type: Concept
sources:
  - resource: /assets/no%20such%20file.csv
---

# Concept
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "concept.md".into(),
                    line: 4,
                    column: 5,
                    kind: ReferenceKind::SourcesResource,
                    target: "/assets/no%20such%20file.csv".into(),
                },
                DeadLinkFinding {
                    source_path: "index.md".into(),
                    line: 1,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "my%20missing%20concept.md".into(),
                },
            ]
        );
    }

    #[test]
    fn reports_targets_inside_dot_paths_as_broken() {
        let mut bundle = BundleSnapshot::new();
        // Even if a dot-path entry exists in snapshot, it is excluded per OKF v0.3 Section 3.2.
        bundle.insert_markdown(".hidden/note.md", "See [broken](missing-in-dot-path.md).\n");
        bundle.insert_markdown(
            "doc.md",
            "\
---
type: Concept
resource: /.hidden/note.md
---

See [dot-rel](.hidden/note.md) and [encoded-dot](/%2Ehidden/note.md).
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 3,
                    column: 1,
                    kind: ReferenceKind::Resource,
                    target: "/.hidden/note.md".into(),
                },
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 6,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: ".hidden/note.md".into(),
                },
                DeadLinkFinding {
                    source_path: "doc.md".into(),
                    line: 6,
                    column: 36,
                    kind: ReferenceKind::MarkdownLink,
                    target: "/%2Ehidden/note.md".into(),
                },
            ]
        );
    }

    #[test]
    fn checks_reference_links_index_log_and_excludes_code_spans_and_wikilinks() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("valid.md", "---\ntype: Concept\n---\n# Valid\n");
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: \"0.3\"
type: IgnoredOnReserved
resource: /ignored-because-reserved.md
---

See [good][good-ref], [bad-ref][], [shortcut-bad], `[code](ignored.md)`, [[ignored-wiki]].

```markdown
[fenced](ignored-fenced.md)
```

[good-ref]: valid.md
[bad-ref]: missing-collapsed.md
[shortcut-bad]: missing-shortcut.md
",
        );
        bundle.insert_markdown(
            "log.md",
            "\
# Log

## 2026-12-12

Added [valid](valid.md) and [broken-log](missing-from-log.md).
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "index.md".into(),
                    line: 7,
                    column: 23,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing-collapsed.md".into(),
                },
                DeadLinkFinding {
                    source_path: "index.md".into(),
                    line: 7,
                    column: 36,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing-shortcut.md".into(),
                },
                DeadLinkFinding {
                    source_path: "log.md".into(),
                    line: 5,
                    column: 29,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing-from-log.md".into(),
                },
            ]
        );
    }

    #[test]
    fn mixed_valid_external_and_broken_targets_reports_only_broken_deterministically() {
        let build_bundle = |reverse: bool| {
            let mut bundle = BundleSnapshot::new();
            let entries = [
                (
                    "actors/developer.md",
                    "---\ntype: Actor\n---\n# Developer\n",
                ),
                (
                    "behaviors/deadlinks.md",
                    "\
---
type: Behavior
resource: /actors/developer.md
sources:
  - resource: https://example.com/spec
  - resource: all queries in BigQuery project X
  - resource: ../missing-source.md
  - resource: ../../../outside.md
---

See [dev](../actors/developer.md), [ext](https://example.com), [out](../../outside.md),
[frag](#top), and [broken](missing-link.md).
",
                ),
                (
                    "index.md",
                    "See [behaviors](behaviors/) and [bad](/does-not-exist.md).\n",
                ),
            ];
            if reverse {
                for (path, content) in entries.into_iter().rev() {
                    bundle.insert_markdown(path, content);
                }
            } else {
                for (path, content) in entries {
                    bundle.insert_markdown(path, content);
                }
            }
            bundle
        };

        let expected = vec![
            DeadLinkFinding {
                source_path: "behaviors/deadlinks.md".into(),
                line: 7,
                column: 5,
                kind: ReferenceKind::SourcesResource,
                target: "../missing-source.md".into(),
            },
            DeadLinkFinding {
                source_path: "behaviors/deadlinks.md".into(),
                line: 12,
                column: 19,
                kind: ReferenceKind::MarkdownLink,
                target: "missing-link.md".into(),
            },
            DeadLinkFinding {
                source_path: "index.md".into(),
                line: 1,
                column: 33,
                kind: ReferenceKind::MarkdownLink,
                target: "/does-not-exist.md".into(),
            },
        ];

        let first = check_deadlinks(&build_bundle(false));
        let second = check_deadlinks(&build_bundle(true));
        assert_eq!(first, expected);
        assert_eq!(second, expected);
        assert_eq!(
            first[0].to_string(),
            "behaviors/deadlinks.md:7: sources[].resource: ../missing-source.md"
        );
        assert_eq!(
            first[1].to_string(),
            "behaviors/deadlinks.md:12: markdown link: missing-link.md"
        );
    }

    #[test]
    fn handles_malformed_frontmatter_and_okf_spec_bundle_patterns_without_panicking() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: \"0.3\"
title: Example Bundle
license: MIT
---

# Example Bundle

* [Actors](actors/) - Actors.
* [Behaviors](behaviors/) - Behaviors.
",
        );
        bundle.insert_markdown("actors/index.md", "# Actors\n\n* [Dev](developer.md)\n");
        bundle.insert_markdown(
            "actors/developer.md",
            "---\ntype: Actor\ntitle: Developer\n---\n\n# Developer\n",
        );
        bundle.insert_markdown(
            "behaviors/deadlinks.md",
            "\
---
type: Behavior
sources:
  - resource: https://example.com/spec
---

# deadlinks

Inline code `[text](target)` and `[[wikilinks]]` are ignored.

| Actor | Link |
| --- | --- |
| `alice` | [`Developer`](../actors/developer.md) |
",
        );
        // Duplicate frontmatter keys: skip invalid OKF path fields, still check body Markdown links.
        bundle.insert_markdown(
            "behaviors/dup.md",
            "\
---
type: Behavior
type: Duplicate
resource: /ignored-because-invalid-fm.md
---

See [broken body link](missing-after-dup.md).
",
        );
        // Unclosed frontmatter: no panic, still checks Markdown links in document.
        bundle.insert_markdown(
            "behaviors/unclosed.md",
            "---\n\nSee [broken after rule](missing-after-rule.md).\n",
        );
        // Non-.md asset entry is not scanned even if manually inserted into markdown_files.
        bundle.insert_markdown("assets/raw.txt", "[not scanned](missing-in-asset.md)\n");

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "behaviors/dup.md".into(),
                    line: 7,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing-after-dup.md".into(),
                },
                DeadLinkFinding {
                    source_path: "behaviors/unclosed.md".into(),
                    line: 3,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "missing-after-rule.md".into(),
                },
            ]
        );
    }

    #[test]
    fn omits_references_resolving_to_or_beneath_external_symlinks_case_sensitively() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_external_symlink("ext-file.md");
        bundle.insert_external_symlink("sub/ExtDir");
        bundle.insert_markdown(
            "index.md",
            "\
See [ext-file](ext-file.md), [ext-file-frag](/ext-file.md#top),
[ext-dir](sub/ExtDir), [ext-dir-slash](sub/ExtDir/),
[ext-child](/sub/ExtDir/nested/guide.md#sec), [ext-dot](sub/ExtDir/.hidden/note.md),
[case-mismatch](sub/extdir/nested.md), and [prefix-collision](sub/ExtDir-other.md).
",
        );
        bundle.insert_markdown(
            "sub/concept.md",
            "\
---
type: Attested Computation
resource: ../ext-file.md
sources:
  - resource: ./ExtDir/table.sql
  - resource: ./extdir/case-wrong.sql
computation: /sub/ExtDir/query.sql
executor:
  resource: ExtDir/
attester:
  resource: /ext-file.md
superseded_by: ./ExtDir/v2.md
---

# Concept
",
        );

        assert_eq!(
            check_deadlinks(&bundle),
            vec![
                DeadLinkFinding {
                    source_path: "index.md".into(),
                    line: 4,
                    column: 1,
                    kind: ReferenceKind::MarkdownLink,
                    target: "sub/extdir/nested.md".into(),
                },
                DeadLinkFinding {
                    source_path: "index.md".into(),
                    line: 4,
                    column: 44,
                    kind: ReferenceKind::MarkdownLink,
                    target: "sub/ExtDir-other.md".into(),
                },
                DeadLinkFinding {
                    source_path: "sub/concept.md".into(),
                    line: 6,
                    column: 5,
                    kind: ReferenceKind::SourcesResource,
                    target: "./extdir/case-wrong.sql".into(),
                },
            ]
        );
    }

    #[test]
    fn reports_exact_line_and_column_for_same_line_fullwidth_and_crlf_targets() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/search.md",
            "---\r\ntype: Concept\r\ntitle: Search\r\n---\r\n\r\n\u{65e5}\u{672c}\u{8a9e} [first](nope-a.md) \u{3068} [second](nope-b.md)\r\n",
        );

        let findings = check_deadlinks(&bundle);
        assert_eq!(
            findings,
            vec![
                DeadLinkFinding {
                    source_path: "concepts/search.md".into(),
                    line: 6,
                    column: 5,
                    kind: ReferenceKind::MarkdownLink,
                    target: "nope-a.md".into(),
                },
                DeadLinkFinding {
                    source_path: "concepts/search.md".into(),
                    line: 6,
                    column: 26,
                    kind: ReferenceKind::MarkdownLink,
                    target: "nope-b.md".into(),
                },
            ]
        );
        assert_eq!(
            findings[0].to_string(),
            "concepts/search.md:6: markdown link: nope-a.md"
        );
        assert_eq!(
            findings[1].to_string(),
            "concepts/search.md:6: markdown link: nope-b.md"
        );
    }

    #[test]
    fn diagnose_deadlinks_appends_case_mismatch_hint_only_for_case_insensitive_matches() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("concepts/cache.md", "---\ntype: Concept\n---\n\n# Cache\n");
        bundle.insert_markdown("Actors/index.md", "# Actors\n");
        bundle.insert_markdown(
            "concepts/\u{c9}tal.md",
            "---\ntype: Concept\n---\n\n# \u{c9}tal\n",
        );
        bundle.insert_markdown(
            "superseded-v2.md",
            "---\ntype: Concept\n---\n\n# Superseded V2\n",
        );
        bundle.insert_markdown(
            "superseded.md",
            "\
---
type: Concept
superseded_by: ./Superseded-V2.md
---

# Superseded
",
        );
        // An external-target symbolic link is not an entry and never produces the hint.
        bundle.insert_external_symlink("ExtDir");
        bundle.insert_markdown(
            "concepts/search-index.md",
            "\
---
type: Concept
resource: /Concepts/Cache.md
---

See [cache](Cache.md), [dir](../actors/), [etal](\u{e9}tal.md), [missing](missing.md), [file-as-dir](cache.md/), [ext](../extdir/nested.md), and [file instead of dir](Cache.md/).
",
        );

        let diagnostics = diagnose_deadlinks(&bundle);
        let lines: Vec<String> = diagnostics.iter().map(ToString::to_string).collect();
        assert_eq!(
            lines,
            vec![
                "concepts/search-index.md:3: resource: /Concepts/Cache.md (case mismatch: concepts/cache.md)",
                "concepts/search-index.md:6: markdown link: Cache.md (case mismatch: concepts/cache.md)",
                "concepts/search-index.md:6: markdown link: ../actors/ (case mismatch: Actors)",
                "concepts/search-index.md:6: markdown link: \u{e9}tal.md (case mismatch: concepts/\u{c9}tal.md)",
                "concepts/search-index.md:6: markdown link: missing.md",
                "concepts/search-index.md:6: markdown link: cache.md/",
                "concepts/search-index.md:6: markdown link: ../extdir/nested.md",
                "concepts/search-index.md:6: markdown link: Cache.md/",
                "superseded.md:3: superseded_by: ./Superseded-V2.md (case mismatch: superseded-v2.md)",
            ]
        );

        // The verdict, the finding values, and the count are those of `check_deadlinks`.
        let findings: Vec<&DeadLinkFinding> = diagnostics.iter().map(|d| &d.finding).collect();
        assert_eq!(
            findings,
            check_deadlinks(&bundle).iter().collect::<Vec<_>>()
        );
        assert_eq!(
            diagnostics[1].finding,
            DeadLinkFinding {
                source_path: "concepts/search-index.md".into(),
                line: 6,
                column: 5,
                kind: ReferenceKind::MarkdownLink,
                target: "Cache.md".into(),
            }
        );
        assert_eq!(
            diagnostics[1].case_mismatch.as_deref(),
            Some("concepts/cache.md")
        );
        assert_eq!(diagnostics[4].case_mismatch, None);

        // The JSON `message` carries the same hint; a finding without one is unchanged.
        assert_eq!(
            diagnostics[1].message(),
            "unresolved markdown link target 'Cache.md' (case mismatch: concepts/cache.md)"
        );
        assert_eq!(
            diagnostics[4].message(),
            "unresolved markdown link target 'missing.md'"
        );
    }

    #[test]
    fn case_mismatch_hint_names_the_first_sorted_entry_among_files_and_directories() {
        // Two files matching `cache.md` case-insensitively: the first in sorted bundle-relative
        // path order wins (`CACHE.md` sorts before `Cache.md`).
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("Cache.md", "# Cache\n");
        bundle.insert_markdown("CACHE.md", "# CACHE\n");
        // A file and a directory both matching `notes.md`: the sorted order spans both kinds
        // (`NOTES.md` sorts before `Notes.md`), and a trailing `/` keeps only the directory.
        bundle.insert_markdown("Notes.md", "# Notes\n");
        bundle.insert_directory("NOTES.md");
        bundle.insert_markdown(
            "index.md",
            "See [a](cache.md), [b](notes.md), [c](notes.md/) and [d](Cache.MD).\n",
        );

        let diagnostics = diagnose_deadlinks(&bundle);
        let hints: Vec<(&str, Option<&str>)> = diagnostics
            .iter()
            .map(|d| (d.finding.target.as_str(), d.case_mismatch.as_deref()))
            .collect();
        assert_eq!(
            hints,
            vec![
                ("cache.md", Some("CACHE.md")),
                ("notes.md", Some("NOTES.md")),
                ("notes.md/", Some("NOTES.md")),
                // The whole path is folded, so `Cache.MD` finds `CACHE.md` as well.
                ("Cache.MD", Some("CACHE.md")),
            ]
        );
    }
}
