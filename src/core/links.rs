//! Pure deterministic OKF v0.3 bundle concept-graph builder and cycle-safe breadth-first
//! traversal for `okfq links` (`docs/behaviors/links.md`, `REQ-LNK-02`, `REQ-LNK-03`,
//! `REQ-LNK-04`, `REQ-LNK-05`, `SPEC.md` Sections 2, 3.1, 3.2, 6, 6.1, 6.2, 6.4).
//!
//! Operates strictly on explicit in-memory inputs (`&BundleSnapshot`, `&LinksQuery`) without
//! filesystem, environment, stdio, process, or system-clock I/O. Nodes are in-bundle concepts
//! only; directed edges reuse the pure Markdown link extraction, OKF path-field extraction, and
//! RFC 3986 URI resolution primitives in [`crate::core::reference`] and [`crate::core::uri`].

use core::error::Error;
use core::fmt;
use core::num::NonZeroUsize;
use core::str::FromStr;

use std::collections::{BTreeMap, BTreeSet};

use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_markdown_path, is_reserved_filename,
};
use crate::core::frontmatter::{FrontmatterError, is_concept_frontmatter, parse_frontmatter};
use crate::core::reference::{
    ExtractedReference, ReferenceKind, extract_markdown_links, extract_okf_path_fields,
};
use crate::core::uri::{ResolvedReference, resolve_uri_reference};

/// Traversal direction followed at each hop (`--direction <dir>`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkDirection {
    /// Follows outgoing edges (`u -> v`).
    Out,
    /// Follows incoming backlink edges (`v -> u`).
    In,
    /// Follows both outgoing and incoming edges at each hop (default).
    #[default]
    Both,
}

impl LinkDirection {
    /// Parses a canonical `--direction <dir>` value (`out`, `in`, or `both`).
    ///
    /// # Errors
    ///
    /// Returns [`LinksQueryError::InvalidDirection`] retaining `raw` if it is not one of the three
    /// exact lowercase direction names.
    pub fn parse(raw: &str) -> Result<Self, LinksQueryError> {
        match raw {
            "out" => Ok(Self::Out),
            "in" => Ok(Self::In),
            "both" => Ok(Self::Both),
            _ => Err(LinksQueryError::InvalidDirection {
                value: raw.to_owned(),
            }),
        }
    }

    /// Returns the canonical lowercase `--direction` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
            Self::Both => "both",
        }
    }
}

impl fmt::Display for LinkDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LinkDirection {
    type Err = LinksQueryError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Edge kind filter selecting which concept-to-concept edges are traversed (`--edge <kind>`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeFilter {
    /// Traverses both `link` and `path-field` edges (default).
    #[default]
    All,
    /// Traverses Markdown `link` edges only.
    Link,
    /// Traverses OKF `path-field` edges only.
    PathField,
}

impl EdgeFilter {
    /// Parses a canonical `--edge <kind>` value (`all`, `link`, or `path-field`).
    ///
    /// # Errors
    ///
    /// Returns [`LinksQueryError::InvalidEdge`] retaining `raw` if it is not one of the three
    /// exact lowercase edge kind names.
    pub fn parse(raw: &str) -> Result<Self, LinksQueryError> {
        match raw {
            "all" => Ok(Self::All),
            "link" => Ok(Self::Link),
            "path-field" => Ok(Self::PathField),
            _ => Err(LinksQueryError::InvalidEdge {
                value: raw.to_owned(),
            }),
        }
    }

    /// Returns the canonical lowercase `--edge` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Link => "link",
            Self::PathField => "path-field",
        }
    }

    /// Returns `true` when edges of `kind` are traversed under this filter.
    #[must_use]
    pub const fn allows(self, kind: EdgeKind) -> bool {
        match (self, kind) {
            (Self::All, _) => true,
            (Self::Link, EdgeKind::Link) => true,
            (Self::PathField, EdgeKind::PathField) => true,
            (Self::Link, EdgeKind::PathField) | (Self::PathField, EdgeKind::Link) => false,
        }
    }
}

impl fmt::Display for EdgeFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EdgeFilter {
    type Err = LinksQueryError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Specific reason a `--depth <n>` value is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DepthErrorKind {
    /// The value was empty.
    Empty,
    /// The value was `0`.
    Zero,
    /// The value was a negative integer.
    Negative,
    /// The value was not a base-10 integer (or exceeded the representable range).
    NotAnInteger,
}

impl fmt::Display for DepthErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("value is empty"),
            Self::Zero => f.write_str("value must be at least 1"),
            Self::Negative => f.write_str("value must not be negative"),
            Self::NotAnInteger => f.write_str("value is not a base-10 integer"),
        }
    }
}

/// Validated `--depth <n>` hop count: a positive base-10 integer `>= 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Depth(NonZeroUsize);

impl Depth {
    /// The default hop count (`1`) used when `--depth` is omitted.
    pub const DEFAULT: Self = Self(NonZeroUsize::MIN);

    /// Constructs a validated hop count.
    ///
    /// # Errors
    ///
    /// Returns [`LinksQueryError::InvalidDepth`] with [`DepthErrorKind::Zero`] if `hops` is `0`.
    pub fn new(hops: usize) -> Result<Self, LinksQueryError> {
        match NonZeroUsize::new(hops) {
            Some(nonzero) => Ok(Self(nonzero)),
            None => Err(LinksQueryError::InvalidDepth {
                value: String::from("0"),
                kind: DepthErrorKind::Zero,
            }),
        }
    }

    /// Parses a raw `--depth <n>` base-10 integer string (`>= 1`).
    ///
    /// # Errors
    ///
    /// Returns [`LinksQueryError::InvalidDepth`] retaining `raw` if it is empty, `0`, negative, or
    /// not a positive base-10 integer within `usize` range.
    pub fn parse(raw: &str) -> Result<Self, LinksQueryError> {
        let invalid = |kind| LinksQueryError::InvalidDepth {
            value: raw.to_owned(),
            kind,
        };

        if raw.is_empty() {
            return Err(invalid(DepthErrorKind::Empty));
        }

        if let Some(digits) = raw.strip_prefix('-') {
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid(DepthErrorKind::NotAnInteger));
            }
            return Err(invalid(DepthErrorKind::Negative));
        }

        if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid(DepthErrorKind::NotAnInteger));
        }

        match raw.parse::<usize>() {
            Ok(hops) => match NonZeroUsize::new(hops) {
                Some(nonzero) => Ok(Self(nonzero)),
                None => Err(invalid(DepthErrorKind::Zero)),
            },
            Err(_overflow) => Err(invalid(DepthErrorKind::NotAnInteger)),
        }
    }

    /// Returns the validated positive number of hops (`>= 1`).
    #[must_use]
    pub const fn hops(self) -> usize {
        self.0.get()
    }
}

impl Default for Depth {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for Depth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for Depth {
    type Err = LinksQueryError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<usize> for Depth {
    type Error = LinksQueryError;

    fn try_from(hops: usize) -> Result<Self, Self::Error> {
        Self::new(hops)
    }
}

/// Specific reason a starting `<concept>` does not resolve to an existing in-bundle concept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownConceptReason {
    /// No in-bundle entry matches the normalized path case-sensitively.
    Missing,
    /// The path matches a reserved file (`index.md` or `log.md`), which is never a concept.
    ReservedFile,
    /// The path matches a non-reserved `.md` file without concept frontmatter (no frontmatter, or
    /// absent, null, empty, or non-string `type`).
    NonConceptMarkdown,
    /// The path matches a non-`.md` asset.
    NonMarkdownAsset,
    /// The path is empty or matches an existing in-bundle directory.
    Directory,
    /// The normalized path contains a dot-path segment.
    DotPath,
    /// The path matches an in-bundle `.md` file whose frontmatter is malformed.
    MalformedFrontmatter {
        /// Underlying frontmatter error.
        cause: FrontmatterError,
    },
    /// The path escapes above the bundle root or resolves through an external-target symbolic link.
    OutsideBundleRoot,
}

impl fmt::Display for UnknownConceptReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(
                "no in-bundle concept matches this bundle-relative path or concept ID (case-sensitive)",
            ),
            Self::ReservedFile => {
                f.write_str("reserved file (`index.md` or `log.md`) is not a concept")
            }
            Self::NonConceptMarkdown => f.write_str(
                ".md file is not a concept: frontmatter is absent or lacks a non-empty `type`",
            ),
            Self::NonMarkdownAsset => f.write_str("non-Markdown asset is not a concept"),
            Self::Directory => f.write_str("directory is not a concept"),
            Self::DotPath => f.write_str("dot-path is excluded from the bundle"),
            Self::MalformedFrontmatter { cause } => {
                write!(f, ".md file has malformed frontmatter: {cause}")
            }
            Self::OutsideBundleRoot => f.write_str("path resolves outside the bundle root"),
        }
    }
}

/// Typed query errors returned when validating `links` traversal options or resolving the
/// starting `<concept>` (`docs/behaviors/links.md`, `docs/rules/explicit-error-handling.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinksQueryError {
    /// `--depth <n>` was empty, `0`, negative, or not a positive base-10 integer.
    InvalidDepth {
        /// Original raw `--depth` value.
        value: String,
        /// Specific structural violation.
        kind: DepthErrorKind,
    },
    /// `--direction <dir>` was not `out`, `in`, or `both`.
    InvalidDirection {
        /// Original raw `--direction` value.
        value: String,
    },
    /// `--edge <kind>` was not `all`, `link`, or `path-field`.
    InvalidEdge {
        /// Original raw `--edge` value.
        value: String,
    },
    /// The starting `<concept>` did not resolve to an existing in-bundle concept.
    UnknownConcept {
        /// Original `<concept>` positional argument.
        concept: String,
        /// Specific reason the concept does not resolve.
        reason: UnknownConceptReason,
    },
}

impl fmt::Display for LinksQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDepth { value, kind } => write!(
                f,
                "invalid --depth value '{value}': expected a positive base-10 integer >= 1 ({kind})"
            ),
            Self::InvalidDirection { value } => write!(
                f,
                "invalid --direction value '{value}': expected one of 'out', 'in', or 'both'"
            ),
            Self::InvalidEdge { value } => write!(
                f,
                "invalid --edge value '{value}': expected one of 'all', 'link', or 'path-field'"
            ),
            Self::UnknownConcept { concept, reason } => {
                write!(f, "invalid <concept> '{concept}': {reason}")
            }
        }
    }
}

impl Error for LinksQueryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::UnknownConcept {
                reason: UnknownConceptReason::MalformedFrontmatter { cause },
                ..
            } => Some(cause),
            Self::InvalidDepth { .. }
            | Self::InvalidDirection { .. }
            | Self::InvalidEdge { .. }
            | Self::UnknownConcept { .. } => None,
        }
    }
}

