//! Pure deterministic OKF v0.3 directory table-of-contents (TOC) tree builder and nested Markdown
//! list renderer for `okfq toc` (`docs/behaviors/toc.md`, `docs/use-cases/show-toc.md`,
//! `REQ-TOC-02`, `REQ-TOC-03`, `REQ-TOC-04`, `REQ-TOC-05`, `REQ-TOC-06`, `SPEC.md` Sections 3.1,
//! 3.2, 4, 4.1, 8, 11.1, 11.2).
//!
//! Operates strictly on explicit in-memory inputs (`&BundleSnapshot`, `&TocQuery`) without
//! filesystem, environment, stdio, process, or system-clock I/O.

use core::error::Error;
use core::fmt;

use std::collections::BTreeMap;

use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_markdown_path, is_reserved_filename,
};
use crate::core::frontmatter::{
    FrontmatterError, YamlMapping, is_concept_frontmatter, parse_frontmatter,
};

/// Specific reason a `toc --depth <n>` value is invalid (`docs/behaviors/toc.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TocDepthErrorKind {
    /// The value was empty.
    Empty,
    /// The value was a negative integer.
    Negative,
    /// The value was not a non-negative base-10 integer (or exceeded `usize` range).
    NotAnInteger,
}

impl fmt::Display for TocDepthErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("value is empty"),
            Self::Negative => f.write_str("value must not be negative"),
            Self::NotAnInteger => f.write_str("value is not a base-10 integer"),
        }
    }
}

/// Specific reason a `<subdir>` argument does not resolve to an existing in-bundle directory
/// (`docs/behaviors/toc.md`, `REQ-TOC-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TocSubdirErrorKind {
    /// `<subdir>` was empty, malformed, case-mismatched, or did not match any in-bundle entry.
    Missing,
    /// `<subdir>` matched an existing in-bundle non-directory file (concept, reserved file,
    /// non-concept `.md`, or asset).
    FilePath,
    /// The normalized path contained a dot-path segment (a segment starting with `.`).
    DotPath,
    /// Lexical normalization escaped above the bundle root via `..` or resolved through an
    /// external-target symbolic link.
    OutsideBundleRoot,
}

impl fmt::Display for TocSubdirErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(
                "no in-bundle directory matches this bundle-relative path (case-sensitive)",
            ),
            Self::FilePath => f.write_str("path refers to a file, not a directory"),
            Self::DotPath => f.write_str("dot-path is excluded from the bundle"),
            Self::OutsideBundleRoot => f.write_str("path resolves outside the bundle root"),
        }
    }
}

/// Typed query errors returned when validating `toc` options or resolving `<subdir>`
/// (`docs/behaviors/toc.md`, `docs/designs/explicit-error-handling.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TocQueryError {
    /// `--depth <n>` was empty, negative, or not a valid non-negative base-10 integer.
    InvalidDepth {
        /// Original raw `--depth` value.
        value: String,
        /// Specific structural violation.
        kind: TocDepthErrorKind,
    },
    /// `<subdir>` did not resolve to an existing in-bundle directory.
    InvalidSubdir {
        /// Original `<subdir>` positional argument.
        subdir: String,
        /// Specific reason `<subdir>` failed directory resolution.
        kind: TocSubdirErrorKind,
    },
}

impl fmt::Display for TocQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDepth { value, kind } => write!(
                f,
                "invalid --depth value '{value}': expected a non-negative base-10 integer >= 0 ({kind})"
            ),
            Self::InvalidSubdir { subdir, kind } => {
                write!(f, "invalid <subdir> '{subdir}': {kind}")
            }
        }
    }
}

impl Error for TocQueryError {}

/// Parses a raw `toc --depth <n>` value as a non-negative base-10 integer (`>= 0`).
///
/// # Errors
///
/// Returns [`TocQueryError::InvalidDepth`] retaining `raw` when it is empty, negative, contains
/// non-ASCII-digit characters, or overflows `usize`.
pub fn parse_toc_depth(raw: &str) -> Result<usize, TocQueryError> {
    let invalid = |kind| TocQueryError::InvalidDepth {
        value: raw.to_owned(),
        kind,
    };

    if raw.is_empty() {
        return Err(invalid(TocDepthErrorKind::Empty));
    }

    if let Some(digits) = raw.strip_prefix('-') {
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid(TocDepthErrorKind::NotAnInteger));
        }
        return Err(invalid(TocDepthErrorKind::Negative));
    }

    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid(TocDepthErrorKind::NotAnInteger));
    }

    raw.parse::<usize>()
        .map_err(|_overflow| invalid(TocDepthErrorKind::NotAnInteger))
}

/// Unvalidated raw inputs for constructing a [`TocQuery`] via [`TocQuery::from_raw`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawTocQuery {
    /// Optional raw `<subdir>` positional argument.
    pub subdir: Option<String>,
    /// Optional raw `--depth <n>` flag value.
    pub depth: Option<String>,
}

/// Typed `okfq toc` query evaluated by [`build_toc`] and [`render_bundle_toc`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TocQuery {
    /// Optional target `<subdir>` relative to the bundle root (`None` scopes to the bundle root).
    pub subdir: Option<String>,
    /// Optional `0`-indexed child-directory expansion depth (`None` expands all nested levels).
    pub depth: Option<usize>,
}

impl TocQuery {
    /// Creates a default TOC query scoped to the bundle root with unlimited depth.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            subdir: None,
            depth: None,
        }
    }

    /// Validates raw `toc` query options and constructs a typed [`TocQuery`].
    ///
    /// `<subdir>` is retained unvalidated here so invalid `--depth` options are rejected before
    /// inspecting the bundle; `<subdir>` is resolved against a [`BundleSnapshot`] by
    /// [`resolve_toc_subdir`], [`build_toc`], and [`render_bundle_toc`].
    ///
    /// # Errors
    ///
    /// Returns [`TocQueryError::InvalidDepth`] when `raw.depth` is `Some` and is not a valid
    /// non-negative base-10 integer (`>= 0`).
    pub fn from_raw(raw: RawTocQuery) -> Result<Self, TocQueryError> {
        let depth = match raw.depth.as_deref() {
            Some(value) => Some(parse_toc_depth(value)?),
            None => None,
        };
        Ok(Self {
            subdir: raw.subdir,
            depth,
        })
    }

    /// Scopes the query to `<subdir>`.
    #[must_use]
    pub fn with_subdir(mut self, subdir: impl Into<String>) -> Self {
        self.subdir = Some(subdir.into());
        self
    }

    /// Limits child-directory expansion to `depth` levels (`0`-indexed).
    #[must_use]
    pub const fn with_depth(mut self, depth: usize) -> Self {
        self.depth = Some(depth);
        self
    }
}

