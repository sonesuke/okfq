//! Pure deterministic document- and bundle-level formatting entry points composing the canonical
//! YAML 1.2 frontmatter formatter with the Markdown body and UAX #11 GFM table formatter.

use crate::core::bundle::{BundleSnapshot, has_dot_path_segment, is_markdown_path};
use crate::core::frontmatter_format::{
    FormatError, compose_document, extract_and_format_frontmatter,
};
use crate::core::markdown_format::format_markdown_body;

/// Result of formatting one in-bundle Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedDocument {
    /// Formatted document text.
    pub content: String,
    /// `true` when `content` differs byte-for-byte from the original document.
    pub changed: bool,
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
}

impl FormattedFile {
    /// Returns `true` when this file's formatted content differs from its original content.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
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
}

/// Formats one in-bundle `.md` document: canonically re-emits its YAML 1.2 frontmatter (never
/// inventing frontmatter), applies safe minimal Markdown body normalization and UAX #11 GFM table
/// alignment to its body, and separates a non-empty body from the closing `---` with a single
/// blank line (`docs/behaviors/format.md`, `REQ-FMT-02`, `REQ-FMT-03`, `REQ-FMT-04`).
///
/// Strictly deterministic and idempotent:
/// `format_document(path, &format_document(path, doc)?.content)? == format_document(path, doc)?`.
///
/// # Errors
///
/// Returns [`FormatError`] retaining `path` and its cause when frontmatter is forbidden on a
/// reserved file, unclosed, invalid YAML 1.2, not a mapping, or contains duplicate keys.
pub fn format_document(path: &str, content: &str) -> Result<FormattedDocument, FormatError> {
    let extracted = extract_and_format_frontmatter(path, content)?;
    let body = format_markdown_body(extracted.body);
    let formatted = match extracted.frontmatter {
        Some(frontmatter) => compose_document(Some(frontmatter), &body),
        None if body == "---" || body.starts_with("---\n") => format!("\n{body}"),
        None => body,
    };
    Ok(FormattedDocument {
        changed: formatted != content,
        content: formatted,
    })
}

/// Formats every in-bundle `.md` file of `snapshot` (concepts, reserved `index.md` / `log.md`, and
/// non-concept `.md` files) in deterministic sorted path order, skipping dot-paths and non-`.md`
/// files (`SPEC.md` Section 3.2, `REQ-FMT-02`, `REQ-FMT-07`).
///
/// Each file either yields a [`FormattedFile`] with its formatted content and change flag, or a
/// typed [`FormatError`] in `errors`; files with errors are never reformatted. Callers decide
/// whether to write `changed` files (`write` mode) or only report them (`check` mode).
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
            }),
            Err(error) => errors.push(error),
        }
    }

    FormattedBundle { files, errors }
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
}