/// Unvalidated raw inputs for constructing a [`LinksQuery`] via [`LinksQuery::from_raw`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawLinksQuery {
    /// Raw `<concept>` positional argument (bundle-relative `.md` path or Concept ID).
    pub concept: String,
    /// Raw `--depth <n>` value, if given.
    pub depth: Option<String>,
    /// Raw `--direction <dir>` value, if given.
    pub direction: Option<String>,
    /// Raw `--edge <kind>` value, if given.
    pub edge: Option<String>,
}

/// Validated `okfq links` traversal query evaluated by [`traverse_links`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinksQuery {
    /// Starting `<concept>` as written on the command line (bundle-relative `.md` path with
    /// optional leading `/` or `./`, or a Concept ID without `.md`).
    pub concept: String,
    /// Maximum number of hops (`>= 1`, default `1`).
    pub depth: Depth,
    /// Direction followed at each hop (default [`LinkDirection::Both`]).
    pub direction: LinkDirection,
    /// Edge kind filter (default [`EdgeFilter::All`]).
    pub edge: EdgeFilter,
}

impl LinksQuery {
    /// Creates a default traversal query (`depth = 1`, `direction = both`, `edge = all`) starting
    /// at `concept`.
    #[must_use]
    pub fn new(concept: impl Into<String>) -> Self {
        Self {
            concept: concept.into(),
            depth: Depth::DEFAULT,
            direction: LinkDirection::Both,
            edge: EdgeFilter::All,
        }
    }

    /// Validates raw `links` traversal options and constructs a typed [`LinksQuery`].
    ///
    /// The `<concept>` value is retained unvalidated here so invalid `--depth`, `--direction`, and
    /// `--edge` options are rejected before touching the bundle; `<concept>` is resolved against a
    /// [`BundleSnapshot`] by [`resolve_starting_concept`] and [`traverse_links`].
    ///
    /// # Errors
    ///
    /// Returns [`LinksQueryError::InvalidDepth`], [`LinksQueryError::InvalidDirection`], or
    /// [`LinksQueryError::InvalidEdge`] (checked in that order) for the first invalid option.
    pub fn from_raw(raw: RawLinksQuery) -> Result<Self, LinksQueryError> {
        let depth = match raw.depth.as_deref() {
            Some(value) => Depth::parse(value)?,
            None => Depth::DEFAULT,
        };
        let direction = match raw.direction.as_deref() {
            Some(value) => LinkDirection::parse(value)?,
            None => LinkDirection::Both,
        };
        let edge = match raw.edge.as_deref() {
            Some(value) => EdgeFilter::parse(value)?,
            None => EdgeFilter::All,
        };

        Ok(Self {
            concept: raw.concept,
            depth,
            direction,
            edge,
        })
    }

    /// Sets the maximum number of hops.
    #[must_use]
    pub const fn with_depth(mut self, depth: Depth) -> Self {
        self.depth = depth;
        self
    }

    /// Sets the traversal direction.
    #[must_use]
    pub const fn with_direction(mut self, direction: LinkDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets the edge kind filter.
    #[must_use]
    pub const fn with_edge(mut self, edge: EdgeFilter) -> Self {
        self.edge = edge;
        self
    }
}

impl TryFrom<RawLinksQuery> for LinksQuery {
    type Error = LinksQueryError;

    fn try_from(raw: RawLinksQuery) -> Result<Self, Self::Error> {
        Self::from_raw(raw)
    }
}

/// Canonical OKF v0.3 frontmatter path field forming a `path-field` graph edge
/// (`SPEC.md` Section 6.2).
///
/// Variants are ordered ascending by Unicode code point of their canonical OKF v0.3 field names so
/// shortest-edge tie-breaking is deterministic (`docs/behaviors/links.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PathField {
    /// Concept frontmatter `attester.resource` path field.
    AttesterResource,
    /// Concept frontmatter `computation` path field.
    Computation,
    /// Concept frontmatter `executor.resource` path field.
    ExecutorResource,
    /// Concept frontmatter `resource` path field.
    Resource,
    /// Concept frontmatter `sources[].resource` path field (including single-item bare-mapping
    /// `sources`).
    SourcesResource,
    /// Concept frontmatter `superseded_by` path field.
    SupersededBy,
}

impl PathField {
    /// Returns the canonical OKF v0.3 path-field name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AttesterResource => "attester.resource",
            Self::Computation => "computation",
            Self::ExecutorResource => "executor.resource",
            Self::Resource => "resource",
            Self::SourcesResource => "sources[].resource",
            Self::SupersededBy => "superseded_by",
        }
    }
}

impl fmt::Display for PathField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Kind of a directed concept-to-concept edge (`SPEC.md` Section 6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeKind {
    /// CommonMark Markdown link edge (`SPEC.md` Section 6.1).
    Link,
    /// OKF path-field edge (`SPEC.md` Section 6.2).
    PathField,
}

impl EdgeKind {
    /// Returns the canonical lowercase edge kind name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Link => "link",
            Self::PathField => "path-field",
        }
    }

    /// Returns `true` when this edge kind is selected by `filter`.
    #[must_use]
    pub const fn is_allowed_by(self, filter: EdgeFilter) -> bool {
        filter.allows(self)
    }
}

impl fmt::Display for EdgeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<ReferenceKind> for EdgeKind {
    fn from(kind: ReferenceKind) -> Self {
        EdgeLabel::from(kind).kind()
    }
}

/// Kind of a directed concept-to-concept edge, retaining the canonical OKF v0.3 field name for
/// `path-field` edges (`SPEC.md` Sections 6.1, 6.2, 6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeLabel {
    /// CommonMark Markdown link edge (`SPEC.md` Section 6.1).
    Link,
    /// OKF path-field edge with its canonical frontmatter field name (`SPEC.md` Section 6.2).
    PathField(PathField),
}

impl EdgeLabel {
    /// Returns the coarse [`EdgeKind`] (`link` or `path-field`).
    #[must_use]
    pub const fn kind(self) -> EdgeKind {
        match self {
            Self::Link => EdgeKind::Link,
            Self::PathField(_) => EdgeKind::PathField,
        }
    }

    /// Returns the canonical OKF v0.3 [`PathField`] when this edge is a `path-field`, or `None`
    /// when it is a Markdown `link`.
    #[must_use]
    pub const fn field(self) -> Option<PathField> {
        match self {
            Self::Link => None,
            Self::PathField(field) => Some(field),
        }
    }

    /// Returns `true` when this edge is selected by `filter`.
    #[must_use]
    pub const fn is_allowed_by(self, filter: EdgeFilter) -> bool {
        filter.allows(self.kind())
    }
}

impl From<ReferenceKind> for EdgeLabel {
    fn from(kind: ReferenceKind) -> Self {
        match kind {
            ReferenceKind::MarkdownLink => Self::Link,
            ReferenceKind::AttesterResource => Self::PathField(PathField::AttesterResource),
            ReferenceKind::Computation => Self::PathField(PathField::Computation),
            ReferenceKind::ExecutorResource => Self::PathField(PathField::ExecutorResource),
            ReferenceKind::Resource => Self::PathField(PathField::Resource),
            ReferenceKind::SourcesResource => Self::PathField(PathField::SourcesResource),
            ReferenceKind::SupersededBy => Self::PathField(PathField::SupersededBy),
        }
    }
}

impl From<EdgeLabel> for EdgeKind {
    fn from(label: EdgeLabel) -> Self {
        label.kind()
    }
}

/// Direction of a single traversed edge step (`"out"` for `u -> v`, `"in"` for `v -> u`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StepDirection {
    /// Outgoing edge (`u -> v`) from the `(hops - 1)`-hop concept to the reached concept.
    Out,
    /// Incoming backlink edge (`v -> u`) into the `(hops - 1)`-hop concept from the reached
    /// concept.
    In,
}

impl StepDirection {
    /// Returns the canonical lowercase step direction name (`"out"` or `"in"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
        }
    }
}

impl fmt::Display for StepDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A concept reached by cycle-safe breadth-first traversal in `okfq links`, recording its
/// bundle-relative file path, minimum hop distance (`>= 1`) from `<concept>`, and the
/// deterministic shortest edge step (`direction` and `edge`) that reaches it
/// (`docs/behaviors/links.md`, `REQ-LNK-04`, `REQ-LNK-10`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReachedConcept {
    /// Bundle-relative `.md` file path of the reached concept.
    pub path: String,
    /// Minimum hop distance (`>= 1`) from the starting concept under the active filters.
    pub hops: usize,
    /// Direction (`"out"` or `"in"`) of the reported shortest edge reaching `path`.
    pub direction: StepDirection,
    /// Kind (`link` or `path-field` with its canonical OKF v0.3 field name) of the reported
    /// shortest edge reaching `path`.
    pub edge: EdgeLabel,
}

impl fmt::Display for ReachedConcept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)
    }
}

/// Directed OKF v0.3 bundle graph whose nodes are in-bundle concepts and whose edges are
/// concept-to-concept Markdown `link` and OKF `path-field` references (`SPEC.md` Section 6.4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConceptGraph {
    nodes: BTreeSet<String>,
    outgoing: BTreeMap<String, BTreeSet<(EdgeLabel, String)>>,
    incoming: BTreeMap<String, BTreeSet<(EdgeLabel, String)>>,
}

impl ConceptGraph {
    /// Builds the concept-to-concept graph from `snapshot` (`REQ-LNK-03`).
    ///
    /// Nodes are in-bundle concepts only: reserved files (`index.md`/`log.md`), non-concept `.md`
    /// files, non-`.md` assets, dot-paths, external-target symbolic links, and `.md` files with
    /// malformed frontmatter are excluded cleanly without panicking. Directed edges are recorded
    /// solely where both endpoints are in-bundle concepts; broken links, external URLs, scope
    /// descriptors, links or paths to assets, directories, non-concept files, dot-paths, and paths
    /// resolving outside the bundle root are ignored without error. Duplicate edges of the same
    /// kind between the same pair are deduplicated.
    #[must_use]
    pub fn build(snapshot: &BundleSnapshot) -> Self {
        let mut nodes = BTreeSet::new();
        let mut references: Vec<(String, Vec<ExtractedReference>)> = Vec::new();

        for (path, content) in snapshot.markdown_files() {
            if !is_markdown_path(path)
                || has_dot_path_segment(path)
                || is_reserved_filename(path)
                || snapshot.resolves_through_external_symlink(path)
            {
                continue;
            }

            let (frontmatter, body) = match parse_frontmatter(content) {
                Ok(Some((mapping, body))) if is_concept_frontmatter(&mapping) => (mapping, body),
                Ok(None | Some((_, _))) => continue,
                Err(
                    FrontmatterError::UnclosedDelimiter
                    | FrontmatterError::DuplicateKey { .. }
                    | FrontmatterError::InvalidYaml { .. }
                    | FrontmatterError::NotAMapping,
                ) => {
                    // Per OKF v0.3 Section 3.2 / Section 11.2 and docs/behaviors/links.md, `.md`
                    // files with malformed frontmatter are excluded from the bundle graph and
                    // skipped cleanly without panicking.
                    continue;
                }
            };

            nodes.insert(path.clone());
            let mut extracted = extract_okf_path_fields(&frontmatter);
            extracted.extend(extract_markdown_links(body));
            references.push((path.clone(), extracted));
        }

        let mut outgoing: BTreeMap<String, BTreeSet<(EdgeLabel, String)>> = BTreeMap::new();
        let mut incoming: BTreeMap<String, BTreeSet<(EdgeLabel, String)>> = BTreeMap::new();

        for (source, extracted) in references {
            for reference in extracted {
                let ResolvedReference::InBundle {
                    path: target,
                    require_directory: false,
                } = resolve_uri_reference(&source, reference.kind, &reference.target)
                else {
                    continue;
                };
                if !nodes.contains(&target) {
                    continue;
                }
                let edge_label = EdgeLabel::from(reference.kind);
                outgoing
                    .entry(source.clone())
                    .or_default()
                    .insert((edge_label, target.clone()));
                incoming
                    .entry(target)
                    .or_default()
                    .insert((edge_label, source.clone()));
            }
        }

        Self {
            nodes,
            outgoing,
            incoming,
        }
    }