impl TryFrom<RawTocQuery> for TocQuery {
    type Error = TocQueryError;

    fn try_from(raw: RawTocQuery) -> Result<Self, Self::Error> {
        Self::from_raw(raw)
    }
}

/// A single entry in a deterministic OKF v0.3 TOC tree (`docs/behaviors/toc.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TocNode {
    /// A concept-bearing subdirectory entry (`- <name>/`).
    Directory {
        /// Directory entry name (single path segment, without trailing `/`).
        name: String,
        /// Bundle-relative directory path using `/` separators without leading or trailing `/`.
        path: String,
        /// Child entries sorted lexicographically by entry name, or empty when unexpanded at the
        /// configured `--depth` limit.
        children: Vec<Self>,
    },
    /// An in-bundle concept entry (`- [<title>](<path>)` or `- [<title>](<path>) - <description>`).
    Concept {
        /// Concept filename including `.md` (single path segment, used for sibling sorting).
        name: String,
        /// Bundle-relative concept file path with `.md` suffix (always used as the link target).
        path: String,
        /// Display title from frontmatter `title`, or filename stem without `.md` fallback.
        title: String,
        /// Optional normalized single-line frontmatter `description`.
        description: Option<String>,
    },
}

impl TocNode {
    /// Returns the entry name used for sibling sorting (`<dir-name>` or `<file-name>.md`).
    #[must_use]
    pub fn entry_name(&self) -> &str {
        match self {
            Self::Directory { name, .. } | Self::Concept { name, .. } => name.as_str(),
        }
    }

    /// Returns the bundle-relative path of this entry.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Directory { path, .. } | Self::Concept { path, .. } => path.as_str(),
        }
    }

    /// Returns `true` when this node is a [`TocNode::Directory`].
    #[must_use]
    pub const fn is_directory(&self) -> bool {
        matches!(self, Self::Directory { .. })
    }

    /// Returns `true` when this node is a [`TocNode::Concept`].
    #[must_use]
    pub const fn is_concept(&self) -> bool {
        matches!(self, Self::Concept { .. })
    }

    const fn kind_sort_rank(&self) -> u8 {
        match self {
            Self::Directory { .. } => 0,
            Self::Concept { .. } => 1,
        }
    }
}

/// Lexical normalization outcome for a raw `<subdir>` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NormalizedSubdirPath {
    /// Lexical normalization escaped above the bundle root via `..`.
    EscapesBundleRoot,
    /// Input was empty, contained a NUL byte, or contained an empty segment (such as `//`).
    Invalid,
    /// Normalized bundle-relative path without leading or trailing `/` (`""` means bundle root).
    Normalized(String),
}

/// Lexically normalizes a raw `<subdir>` argument against the bundle root without percent
/// decoding, `#fragment` stripping, or host filesystem access (`docs/behaviors/toc.md`).
fn normalize_subdir_input(raw: &str) -> NormalizedSubdirPath {
    if raw.is_empty() || raw.contains('\0') {
        return NormalizedSubdirPath::Invalid;
    }

    let rest = match raw.strip_prefix('/') {
        Some("") => return NormalizedSubdirPath::Normalized(String::new()),
        Some(after_root) => after_root,
        None => raw,
    };

    let trimmed = rest.strip_suffix('/').unwrap_or(rest);
    if trimmed.is_empty() {
        return NormalizedSubdirPath::Invalid;
    }

    let mut stack: Vec<&str> = Vec::new();

    for segment in trimmed.split('/') {
        if segment.is_empty() {
            return NormalizedSubdirPath::Invalid;
        }
        match segment {
            "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return NormalizedSubdirPath::EscapesBundleRoot;
                }
            }
            _ => stack.push(segment),
        }
    }

    NormalizedSubdirPath::Normalized(stack.join("/"))
}

/// Resolves `<subdir>` lexically and case-sensitively against `snapshot`, returning the
/// normalized bundle-relative directory path (`""` for the bundle root) (`REQ-TOC-02`,
/// `docs/behaviors/toc.md`, `docs/designs/bundle-root-path-isolation.md`).
///
/// Accepts optional leading `/` or `./` and optional trailing `/`, and resolves `/`, `.`, and
/// `./` to the bundle root (`""`). Does not issue any host filesystem call.
///
/// # Errors
///
/// Returns [`TocQueryError::InvalidSubdir`] retaining `subdir` when `<subdir>` is empty or
/// missing/case-mismatched ([`TocSubdirErrorKind::Missing`]), names an existing file
/// ([`TocSubdirErrorKind::FilePath`]), contains a normalized dot-path segment
/// ([`TocSubdirErrorKind::DotPath`]), or escapes above the bundle root / resolves through an
/// external-target symbolic link ([`TocSubdirErrorKind::OutsideBundleRoot`]).
pub fn resolve_toc_subdir(
    snapshot: &BundleSnapshot,
    subdir: &str,
) -> Result<String, TocQueryError> {
    let invalid = |kind| TocQueryError::InvalidSubdir {
        subdir: subdir.to_owned(),
        kind,
    };

    let normalized = match normalize_subdir_input(subdir) {
        NormalizedSubdirPath::EscapesBundleRoot => {
            return Err(invalid(TocSubdirErrorKind::OutsideBundleRoot));
        }
        NormalizedSubdirPath::Invalid => {
            return Err(invalid(TocSubdirErrorKind::Missing));
        }
        NormalizedSubdirPath::Normalized(path) => path,
    };

    if snapshot.resolves_through_external_symlink(&normalized) {
        return Err(invalid(TocSubdirErrorKind::OutsideBundleRoot));
    }

    if has_dot_path_segment(&normalized) {
        return Err(invalid(TocSubdirErrorKind::DotPath));
    }

    if normalized.is_empty() || snapshot.contains_directory(&normalized) {
        return Ok(normalized);
    }

    if snapshot.contains_file(&normalized) {
        return Err(invalid(TocSubdirErrorKind::FilePath));
    }

    Err(invalid(TocSubdirErrorKind::Missing))
}