    /// Returns all concept node paths in deterministic sorted order.
    #[must_use]
    pub fn nodes(&self) -> &BTreeSet<String> {
        &self.nodes
    }

    /// Returns `true` when `path` is a concept node in this graph.
    #[must_use]
    pub fn is_concept(&self, path: &str) -> bool {
        self.nodes.contains(path)
    }

    /// Returns the number of concept nodes in this graph.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Iterates the distinct outgoing edges (`node -> v`) of `node` as `(kind, target)` pairs in
    /// deterministic sorted order.
    pub fn outgoing_edges(&self, node: &str) -> impl Iterator<Item = (EdgeKind, &str)> {
        distinct_kind_edges(self.outgoing.get(node))
    }

    /// Iterates the distinct incoming edges (`v -> node`) of `node` as `(kind, source)` pairs in
    /// deterministic sorted order.
    pub fn incoming_edges(&self, node: &str) -> impl Iterator<Item = (EdgeKind, &str)> {
        distinct_kind_edges(self.incoming.get(node))
    }

    /// Iterates the distinct outgoing labeled edges (`node -> v`) of `node` as `(label, target)`
    /// pairs (retaining the canonical OKF v0.3 [`PathField`] name) in deterministic sorted order.
    pub fn outgoing_labeled_edges(&self, node: &str) -> impl Iterator<Item = (EdgeLabel, &str)> {
        labeled_edges_of(self.outgoing.get(node))
    }

    /// Iterates the distinct incoming labeled edges (`v -> node`) of `node` as `(label, source)`
    /// pairs (retaining the canonical OKF v0.3 [`PathField`] name) in deterministic sorted order.
    pub fn incoming_labeled_edges(&self, node: &str) -> impl Iterator<Item = (EdgeLabel, &str)> {
        labeled_edges_of(self.incoming.get(node))
    }

    /// Runs cycle-safe breadth-first traversal from the bundle-relative concept path `start` up to
    /// `depth` hops following `direction` and `edge` (`REQ-LNK-04`, `REQ-LNK-05`, `REQ-LNK-10`).
    ///
    /// Returns the distinct reached concepts excluding `start` itself (even via cycles or
    /// self-links), ordered lexicographically ascending by bundle-relative file path, each paired
    /// with its minimum hop distance (`>= 1`) and the deterministic shortest edge (`"out"` before
    /// `"in"`, `"link"` before `"path-field"`, then `"field"` ordered ascending by Unicode code
    /// point) that reaches it.
    #[must_use]
    pub fn traverse_reached(
        &self,
        start: &str,
        depth: Depth,
        direction: LinkDirection,
        edge: EdgeFilter,
    ) -> Vec<ReachedConcept> {
        let mut reached: BTreeMap<String, (usize, StepDirection, EdgeLabel)> = BTreeMap::new();
        let mut frontier: BTreeSet<String> = BTreeSet::new();
        frontier.insert(start.to_owned());

        for hops in 1..=depth.hops() {
            let mut next_candidates: BTreeMap<String, (StepDirection, EdgeLabel)> = BTreeMap::new();
            for node in &frontier {
                if matches!(direction, LinkDirection::Out | LinkDirection::Both) {
                    record_step_candidates(
                        self.outgoing_labeled_edges(node),
                        StepDirection::Out,
                        edge,
                        start,
                        &reached,
                        &mut next_candidates,
                    );
                }
                if matches!(direction, LinkDirection::In | LinkDirection::Both) {
                    record_step_candidates(
                        self.incoming_labeled_edges(node),
                        StepDirection::In,
                        edge,
                        start,
                        &reached,
                        &mut next_candidates,
                    );
                }
            }
            if next_candidates.is_empty() {
                break;
            }
            let mut next_frontier = BTreeSet::new();
            for (neighbor, (step_dir, label)) in next_candidates {
                next_frontier.insert(neighbor.clone());
                reached.insert(neighbor, (hops, step_dir, label));
            }
            frontier = next_frontier;
        }

        reached
            .into_iter()
            .map(|(path, (hops, direction, edge))| ReachedConcept {
                path,
                hops,
                direction,
                edge,
            })
            .collect()
    }

    /// Runs cycle-safe breadth-first traversal from the bundle-relative concept path `start` up to
    /// `depth` hops following `direction` and `edge` (`REQ-LNK-04`, `REQ-LNK-05`).
    ///
    /// Returns the distinct reached concepts excluding `start` itself (even via cycles or
    /// self-links), as lexicographically sorted bundle-relative file paths.
    #[must_use]
    pub fn traverse(
        &self,
        start: &str,
        depth: Depth,
        direction: LinkDirection,
        edge: EdgeFilter,
    ) -> Vec<String> {
        self.traverse_reached(start, depth, direction, edge)
            .into_iter()
            .map(|entry| entry.path)
            .collect()
    }
}

fn record_step_candidates<'a, I>(
    edges: I,
    step_direction: StepDirection,
    filter: EdgeFilter,
    start: &str,
    reached: &BTreeMap<String, (usize, StepDirection, EdgeLabel)>,
    next_candidates: &mut BTreeMap<String, (StepDirection, EdgeLabel)>,
) where
    I: Iterator<Item = (EdgeLabel, &'a str)>,
{
    for (label, neighbor) in edges {
        if !label.is_allowed_by(filter) || neighbor == start || reached.contains_key(neighbor) {
            continue;
        }
        let candidate = (step_direction, label);
        match next_candidates.get_mut(neighbor) {
            Some(existing) => {
                if candidate < *existing {
                    *existing = candidate;
                }
            }
            None => {
                next_candidates.insert(neighbor.to_owned(), candidate);
            }
        }
    }
}

fn labeled_edges_of(
    edges: Option<&BTreeSet<(EdgeLabel, String)>>,
) -> impl Iterator<Item = (EdgeLabel, &str)> {
    edges
        .into_iter()
        .flat_map(|set| set.iter())
        .map(|(label, path)| (*label, path.as_str()))
}

fn distinct_kind_edges(
    edges: Option<&BTreeSet<(EdgeLabel, String)>>,
) -> impl Iterator<Item = (EdgeKind, &str)> {
    let distinct: BTreeSet<(EdgeKind, &str)> = edges
        .into_iter()
        .flat_map(|set| set.iter())
        .map(|(label, path)| (label.kind(), path.as_str()))
        .collect();
    distinct.into_iter()
}

/// Lexical normalization outcome for a raw `<concept>` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NormalizedConceptPath {
    /// Normalization escaped above the bundle root via `..`.
    EscapesBundleRoot,
    /// Input contained a NUL byte or an empty path segment (such as `//` or `a//b`).
    Invalid,
    /// Normalized bundle-relative path without leading or trailing `/`.
    Normalized {
        path: String,
        require_directory: bool,
    },
}

/// Lexically normalizes a starting `<concept>` input against the bundle root without percent
/// decoding, `#fragment` stripping, or host filesystem access (`docs/behaviors/links.md`).
fn normalize_concept_input(raw: &str) -> NormalizedConceptPath {
    if raw.is_empty() {
        return NormalizedConceptPath::Normalized {
            path: String::new(),
            require_directory: true,
        };
    }

    if raw.contains('\0') {
        return NormalizedConceptPath::Invalid;
    }

    let rest = match raw.strip_prefix('/') {
        Some("") => {
            return NormalizedConceptPath::Normalized {
                path: String::new(),
                require_directory: true,
            };
        }
        Some(after_root) => after_root,
        None => raw,
    };

    let (trimmed, mut require_directory) = match rest.strip_suffix('/') {
        Some(prefix) => (prefix, true),
        None => (rest, false),
    };

    // Reject paths such as `//` that yield no segments after stripping the single trailing `/`.
    if trimmed.is_empty() {
        return NormalizedConceptPath::Invalid;
    }

    let mut stack: Vec<&str> = Vec::new();
    let mut last_was_dot_segment = false;

    for segment in trimmed.split('/') {
        if segment.is_empty() {
            return NormalizedConceptPath::Invalid;
        }
        match segment {
            "." => {
                last_was_dot_segment = true;
            }
            ".." => {
                last_was_dot_segment = true;
                if stack.pop().is_none() {
                    return NormalizedConceptPath::EscapesBundleRoot;
                }
            }
            _ => {
                last_was_dot_segment = false;
                stack.push(segment);
            }
        }
    }

    if last_was_dot_segment || stack.is_empty() {
        require_directory = true;
    }

    NormalizedConceptPath::Normalized {
        path: stack.join("/"),
        require_directory,
    }
}

/// Classification of an existing or missing bundle-relative `.md` file path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum MarkdownFileClassification {
    Concept,
    NotConcept(UnknownConceptReason),
}

/// Classifies a non-dot, non-external-symlink bundle-relative `.md` file path.
fn classify_markdown_file(snapshot: &BundleSnapshot, path: &str) -> MarkdownFileClassification {
    if !snapshot.contains_file(path) {
        return MarkdownFileClassification::NotConcept(UnknownConceptReason::Missing);
    }
    if is_reserved_filename(path) {
        return MarkdownFileClassification::NotConcept(UnknownConceptReason::ReservedFile);
    }
    let Some(content) = snapshot.markdown_files().get(path) else {
        return MarkdownFileClassification::NotConcept(UnknownConceptReason::NonConceptMarkdown);
    };
    match parse_frontmatter(content) {
        Ok(Some((mapping, _))) if is_concept_frontmatter(&mapping) => {
            MarkdownFileClassification::Concept
        }
        Ok(None | Some((_, _))) => {
            MarkdownFileClassification::NotConcept(UnknownConceptReason::NonConceptMarkdown)
        }
        Err(cause) => {
            MarkdownFileClassification::NotConcept(UnknownConceptReason::MalformedFrontmatter {
                cause,
            })
        }
    }
}

/// Resolves the starting `<concept>` argument case-sensitively within the bundle root and returns
/// its bundle-relative concept file path (`REQ-LNK-02`, `docs/behaviors/links.md`, `SPEC.md`
/// Sections 2, 3.1, 3.2).
///
/// Accepts either a bundle-relative `.md` path (with optional leading `/` or `./`) or a Concept ID
/// (without `.md` suffix), normalizing `.` and `..` segments lexically against the bundle root
/// without reading outside the bundle root. When `<concept>` does not end in `.md` or `/`,
/// `<normalized>.md` is checked case-sensitively first so a Concept ID matches its `.md` file even
/// when a sibling directory shares the same name.
///
/// # Errors
///
/// Returns [`LinksQueryError::UnknownConcept`] retaining `concept` when it does not resolve to an
/// existing in-bundle concept (missing, reserved file, non-concept `.md` file, non-Markdown
/// asset, directory, dot-path, malformed-frontmatter `.md` file, or path outside the bundle root).
pub fn resolve_starting_concept(
    snapshot: &BundleSnapshot,
    concept: &str,
) -> Result<String, LinksQueryError> {
    let unknown = |reason| LinksQueryError::UnknownConcept {
        concept: concept.to_owned(),
        reason,
    };

    let (path, require_directory) = match normalize_concept_input(concept) {
        NormalizedConceptPath::EscapesBundleRoot => {
            return Err(unknown(UnknownConceptReason::OutsideBundleRoot));
        }
        NormalizedConceptPath::Invalid => return Err(unknown(UnknownConceptReason::Missing)),
        NormalizedConceptPath::Normalized {
            path,
            require_directory,
        } => (path, require_directory),
    };

    if path.is_empty() {
        return Err(unknown(UnknownConceptReason::Directory));
    }

    if require_directory {
        if snapshot.resolves_through_external_symlink(&path) {
            return Err(unknown(UnknownConceptReason::OutsideBundleRoot));
        }
        if has_dot_path_segment(&path) {
            return Err(unknown(UnknownConceptReason::DotPath));
        }
        if snapshot.contains_directory(&path) {
            return Err(unknown(UnknownConceptReason::Directory));
        }
        return Err(unknown(UnknownConceptReason::Missing));
    }

    if is_markdown_path(&path) {
        if snapshot.resolves_through_external_symlink(&path) {
            return Err(unknown(UnknownConceptReason::OutsideBundleRoot));
        }
        if has_dot_path_segment(&path) {
            return Err(unknown(UnknownConceptReason::DotPath));
        }
        if snapshot.contains_directory(&path) {
            return Err(unknown(UnknownConceptReason::Directory));
        }
        return match classify_markdown_file(snapshot, &path) {
            MarkdownFileClassification::Concept => Ok(path),
            MarkdownFileClassification::NotConcept(reason) => Err(unknown(reason)),
        };
    }

    // Concept ID: check `<normalized>.md` case-sensitively first so a Concept ID matches its `.md`
    // file even when a sibling directory or external symlink shares the same bare name.
    let with_suffix = format!("{path}.md");
    if snapshot.resolves_through_external_symlink(&with_suffix) {
        return Err(unknown(UnknownConceptReason::OutsideBundleRoot));
    }
    if has_dot_path_segment(&path) {
        return Err(unknown(UnknownConceptReason::DotPath));
    }

    match classify_markdown_file(snapshot, &with_suffix) {
        MarkdownFileClassification::Concept => Ok(with_suffix),
        MarkdownFileClassification::NotConcept(UnknownConceptReason::Missing) => {
            if snapshot.resolves_through_external_symlink(&path) {
                Err(unknown(UnknownConceptReason::OutsideBundleRoot))
            } else if snapshot.contains_directory(&path) {
                Err(unknown(UnknownConceptReason::Directory))
            } else if snapshot.contains_file(&path) {
                Err(unknown(UnknownConceptReason::NonMarkdownAsset))
            } else {
                Err(unknown(UnknownConceptReason::Missing))
            }
        }
        MarkdownFileClassification::NotConcept(reason) => Err(unknown(reason)),
    }
}

/// Resolves the starting `<concept>` in `query`, builds the concept graph of `snapshot`, and
/// returns the distinct concepts reached by cycle-safe breadth-first traversal up to `query.depth`
/// hops along `query.direction` and `query.edge`, excluding the starting concept itself, ordered
/// lexicographically ascending by bundle-relative file path together with each reached concept's
/// minimum hop distance and deterministic shortest edge (`docs/behaviors/links.md`).
///
/// # Errors
///
/// Returns [`LinksQueryError::UnknownConcept`] when `query.concept` does not resolve to an
/// existing in-bundle concept.
pub fn evaluate_links(
    snapshot: &BundleSnapshot,
    query: &LinksQuery,
) -> Result<Vec<ReachedConcept>, LinksQueryError> {
    let start = resolve_starting_concept(snapshot, &query.concept)?;
    let graph = ConceptGraph::build(snapshot);
    Ok(graph.traverse_reached(&start, query.depth, query.direction, query.edge))
}

/// Resolves the starting `<concept>` in `query`, builds the concept graph of `snapshot`, and
/// returns the concepts reached by cycle-safe breadth-first traversal up to `query.depth` hops
/// along `query.direction` and `query.edge`, excluding the starting concept itself, as
/// lexicographically sorted bundle-relative file paths (`docs/behaviors/links.md`).
///
/// # Errors
///
/// Returns [`LinksQueryError::UnknownConcept`] when `query.concept` does not resolve to an
/// existing in-bundle concept.
pub fn traverse_links(
    snapshot: &BundleSnapshot,
    query: &LinksQuery,
) -> Result<Vec<String>, LinksQueryError> {
    evaluate_links(snapshot, query)
        .map(|entries| entries.into_iter().map(|entry| entry.path).collect())
}

#[cfg(test)]
mod tests {
    use core::error::Error;
    use core::str::FromStr;

    use super::{
        ConceptGraph, Depth, DepthErrorKind, EdgeFilter, EdgeKind, EdgeLabel, LinkDirection,
        LinksQuery, LinksQueryError, PathField, RawLinksQuery, ReachedConcept, StepDirection,
        UnknownConceptReason, evaluate_links, resolve_starting_concept, traverse_links,
    };
    use crate::core::bundle::BundleSnapshot;
    use crate::core::frontmatter::FrontmatterError;
    use crate::core::reference::ReferenceKind;

    fn concept_doc(body: &str) -> String {
        format!("---\ntype: Concept\n---\n\n{body}\n")
    }

    fn concept_with_frontmatter(extra_yaml: &str, body: &str) -> String {
        format!("---\ntype: Concept\n{extra_yaml}\n---\n\n{body}\n")
    }

    #[test]
    fn parses_valid_and_rejects_invalid_depth_direction_and_edge() {
        assert_eq!(Depth::DEFAULT.hops(), 1);
        assert_eq!(Depth::default(), Depth::DEFAULT);
        assert_eq!(Depth::new(1).expect("depth 1").hops(), 1);
        assert_eq!(Depth::try_from(3).expect("depth 3").hops(), 3);
        assert_eq!(Depth::parse("1").expect("parse 1").hops(), 1);
        assert_eq!(Depth::parse("02").expect("parse 02").hops(), 2);
        assert_eq!(Depth::from_str("42").expect("from_str 42").hops(), 42);
        assert_eq!(Depth::new(2).expect("depth 2").to_string(), "2");

        assert_eq!(
            Depth::new(0),
            Err(LinksQueryError::InvalidDepth {
                value: "0".into(),
                kind: DepthErrorKind::Zero,
            })
        );
        assert_eq!(
            Depth::parse("0"),
            Err(LinksQueryError::InvalidDepth {
                value: "0".into(),
                kind: DepthErrorKind::Zero,
            })
        );
        assert_eq!(
            Depth::parse("00"),
            Err(LinksQueryError::InvalidDepth {
                value: "00".into(),
                kind: DepthErrorKind::Zero,
            })
        );
        assert_eq!(
            Depth::parse(""),
            Err(LinksQueryError::InvalidDepth {
                value: String::new(),
                kind: DepthErrorKind::Empty,
            })
        );
        assert_eq!(
            Depth::parse("-1"),
            Err(LinksQueryError::InvalidDepth {
                value: "-1".into(),
                kind: DepthErrorKind::Negative,
            })
        );
        assert_eq!(
            Depth::parse("-0"),
            Err(LinksQueryError::InvalidDepth {
                value: "-0".into(),
                kind: DepthErrorKind::Negative,
            })
        );
        assert_eq!(
            Depth::parse("-999999999999999999999999999999"),
            Err(LinksQueryError::InvalidDepth {
                value: "-999999999999999999999999999999".into(),
                kind: DepthErrorKind::Negative,
            })
        );
        for raw in [
            "abc",
            "+1",
            "1.5",
            " 1",
            "1 ",
            "-",
            "-abc",
            "999999999999999999999999999999",
        ] {
            assert_eq!(
                Depth::parse(raw),
                Err(LinksQueryError::InvalidDepth {
                    value: raw.into(),
                    kind: DepthErrorKind::NotAnInteger,
                }),
                "expected NotAnInteger for {raw:?}"
            );
        }

        assert_eq!(LinkDirection::default(), LinkDirection::Both);
        assert_eq!(LinkDirection::parse("out"), Ok(LinkDirection::Out));
        assert_eq!(LinkDirection::parse("in"), Ok(LinkDirection::In));
        assert_eq!(LinkDirection::from_str("both"), Ok(LinkDirection::Both));
        assert_eq!(LinkDirection::Out.to_string(), "out");
        assert_eq!(LinkDirection::In.to_string(), "in");
        assert_eq!(LinkDirection::Both.to_string(), "both");
        for bad in ["OUT", "sideways", "", "in "] {
            assert_eq!(
                LinkDirection::parse(bad),
                Err(LinksQueryError::InvalidDirection { value: bad.into() })
            );
        }

        assert_eq!(EdgeFilter::default(), EdgeFilter::All);
        assert_eq!(EdgeFilter::parse("all"), Ok(EdgeFilter::All));
        assert_eq!(EdgeFilter::parse("link"), Ok(EdgeFilter::Link));
        assert_eq!(
            EdgeFilter::from_str("path-field"),
            Ok(EdgeFilter::PathField)
        );
        assert_eq!(EdgeFilter::All.to_string(), "all");
        assert_eq!(EdgeFilter::Link.to_string(), "link");
        assert_eq!(EdgeFilter::PathField.to_string(), "path-field");
        for bad in ["ALL", "wikilink", "path_field", ""] {
            assert_eq!(
                EdgeFilter::parse(bad),
                Err(LinksQueryError::InvalidEdge { value: bad.into() })
            );
        }

        assert_eq!(EdgeKind::from(ReferenceKind::MarkdownLink), EdgeKind::Link);
        for kind in [
            ReferenceKind::Resource,
            ReferenceKind::SourcesResource,
            ReferenceKind::Computation,
            ReferenceKind::ExecutorResource,
            ReferenceKind::AttesterResource,
            ReferenceKind::SupersededBy,
        ] {
            assert_eq!(EdgeKind::from(kind), EdgeKind::PathField);
        }
        assert_eq!(EdgeKind::Link.to_string(), "link");
        assert_eq!(EdgeKind::PathField.to_string(), "path-field");
        assert!(EdgeKind::Link.is_allowed_by(EdgeFilter::All));
        assert!(EdgeKind::Link.is_allowed_by(EdgeFilter::Link));
        assert!(!EdgeKind::Link.is_allowed_by(EdgeFilter::PathField));
        assert!(EdgeKind::PathField.is_allowed_by(EdgeFilter::All));
        assert!(!EdgeKind::PathField.is_allowed_by(EdgeFilter::Link));
        assert!(EdgeKind::PathField.is_allowed_by(EdgeFilter::PathField));
    }