/// Builds the filtered, pruned, and sorted OKF v0.3 TOC node tree for `query` against `snapshot`
/// (`REQ-TOC-02`, `REQ-TOC-03`, `REQ-TOC-04`, `REQ-TOC-05`).
///
/// Includes only in-bundle concepts and concept-bearing subdirectories beneath the resolved target
/// directory, pruning concept-free subdirectories and excluding reserved files (`index.md`,
/// `log.md`), non-concept `.md` files, assets, dot-paths, external-target symbolic links, and
/// `.md` files with malformed YAML frontmatter (skipped cleanly without panicking). Applies
/// `query.depth` (`0`-indexed) to control child-directory expansion.
///
/// # Errors
///
/// Returns [`TocQueryError::InvalidSubdir`] if `query.subdir` is `Some` and does not resolve to
/// an existing in-bundle directory.
pub fn build_toc(
    snapshot: &BundleSnapshot,
    query: &TocQuery,
) -> Result<Vec<TocNode>, TocQueryError> {
    let target_dir = match query.subdir.as_deref() {
        Some(subdir) => resolve_toc_subdir(snapshot, subdir)?,
        None => String::new(),
    };

    let mut root = DirBuilder::new(target_dir.clone());

    for (path, content) in snapshot.markdown_files() {
        let Some(relative_to_target) = strip_target_dir_prefix(path, &target_dir) else {
            continue;
        };
        if relative_to_target.split('/').any(str::is_empty) {
            continue;
        }
        if !is_markdown_path(path)
            || has_dot_path_segment(path)
            || is_reserved_filename(path)
            || snapshot.resolves_through_external_symlink(path)
        {
            continue;
        }

        let frontmatter = match parse_frontmatter(content) {
            Ok(Some((mapping, _body))) if is_concept_frontmatter(&mapping) => mapping,
            Ok(None | Some((_, _))) => continue,
            Err(
                FrontmatterError::UnclosedDelimiter
                | FrontmatterError::DuplicateKey { .. }
                | FrontmatterError::InvalidYaml { .. }
                | FrontmatterError::NotAMapping,
            ) => {
                // Per OKF v0.3 Section 3.2 / Section 11.2 and docs/behaviors/toc.md, `.md` files
                // with malformed frontmatter are excluded and skipped cleanly without panicking.
                continue;
            }
        };

        let (dir_prefix, file_name) = match relative_to_target.rsplit_once('/') {
            Some((dirs, file)) => (Some(dirs), file),
            None => (None, relative_to_target),
        };

        let concept = ConceptEntry {
            path: path.clone(),
            title: extract_title(&frontmatter, file_name),
            description: extract_description(&frontmatter),
        };

        root.insert_concept(&target_dir, dir_prefix, file_name, concept);
    }

    Ok(root.into_nodes(0, query.depth))
}

/// Renders `nodes` as a deterministic nested Markdown bullet list (`REQ-TOC-05`, `REQ-TOC-06`,
/// `docs/behaviors/toc.md`).
///
/// Indents each nesting level by 2 spaces, terminates every line with LF (`\n`), emits no outer
/// wrapper line, and returns an empty string (`""`) when `nodes` is empty.
#[must_use]
pub fn render_toc(nodes: &[TocNode]) -> String {
    let mut output = String::new();
    render_toc_nodes(nodes, 0, &mut output);
    output
}

/// Resolves `query`, builds the filtered TOC tree from `snapshot`, and renders it as a nested
/// Markdown bullet list (`REQ-TOC-02`, `REQ-TOC-03`, `REQ-TOC-04`, `REQ-TOC-05`, `REQ-TOC-06`).
///
/// Returns `Ok(String::new())` when the target directory contains zero concepts.
///
/// # Errors
///
/// Returns [`TocQueryError::InvalidSubdir`] if `query.subdir` is `Some` and does not resolve to
/// an existing in-bundle directory.
pub fn render_bundle_toc(
    snapshot: &BundleSnapshot,
    query: &TocQuery,
) -> Result<String, TocQueryError> {
    let nodes = build_toc(snapshot, query)?;
    Ok(render_toc(&nodes))
}

struct ConceptEntry {
    path: String,
    title: String,
    description: Option<String>,
}

struct DirBuilder {
    path: String,
    subdirs: BTreeMap<String, Self>,
    concepts: BTreeMap<String, ConceptEntry>,
}

impl DirBuilder {
    const fn new(path: String) -> Self {
        Self {
            path,
            subdirs: BTreeMap::new(),
            concepts: BTreeMap::new(),
        }
    }

    fn insert_concept(
        &mut self,
        target_dir: &str,
        dir_prefix: Option<&str>,
        file_name: &str,
        concept: ConceptEntry,
    ) {
        let mut current = self;
        let mut current_path = target_dir.to_owned();

        if let Some(dirs) = dir_prefix {
            for segment in dirs.split('/') {
                if !current_path.is_empty() {
                    current_path.push('/');
                }
                current_path.push_str(segment);
                let subdir_path = current_path.clone();
                current = current
                    .subdirs
                    .entry(segment.to_owned())
                    .or_insert_with(|| Self::new(subdir_path));
            }
        }

        current.concepts.insert(file_name.to_owned(), concept);
    }

    fn into_nodes(self, level: usize, max_depth: Option<usize>) -> Vec<TocNode> {
        let expand_children = max_depth.is_none_or(|limit| level < limit);
        let mut nodes = Vec::with_capacity(self.subdirs.len() + self.concepts.len());

        for (name, subdir) in self.subdirs {
            let path = subdir.path.clone();
            let children = if expand_children {
                subdir.into_nodes(level.saturating_add(1), max_depth)
            } else {
                Vec::new()
            };
            nodes.push(TocNode::Directory {
                name,
                path,
                children,
            });
        }

        for (name, concept) in self.concepts {
            nodes.push(TocNode::Concept {
                name,
                path: concept.path,
                title: concept.title,
                description: concept.description,
            });
        }

        nodes.sort_by(|left, right| {
            left.entry_name()
                .cmp(right.entry_name())
                .then_with(|| left.kind_sort_rank().cmp(&right.kind_sort_rank()))
        });

        nodes
    }
}

fn strip_target_dir_prefix<'a>(path: &'a str, target_dir: &str) -> Option<&'a str> {
    if path.is_empty() {
        return None;
    }
    if target_dir.is_empty() {
        return Some(path);
    }
    path.strip_prefix(target_dir)?.strip_prefix('/')
}

fn extract_title(frontmatter: &YamlMapping, file_name: &str) -> String {
    if let Some(title) = frontmatter
        .get_str("title")
        .and_then(normalize_single_line_text)
    {
        return title;
    }
    filename_stem(file_name).to_owned()
}

fn extract_description(frontmatter: &YamlMapping) -> Option<String> {
    frontmatter
        .get_str("description")
        .and_then(normalize_single_line_text)
}

fn filename_stem(file_name: &str) -> &str {
    file_name.strip_suffix(".md").unwrap_or(file_name)
}

fn normalize_single_line_text(raw: &str) -> Option<String> {
    let mut result = String::new();
    for line in raw.split(is_line_break) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(trimmed);
    }
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