    #[test]
    fn links_query_from_raw_defaults_builders_and_error_display() {
        let default_query = LinksQuery::try_from(RawLinksQuery {
            concept: "a/b".into(),
            depth: None,
            direction: None,
            edge: None,
        })
        .expect("default query");
        assert_eq!(default_query, LinksQuery::new("a/b"));
        assert_eq!(default_query.depth, Depth::DEFAULT);
        assert_eq!(default_query.direction, LinkDirection::Both);
        assert_eq!(default_query.edge, EdgeFilter::All);

        let custom = LinksQuery::from_raw(RawLinksQuery {
            concept: "a/b.md".into(),
            depth: Some("2".into()),
            direction: Some("out".into()),
            edge: Some("link".into()),
        })
        .expect("custom query");
        assert_eq!(
            custom,
            LinksQuery::new("a/b.md")
                .with_depth(Depth::new(2).expect("depth 2"))
                .with_direction(LinkDirection::Out)
                .with_edge(EdgeFilter::Link)
        );

        let depth_err = LinksQuery::from_raw(RawLinksQuery {
            concept: "missing".into(),
            depth: Some("0".into()),
            direction: Some("bad".into()),
            edge: Some("bad".into()),
        })
        .expect_err("invalid depth");
        assert!(depth_err.to_string().contains("--depth"));
        assert!(depth_err.to_string().contains("'0'"));
        assert!(depth_err.source().is_none());

        let dir_err = LinksQuery::from_raw(RawLinksQuery {
            concept: "a".into(),
            depth: Some("1".into()),
            direction: Some("sideways".into()),
            edge: None,
        })
        .expect_err("invalid direction");
        assert!(dir_err.to_string().contains("--direction"));
        assert!(dir_err.to_string().contains("'sideways'"));

        let edge_err = LinksQuery::from_raw(RawLinksQuery {
            concept: "a".into(),
            depth: None,
            direction: None,
            edge: Some("wikilink".into()),
        })
        .expect_err("invalid edge");
        assert!(edge_err.to_string().contains("--edge"));
        assert!(edge_err.to_string().contains("'wikilink'"));
    }

    #[test]
    fn resolves_starting_concept_by_path_and_id_with_leading_slash_dot_and_sibling_dir() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "use-cases/check-deadlinks.md",
            concept_doc("See [dev](../actors/developer.md)."),
        );
        bundle.insert_directory("use-cases/check-deadlinks");
        bundle.insert_markdown("actors/developer.md", concept_doc("# Developer"));
        bundle.insert_markdown("my concept.md", concept_doc("# Spaced"));
        bundle.insert_markdown("100%.md", concept_doc("# Literal Percent"));

        for input in [
            "use-cases/check-deadlinks.md",
            "/use-cases/check-deadlinks.md",
            "./use-cases/check-deadlinks.md",
            "/./use-cases/check-deadlinks.md",
            "actors/../use-cases/./check-deadlinks.md",
            "use-cases/check-deadlinks",
            "/use-cases/check-deadlinks",
            "./use-cases/check-deadlinks",
            "actors/../use-cases/check-deadlinks",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, input),
                Ok("use-cases/check-deadlinks.md".into()),
                "failed for input {input:?}"
            );
            assert_eq!(
                traverse_links(&bundle, &LinksQuery::new(input)),
                Ok(vec!["actors/developer.md".into()]),
                "traversal mismatch for input {input:?}"
            );
        }

        // Trailing `/` on a name shared by a concept and a directory selects the directory error.
        assert_eq!(
            resolve_starting_concept(&bundle, "use-cases/check-deadlinks/"),
            Err(LinksQueryError::UnknownConcept {
                concept: "use-cases/check-deadlinks/".into(),
                reason: UnknownConceptReason::Directory,
            })
        );

        // Literal spaces and `%` characters are matched verbatim without percent-decoding.
        assert_eq!(
            resolve_starting_concept(&bundle, "my concept.md"),
            Ok("my concept.md".into())
        );
        assert_eq!(
            resolve_starting_concept(&bundle, "my concept"),
            Ok("my concept.md".into())
        );
        assert_eq!(
            resolve_starting_concept(&bundle, "100%"),
            Ok("100%.md".into())
        );
        assert_eq!(
            resolve_starting_concept(&bundle, "my%20concept.md"),
            Err(LinksQueryError::UnknownConcept {
                concept: "my%20concept.md".into(),
                reason: UnknownConceptReason::Missing,
            })
        );

        // `#fragment` is not stripped from `<concept>`.
        assert_eq!(
            resolve_starting_concept(&bundle, "actors/developer.md#top"),
            Err(LinksQueryError::UnknownConcept {
                concept: "actors/developer.md#top".into(),
                reason: UnknownConceptReason::Missing,
            })
        );

        // Concept ID still resolves when a sibling external symlink shares the bare name.
        bundle.insert_external_symlink("actors/developer");
        assert_eq!(
            resolve_starting_concept(&bundle, "actors/developer"),
            Ok("actors/developer.md".into())
        );
    }

    #[test]
    fn rejects_all_invalid_and_non_concept_starting_concepts_with_typed_reasons() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("actors/developer.md", concept_doc("# Developer"));
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: \"0.3\"\ntype: Ignored\n---\n",
        );
        bundle.insert_markdown("behaviors/index.md", "# Behaviors\n");
        bundle.insert_markdown("log.md", "# Log\n");
        bundle.insert_markdown("README.md", "# No frontmatter\n");
        bundle.insert_markdown("notes/no-type.md", "---\ntitle: Notes\n---\n# Notes\n");
        bundle.insert_markdown("notes/empty-type.md", "---\ntype: \"   \"\n---\n");
        bundle.insert_markdown("notes/null-type.md", "---\ntype: null\n---\n");
        bundle.insert_markdown("notes/int-type.md", "---\ntype: 42\n---\n");
        bundle.insert_file("assets/diagram.svg");
        bundle.insert_file("assets/NOTE.MD");
        bundle.insert_directory("behaviors/empty");
        bundle.insert_directory("weird.md");
        bundle.insert_markdown(".hidden/note.md", concept_doc("# Hidden"));
        bundle.insert_markdown("broken/unclosed.md", "---\ntype: Concept\n");
        bundle.insert_markdown("broken/invalid.md", "---\ntype: [unclosed\n---\n");
        bundle.insert_markdown("broken/dup.md", "---\ntype: A\ntype: B\n---\n");
        bundle.insert_markdown("broken/list.md", "---\n- a\n- b\n---\n");
        bundle.insert_external_symlink("ext-file.md");
        bundle.insert_external_symlink("ext-asset");
        bundle.insert_external_symlink("sub/ext-dir");

        // Missing concepts (including case mismatches, double slashes, trailing slash on file, NUL).
        for missing in [
            "actors/no-such-concept",
            "actors/no-such-concept.md",
            "actors/Developer.md",
            "actors/Developer",
            "Actors/developer",
            "actors/developer.md/",
            "behaviors/missing/",
            "actors//developer.md",
            "//actors/developer.md",
            "actors/dev\0.md",
            "missing/a/..",
        ] {
            let err = traverse_links(&bundle, &LinksQuery::new(missing))
                .expect_err("expected missing error");
            assert_eq!(
                err,
                LinksQueryError::UnknownConcept {
                    concept: missing.into(),
                    reason: UnknownConceptReason::Missing,
                },
                "wrong error for {missing:?}"
            );
            assert!(err.to_string().contains(missing));
        }

        // Reserved files (both `.md` and Concept ID).
        for reserved in [
            "index.md",
            "/index.md",
            "index",
            "behaviors/index.md",
            "behaviors/index",
            "log.md",
            "./log",
        ] {
            let err = resolve_starting_concept(&bundle, reserved).expect_err("reserved");
            assert_eq!(
                err,
                LinksQueryError::UnknownConcept {
                    concept: reserved.into(),
                    reason: UnknownConceptReason::ReservedFile,
                }
            );
            assert!(err.to_string().contains(reserved));
        }

        // Non-concept `.md` files (both `.md` and Concept ID).
        for non_concept in [
            "README.md",
            "README",
            "notes/no-type.md",
            "notes/no-type",
            "notes/empty-type.md",
            "notes/null-type",
            "notes/int-type.md",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, non_concept),
                Err(LinksQueryError::UnknownConcept {
                    concept: non_concept.into(),
                    reason: UnknownConceptReason::NonConceptMarkdown,
                }),
                "wrong error for {non_concept:?}"
            );
        }

        // Non-Markdown assets (including uppercase `.MD`).
        for asset in [
            "assets/diagram.svg",
            "./assets/diagram.svg",
            "assets/NOTE.MD",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, asset),
                Err(LinksQueryError::UnknownConcept {
                    concept: asset.into(),
                    reason: UnknownConceptReason::NonMarkdownAsset,
                })
            );
        }

        // Directories (including bundle root forms and directory named `weird.md`).
        for dir in [
            "",
            "/",
            ".",
            "./",
            "/./",
            "behaviors/..",
            "behaviors",
            "behaviors/",
            "behaviors/empty",
            "behaviors/empty/.",
            "weird.md",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, dir),
                Err(LinksQueryError::UnknownConcept {
                    concept: dir.into(),
                    reason: UnknownConceptReason::Directory,
                }),
                "wrong error for directory {dir:?}"
            );
        }

        // Dot-paths.
        for dot in [
            ".hidden/note.md",
            "/.hidden/note.md",
            "./.hidden/note",
            ".hidden/",
            "actors/.secret",
            "actors/.secret.md",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, dot),
                Err(LinksQueryError::UnknownConcept {
                    concept: dot.into(),
                    reason: UnknownConceptReason::DotPath,
                }),
                "wrong error for dot-path {dot:?}"
            );
        }

        // Malformed frontmatter `.md` files (retaining underlying `FrontmatterError` as `source`).
        let unclosed = resolve_starting_concept(&bundle, "broken/unclosed.md")
            .expect_err("unclosed frontmatter");
        assert_eq!(
            unclosed,
            LinksQueryError::UnknownConcept {
                concept: "broken/unclosed.md".into(),
                reason: UnknownConceptReason::MalformedFrontmatter {
                    cause: FrontmatterError::UnclosedDelimiter,
                },
            }
        );
        assert!(unclosed.source().is_some());
        assert!(unclosed.to_string().contains("broken/unclosed.md"));

        assert!(matches!(
            resolve_starting_concept(&bundle, "broken/invalid"),
            Err(LinksQueryError::UnknownConcept {
                reason: UnknownConceptReason::MalformedFrontmatter {
                    cause: FrontmatterError::InvalidYaml { .. },
                },
                ..
            })
        ));
        assert!(matches!(
            resolve_starting_concept(&bundle, "broken/dup.md"),
            Err(LinksQueryError::UnknownConcept {
                reason: UnknownConceptReason::MalformedFrontmatter {
                    cause: FrontmatterError::DuplicateKey { .. },
                },
                ..
            })
        ));
        assert!(matches!(
            resolve_starting_concept(&bundle, "broken/list"),
            Err(LinksQueryError::UnknownConcept {
                reason: UnknownConceptReason::MalformedFrontmatter {
                    cause: FrontmatterError::NotAMapping,
                },
                ..
            })
        ));

        // Paths escaping the bundle root or resolving through external-target symbolic links.
        for outside in [
            "..",
            "../outside.md",
            "/../outside",
            "./../outside.md",
            "actors/../../outside.md",
            "ext-file.md",
            "ext-file",
            "ext-asset",
            "sub/ext-dir",
            "sub/ext-dir/",
            "sub/ext-dir/nested.md",
            "sub/ext-dir/nested",
            "sub/ext-dir/.hidden/secret.md",
        ] {
            assert_eq!(
                resolve_starting_concept(&bundle, outside),
                Err(LinksQueryError::UnknownConcept {
                    concept: outside.into(),
                    reason: UnknownConceptReason::OutsideBundleRoot,
                }),
                "wrong error for outside path {outside:?}"
            );
        }
    }

    #[test]
    fn default_direction_and_edge_filters_on_adjacent_concepts() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "center.md",
            concept_with_frontmatter("resource: /out-path.md", "See [out link](./out-link.md)."),
        );
        bundle.insert_markdown("out-link.md", concept_doc("Two-hop [far](far.md)."));
        bundle.insert_markdown("out-path.md", concept_doc("# Out Path"));
        bundle.insert_markdown(
            "in-link.md",
            concept_doc("Backlink to [center](center.md#heading)."),
        );
        bundle.insert_markdown(
            "in-path.md",
            concept_with_frontmatter("superseded_by: /center.md", "# In Path"),
        );
        bundle.insert_markdown("far.md", concept_doc("# Far"));
        bundle.insert_markdown("isolated.md", concept_doc("# Isolated"));

        // Default (`depth=1, direction=both, edge=all`) reaches all 4 1-hop neighbors, not `far.md` or `center.md`.
        let default_res =
            traverse_links(&bundle, &LinksQuery::new("center.md")).expect("default traversal");
        assert_eq!(
            default_res,
            vec!["in-link.md", "in-path.md", "out-link.md", "out-path.md",]
        );

        // Explicit defaults behave identically.
        let explicit_default = traverse_links(
            &bundle,
            &LinksQuery::new("center")
                .with_depth(Depth::new(1).expect("depth 1"))
                .with_direction(LinkDirection::Both)
                .with_edge(EdgeFilter::All),
        )
        .expect("explicit default");
        assert_eq!(explicit_default, default_res);

        // `--direction out`
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("center").with_direction(LinkDirection::Out),
            ),
            Ok(vec!["out-link.md".into(), "out-path.md".into()])
        );

        // `--direction in`
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("center").with_direction(LinkDirection::In),
            ),
            Ok(vec!["in-link.md".into(), "in-path.md".into()])
        );

        // `--edge link`
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("center").with_edge(EdgeFilter::Link),
            ),
            Ok(vec!["in-link.md".into(), "out-link.md".into()])
        );

        // `--edge path-field`
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("center").with_edge(EdgeFilter::PathField),
            ),
            Ok(vec!["in-path.md".into(), "out-path.md".into()])
        );

        // Empty results when direction/edge has no matching edges or concept is isolated.
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("in-link").with_direction(LinkDirection::In),
            ),
            Ok(Vec::new())
        );
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("out-path").with_direction(LinkDirection::Out),
            ),
            Ok(Vec::new())
        );
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("in-link").with_edge(EdgeFilter::PathField),
            ),
            Ok(Vec::new())
        );
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("in-path").with_edge(EdgeFilter::Link),
            ),
            Ok(Vec::new())
        );
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("isolated")),
            Ok(Vec::new())
        );
    }

    #[test]
    fn multi_hop_bfs_depth_2_depth_3_mixed_direction_and_combined_filters() {
        let mut bundle = BundleSnapshot::new();
        // Outgoing link chain: start -> l1 -> l2 -> l3
        // Outgoing path-field chain: start -> p1 -> p2 -> p3
        // Mixed direction 2-hop via both: start -> l1 <- sibling_in (link)
        // Incoming path-field chain: ip2 -> ip1 -> start
        // Diamond deduplication: start -> l1 -> diamond and start -> p1 -> diamond
        bundle.insert_markdown(
            "start.md",
            concept_with_frontmatter("resource: /p1.md", "See [l1](l1.md)."),
        );
        bundle.insert_markdown(
            "l1.md",
            concept_doc("See [l2](l2.md) and [diamond](diamond.md)."),
        );
        bundle.insert_markdown("l2.md", concept_doc("See [l3](l3.md)."));
        bundle.insert_markdown("l3.md", concept_doc("# L3"));
        bundle.insert_markdown(
            "p1.md",
            concept_with_frontmatter(
                "sources:\n  - resource: ./p2.md\n  - resource: ./diamond.md",
                "# P1",
            ),
        );
        bundle.insert_markdown(
            "p2.md",
            concept_with_frontmatter("superseded_by: /p3.md", "# P2"),
        );
        bundle.insert_markdown("p3.md", concept_doc("# P3"));
        bundle.insert_markdown("diamond.md", concept_doc("# Diamond"));
        bundle.insert_markdown("sibling-in.md", concept_doc("Points to [l1](l1.md)."));
        bundle.insert_markdown(
            "ip1.md",
            concept_with_frontmatter("executor:\n  resource: /start.md", "# IP1"),
        );
        bundle.insert_markdown(
            "ip2.md",
            concept_with_frontmatter("attester:\n  resource: /ip1.md", "# IP2"),
        );
        bundle.insert_markdown(
            "ip3.md",
            concept_with_frontmatter("computation: ./ip2.md", "# IP3"),
        );

        let d2 = Depth::new(2).expect("depth 2");
        let d3 = Depth::new(3).expect("depth 3");

        // `depth=2, direction=both, edge=all` reaches 1-hop + 2-hop (including mixed-direction
        // `sibling-in.md` and deduplicated `diamond.md`), excluding 3-hop-only `l3`, `p3`, `ip3`.
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("start").with_depth(d2)),
            Ok(vec![
                "diamond.md".into(),
                "ip1.md".into(),
                "ip2.md".into(),
                "l1.md".into(),
                "l2.md".into(),
                "p1.md".into(),
                "p2.md".into(),
                "sibling-in.md".into(),
            ])
        );

        // `depth=3, direction=both, edge=all` now also reaches 3-hop `ip3`, `l3`, `p3`.
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("start").with_depth(d3)),
            Ok(vec![
                "diamond.md".into(),
                "ip1.md".into(),
                "ip2.md".into(),
                "ip3.md".into(),
                "l1.md".into(),
                "l2.md".into(),
                "l3.md".into(),
                "p1.md".into(),
                "p2.md".into(),
                "p3.md".into(),
                "sibling-in.md".into(),
            ])
        );

        // `--depth 2 --direction out --edge link`: only `l1`, `l2`, `diamond` (excludes `sibling-in` and `l3`).
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("start")
                    .with_depth(d2)
                    .with_direction(LinkDirection::Out)
                    .with_edge(EdgeFilter::Link),
            ),
            Ok(vec!["diamond.md".into(), "l1.md".into(), "l2.md".into()])
        );

        // `--depth 2 --direction in --edge path-field`: only `ip1`, `ip2` (excludes `ip3`).
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("start")
                    .with_depth(d2)
                    .with_direction(LinkDirection::In)
                    .with_edge(EdgeFilter::PathField),
            ),
            Ok(vec!["ip1.md".into(), "ip2.md".into()])
        );

        // `--depth 3 --direction in --edge path-field`: adds `ip3`.
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("start")
                    .with_depth(d3)
                    .with_direction(LinkDirection::In)
                    .with_edge(EdgeFilter::PathField),
            ),
            Ok(vec!["ip1.md".into(), "ip2.md".into(), "ip3.md".into()])
        );
    }

    #[test]
    fn cycles_and_self_links_terminate_and_exclude_starting_concept() {
        let mut bundle = BundleSnapshot::new();
        // Cycle A -> B -> C -> A plus bidirectional A <-> B and self-links on A.
        bundle.insert_markdown(
            "a.md",
            concept_with_frontmatter(
                "resource: ./a.md\nsuperseded_by: /b.md",
                "Self [frag](#top), [self](a.md), [empty](), and [b](b.md).",
            ),
        );
        bundle.insert_markdown(
            "b.md",
            concept_with_frontmatter("sources:\n  resource: ./a.md", "See [c](c.md)."),
        );
        bundle.insert_markdown("c.md", concept_doc("Back to [a](a.md)."));
        // Self-link-only concept.
        bundle.insert_markdown(
            "self-only.md",
            concept_with_frontmatter(
                "resource: ./self-only.md#sec\nsuperseded_by: /self-only.md",
                "Only [self](#sec) and [self-file](./self-only.md).",
            ),
        );

        for hops in [1, 2, 3, 10, usize::MAX] {
            let depth = Depth::new(hops).expect("positive depth");
            let expected_out: Vec<String> = if hops == 1 {
                vec!["b.md".into()]
            } else {
                vec!["b.md".into(), "c.md".into()]
            };
            assert_eq!(
                traverse_links(
                    &bundle,
                    &LinksQuery::new("a")
                        .with_depth(depth)
                        .with_direction(LinkDirection::Out),
                ),
                Ok(expected_out),
                "unexpected cycle out result at depth {hops}"
            );
            assert_eq!(
                traverse_links(&bundle, &LinksQuery::new("a").with_depth(depth)),
                Ok(vec!["b.md".into(), "c.md".into()]),
                "unexpected cycle both result at depth {hops}"
            );
            assert_eq!(
                traverse_links(&bundle, &LinksQuery::new("self-only").with_depth(depth)),
                Ok(Vec::new()),
                "self-only must exclude itself at depth {hops}"
            );
        }
    }

    #[test]
    fn covers_all_okf_path_fields_bare_sources_markdown_link_forms_and_percent_encoding() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("targets/res.md", concept_doc("# Resource"));
        bundle.insert_markdown("targets/src1.md", concept_doc("# Source 1"));
        bundle.insert_markdown("targets/src2.md", concept_doc("# Source 2"));
        bundle.insert_markdown("targets/bare-src.md", concept_doc("# Bare Source"));
        bundle.insert_markdown("targets/comp.md", concept_doc("# Computation"));
        bundle.insert_markdown("targets/exec.md", concept_doc("# Executor"));
        bundle.insert_markdown("targets/att.md", concept_doc("# Attester"));
        bundle.insert_markdown("targets/sup.md", concept_doc("# Superseded By"));
        bundle.insert_markdown("targets/inline.md", concept_doc("# Inline"));
        bundle.insert_markdown("targets/ref-full.md", concept_doc("# Ref Full"));
        bundle.insert_markdown("targets/ref-collapsed.md", concept_doc("# Ref Collapsed"));
        bundle.insert_markdown("targets/ref-shortcut.md", concept_doc("# Ref Shortcut"));
        bundle.insert_markdown("targets/table.md", concept_doc("# Table"));
        bundle.insert_markdown("targets/foot.md", concept_doc("# Footnote"));
        bundle.insert_markdown("targets/my concept.md", concept_doc("# Spaced"));
        bundle.insert_markdown("targets/caf\u{00e9}.md", concept_doc("# Cafe"));

        bundle.insert_markdown(
            "hub/all-fields.md",
            concept_with_frontmatter(
                "\
resource: /targets/res.md#top
sources:
  - resource: ../targets/src1.md
  - resource: \"\"
  - title: missing resource key
  - resource: /targets/src2.md#section
  - resource: all queries in BigQuery project X
computation: ../targets/comp.md
executor:
  resource: /targets/exec.md
attester:
  resource: ../targets/att.md
superseded_by: /targets/sup.md#v2",
                "\
See [inline](../targets/inline.md#a), [full][r1], [r2][], [r3],
[spaced](../targets/my%20concept.md), and [cafe](/targets/caf%C3%A9.md).

| Col | Link |
| --- | --- |
| 1 | [tbl](../targets/table.md) |

Footnote[^1].

[^1]: See [fn](../targets/foot.md).

Ignored: `[code](../targets/res.md)`, [[targets/sup.md]], ![img](../targets/comp.md),
<https://example.com>.

```markdown
[fenced](../targets/exec.md)
```

    [indented](../targets/att.md)

[r1]: ../targets/ref-full.md
[r2]: /targets/ref-collapsed.md
[r3]: ../targets/ref-shortcut.md",
            ),
        );

        // Bare-mapping single-item `sources` (`SPEC.md` Section 11.2) + percent-encoded path field.
        bundle.insert_markdown(
            "hub/bare.md",
            concept_with_frontmatter(
                "\
resource: /targets/my%20concept.md
sources:
  resource: ../targets/bare-src.md
  title: Single bare source",
                "# Bare",
            ),
        );

        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("hub/all-fields")
                    .with_direction(LinkDirection::Out)
                    .with_edge(EdgeFilter::PathField),
            ),
            Ok(vec![
                "targets/att.md".into(),
                "targets/comp.md".into(),
                "targets/exec.md".into(),
                "targets/res.md".into(),
                "targets/src1.md".into(),
                "targets/src2.md".into(),
                "targets/sup.md".into(),
            ])
        );

        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("hub/all-fields")
                    .with_direction(LinkDirection::Out)
                    .with_edge(EdgeFilter::Link),
            ),
            Ok(vec![
                "targets/caf\u{00e9}.md".into(),
                "targets/foot.md".into(),
                "targets/inline.md".into(),
                "targets/my concept.md".into(),
                "targets/ref-collapsed.md".into(),
                "targets/ref-full.md".into(),
                "targets/ref-shortcut.md".into(),
                "targets/table.md".into(),
            ])
        );

        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("hub/bare")
                    .with_direction(LinkDirection::Out)
                    .with_edge(EdgeFilter::PathField),
            ),
            Ok(vec![
                "targets/bare-src.md".into(),
                "targets/my concept.md".into(),
            ])
        );
    }

    #[test]
    fn deduplicates_multiple_edges_between_same_pair() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "a.md",
            concept_with_frontmatter(
                "resource: ./b.md\nsuperseded_by: /b.md#v2",
                "See [b1](b.md), [b2](./b.md#one), and [b3](/b.md).",
            ),
        );
        bundle.insert_markdown(
            "b.md",
            concept_with_frontmatter("resource: ./a.md", "Back to [a](a.md) and [a2](/a.md)."),
        );

        let graph = ConceptGraph::build(&bundle);
        assert_eq!(graph.node_count(), 2);
        assert_eq!(
            graph.outgoing_edges("a.md").collect::<Vec<_>>(),
            vec![(EdgeKind::Link, "b.md"), (EdgeKind::PathField, "b.md")]
        );
        assert_eq!(
            graph.incoming_edges("a.md").collect::<Vec<_>>(),
            vec![(EdgeKind::Link, "b.md"), (EdgeKind::PathField, "b.md")]
        );

        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("a")),
            Ok(vec!["b.md".into()])
        );
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("a").with_edge(EdgeFilter::Link)),
            Ok(vec!["b.md".into()])
        );
        assert_eq!(
            traverse_links(
                &bundle,
                &LinksQuery::new("a").with_edge(EdgeFilter::PathField),
            ),
            Ok(vec!["b.md".into()])
        );
    }

    #[test]
    fn ignores_non_concept_asset_broken_external_dot_path_malformed_and_excluded_references() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_file("assets/diagram.svg");
        bundle.insert_directory("docs-dir");
        bundle.insert_external_symlink("ext-concept.md");
        bundle.insert_external_symlink("ext-dir");
        // Even if manually inserted, dot-path and external-symlink markdown files are ignored.
        bundle.insert_markdown(
            ".hidden/secret.md",
            concept_with_frontmatter("resource: /start.md", "See [start](/start.md)."),
        );
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: \"0.3\"\ntype: Ignored\nresource: /start.md\n---\nSee [start](start.md).\n",
        );
        bundle.insert_markdown("log.md", "# Log\n\nSee [start](start.md).\n");
        bundle.insert_markdown(
            "README.md",
            "---\ntitle: Readme\nresource: /start.md\n---\nSee [start](start.md).\n",
        );
        bundle.insert_markdown(
            "malformed/unclosed.md",
            "---\ntype: Concept\nresource: /start.md\n[start](/start.md)\n",
        );
        bundle.insert_markdown(
            "malformed/dup.md",
            "---\ntype: A\ntype: B\nresource: /start.md\n---\nSee [start](/start.md).\n",
        );
        bundle.insert_markdown(
            "malformed/invalid.md",
            "---\ntype: [bad\n---\nSee [start](/start.md).\n",
        );
        bundle.insert_markdown(
            "malformed/scalar.md",
            "---\njust a scalar\n---\nSee [start](/start.md).\n",
        );
        bundle.insert_markdown("valid-neighbor.md", concept_doc("# Neighbor"));

        // Starting concept references every ignored target kind and zero valid concepts.
        bundle.insert_markdown(
            "start.md",
            concept_with_frontmatter(
                "\
resource: /assets/diagram.svg
sources:
  - resource: https://example.com/spec
  - resource: mailto:alice@example.com
  - resource: all queries in BigQuery project X
  - resource: /missing.md
  - resource: /index.md
  - resource: /log.md
  - resource: /README.md
  - resource: /docs-dir/
  - resource: /valid-neighbor.md/
  - resource: /Valid-Neighbor.md
  - resource: /.hidden/secret.md
  - resource: /%2Ehidden/secret.md
  - resource: ../outside.md
  - resource: /../outside.md
  - resource: /ext-concept.md
  - resource: /ext-dir/nested.md
  - resource: /malformed/dup.md
  - resource: /malformed/unclosed.md
  - resource: /malformed/invalid.md
  - resource: /malformed/scalar.md
  - resource: bad%ZZ.md
  - resource: a//b.md",
                "\
[broken](missing.md), [ext](https://example.com), [asset](assets/diagram.svg),
[dir](docs-dir/), [as-dir](valid-neighbor.md/), [case-wrong](Valid-Neighbor.md),
[idx](index.md), [log](log.md), [readme](README.md), [dot](.hidden/secret.md),
[outside](../outside.md), [ext-link](ext-concept.md), [bad-fm](malformed/dup.md),
`[code](valid-neighbor.md)`, [[valid-neighbor.md]].",
            ),
        );

        let graph = ConceptGraph::build(&bundle);
        assert!(graph.is_concept("start.md"));
        assert!(graph.is_concept("valid-neighbor.md"));
        assert_eq!(graph.node_count(), 2);

        // No valid concept-to-concept edges touch `start.md`.
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("start")),
            Ok(Vec::new())
        );

        // Adding one valid concept link amid all ignored references yields solely that concept.
        bundle.insert_markdown(
            "with-valid.md",
            concept_with_frontmatter(
                "resource: /missing.md\nsuperseded_by: ../outside.md",
                "See [broken](nope.md) and [ok](valid-neighbor.md).",
            ),
        );
        assert_eq!(
            traverse_links(&bundle, &LinksQuery::new("with-valid")),
            Ok(vec!["valid-neighbor.md".into()])
        );
    }

    #[test]
    fn results_are_deterministic_and_lexicographically_sorted_by_unicode_code_point() {
        let build = |reverse: bool| {
            let mut bundle = BundleSnapshot::new();
            let entries = [
                (
                    "root.md",
                    concept_doc(
                        "[1](\u{65e5}\u{672c}\u{8a9e}.md) [2](\u{00e9}clair.md) [3](caf\u{00e9}.md) [4](z.md) [5](a/b.md) [6](A.md) [7](a.md)",
                    ),
                ),
                ("A.md", concept_doc("# A")),
                ("a.md", concept_doc("# a")),
                ("a/b.md", concept_doc("# a/b")),
                ("caf\u{00e9}.md", concept_doc("# cafe")),
                ("z.md", concept_doc("# z")),
                ("\u{00e9}clair.md", concept_doc("# eclair")),
                ("\u{65e5}\u{672c}\u{8a9e}.md", concept_doc("# jp")),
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
            "A.md".to_owned(),
            "a.md".to_owned(),
            "a/b.md".to_owned(),
            "caf\u{00e9}.md".to_owned(),
            "z.md".to_owned(),
            "\u{00e9}clair.md".to_owned(),
            "\u{65e5}\u{672c}\u{8a9e}.md".to_owned(),
        ];

        let query = LinksQuery::new("root");
        let forward = traverse_links(&build(false), &query).expect("forward");
        let reverse = traverse_links(&build(true), &query).expect("reverse");
        assert_eq!(forward, expected);
        assert_eq!(reverse, expected);
    }

    #[test]
    fn mixed_edge_kind_multi_hop_and_direct_graph_traversal() {
        let mut bundle = BundleSnapshot::new();
        // A --link--> B --path-field--> C
        // A --path-field--> D --link--> E
        bundle.insert_markdown(
            "a.md",
            concept_with_frontmatter("resource: /d.md", "See [b](b.md)."),
        );
        bundle.insert_markdown(
            "b.md",
            concept_with_frontmatter("superseded_by: /c.md", "# B"),
        );
        bundle.insert_markdown("c.md", concept_doc("# C"));
        bundle.insert_markdown("d.md", concept_doc("See [e](e.md)."));
        bundle.insert_markdown("e.md", concept_doc("# E"));

        let graph = ConceptGraph::build(&bundle);
        assert_eq!(
            graph.nodes().iter().map(String::as_str).collect::<Vec<_>>(),
            vec!["a.md", "b.md", "c.md", "d.md", "e.md"]
        );

        let d2 = Depth::new(2).expect("depth 2");

        // `edge=all` follows both `link -> path-field` and `path-field -> link`.
        assert_eq!(
            graph.traverse("a.md", d2, LinkDirection::Out, EdgeFilter::All),
            vec!["b.md", "c.md", "d.md", "e.md"]
        );
        // `edge=link` reaches `b.md` at hop 1, stops before `b --path-field--> c`.
        assert_eq!(
            graph.traverse("a.md", d2, LinkDirection::Out, EdgeFilter::Link),
            vec!["b.md"]
        );
        // `edge=path-field` reaches `d.md` at hop 1, stops before `d --link--> e`.
        assert_eq!(
            graph.traverse("a.md", d2, LinkDirection::Out, EdgeFilter::PathField),
            vec!["d.md"]
        );
        // Unknown node passed directly to `ConceptGraph::traverse` yields empty without panicking.
        assert_eq!(
            graph.traverse("missing.md", d2, LinkDirection::Both, EdgeFilter::All),
            Vec::<String>::new()
        );
    }

    #[test]
    fn unknown_concept_reason_display_explains_every_variant() {
        let cases = [
            (UnknownConceptReason::Missing, "no in-bundle concept"),
            (UnknownConceptReason::ReservedFile, "reserved file"),
            (UnknownConceptReason::NonConceptMarkdown, "not a concept"),
            (UnknownConceptReason::NonMarkdownAsset, "non-Markdown asset"),
            (UnknownConceptReason::Directory, "directory"),
            (UnknownConceptReason::DotPath, "dot-path"),
            (
                UnknownConceptReason::MalformedFrontmatter {
                    cause: FrontmatterError::UnclosedDelimiter,
                },
                "malformed frontmatter",
            ),
            (
                UnknownConceptReason::OutsideBundleRoot,
                "outside the bundle root",
            ),
        ];

        for (reason, expected_substr) in cases {
            let err = LinksQueryError::UnknownConcept {
                concept: "sample/path".into(),
                reason,
            };
            let rendered = err.to_string();
            assert!(
                rendered.contains("sample/path") && rendered.contains(expected_substr),
                "unexpected Display output: {rendered}"
            );
        }
    }

    #[test]
    fn evaluate_links_reports_hops_direction_edge_kind_field_and_deterministic_tie_breaking() {
        // Verify canonical PathField strings and Unicode code point ordering.
        let all_fields = [
            (PathField::AttesterResource, "attester.resource"),
            (PathField::Computation, "computation"),
            (PathField::ExecutorResource, "executor.resource"),
            (PathField::Resource, "resource"),
            (PathField::SourcesResource, "sources[].resource"),
            (PathField::SupersededBy, "superseded_by"),
        ];
        for window in all_fields.windows(2) {
            assert!(window[0].0 < window[1].0);
            assert!(window[0].1 < window[1].1);
        }
        for (field, name) in all_fields {
            assert_eq!(field.as_str(), name);
            assert_eq!(field.to_string(), name);
            let label = EdgeLabel::PathField(field);
            assert_eq!(label.kind(), EdgeKind::PathField);
            assert_eq!(EdgeKind::from(label), EdgeKind::PathField);
            assert_eq!(label.field(), Some(field));
        }
        assert_eq!(EdgeLabel::Link.kind(), EdgeKind::Link);
        assert_eq!(EdgeKind::from(EdgeLabel::Link), EdgeKind::Link);
        assert_eq!(EdgeLabel::Link.field(), None);
        assert_eq!(StepDirection::Out.as_str(), "out");
        assert_eq!(StepDirection::In.as_str(), "in");
        assert_eq!(StepDirection::Out.to_string(), "out");
        assert_eq!(StepDirection::In.to_string(), "in");
        assert!(StepDirection::Out < StepDirection::In);

        let mut bundle = BundleSnapshot::new();
        // `start` reaches:
        // - `both-dir.md` at hop 1 via both outgoing path-field (`superseded_by`) and incoming
        //   Markdown link (`both-dir -> start`): `"out"` beats `"in"`.
        // - `link-and-pf.md` at hop 1 via both outgoing `link` and outgoing `resource`:
        //   `"link"` beats `"path-field"`.
        // - `two-pf.md` at hop 1 via both outgoing `superseded_by` and outgoing `resource`:
        //   `"resource"` beats `"superseded_by"`.
        // - `short-vs-long.md` at hop 1 via outgoing `superseded_by` AND at hop 2 via
        //   `start --link--> z-mid.md --link--> short-vs-long.md`: hop 1 beats hop 2.
        // - `a-mid.md` (hop 1, `resource`) and `z-mid.md` (hop 1, `link`), which both reach
        //   `diamond.md` at hop 2 (`a-mid --resource--> diamond` vs `z-mid --link--> diamond`):
        //   `"link"` beats `"path-field"` regardless of predecessor path order (`a-mid` < `z-mid`).
        // - `mixed-in.md` at hop 2 via `start -> z-mid.md <- mixed-in.md` (`computation` path
        //   field): `hops: 2`, `direction: In`, `PathField(Computation)`.
        bundle.insert_markdown(
            "start.md",
            concept_with_frontmatter(
                "\
resource: /a-mid.md
sources:
  - resource: /link-and-pf.md
  - resource: /two-pf.md
superseded_by: /both-dir.md
executor:
  resource: /short-vs-long.md",
                "See [lp](link-and-pf.md) and [z](z-mid.md).",
            ),
        );
        bundle.insert_markdown("both-dir.md", concept_doc("Backlink [start](start.md)."));
        bundle.insert_markdown("link-and-pf.md", concept_doc("# Link and PF"));
        bundle.insert_markdown(
            "two-pf.md",
            concept_with_frontmatter("attester:\n  resource: /start.md", "# Two PF"),
        );
        bundle.insert_markdown("short-vs-long.md", concept_doc("# Short vs Long"));
        bundle.insert_markdown(
            "a-mid.md",
            concept_with_frontmatter("resource: /diamond.md", "# A Mid"),
        );
        bundle.insert_markdown(
            "z-mid.md",
            concept_doc("See [d](diamond.md) and [svl](short-vs-long.md)."),
        );
        bundle.insert_markdown("diamond.md", concept_doc("# Diamond"));
        bundle.insert_markdown(
            "mixed-in.md",
            concept_with_frontmatter("computation: /z-mid.md", "# Mixed In"),
        );

        let d2 = Depth::new(2).expect("depth 2");
        let reached =
            evaluate_links(&bundle, &LinksQuery::new("start").with_depth(d2)).expect("evaluate");
        assert_eq!(
            reached,
            vec![
                ReachedConcept {
                    path: "a-mid.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::PathField(PathField::Resource),
                },
                ReachedConcept {
                    path: "both-dir.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::PathField(PathField::SupersededBy),
                },
                ReachedConcept {
                    path: "diamond.md".into(),
                    hops: 2,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::Link,
                },
                ReachedConcept {
                    path: "link-and-pf.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::Link,
                },
                ReachedConcept {
                    path: "mixed-in.md".into(),
                    hops: 2,
                    direction: StepDirection::In,
                    edge: EdgeLabel::PathField(PathField::Computation),
                },
                ReachedConcept {
                    path: "short-vs-long.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::PathField(PathField::ExecutorResource),
                },
                ReachedConcept {
                    path: "two-pf.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::PathField(PathField::SourcesResource),
                },
                ReachedConcept {
                    path: "z-mid.md".into(),
                    hops: 1,
                    direction: StepDirection::Out,
                    edge: EdgeLabel::Link,
                },
            ]
        );
        assert_eq!(reached[0].to_string(), "a-mid.md");

        // Filtering to `--direction in` selects incoming edges instead of outgoing ones.
        let incoming_only = evaluate_links(
            &bundle,
            &LinksQuery::new("start").with_direction(LinkDirection::In),
        )
        .expect("incoming");
        assert_eq!(
            incoming_only,
            vec![
                ReachedConcept {
                    path: "both-dir.md".into(),
                    hops: 1,
                    direction: StepDirection::In,
                    edge: EdgeLabel::Link,
                },
                ReachedConcept {
                    path: "two-pf.md".into(),
                    hops: 1,
                    direction: StepDirection::In,
                    edge: EdgeLabel::PathField(PathField::AttesterResource),
                },
            ]
        );

        // Same-direction multiple path fields between the same pair tie-break ascending by field
        // name (`resource` before `superseded_by`).
        let mut multi_pf = BundleSnapshot::new();
        multi_pf.insert_markdown(
            "a.md",
            concept_with_frontmatter("superseded_by: /b.md\nresource: /b.md", "# A"),
        );
        multi_pf.insert_markdown("b.md", concept_doc("# B"));
        assert_eq!(
            evaluate_links(&multi_pf, &LinksQuery::new("a")),
            Ok(vec![ReachedConcept {
                path: "b.md".into(),
                hops: 1,
                direction: StepDirection::Out,
                edge: EdgeLabel::PathField(PathField::Resource),
            }])
        );
    }
}