const fn is_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn render_toc_nodes(nodes: &[TocNode], level: usize, output: &mut String) {
    for node in nodes {
        for _ in 0..level {
            output.push_str("  ");
        }
        match node {
            TocNode::Directory { name, children, .. } => {
                output.push_str("- ");
                output.push_str(name);
                output.push_str("/\n");
                render_toc_nodes(children, level.saturating_add(1), output);
            }
            TocNode::Concept {
                path,
                title,
                description,
                ..
            } => {
                output.push_str("- [");
                output.push_str(title);
                output.push_str("](");
                output.push_str(path);
                output.push(')');
                if let Some(desc) = description.as_deref().filter(|text| !text.is_empty()) {
                    output.push_str(" - ");
                    output.push_str(desc);
                }
                output.push('\n');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        RawTocQuery, TocDepthErrorKind, TocNode, TocQuery, TocQueryError, TocSubdirErrorKind,
        build_toc, parse_toc_depth, render_bundle_toc, render_toc, resolve_toc_subdir,
    };
    use crate::core::bundle::BundleSnapshot;

    fn concept_doc(title: Option<&str>, description: Option<&str>) -> String {
        let mut yaml = String::from("---\ntype: Concept\n");
        if let Some(title) = title {
            yaml.push_str("title: ");
            yaml.push_str(title);
            yaml.push('\n');
        }
        if let Some(description) = description {
            yaml.push_str("description: ");
            yaml.push_str(description);
            yaml.push('\n');
        }
        yaml.push_str("---\n# Body\n");
        yaml
    }

    fn nested_hierarchy_bundle() -> BundleSnapshot {
        let mut snapshot = BundleSnapshot::new();
        snapshot.insert_markdown(
            "root.md",
            concept_doc(Some("\"Root Concept\""), Some("\"Top-level entry.\"")),
        );
        snapshot.insert_markdown("a/alpha.md", concept_doc(Some("\"Alpha\""), None));
        snapshot.insert_markdown(
            "a/b/beta.md",
            concept_doc(Some("\"Beta\""), Some("\"Second-level entry.\"")),
        );
        snapshot.insert_markdown(
            "a/b/c/gamma.md",
            concept_doc(Some("\"Gamma\""), Some("\"Third-level entry.\"")),
        );
        snapshot.insert_markdown("deep/x/y/leaf.md", concept_doc(Some("\"Deep Leaf\""), None));
        snapshot.insert_markdown(
            "constraints/local/rust-toolset.md",
            concept_doc(
                Some("\"Rust Toolset\""),
                Some("\"Fixed repository-local Rust toolset.\""),
            ),
        );
        snapshot.insert_markdown(
            "constraints/specifications/okf.md",
            concept_doc(Some("\"OKF v0.3\""), None),
        );
        snapshot.insert_markdown(
            "constraints-extra/other.md",
            concept_doc(Some("\"Other\""), None),
        );
        snapshot
    }

    #[test]
    fn parses_toc_depth_and_validates_raw_queries() {
        assert_eq!(parse_toc_depth("0"), Ok(0));
        assert_eq!(parse_toc_depth("00"), Ok(0));
        assert_eq!(parse_toc_depth("1"), Ok(1));
        assert_eq!(parse_toc_depth("2"), Ok(2));
        assert_eq!(parse_toc_depth("42"), Ok(42));

        assert_eq!(
            parse_toc_depth(""),
            Err(TocQueryError::InvalidDepth {
                value: String::new(),
                kind: TocDepthErrorKind::Empty,
            })
        );
        assert_eq!(
            parse_toc_depth("-1"),
            Err(TocQueryError::InvalidDepth {
                value: String::from("-1"),
                kind: TocDepthErrorKind::Negative,
            })
        );
        assert_eq!(
            parse_toc_depth("-0"),
            Err(TocQueryError::InvalidDepth {
                value: String::from("-0"),
                kind: TocDepthErrorKind::Negative,
            })
        );

        for invalid in [
            "-",
            "-abc",
            "+1",
            " 1",
            "1 ",
            "1.5",
            "abc",
            "99999999999999999999999999999999999999",
        ] {
            assert_eq!(
                parse_toc_depth(invalid),
                Err(TocQueryError::InvalidDepth {
                    value: invalid.to_owned(),
                    kind: TocDepthErrorKind::NotAnInteger,
                }),
                "expected NotAnInteger for {invalid:?}"
            );
        }

        assert_eq!(
            TocQuery::from_raw(RawTocQuery {
                subdir: Some(String::from("constraints")),
                depth: None,
            }),
            Ok(TocQuery::new().with_subdir("constraints"))
        );
        assert_eq!(
            TocQuery::try_from(RawTocQuery {
                subdir: None,
                depth: Some(String::from("0")),
            }),
            Ok(TocQuery::new().with_depth(0))
        );

        let depth_err = TocQuery::from_raw(RawTocQuery {
            subdir: Some(String::from("missing")),
            depth: Some(String::from("-3")),
        })
        .expect_err("invalid --depth should fail before inspecting bundle");
        let rendered_err = depth_err.to_string();
        assert!(rendered_err.contains("--depth"));
        assert!(rendered_err.contains("-3"));
        assert!(rendered_err.contains("negative"));
    }

    #[test]
    fn resolves_subdir_variants_and_rejects_invalid_targets_with_typed_errors() {
        let mut snapshot = nested_hierarchy_bundle();
        snapshot.insert_directory("empty-dir");
        snapshot.insert_directory("dir with spaces/sub%20dir#1");
        snapshot.insert_markdown("index.md", "# Bundle Index\n");
        snapshot.insert_markdown("constraints/index.md", "# Constraints Index\n");
        snapshot.insert_markdown("log.md", "# Log\n");
        snapshot.insert_markdown("README.md", "# Readme\n");
        snapshot.insert_markdown("malformed.md", "---\ntype: [broken\n---\n");
        snapshot.insert_file("assets/diagram.png");
        snapshot.insert_external_symlink("ext-dir");
        snapshot.insert_external_symlink("ext-file.md");
        snapshot.insert_external_symlink("sub/ExtDir");
        snapshot.insert_external_symlink(".hidden/ext-in-dot");
        snapshot.insert_directory(".hidden");
        snapshot.insert_directory(".schema");

        // Bundle root forms.
        for root_alias in [
            "/",
            ".",
            "./",
            "/.",
            "/./",
            "./.",
            "././",
            "constraints/..",
            "/constraints/local/../..",
        ] {
            assert_eq!(
                resolve_toc_subdir(&snapshot, root_alias),
                Ok(String::new()),
                "expected bundle root for {root_alias:?}"
            );
        }

        // Existing in-bundle directories (including empty directories and literal special chars).
        for (input, expected) in [
            ("constraints", "constraints"),
            ("/constraints", "constraints"),
            ("./constraints", "constraints"),
            ("constraints/", "constraints"),
            ("/constraints/", "constraints"),
            ("./constraints/", "constraints"),
            ("constraints/local", "constraints/local"),
            ("./constraints/local/", "constraints/local"),
            ("/constraints/./local/../local/", "constraints/local"),
            ("empty-dir", "empty-dir"),
            ("dir with spaces/sub%20dir#1", "dir with spaces/sub%20dir#1"),
            ("sub", "sub"),
        ] {
            assert_eq!(
                resolve_toc_subdir(&snapshot, input),
                Ok(expected.to_owned()),
                "unexpected resolution for {input:?}"
            );
        }

        // Missing subdirectories (empty, missing, case mismatch, invalid syntax, through file).
        for missing in [
            "",
            "no-such-dir",
            "Constraints",
            "constraints/Local",
            "constraints/missing",
            "missing/local",
            "constraints/local/rust-toolset.md/child",
            "//",
            "//constraints",
            "constraints//",
            "constraints//local",
            "constraints\0local",
            "constraints\\local",
            "sub/extdir",
            "sub/ExtDir-other",
            "dir%20with%20spaces",
            "constraints#frag",
        ] {
            let err = resolve_toc_subdir(&snapshot, missing)
                .expect_err("expected missing subdirectory error");
            assert_eq!(
                err,
                TocQueryError::InvalidSubdir {
                    subdir: missing.to_owned(),
                    kind: TocSubdirErrorKind::Missing,
                },
                "expected Missing for {missing:?}"
            );
            assert!(err.to_string().contains(missing));
        }

        // File paths (concept, reserved, non-concept, malformed YAML, non-.md asset).
        for file_path in [
            "constraints/local/rust-toolset.md",
            "/constraints/local/rust-toolset.md",
            "./constraints/local/rust-toolset.md/",
            "index.md",
            "constraints/index.md",
            "log.md",
            "README.md",
            "malformed.md",
            "assets/diagram.png",
        ] {
            let err =
                resolve_toc_subdir(&snapshot, file_path).expect_err("expected file path error");
            assert_eq!(
                err,
                TocQueryError::InvalidSubdir {
                    subdir: file_path.to_owned(),
                    kind: TocSubdirErrorKind::FilePath,
                },
                "expected FilePath for {file_path:?}"
            );
            assert!(err.to_string().contains(file_path));
            assert!(err.to_string().contains("file"));
        }

        // Dot-paths.
        for dot_path in [
            ".hidden",
            "/.hidden",
            "./.hidden/",
            ".schema",
            "constraints/.hidden",
            "...",
            ".hidden/ext-in-dot",
        ] {
            let err = resolve_toc_subdir(&snapshot, dot_path).expect_err("expected dot-path error");
            assert_eq!(
                err,
                TocQueryError::InvalidSubdir {
                    subdir: dot_path.to_owned(),
                    kind: TocSubdirErrorKind::DotPath,
                },
                "expected DotPath for {dot_path:?}"
            );
            assert!(err.to_string().contains(dot_path));
            assert!(err.to_string().contains("dot-path"));
        }

        // Paths escaping above bundle root or resolving through external-target symbolic links.
        for outside in [
            "..",
            "../",
            "/..",
            "./..",
            "../outside",
            "/../outside",
            "constraints/../../outside",
            ".hidden/../..",
            "ext-dir",
            "ext-dir/",
            "ext-dir/nested",
            "ext-file.md",
            "sub/ExtDir",
            "sub/ExtDir/nested",
            "sub/ExtDir/.hidden",
        ] {
            let err = resolve_toc_subdir(&snapshot, outside)
                .expect_err("expected outside bundle root error");
            assert_eq!(
                err,
                TocQueryError::InvalidSubdir {
                    subdir: outside.to_owned(),
                    kind: TocSubdirErrorKind::OutsideBundleRoot,
                },
                "expected OutsideBundleRoot for {outside:?}"
            );
            assert!(err.to_string().contains(outside));
            assert!(err.to_string().contains("outside the bundle root"));
        }
    }

    #[test]
    fn builds_and_renders_full_bundle_toc_with_unlimited_depth() {
        let snapshot = nested_hierarchy_bundle();
        let query = TocQuery::new();

        let nodes = build_toc(&snapshot, &query).expect("valid full-bundle query");
        assert_eq!(
            nodes,
            vec![
                TocNode::Directory {
                    name: String::from("a"),
                    path: String::from("a"),
                    children: vec![
                        TocNode::Concept {
                            name: String::from("alpha.md"),
                            path: String::from("a/alpha.md"),
                            title: String::from("Alpha"),
                            description: None,
                        },
                        TocNode::Directory {
                            name: String::from("b"),
                            path: String::from("a/b"),
                            children: vec![
                                TocNode::Concept {
                                    name: String::from("beta.md"),
                                    path: String::from("a/b/beta.md"),
                                    title: String::from("Beta"),
                                    description: Some(String::from("Second-level entry.")),
                                },
                                TocNode::Directory {
                                    name: String::from("c"),
                                    path: String::from("a/b/c"),
                                    children: vec![TocNode::Concept {
                                        name: String::from("gamma.md"),
                                        path: String::from("a/b/c/gamma.md"),
                                        title: String::from("Gamma"),
                                        description: Some(String::from("Third-level entry.")),
                                    }],
                                },
                            ],
                        },
                    ],
                },
                TocNode::Directory {
                    name: String::from("constraints"),
                    path: String::from("constraints"),
                    children: vec![
                        TocNode::Directory {
                            name: String::from("local"),
                            path: String::from("constraints/local"),
                            children: vec![TocNode::Concept {
                                name: String::from("rust-toolset.md"),
                                path: String::from("constraints/local/rust-toolset.md"),
                                title: String::from("Rust Toolset"),
                                description: Some(String::from(
                                    "Fixed repository-local Rust toolset."
                                )),
                            }],
                        },
                        TocNode::Directory {
                            name: String::from("specifications"),
                            path: String::from("constraints/specifications"),
                            children: vec![TocNode::Concept {
                                name: String::from("okf.md"),
                                path: String::from("constraints/specifications/okf.md"),
                                title: String::from("OKF v0.3"),
                                description: None,
                            }],
                        },
                    ],
                },
                TocNode::Directory {
                    name: String::from("constraints-extra"),
                    path: String::from("constraints-extra"),
                    children: vec![TocNode::Concept {
                        name: String::from("other.md"),
                        path: String::from("constraints-extra/other.md"),
                        title: String::from("Other"),
                        description: None,
                    }],
                },
                TocNode::Directory {
                    name: String::from("deep"),
                    path: String::from("deep"),
                    children: vec![TocNode::Directory {
                        name: String::from("x"),
                        path: String::from("deep/x"),
                        children: vec![TocNode::Directory {
                            name: String::from("y"),
                            path: String::from("deep/x/y"),
                            children: vec![TocNode::Concept {
                                name: String::from("leaf.md"),
                                path: String::from("deep/x/y/leaf.md"),
                                title: String::from("Deep Leaf"),
                                description: None,
                            }],
                        }],
                    }],
                },
                TocNode::Concept {
                    name: String::from("root.md"),
                    path: String::from("root.md"),
                    title: String::from("Root Concept"),
                    description: Some(String::from("Top-level entry.")),
                },
            ]
        );

        assert!(nodes[0].is_directory());
        assert_eq!(nodes[0].entry_name(), "a");
        assert_eq!(nodes[0].path(), "a");
        assert!(nodes[4].is_concept());
        assert_eq!(nodes[4].entry_name(), "root.md");
        assert_eq!(nodes[4].path(), "root.md");

        let expected_md = "\
- a/
  - [Alpha](a/alpha.md)
  - b/
    - [Beta](a/b/beta.md) - Second-level entry.
    - c/
      - [Gamma](a/b/c/gamma.md) - Third-level entry.
- constraints/
  - local/
    - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
  - specifications/
    - [OKF v0.3](constraints/specifications/okf.md)
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
    - y/
      - [Deep Leaf](deep/x/y/leaf.md)
- [Root Concept](root.md) - Top-level entry.
";
        assert_eq!(render_toc(&nodes), expected_md);
        assert_eq!(render_bundle_toc(&snapshot, &query), Ok(expected_md.into()));
    }

    #[test]
    fn scopes_to_subdir_preserving_bundle_relative_concept_links() {
        let snapshot = nested_hierarchy_bundle();

        let expected_constraints = "\
- local/
  - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
- specifications/
  - [OKF v0.3](constraints/specifications/okf.md)
";
        for variant in [
            "constraints",
            "/constraints",
            "./constraints",
            "constraints/",
            "/constraints/",
            "./constraints/",
        ] {
            let query = TocQuery::new().with_subdir(variant);
            assert_eq!(
                render_bundle_toc(&snapshot, &query),
                Ok(expected_constraints.to_owned()),
                "unexpected TOC for subdir variant {variant:?}"
            );
        }

        let expected_local = "- [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.\n";
        assert_eq!(
            render_bundle_toc(
                &snapshot,
                &TocQuery::new().with_subdir("./constraints/local/")
            ),
            Ok(expected_local.to_owned())
        );

        let full = render_bundle_toc(&snapshot, &TocQuery::new()).expect("full TOC");
        for root_alias in ["/", ".", "./"] {
            assert_eq!(
                render_bundle_toc(&snapshot, &TocQuery::new().with_subdir(root_alias)),
                Ok(full.clone()),
                "root alias {root_alias:?} must match omitted subdir"
            );
        }

        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_subdir("Constraints")),
            Err(TocQueryError::InvalidSubdir {
                subdir: String::from("Constraints"),
                kind: TocSubdirErrorKind::Missing,
            })
        );
    }

    #[test]
    fn applies_zero_indexed_depth_limits_at_root_and_subdir() {
        let mut snapshot = nested_hierarchy_bundle();
        snapshot.insert_directory("empty-dir");
        snapshot.insert_file("assets-only/icon.png");

        // --depth 0: direct concepts + concept-bearing child directory names only (unexpanded).
        let depth_0 =
            render_bundle_toc(&snapshot, &TocQuery::new().with_depth(0)).expect("depth 0 succeeds");
        assert_eq!(
            depth_0,
            "\
- a/
- constraints/
- constraints-extra/
- deep/
- [Root Concept](root.md) - Top-level entry.
"
        );
        let depth_0_nodes = build_toc(&snapshot, &TocQuery::new().with_depth(0)).expect("depth 0");
        assert!(depth_0_nodes.iter().all(|node| match node {
            TocNode::Directory { children, .. } => children.is_empty(),
            TocNode::Concept { .. } => true,
        }));

        // --depth 1: expands child directories, lists grandchild directory names unexpanded.
        let depth_1 =
            render_bundle_toc(&snapshot, &TocQuery::new().with_depth(1)).expect("depth 1 succeeds");
        assert_eq!(
            depth_1,
            "\
- a/
  - [Alpha](a/alpha.md)
  - b/
- constraints/
  - local/
  - specifications/
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
- [Root Concept](root.md) - Top-level entry.
"
        );

        // --depth 2: expands child and grandchild directories, lists great-grandchildren unexpanded.
        let depth_2 =
            render_bundle_toc(&snapshot, &TocQuery::new().with_depth(2)).expect("depth 2 succeeds");
        assert_eq!(
            depth_2,
            "\
- a/
  - [Alpha](a/alpha.md)
  - b/
    - [Beta](a/b/beta.md) - Second-level entry.
    - c/
- constraints/
  - local/
    - [Rust Toolset](constraints/local/rust-toolset.md) - Fixed repository-local Rust toolset.
  - specifications/
    - [OKF v0.3](constraints/specifications/okf.md)
- constraints-extra/
  - [Other](constraints-extra/other.md)
- deep/
  - x/
    - y/
- [Root Concept](root.md) - Top-level entry.
"
        );

        // --depth 3 and --depth usize::MAX expand everything identically to unlimited depth.
        let unlimited = render_bundle_toc(&snapshot, &TocQuery::new()).expect("unlimited");
        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_depth(3)),
            Ok(unlimited.clone())
        );
        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_depth(usize::MAX)),
            Ok(unlimited)
        );

        // Combined <subdir> + --depth 0 / --depth 1 / --depth 2.
        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_subdir("a").with_depth(0)),
            Ok(String::from("- [Alpha](a/alpha.md)\n- b/\n"))
        );
        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_subdir("a").with_depth(1)),
            Ok(String::from(
                "- [Alpha](a/alpha.md)\n- b/\n  - [Beta](a/b/beta.md) - Second-level entry.\n  - c/\n"
            ))
        );
        assert_eq!(
            render_bundle_toc(&snapshot, &TocQuery::new().with_subdir("a").with_depth(2)),
            Ok(String::from(
                "- [Alpha](a/alpha.md)\n- b/\n  - [Beta](a/b/beta.md) - Second-level entry.\n  - c/\n    - [Gamma](a/b/c/gamma.md) - Third-level entry.\n"
            ))
        );
    }

    #[test]
    fn handles_title_fallbacks_description_omissions_and_whitespace_normalization() {
        let mut snapshot = BundleSnapshot::new();

        // Standard present title and description.
        snapshot.insert_markdown(
            "01-full.md",
            "---\ntype: Concept\ntitle: Full Title\ndescription: Concise summary.\n---\n",
        );
        // Absent title and absent description -> stem fallback, no description suffix.
        snapshot.insert_markdown("02-absent.md", "---\ntype: Concept\n---\n");
        // Null title and null description.
        snapshot.insert_markdown(
            "03-null.md",
            "---\ntype: Concept\ntitle: null\ndescription: ~\n---\n",
        );
        // Empty string title and empty string description.
        snapshot.insert_markdown(
            "04-empty.md",
            "---\ntype: Concept\ntitle: \"\"\ndescription: \"\"\n---\n",
        );
        // Whitespace-only title and description (including ASCII and U+3000 whitespace).
        snapshot.insert_markdown(
            "05-whitespace.md",
            "---\ntype: Concept\ntitle: \"  \\t\\n\\r\\n\u{3000} \"\ndescription: \"   \\n\\t  \"\n---\n",
        );
        // Empty lists (OKF v0.3 Section 11.2).
        snapshot.insert_markdown(
            "06-empty-list.md",
            "---\ntype: Concept\ntitle: []\ndescription: []\n---\n",
        );
        // Non-string values (int, bool, float, list, mapping, tagged).
        snapshot.insert_markdown(
            "07-int-bool.md",
            "---\ntype: Concept\ntitle: 42\ndescription: true\n---\n",
        );
        snapshot.insert_markdown(
            "08-float-list.md",
            "---\ntype: Concept\ntitle: 3.14\ndescription:\n  - one\n  - two\n---\n",
        );
        snapshot.insert_markdown(
            "09-map-tagged.md",
            "---\ntype: Concept\ntitle:\n  nested: value\ndescription: !custom text\n---\n",
        );
        // YAML 1.2 plain scalars such as yes/no and dates remain strings under core schema.
        snapshot.insert_markdown(
            "10-yaml12-strings.md",
            "---\ntype: Concept\ntitle: yes\ndescription: no\n---\n",
        );
        // Trimming and multiline collapse (literal block, blank line, CRLF, Unicode line breaks,
        // preserving intra-line spacing).
        snapshot.insert_markdown(
            "11-multiline.md",
            "---\ntype: Concept\ntitle: \"  Title  Line 1\\r\\n\\r\\n  Line 2  \"\ndescription: |\n  First line.\n\n  Second  line.\n  Third line.\n---\n",
        );
        snapshot.insert_markdown(
            "12-unicode-breaks.md",
            "---\ntype: Concept\ntitle: \"  \u{65e5}\u{672c}\u{8a9e}\u{2028}\u{30bf}\u{30a4}\u{30c8}\u{30eb}  \"\ndescription: \"Part A\u{0085}Part B\u{2029}Part C\"\n---\n",
        );
        // Multi-dot filename stem preserves everything before final `.md`.
        snapshot.insert_markdown(
            "13-v0.3.spec.md",
            "---\ntype: Concept\ndescription: Multi-dot stem fallback.\n---\n",
        );

        let rendered =
            render_bundle_toc(&snapshot, &TocQuery::new()).expect("valid metadata test bundle");
        assert_eq!(
            rendered,
            "\
- [Full Title](01-full.md) - Concise summary.
- [02-absent](02-absent.md)
- [03-null](03-null.md)
- [04-empty](04-empty.md)
- [05-whitespace](05-whitespace.md)
- [06-empty-list](06-empty-list.md)
- [07-int-bool](07-int-bool.md)
- [08-float-list](08-float-list.md)
- [09-map-tagged](09-map-tagged.md)
- [yes](10-yaml12-strings.md) - no
- [Title  Line 1 Line 2](11-multiline.md) - First line. Second  line. Third line.
- [\u{65e5}\u{672c}\u{8a9e} \u{30bf}\u{30a4}\u{30c8}\u{30eb}](12-unicode-breaks.md) - Part A Part B Part C
- [13-v0.3.spec](13-v0.3.spec.md) - Multi-dot stem fallback.
"
        );
    }

    #[test]
    fn excludes_non_concepts_reserved_assets_dot_paths_external_symlinks_malformed_and_prunes_empty_dirs()
     {
        let mut snapshot = BundleSnapshot::new();

        // Included concepts (including case-distinct Index.md / LOG.md which are NOT reserved).
        snapshot.insert_markdown(
            "valid/concept.md",
            concept_doc(Some("\"Valid\""), Some("\"Included.\"")),
        );
        snapshot.insert_markdown("Index.md", concept_doc(Some("\"Capital Index\""), None));
        snapshot.insert_markdown("LOG.md", concept_doc(Some("\"Capital Log\""), None));

        // Reserved files at root and subdirectories (even if given concept-like frontmatter).
        snapshot.insert_markdown(
            "index.md",
            "---\nokf_version: \"0.3\"\ntype: Concept\ntitle: Ignored Root Index\n---\n",
        );
        snapshot.insert_markdown(
            "valid/index.md",
            "---\ntype: Concept\ntitle: Ignored Subdir Index\n---\n",
        );
        snapshot.insert_markdown(
            "log.md",
            "---\ntype: Concept\ntitle: Ignored Root Log\n---\n",
        );
        snapshot.insert_markdown(
            "reserved-only/log.md",
            "---\ntype: Concept\ntitle: Ignored Subdir Log\n---\n",
        );

        // Non-concept Markdown files.
        snapshot.insert_markdown("README.md", "# No frontmatter\n");
        snapshot.insert_markdown("non-concept-only/empty-map.md", "---\n{}\n---\n");
        snapshot.insert_markdown("non-concept-only/null-type.md", "---\ntype: null\n---\n");
        snapshot.insert_markdown("non-concept-only/empty-type.md", "---\ntype: \"\"\n---\n");
        snapshot.insert_markdown("non-concept-only/ws-type.md", "---\ntype: \"   \"\n---\n");
        snapshot.insert_markdown("non-concept-only/int-type.md", "---\ntype: 123\n---\n");
        snapshot.insert_markdown("non-concept-only/bool-type.md", "---\ntype: true\n---\n");
        snapshot.insert_markdown("non-concept-only/list-type.md", "---\ntype: [A]\n---\n");

        // Non-Markdown assets (including case-mismatched .MD extension).
        snapshot.insert_file("assets/diagram.png");
        snapshot.insert_markdown("assets/UPPER.MD", concept_doc(Some("\"Upper\""), None));

        // Dot-paths.
        snapshot.insert_markdown(".dotfile.md", concept_doc(Some("\"Dotfile\""), None));
        snapshot.insert_markdown(".hidden/secret.md", concept_doc(Some("\"Hidden\""), None));
        snapshot.insert_markdown(
            ".schema/schema-concept.md",
            concept_doc(Some("\"Schema\""), None),
        );
        snapshot.insert_markdown(
            "valid/.nested-hidden/item.md",
            concept_doc(Some("\"Nested Hidden\""), None),
        );

        // External-target symlinks (even if synthetic snapshot also carries markdown beneath them).
        snapshot.insert_external_symlink("ext-link");
        snapshot.insert_markdown("ext-link/leaked.md", concept_doc(Some("\"Leaked\""), None));
        snapshot.insert_external_symlink("ext-file.md");
        snapshot.insert_markdown("ext-file.md", concept_doc(Some("\"Leaked File\""), None));

        // Malformed YAML frontmatter files (must be skipped cleanly without panicking).
        snapshot.insert_markdown("malformed-only/unclosed.md", "---\ntype: Concept\n");
        snapshot.insert_markdown("malformed-only/bad-yaml.md", "---\ntype: [unclosed\n---\n");
        snapshot.insert_markdown(
            "malformed-only/dup-key.md",
            "---\ntype: Concept\ntype: Duplicate\n---\n",
        );
        snapshot.insert_markdown(
            "malformed-only/not-mapping.md",
            "---\n- item1\n- item2\n---\n",
        );
        snapshot.insert_markdown("malformed-only/empty-fm.md", "---\n---\n");
        snapshot.insert_markdown(
            "malformed-only/multi-doc.md",
            "---\ntype: A\n...\ntype: B\n---\n",
        );

        // Concept-free subdirectories (empty and deeply nested empty).
        snapshot.insert_directory("empty-dir");
        snapshot.insert_directory("empty-tree/level1/level2/level3");

        let rendered = render_bundle_toc(&snapshot, &TocQuery::new())
            .expect("excluded entries and malformed YAML must not fail TOC");
        assert_eq!(
            rendered,
            "\
- [Capital Index](Index.md)
- [Capital Log](LOG.md)
- valid/
  - [Valid](valid/concept.md) - Included.
"
        );
    }

    #[test]
    fn returns_empty_output_for_empty_and_concept_free_target_directories() {
        // Completely empty bundle root.
        let empty_bundle = BundleSnapshot::new();
        for depth in [None, Some(0), Some(1)] {
            let query = TocQuery {
                subdir: None,
                depth,
            };
            assert_eq!(build_toc(&empty_bundle, &query), Ok(Vec::new()));
            assert_eq!(render_bundle_toc(&empty_bundle, &query), Ok(String::new()));
        }

        // Concept-free subdirectories only.
        let mut dirs_only = BundleSnapshot::new();
        dirs_only.insert_directory("a/b/c");
        dirs_only.insert_file("assets/logo.svg");
        dirs_only.insert_markdown("notes/README.md", "# Plain notes\n");
        dirs_only.insert_markdown("notes/index.md", "# Index\n");
        dirs_only.insert_markdown("broken/bad.md", "---\ntype: [oops\n---\n");
        for depth in [None, Some(0), Some(2)] {
            let query = TocQuery {
                subdir: None,
                depth,
            };
            assert_eq!(render_bundle_toc(&dirs_only, &query), Ok(String::new()));
        }

        // Existing empty or concept-free subdirectory inside a populated bundle.
        let mut mixed = nested_hierarchy_bundle();
        mixed.insert_directory("empty-sub");
        mixed.insert_file("assets-sub/nested/image.png");
        assert_eq!(
            render_bundle_toc(&mixed, &TocQuery::new().with_subdir("empty-sub")),
            Ok(String::new())
        );
        assert_eq!(
            render_bundle_toc(&mixed, &TocQuery::new().with_subdir("assets-sub")),
            Ok(String::new())
        );
        assert_eq!(
            render_bundle_toc(
                &mixed,
                &TocQuery::new().with_subdir("assets-sub").with_depth(0)
            ),
            Ok(String::new())
        );
    }

    #[test]
    fn sorts_siblings_deterministically_by_unicode_code_point_of_entry_name() {
        let mut snapshot = BundleSnapshot::new();
        // Insert in reverse/mixed order to prove insertion order does not affect output.
        snapshot.insert_markdown("\u{3042}/kana.md", concept_doc(Some("\"Kana\""), None));
        snapshot.insert_markdown("\u{00e9}.md", concept_doc(Some("\"Accent\""), None));
        snapshot.insert_markdown("foo.md", concept_doc(Some("\"Foo File\""), None));
        snapshot.insert_markdown("foo-bar.md", concept_doc(Some("\"Foo Bar\""), None));
        snapshot.insert_markdown("foo/child.md", concept_doc(Some("\"Foo Child\""), None));
        snapshot.insert_markdown("beta/child.md", concept_doc(Some("\"Beta Child\""), None));
        snapshot.insert_markdown("alpha.md", concept_doc(Some("\"Alpha File\""), None));
        snapshot.insert_markdown(
            "_under/child.md",
            concept_doc(Some("\"Under Child\""), None),
        );
        snapshot.insert_markdown("Beta.md", concept_doc(Some("\"Upper Beta\""), None));
        snapshot.insert_markdown("Alpha/child.md", concept_doc(Some("\"Upper Alpha\""), None));

        // Expected Unicode code point order of entry names (`<dir-name>` vs `<file-name>.md`):
        // "Alpha" (0x41) < "Beta.md" (0x42) < "_under" (0x5F) < "alpha.md" (0x61) < "beta" (0x62)
        // < "foo" (len 3) < "foo-bar.md" ('-'=0x2D) < "foo.md" ('.'=0x2E)
        // < "\u{00e9}.md" (U+00E9) < "\u{3042}" (U+3042)
        let first = render_bundle_toc(&snapshot, &TocQuery::new().with_depth(0))
            .expect("deterministic render");
        let second = render_bundle_toc(&snapshot, &TocQuery::new().with_depth(0))
            .expect("repeatable render");
        assert_eq!(first, second);
        assert_eq!(
            first,
            "\
- Alpha/
- [Upper Beta](Beta.md)
- _under/
- [Alpha File](alpha.md)
- beta/
- foo/
- [Foo Bar](foo-bar.md)
- [Foo File](foo.md)
- [Accent](\u{00e9}.md)
- \u{3042}/
"
        );
    }

    #[test]
    fn render_toc_handles_empty_slice_and_empty_description_defensively() {
        assert_eq!(render_toc(&[]), "");

        let manual = vec![TocNode::Concept {
            name: String::from("a.md"),
            path: String::from("a.md"),
            title: String::from("A"),
            description: Some(String::new()),
        }];
        assert_eq!(render_toc(&manual), "- [A](a.md)\n");
    }
}
