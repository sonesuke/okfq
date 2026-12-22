//! Pure deterministic OKF v0.3 concept filtering engine for `okfq find`
//! (`docs/behaviors/find.md`, `SPEC.md` Sections 3.1, 3.2, 4, 5, 7, 11.2).
//!
//! Operates strictly on explicit in-memory inputs (`&BundleSnapshot`, `&FindQuery`, and explicit
//! `now: UtcTimestamp`) without filesystem, environment, stdio, process, or system-clock I/O.

use core::error::Error;
use core::fmt;
use core::str::FromStr;
use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;

use crate::core::bundle::{
    BundleSnapshot, has_dot_path_segment, is_markdown_path, is_reserved_filename,
};
use crate::core::frontmatter::{
    FrontmatterError, YamlMapping, YamlValue, is_concept_frontmatter, parse_frontmatter,
};
use crate::core::frontmatter_format::emit_float;
use crate::core::timestamp::{UtcTimestamp, parse_okf_timestamp};

/// OKF v0.3 concept trust tier computed solely from current verification events
/// (`SPEC.md` Section 5.3, Section 7, Section 11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrustTier {
    /// No current verification event exists (`verified` is absent, all valid events precede
    /// `generated.at`, or `generated.at` is present and unparseable).
    Unverified,
    /// At least one current verification event exists, all from non-`human:` actors
    /// (`<producer>/<version>`, `team:<id>`, `process:<id>`, or unknown `<scheme>:<id>`).
    MachineConfirmed,
    /// At least one current verification event exists from a `human:<id>` actor with a non-empty
    /// `<id>`.
    HumanReviewed,
}

impl TrustTier {
    /// Parses a canonical `--trust <tier>` string (`unverified`, `machine-confirmed`, or
    /// `human-reviewed`).
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError::InvalidTrustTier`] if `raw` is not one of the three exact
    /// lowercase OKF v0.3 trust tier names.
    pub fn parse(raw: &str) -> Result<Self, FindQueryError> {
        match raw {
            "unverified" => Ok(Self::Unverified),
            "machine-confirmed" => Ok(Self::MachineConfirmed),
            "human-reviewed" => Ok(Self::HumanReviewed),
            _ => Err(FindQueryError::InvalidTrustTier {
                value: raw.to_owned(),
            }),
        }
    }

    /// Returns the canonical lowercase OKF v0.3 trust tier label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::MachineConfirmed => "machine-confirmed",
            Self::HumanReviewed => "human-reviewed",
        }
    }
}

impl fmt::Display for TrustTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TrustTier {
    type Err = FindQueryError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Specific structural reason a `--where <field=value>` predicate is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WhereErrorKind {
    /// The argument did not contain an `=` delimiter.
    MissingEquals,
    /// The `<field>` portion before the first `=` was empty.
    EmptyField,
    /// A dot-separated key segment in `<field>` was empty (for example `.a`, `a.`, or `a..b`).
    EmptyPathSegment,
}

/// Typed validation errors returned when constructing a [`FindQuery`] or its predicates
/// (`docs/behaviors/find.md`, `REQ-FIND-06`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindQueryError {
    /// A `--where` argument was missing `=`, had an empty field key, or had an empty
    /// dot-separated path segment.
    InvalidWhere {
        /// Original raw `--where` argument.
        argument: String,
        /// Specific structural violation.
        kind: WhereErrorKind,
    },
    /// `--regex` was enabled without a `--match` pattern.
    RegexWithoutMatch,
    /// A `--match --regex` pattern failed regular expression compilation.
    InvalidRegex {
        /// Original raw `--match` pattern.
        pattern: String,
        /// Underlying regular expression compilation error message.
        message: String,
    },
    /// A `--trust` argument was not `unverified`, `machine-confirmed`, or `human-reviewed`.
    InvalidTrustTier {
        /// Original raw `--trust` value.
        value: String,
    },
}

impl fmt::Display for FindQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWhere {
                argument,
                kind: WhereErrorKind::MissingEquals,
            } => write!(
                f,
                "invalid --where argument '{argument}': expected <field=value> containing '='"
            ),
            Self::InvalidWhere {
                argument,
                kind: WhereErrorKind::EmptyField,
            } => write!(
                f,
                "invalid --where argument '{argument}': field name before '=' must not be empty"
            ),
            Self::InvalidWhere {
                argument,
                kind: WhereErrorKind::EmptyPathSegment,
            } => write!(
                f,
                "invalid --where argument '{argument}': dot-separated field path must not contain empty segments"
            ),
            Self::RegexWithoutMatch => {
                f.write_str("invalid --regex option: --regex requires --match <pattern>")
            }
            Self::InvalidRegex { pattern, message } => {
                write!(f, "invalid --match --regex pattern '{pattern}': {message}")
            }
            Self::InvalidTrustTier { value } => write!(
                f,
                "invalid --trust value '{value}': expected one of 'unverified', 'machine-confirmed', or 'human-reviewed'"
            ),
        }
    }
}

impl Error for FindQueryError {}

/// Validated `--where <field=value>` frontmatter field predicate (`docs/behaviors/find.md`).
///
/// Splits on the first `=`, resolves top-level and dot-separated nested mapping keys (including
/// `x-*` extension keys), and matches non-empty scalar values (or non-empty lists containing a
/// matching scalar element) against `<value>` using canonical YAML 1.2 string representations.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WherePredicate {
    field: String,
    value: String,
}

impl WherePredicate {
    /// Parses a raw `--where` `<field=value>` string by splitting on the first `=`.
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError::InvalidWhere`] if `raw` contains no `=`, has an empty `<field>`,
    /// or contains an empty dot-separated segment in `<field>`.
    pub fn parse(raw: &str) -> Result<Self, FindQueryError> {
        let Some((field, value)) = raw.split_once('=') else {
            return Err(FindQueryError::InvalidWhere {
                argument: raw.to_owned(),
                kind: WhereErrorKind::MissingEquals,
            });
        };
        validate_where_field(field, raw)?;
        Ok(Self {
            field: field.to_owned(),
            value: value.to_owned(),
        })
    }

    /// Constructs a validated [`WherePredicate`] from separate `field` path and `value` strings.
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError::InvalidWhere`] if `field` is empty or contains an empty
    /// dot-separated path segment.
    pub fn new(field: impl Into<String>, value: impl Into<String>) -> Result<Self, FindQueryError> {
        let field = field.into();
        let value = value.into();
        let argument = format!("{field}={value}");
        validate_where_field(&field, &argument)?;
        Ok(Self { field, value })
    }

    /// Returns the validated top-level or dot-separated frontmatter key path.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// Returns the expected canonical scalar value string.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Evaluates this predicate against raw parsed concept frontmatter (`docs/behaviors/find.md`).
    ///
    /// Does not apply the `--status` absent-defaults-to-`stable` rule.
    #[must_use]
    pub fn matches_frontmatter(&self, frontmatter: &YamlMapping) -> bool {
        let Some(target) = resolve_dot_path(frontmatter, &self.field) else {
            return false;
        };
        matches_where_value(target, &self.value)
    }
}

impl fmt::Display for WherePredicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.field, self.value)
    }
}

impl FromStr for WherePredicate {
    type Err = FindQueryError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Validated `--match <pattern> [--regex]` content search pattern (`docs/behaviors/find.md`).
///
/// Searches a concept's `title`, `description`, and Markdown body independently.
#[derive(Debug, Clone)]
pub enum MatchPattern {
    /// Case-insensitive substring pattern (`--match <pattern>` without `--regex`).
    Substring(String),
    /// Compiled regular expression pattern (`--match <pattern> --regex`).
    Regex(Regex),
}

impl MatchPattern {
    /// Constructs a case-insensitive substring match pattern.
    #[must_use]
    pub fn substring(pattern: impl Into<String>) -> Self {
        Self::Substring(pattern.into())
    }

    /// Compiles a regular expression match pattern.
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError::InvalidRegex`] if `pattern` is not a valid regular expression.
    pub fn regex(pattern: &str) -> Result<Self, FindQueryError> {
        Regex::new(pattern)
            .map(Self::Regex)
            .map_err(|err| FindQueryError::InvalidRegex {
                pattern: pattern.to_owned(),
                message: err.to_string(),
            })
    }

    /// Constructs an optional [`MatchPattern`] from raw `--match` and `--regex` inputs.
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError::RegexWithoutMatch`] if `use_regex` is `true` while `pattern` is
    /// `None`, or [`FindQueryError::InvalidRegex`] if `use_regex` is `true` and regex compilation
    /// fails.
    pub fn from_parts(
        pattern: Option<&str>,
        use_regex: bool,
    ) -> Result<Option<Self>, FindQueryError> {
        match (pattern, use_regex) {
            (None, false) => Ok(None),
            (None, true) => Err(FindQueryError::RegexWithoutMatch),
            (Some(raw), false) => Ok(Some(Self::substring(raw))),
            (Some(raw), true) => Self::regex(raw).map(Some),
        }
    }

    /// Returns the original pattern text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Substring(pattern) => pattern.as_str(),
            Self::Regex(regex) => regex.as_str(),
        }
    }

    /// Returns `true` when this pattern uses regular-expression matching.
    #[must_use]
    pub const fn is_regex(&self) -> bool {
        matches!(self, Self::Regex(_))
    }

    /// Returns `true` when this pattern matches `text`.
    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Substring(pattern) => text.to_lowercase().contains(&pattern.to_lowercase()),
            Self::Regex(regex) => regex.is_match(text),
        }
    }
}

impl PartialEq for MatchPattern {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Substring(a), Self::Substring(b)) => a == b,
            (Self::Regex(a), Self::Regex(b)) => a.as_str() == b.as_str(),
            _ => false,
        }
    }
}

impl Eq for MatchPattern {}

/// Unvalidated raw filter inputs for constructing a [`FindQuery`] via [`FindQuery::from_raw`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawFindQuery {
    /// Raw `--tag` values (AND across repeated values).
    pub tags: Vec<String>,
    /// Raw `--type` values (OR across repeated values).
    pub types: Vec<String>,
    /// Raw `--where` `<field=value>` strings (AND across repeated values).
    pub where_predicates: Vec<String>,
    /// Raw `--match` pattern string, if given.
    pub match_pattern: Option<String>,
    /// Whether `--regex` was enabled.
    pub use_regex: bool,
    /// Raw `--status` values (OR across repeated values).
    pub statuses: Vec<String>,
    /// Raw `--trust` tier string, if given.
    pub trust: Option<String>,
    /// Whether `--stale` was enabled.
    pub stale: bool,
}

/// Validated concept filtering query evaluated by [`find_concepts`] (`docs/behaviors/find.md`).
///
/// Different filter kinds combine with logical AND. Repeated `tags` and `where_predicates`
/// combine with AND; repeated `types` and `statuses` combine with OR.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindQuery {
    /// Required tags (`--tag`, AND across entries).
    pub tags: Vec<String>,
    /// Allowed concept types (`--type`, OR across entries; empty matches any concept type).
    pub types: Vec<String>,
    /// Required frontmatter predicates (`--where`, AND across entries).
    pub where_predicates: Vec<WherePredicate>,
    /// Optional content pattern (`--match` / `--regex`).
    pub match_pattern: Option<MatchPattern>,
    /// Allowed effective lifecycle statuses (`--status`, OR across entries; empty matches any
    /// effective status).
    pub statuses: Vec<String>,
    /// Optional computed trust tier filter (`--trust`).
    pub trust: Option<TrustTier>,
    /// When `true`, matches only stale concepts (`--stale`).
    pub stale: bool,
}

impl FindQuery {
    /// Creates an unfiltered [`FindQuery`] that matches every concept in a bundle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates raw filter inputs and constructs a typed [`FindQuery`].
    ///
    /// # Errors
    ///
    /// Returns [`FindQueryError`] if any `--where` argument is malformed, `--regex` is set
    /// without `--match`, `--match --regex` has invalid regex syntax, or `--trust` is not a valid
    /// OKF v0.3 trust tier.
    pub fn from_raw(raw: RawFindQuery) -> Result<Self, FindQueryError> {
        let mut where_predicates = Vec::with_capacity(raw.where_predicates.len());
        for predicate in &raw.where_predicates {
            where_predicates.push(WherePredicate::parse(predicate)?);
        }

        let match_pattern = MatchPattern::from_parts(raw.match_pattern.as_deref(), raw.use_regex)?;
        let trust = match raw.trust.as_deref() {
            Some(tier) => Some(TrustTier::parse(tier)?),
            None => None,
        };

        Ok(Self {
            tags: raw.tags,
            types: raw.types,
            where_predicates,
            match_pattern,
            statuses: raw.statuses,
            trust,
            stale: raw.stale,
        })
    }

    /// Appends a required tag (`--tag`, combined with AND).
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Appends an allowed concept type (`--type`, combined with OR).
    #[must_use]
    pub fn with_type(mut self, concept_type: impl Into<String>) -> Self {
        self.types.push(concept_type.into());
        self
    }

    /// Appends a validated frontmatter predicate (`--where`, combined with AND).
    #[must_use]
    pub fn with_where(mut self, predicate: WherePredicate) -> Self {
        self.where_predicates.push(predicate);
        self
    }

    /// Sets the content search pattern (`--match` / `--regex`).
    #[must_use]
    pub fn with_match(mut self, pattern: MatchPattern) -> Self {
        self.match_pattern = Some(pattern);
        self
    }

    /// Appends an allowed effective lifecycle status filter (`--status`, combined with OR).
    #[must_use]
    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.statuses.push(status.into());
        self
    }

    /// Sets the computed trust tier filter (`--trust`).
    #[must_use]
    pub const fn with_trust(mut self, trust: TrustTier) -> Self {
        self.trust = Some(trust);
        self
    }

    /// Enables or disables staleness filtering (`--stale`).
    #[must_use]
    pub const fn with_stale(mut self, stale: bool) -> Self {
        self.stale = stale;
        self
    }
}

impl TryFrom<RawFindQuery> for FindQuery {
    type Error = FindQueryError;

    fn try_from(raw: RawFindQuery) -> Result<Self, Self::Error> {
        Self::from_raw(raw)
    }
}

/// Computes the effective lifecycle status of a concept per OKF v0.3 Section 5.4 and Section 11.2.
///
/// - Absent, `null`, empty string `""`, or empty list `[]` `status` defaults to `Some("stable")`.
/// - Any non-empty string `status` (including unknown values outside `draft`, `stable`,
///   `deprecated`) retains its raw value as `Some(raw)`.
/// - A non-absent, non-string `status` value (for example an integer, boolean, mapping, or
///   non-empty list) does not default to `stable` and returns `None`.
#[must_use]
pub fn effective_status(frontmatter: &YamlMapping) -> Option<&str> {
    let Some(value) = frontmatter.get("status") else {
        return Some("stable");
    };
    if value.is_absent() {
        return Some("stable");
    }
    match value {
        YamlValue::String(status) => Some(status.as_str()),
        _ => None,
    }
}

/// Computes the OKF v0.3 trust tier of a concept solely from current verification events
/// (`SPEC.md` Section 5, Section 5.2, Section 5.3, Section 7, Section 11.2).
///
/// - Accepts `verified` as either a sequence of event mappings or a bare `{ by, at }` mapping.
/// - Ignores events missing a non-empty `by` string or a valid RFC 3339 `at` timestamp.
/// - When `generated` is absent or `generated.at` is absent, `null`, empty string, or empty list,
///   all valid verification events are current.
/// - When `generated.at` is a valid RFC 3339 timestamp, a valid event is current iff
///   `verified[].at >= generated.at` (comparing UTC instants).
/// - When `generated.at` is present and unparseable as RFC 3339, no verification event is current
///   and [`TrustTier::Unverified`] is returned.
/// - Only `human:<id>` (non-empty `<id>`) grants [`TrustTier::HumanReviewed`]; non-`human:`
///   actors grant [`TrustTier::MachineConfirmed`].
#[must_use]
pub fn compute_trust_tier(frontmatter: &YamlMapping) -> TrustTier {
    let cutoff = match resolve_generated_at_cutoff(frontmatter) {
        GeneratedAtCutoff::Unparseable => return TrustTier::Unverified,
        other => other,
    };

    let Some(verified) = frontmatter.get("verified") else {
        return TrustTier::Unverified;
    };
    if verified.is_absent() {
        return TrustTier::Unverified;
    }

    match verified {
        YamlValue::Mapping(entry) => evaluate_verified_entry(entry, cutoff),
        YamlValue::Sequence(items) => {
            let mut tier = TrustTier::Unverified;
            for item in items {
                if let YamlValue::Mapping(entry) = item {
                    tier = tier.max(evaluate_verified_entry(entry, cutoff));
                    if tier == TrustTier::HumanReviewed {
                        break;
                    }
                }
            }
            tier
        }
        _ => TrustTier::Unverified,
    }
}

/// Determines whether a concept is stale at the explicit UTC instant `now`
/// (`SPEC.md` Section 5, Section 5.5, Section 11.2; `docs/behaviors/find.md`).
///
/// - Absent, `null`, empty string `""`, or empty list `[]` `stale_after` is not stale (`false`).
/// - A valid RFC 3339 `stale_after` (`date-time` with timezone offset or `full-date` `YYYY-MM-DD`
///   interpreted as UTC `00:00:00Z`) is stale iff `now >= stale_after`.
/// - A present and unparseable/malformed `stale_after` is always treated as stale (`true`), never
///   as fresh.
#[must_use]
pub fn is_concept_stale(frontmatter: &YamlMapping, now: UtcTimestamp) -> bool {
    let Some(value) = frontmatter.get("stale_after") else {
        return false;
    };
    if value.is_absent() {
        return false;
    }

    match extract_yaml_timestamp(value) {
        Some(stale_after) => now >= stale_after,
        None => true,
    }
}

/// Distinct concept `type` value and its matching concept count produced for `--list-types`
/// (`docs/behaviors/find.md`, `REQ-FIND-08`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeCount {
    /// Exact concept `type` string as written in concept frontmatter.
    pub concept_type: String,
    /// Number of matching concepts having `concept_type`.
    pub count: usize,
}

/// Filter value passed to `okfq find` (`--type`, `--status`, or `--trust`) that occurs on zero
/// concepts in the bundle (`docs/behaviors/find.md`, `REQ-FIND-09`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AbsentFilterValue {
    /// A `--type <value>` that occurs on zero concepts in the bundle.
    Type(String),
    /// A `--status <value>` matching no concept's effective status in the bundle.
    Status(String),
    /// A valid `--trust <tier>` matching no concept's computed trust tier in the bundle.
    Trust(TrustTier),
}

/// Complete pure-core result of evaluating a [`FindQuery`] against a [`BundleSnapshot`]
/// (`docs/behaviors/find.md`).
///
/// Captures matching bundle-relative concept paths (sorted lexicographically ascending by Unicode
/// code point), distinct concept `type` counts among the matching concepts (sorted
/// lexicographically ascending by Unicode code point), and any `--type`, `--status`, or `--trust`
/// filter values that occur on zero concepts anywhere in the bundle (independent of other filters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindReport {
    /// Matching bundle-relative concept paths, sorted ascending by Unicode code point.
    pub paths: Vec<String>,
    /// Distinct concept `type` values and counts among matching concepts, sorted ascending by
    /// Unicode code point.
    pub type_counts: Vec<TypeCount>,
    /// Requested `--type` and `--status` (deduplicated, in argument order), and `--trust` filter
    /// values that occur on zero concepts in the bundle.
    pub absent_filter_values: Vec<AbsentFilterValue>,
}

/// Evaluates `query` against all concepts in `snapshot` at the explicit UTC instant `now`,
/// returning matching bundle-relative paths, matching distinct concept `type` counts, and any
/// `--type`, `--status`, or `--trust` filter values that occur on zero concepts in the bundle
/// (`docs/behaviors/find.md`, `SPEC.md` Sections 3.1, 3.2, 4, 5, 7, 11.2).
///
/// Reserved filenames (`index.md`, `log.md`), dot-paths, non-`.md` assets, external-target
/// symbolic links, non-concept `.md` files (no frontmatter or missing/empty `type`), and `.md`
/// files with malformed frontmatter (unclosed `---`, invalid YAML 1.2, duplicate keys, or
/// non-mapping root) are skipped cleanly without panicking and never contribute to counts or
/// filter-value presence.
#[must_use]
pub fn evaluate_find(
    snapshot: &BundleSnapshot,
    query: &FindQuery,
    now: UtcTimestamp,
) -> FindReport {
    let prepared_match = query.match_pattern.as_ref().map(PreparedMatch::new);
    let mut paths = Vec::new();
    let mut matched_type_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_requested_types: BTreeSet<String> = BTreeSet::new();
    let mut seen_requested_statuses: BTreeSet<String> = BTreeSet::new();
    let mut saw_requested_trust = false;

    visit_concepts(snapshot, |path, frontmatter, body, concept_type| {
        if !query.types.is_empty()
            && !seen_requested_types.contains(concept_type)
            && query.types.iter().any(|wanted| wanted == concept_type)
        {
            seen_requested_types.insert(concept_type.to_owned());
        }
        if let Some(status) = effective_status(frontmatter)
            && !seen_requested_statuses.contains(status)
            && query.statuses.iter().any(|wanted| wanted == status)
        {
            seen_requested_statuses.insert(status.to_owned());
        }
        if let Some(wanted_trust) = query.trust
            && !saw_requested_trust
            && compute_trust_tier(frontmatter) == wanted_trust
        {
            saw_requested_trust = true;
        }

        if concept_matches(frontmatter, body, query, prepared_match.as_ref(), now) {
            paths.push(path.to_owned());
            *matched_type_counts
                .entry(concept_type.to_owned())
                .or_insert(0) += 1;
        }
    });

    let type_counts = matched_type_counts
        .into_iter()
        .map(|(concept_type, count)| TypeCount {
            concept_type,
            count,
        })
        .collect();

    let mut absent_filter_values = Vec::new();
    let mut emitted_absent_types: BTreeSet<&str> = BTreeSet::new();
    for wanted_type in &query.types {
        if !seen_requested_types.contains(wanted_type.as_str())
            && emitted_absent_types.insert(wanted_type.as_str())
        {
            absent_filter_values.push(AbsentFilterValue::Type(wanted_type.clone()));
        }
    }
    let mut emitted_absent_statuses: BTreeSet<&str> = BTreeSet::new();
    for wanted_status in &query.statuses {
        if !seen_requested_statuses.contains(wanted_status.as_str())
            && emitted_absent_statuses.insert(wanted_status.as_str())
        {
            absent_filter_values.push(AbsentFilterValue::Status(wanted_status.clone()));
        }
    }
    if let Some(wanted_trust) = query.trust
        && !saw_requested_trust
    {
        absent_filter_values.push(AbsentFilterValue::Trust(wanted_trust));
    }

    FindReport {
        paths,
        type_counts,
        absent_filter_values,
    }
}

/// Evaluates `query` against all concepts in `snapshot` at the explicit UTC instant `now` and
/// returns the distinct concept `type` values and counts among the matched concepts, sorted
/// lexicographically ascending by Unicode code point (`docs/behaviors/find.md`, `REQ-FIND-08`).
#[must_use]
pub fn list_concept_types(
    snapshot: &BundleSnapshot,
    query: &FindQuery,
    now: UtcTimestamp,
) -> Vec<TypeCount> {
    evaluate_find(snapshot, query, now).type_counts
}

/// Evaluates `query` against all concepts in `snapshot` at the explicit UTC instant `now` and
/// returns matching bundle-relative file paths sorted lexicographically ascending by Unicode code
/// point (`docs/behaviors/find.md`, `SPEC.md` Sections 3.1, 3.2, 4, 5, 7, 11.2).
///
/// Reserved filenames (`index.md`, `log.md`), dot-paths, non-`.md` assets, external-target
/// symbolic links, non-concept `.md` files (no frontmatter or missing/empty `type`), and `.md`
/// files with malformed frontmatter (unclosed `---`, invalid YAML 1.2, duplicate keys, or
/// non-mapping root) are skipped cleanly without panicking.
#[must_use]
pub fn find_concepts(
    snapshot: &BundleSnapshot,
    query: &FindQuery,
    now: UtcTimestamp,
) -> Vec<String> {
    let prepared_match = query.match_pattern.as_ref().map(PreparedMatch::new);
    let mut matches = Vec::new();

    visit_concepts(snapshot, |path, frontmatter, body, _concept_type| {
        if concept_matches(frontmatter, body, query, prepared_match.as_ref(), now) {
            matches.push(path.to_owned());
        }
    });

    matches
}

fn visit_concepts<F>(snapshot: &BundleSnapshot, mut visitor: F)
where
    F: FnMut(&str, &YamlMapping, &str, &str),
{
    // `BundleSnapshot::markdown_files()` is a `BTreeMap<String, String>`, so iteration order is
    // deterministic and strictly ascending lexicographically by UTF-8 / Unicode scalar value.
    for (path, content) in snapshot.markdown_files() {
        if !is_markdown_path(path)
            || has_dot_path_segment(path)
            || is_reserved_filename(path)
            || snapshot.resolves_through_external_symlink(path)
        {
            continue;
        }

        let (frontmatter, body) = match parse_frontmatter(content) {
            Ok(Some((mapping, body))) => (mapping, body),
            Ok(None) => continue,
            Err(
                FrontmatterError::UnclosedDelimiter
                | FrontmatterError::DuplicateKey { .. }
                | FrontmatterError::InvalidYaml { .. }
                | FrontmatterError::NotAMapping,
            ) => {
                // Per OKF v0.3 Section 3.2 / Section 11.2 and docs/behaviors/find.md, `.md` files
                // with malformed frontmatter are skipped cleanly without panicking or failing.
                continue;
            }
        };

        if !is_concept_frontmatter(&frontmatter) {
            continue;
        }

        let Some(concept_type) = frontmatter.get_str("type") else {
            continue;
        };

        visitor(path, &frontmatter, body, concept_type);
    }
}

enum PreparedMatch<'a> {
    Substring { lowercase: String },
    Regex(&'a Regex),
}

impl<'a> PreparedMatch<'a> {
    fn new(pattern: &'a MatchPattern) -> Self {
        match pattern {
            MatchPattern::Substring(raw) => Self::Substring {
                lowercase: raw.to_lowercase(),
            },
            MatchPattern::Regex(regex) => Self::Regex(regex),
        }
    }

    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Substring { lowercase } => text.to_lowercase().contains(lowercase.as_str()),
            Self::Regex(regex) => regex.is_match(text),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GeneratedAtCutoff {
    NoCutoff,
    AtOrAfter(UtcTimestamp),
    Unparseable,
}

fn concept_matches(
    frontmatter: &YamlMapping,
    body: &str,
    query: &FindQuery,
    prepared_match: Option<&PreparedMatch<'_>>,
    now: UtcTimestamp,
) -> bool {
    if !matches_types(frontmatter, &query.types) {
        return false;
    }
    if !matches_tags(frontmatter, &query.tags) {
        return false;
    }
    if !query
        .where_predicates
        .iter()
        .all(|predicate| predicate.matches_frontmatter(frontmatter))
    {
        return false;
    }
    if !matches_statuses(frontmatter, &query.statuses) {
        return false;
    }
    if let Some(expected_trust) = query.trust
        && compute_trust_tier(frontmatter) != expected_trust
    {
        return false;
    }
    if query.stale && !is_concept_stale(frontmatter, now) {
        return false;
    }
    if let Some(pattern) = prepared_match
        && !matches_content(frontmatter, body, pattern)
    {
        return false;
    }
    true
}

fn matches_types(frontmatter: &YamlMapping, allowed_types: &[String]) -> bool {
    if allowed_types.is_empty() {
        return true;
    }
    let Some(concept_type) = frontmatter.get_str("type") else {
        return false;
    };
    allowed_types.iter().any(|wanted| wanted == concept_type)
}

fn matches_statuses(frontmatter: &YamlMapping, allowed_statuses: &[String]) -> bool {
    if allowed_statuses.is_empty() {
        return true;
    }
    let Some(status) = effective_status(frontmatter) else {
        return false;
    };
    allowed_statuses.iter().any(|wanted| wanted == status)
}

fn matches_tags(frontmatter: &YamlMapping, required_tags: &[String]) -> bool {
    if required_tags.is_empty() {
        return true;
    }
    let Some(value) = frontmatter.get("tags") else {
        return false;
    };
    if value.is_absent() {
        return false;
    }

    match value {
        // OKF v0.3 Section 11.2: a single scalar `tags` value is a one-item list and is never
        // split at commas.
        YamlValue::String(single_tag) => required_tags.iter().all(|wanted| wanted == single_tag),
        YamlValue::Sequence(items) => required_tags.iter().all(|wanted| {
            items.iter().any(
                |item| matches!(item, YamlValue::String(tag) if !tag.is_empty() && tag == wanted),
            )
        }),
        _ => false,
    }
}

fn matches_content(frontmatter: &YamlMapping, body: &str, pattern: &PreparedMatch<'_>) -> bool {
    if let Some(title) = frontmatter.get_non_empty_str("title")
        && pattern.is_match(title)
    {
        return true;
    }
    if let Some(description) = frontmatter.get_non_empty_str("description")
        && pattern.is_match(description)
    {
        return true;
    }
    pattern.is_match(body)
}

fn validate_where_field(field: &str, raw_argument: &str) -> Result<(), FindQueryError> {
    if field.is_empty() {
        return Err(FindQueryError::InvalidWhere {
            argument: raw_argument.to_owned(),
            kind: WhereErrorKind::EmptyField,
        });
    }
    if field.split('.').any(str::is_empty) {
        return Err(FindQueryError::InvalidWhere {
            argument: raw_argument.to_owned(),
            kind: WhereErrorKind::EmptyPathSegment,
        });
    }
    Ok(())
}

fn resolve_dot_path<'a>(frontmatter: &'a YamlMapping, field: &str) -> Option<&'a YamlValue> {
    let mut segments = field.split('.');
    let first = segments.next()?;
    let mut current = frontmatter.get(first)?;

    for segment in segments {
        let YamlValue::Mapping(next_mapping) = current else {
            return None;
        };
        current = next_mapping.get(segment)?;
    }

    Some(current)
}

fn matches_where_value(value: &YamlValue, expected: &str) -> bool {
    match value {
        YamlValue::Sequence(items) => {
            !items.is_empty() && items.iter().any(|item| scalar_matches(item, expected))
        }
        other => scalar_matches(other, expected),
    }
}

fn scalar_matches(value: &YamlValue, expected: &str) -> bool {
    match value {
        YamlValue::Null | YamlValue::Sequence(_) | YamlValue::Mapping(_) => false,
        YamlValue::String(text) => !text.is_empty() && text == expected,
        YamlValue::Bool(true) => expected == "true",
        YamlValue::Bool(false) => expected == "false",
        YamlValue::Integer(number) => number.to_string() == expected,
        YamlValue::Float(number) => {
            let mut rendered = String::new();
            emit_float(&mut rendered, *number);
            rendered == expected
        }
        YamlValue::Tagged { .. } => value
            .as_timestamp_str()
            .is_some_and(|text| !text.is_empty() && text == expected),
    }
}

fn resolve_generated_at_cutoff(frontmatter: &YamlMapping) -> GeneratedAtCutoff {
    let Some(generated) = frontmatter.get("generated") else {
        return GeneratedAtCutoff::NoCutoff;
    };
    if generated.is_absent() {
        return GeneratedAtCutoff::NoCutoff;
    }
    let YamlValue::Mapping(generated_map) = generated else {
        return GeneratedAtCutoff::NoCutoff;
    };
    let Some(at_value) = generated_map.get("at") else {
        return GeneratedAtCutoff::NoCutoff;
    };
    if at_value.is_absent() {
        return GeneratedAtCutoff::NoCutoff;
    }
    match extract_yaml_timestamp(at_value) {
        Some(timestamp) => GeneratedAtCutoff::AtOrAfter(timestamp),
        None => GeneratedAtCutoff::Unparseable,
    }
}

fn evaluate_verified_entry(entry: &YamlMapping, cutoff: GeneratedAtCutoff) -> TrustTier {
    let Some(by) = entry.get_str("by").filter(|value| !value.trim().is_empty()) else {
        return TrustTier::Unverified;
    };
    let Some(at_value) = entry.get("at") else {
        return TrustTier::Unverified;
    };
    if at_value.is_absent() {
        return TrustTier::Unverified;
    }
    let Some(verified_at) = extract_yaml_timestamp(at_value) else {
        return TrustTier::Unverified;
    };

    let is_current = match cutoff {
        GeneratedAtCutoff::NoCutoff => true,
        GeneratedAtCutoff::AtOrAfter(generated_at) => verified_at >= generated_at,
        GeneratedAtCutoff::Unparseable => false,
    };
    if !is_current {
        return TrustTier::Unverified;
    }

    classify_actor_trust(by)
}

fn classify_actor_trust(actor: &str) -> TrustTier {
    if let Some(human_id) = actor.strip_prefix("human:") {
        if human_id.trim().is_empty() {
            // `human:` without a non-empty `<id>` neither grants `human-reviewed` nor represents
            // a non-`human:` machine confirmation (`docs/behaviors/find.md`, `SPEC.md` Section 7).
            TrustTier::Unverified
        } else {
            TrustTier::HumanReviewed
        }
    } else {
        TrustTier::MachineConfirmed
    }
}

fn extract_yaml_timestamp(value: &YamlValue) -> Option<UtcTimestamp> {
    value.as_timestamp_str().and_then(parse_okf_timestamp)
}

#[cfg(test)]
mod tests {
    use super::{
        AbsentFilterValue, FindQuery, FindQueryError, FindReport, MatchPattern, RawFindQuery,
        TrustTier, TypeCount, WhereErrorKind, WherePredicate, compute_trust_tier, effective_status,
        evaluate_find, find_concepts, is_concept_stale, list_concept_types,
    };
    use crate::core::bundle::BundleSnapshot;
    use crate::core::frontmatter::parse_frontmatter_yaml;
    use crate::core::timestamp::UtcTimestamp;

    fn utc(text: &str) -> UtcTimestamp {
        UtcTimestamp::parse(text).expect("valid test UTC timestamp")
    }

    fn default_now() -> UtcTimestamp {
        utc("2026-06-30T12:00:00Z")
    }

    #[test]
    fn unfiltered_lists_only_valid_concepts_and_skips_reserved_non_concept_and_malformed_files() {
        let empty = BundleSnapshot::new();
        assert!(find_concepts(&empty, &FindQuery::new(), default_now()).is_empty());

        let mut bundle = BundleSnapshot::new();
        // Valid concepts (including case-distinct Index.md and LOG.md, which are NOT reserved).
        bundle.insert_markdown(
            "concepts/alpha.md",
            "---\ntype: Concept\ntitle: Alpha\n---\n\n# Alpha\n",
        );
        bundle.insert_markdown(
            "concepts/crlf.md",
            "---\r\ntype: Concept\r\ntitle: CRLF\r\n---\r\n\r\n# CRLF\r\n",
        );
        bundle.insert_markdown("Index.md", "---\ntype: Concept\n---\n\n# Uppercase Index\n");
        bundle.insert_markdown("sub/LOG.md", "---\ntype: Concept\n---\n\n# Uppercase Log\n");

        // Reserved files with concept-like frontmatter MUST be skipped.
        bundle.insert_markdown(
            "index.md",
            "---\ntype: Concept\ntags: [match]\n---\n\n# Root Index\n",
        );
        bundle.insert_markdown(
            "sub/index.md",
            "---\ntype: Concept\ntags: [match]\n---\n\n# Sub Index\n",
        );
        bundle.insert_markdown(
            "log.md",
            "---\ntype: Concept\ntags: [match]\n---\n\n# Root Log\n",
        );
        bundle.insert_markdown(
            "sub/log.md",
            "---\ntype: Concept\ntags: [match]\n---\n\n# Sub Log\n",
        );

        // Non-concept `.md` files (no frontmatter, absent/null/empty/blank/non-string type).
        bundle.insert_markdown("README.md", "# Readme without frontmatter\n");
        bundle.insert_markdown("notes/no-type.md", "---\ntitle: Just Notes\n---\nBody\n");
        bundle.insert_markdown("notes/null-type.md", "---\ntype: null\n---\nBody\n");
        bundle.insert_markdown("notes/empty-type.md", "---\ntype: \"\"\n---\nBody\n");
        bundle.insert_markdown("notes/blank-type.md", "---\ntype: \"   \"\n---\nBody\n");
        bundle.insert_markdown("notes/list-type.md", "---\ntype: []\n---\nBody\n");
        bundle.insert_markdown("notes/int-type.md", "---\ntype: 42\n---\nBody\n");
        bundle.insert_markdown("notes/bool-type.md", "---\ntype: true\n---\nBody\n");

        // Malformed frontmatter `.md` files MUST be skipped cleanly without panicking.
        bundle.insert_markdown(
            "broken/unclosed.md",
            "---\ntype: Concept\ntags: [match]\n# Missing closing delimiter\n",
        );
        bundle.insert_markdown(
            "broken/invalid-yaml.md",
            "---\ntype: [unclosed\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/duplicate-key.md",
            "---\ntype: Concept\ntype: Duplicate\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/nested-duplicate-key.md",
            "---\ntype: Concept\ngenerated:\n  by: a\n  by: b\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/non-mapping-seq.md",
            "---\n- item1\n- item2\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/non-mapping-scalar.md",
            "---\njust text\n---\nBody\n",
        );
        bundle.insert_markdown("broken/empty-fm.md", "---\n---\nBody\n");
        bundle.insert_markdown(
            "broken/multi-doc.md",
            "---\ntype: A\n...\ntype: B\n---\nBody\n",
        );
        bundle.insert_markdown(
            "broken/bad-alias.md",
            "---\ntype: Concept\nbad: *missing\n---\nBody\n",
        );

        // Non-`.md` assets, dot-paths, and external symlinks MUST be skipped.
        bundle.insert_file("assets/diagram.png");
        bundle.insert_markdown("assets/CONCEPT.MD", "---\ntype: Concept\n---\n");
        bundle.insert_markdown("assets/notes.txt", "---\ntype: Concept\n---\n");
        bundle.insert_markdown(".hidden/concept.md", "---\ntype: Concept\n---\n");
        bundle.insert_markdown("concepts/.secret.md", "---\ntype: Concept\n---\n");
        bundle.insert_external_symlink("external.md");

        assert_eq!(
            find_concepts(&bundle, &FindQuery::new(), default_now()),
            vec![
                "Index.md",
                "concepts/alpha.md",
                "concepts/crlf.md",
                "sub/LOG.md",
            ]
        );
    }

    #[test]
    fn tag_filter_supports_single_multiple_and_scalar_without_comma_splitting() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "a.md",
            "---\ntype: Concept\ntags:\n  - marketing\n  - growth\n---\n",
        );
        bundle.insert_markdown("b.md", "---\ntype: Concept\ntags: marketing\n---\n");
        bundle.insert_markdown(
            "c.md",
            "---\ntype: Concept\ntags: \"marketing, growth\"\n---\n",
        );
        bundle.insert_markdown("d.md", "---\ntype: Concept\ntags: Marketing\n---\n");
        bundle.insert_markdown("e.md", "---\ntype: Concept\ntags: null\n---\n");
        bundle.insert_markdown("f.md", "---\ntype: Concept\ntags: \"\"\n---\n");
        bundle.insert_markdown("g.md", "---\ntype: Concept\ntags: []\n---\n");
        bundle.insert_markdown("h.md", "---\ntype: Concept\n---\n");
        bundle.insert_markdown("i.md", "---\ntype: Concept\ntags: 42\n---\n");
        bundle.insert_markdown(
            "j.md",
            "---\ntype: Concept\ntags: [marketing, \"\", null]\n---\n",
        );

        // Single tag matches both list and scalar `tags`, case-sensitively, without comma split.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_tag("marketing"),
                default_now()
            ),
            vec!["a.md", "b.md", "j.md"]
        );

        // Multiple --tag flags combine with AND.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_tag("marketing").with_tag("growth"),
                default_now(),
            ),
            vec!["a.md"]
        );

        // Scalar with comma is matched as a single literal tag, never split.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_tag("marketing, growth"),
                default_now(),
            ),
            vec!["c.md"]
        );

        // Case-sensitive matching.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_tag("Marketing"),
                default_now()
            ),
            vec!["d.md"]
        );

        // Empty tag never matches null/empty-string/empty-list tags.
        assert!(find_concepts(&bundle, &FindQuery::new().with_tag(""), default_now()).is_empty());

        // Non-matching tag returns empty.
        assert!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_tag("retired"),
                default_now()
            )
            .is_empty()
        );
    }

    #[test]
    fn type_filter_supports_known_unknown_and_multiple_or() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("a.md", "---\ntype: Behavior\n---\n");
        bundle.insert_markdown("b.md", "---\ntype: Rule\n---\n");
        bundle.insert_markdown("c.md", "---\ntype: CustomMetric\n---\n");
        bundle.insert_markdown("d.md", "---\ntype: behavior\n---\n");

        // Single known type (case-sensitive).
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_type("Behavior"),
                default_now()
            ),
            vec!["a.md"]
        );

        // Single unknown type accepted and matched verbatim.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_type("CustomMetric"),
                default_now(),
            ),
            vec!["c.md"]
        );

        // Repeated --type flags combine with OR.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new()
                    .with_type("Behavior")
                    .with_type("CustomMetric"),
                default_now(),
            ),
            vec!["a.md", "c.md"]
        );

        // Non-matching type yields zero results.
        assert!(
            find_concepts(&bundle, &FindQuery::new().with_type("Actor"), default_now()).is_empty()
        );
    }

    #[test]
    fn where_predicate_parsing_and_matching_covers_nested_extensions_scalars_lists_and_errors() {
        // Invalid --where inputs.
        assert_eq!(
            WherePredicate::parse("x-owner"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("x-owner"),
                kind: WhereErrorKind::MissingEquals,
            })
        );
        assert_eq!(
            WherePredicate::parse("=value"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("=value"),
                kind: WhereErrorKind::EmptyField,
            })
        );
        assert_eq!(
            WherePredicate::parse("="),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("="),
                kind: WhereErrorKind::EmptyField,
            })
        );
        assert_eq!(
            WherePredicate::parse(".owner=team-a"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from(".owner=team-a"),
                kind: WhereErrorKind::EmptyPathSegment,
            })
        );
        assert_eq!(
            WherePredicate::parse("generated.=agent/1"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("generated.=agent/1"),
                kind: WhereErrorKind::EmptyPathSegment,
            })
        );
        assert_eq!(
            WherePredicate::parse("a..b=1"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("a..b=1"),
                kind: WhereErrorKind::EmptyPathSegment,
            })
        );
        assert_eq!(
            WherePredicate::new("a..b", "1"),
            Err(FindQueryError::InvalidWhere {
                argument: String::from("a..b=1"),
                kind: WhereErrorKind::EmptyPathSegment,
            })
        );

        // Split on first `=` preserves subsequent `=` in value; empty value is syntactically valid.
        let with_equals = WherePredicate::parse("x-query=a=1&b=2").expect("valid predicate");
        assert_eq!(with_equals.field(), "x-query");
        assert_eq!(with_equals.value(), "a=1&b=2");
        assert_eq!(with_equals.to_string(), "x-query=a=1&b=2");

        let only_equals_val = WherePredicate::parse("x-eq==").expect("valid predicate");
        assert_eq!(only_equals_val.field(), "x-eq");
        assert_eq!(only_equals_val.value(), "=");

        let empty_value = WherePredicate::parse("x-empty=").expect("empty value allowed");
        assert_eq!(empty_value.field(), "x-empty");
        assert_eq!(empty_value.value(), "");

        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "rich.md",
            "\
---
type: Behavior
title: Rich
x-owner: team-a
x-query: \"a=1&b=2\"
x-flag-true: True
x-flag-false: FALSE
x-yaml12-yes: yes
x-int-hex: 0x10
x-int-neg: -7
x-float-dot: 0.3
x-float-whole: 1.0
x-float-inf: .inf
x-float-ninf: -.inf
x-float-nan: .nan
x-date: 2026-06-30
x-ts-unquoted: 2026-06-30T14:00:00Z
x-ts-tagged: !<tag:yaml.org,2002:timestamp> 2026-06-30T14:00:00Z
x-list:
  - null
  - \"\"
  - alpha
  - 42
  - true
x-empty-str: \"\"
x-null: null
x-empty-list: []
generated:
  by: agent/1
  meta:
    env: prod
sources:
  - resource: https://example.com/a
---
",
        );
        bundle.insert_markdown(
            "plain.md",
            "\
---
type: Behavior
x-owner: team-b
generated: agent/1
---
",
        );

        let query_match = |pred: &str| {
            let p = WherePredicate::parse(pred).expect("valid where");
            find_concepts(&bundle, &FindQuery::new().with_where(p), default_now())
        };

        // Top-level, extension `x-*`, `=` in value, nested dot paths.
        assert_eq!(query_match("x-owner=team-a"), vec!["rich.md"]);
        assert_eq!(query_match("x-owner=team-b"), vec!["plain.md"]);
        assert_eq!(query_match("x-query=a=1&b=2"), vec!["rich.md"]);
        assert_eq!(query_match("generated.by=agent/1"), vec!["rich.md"]);
        assert_eq!(query_match("generated.meta.env=prod"), vec!["rich.md"]);

        // Canonical YAML 1.2 scalars: booleans, YAML 1.2 `yes`, integers, floats, timestamps.
        assert_eq!(query_match("x-flag-true=true"), vec!["rich.md"]);
        assert!(query_match("x-flag-true=True").is_empty());
        assert_eq!(query_match("x-flag-false=false"), vec!["rich.md"]);
        assert_eq!(query_match("x-yaml12-yes=yes"), vec!["rich.md"]);
        assert!(query_match("x-yaml12-yes=true").is_empty());
        assert_eq!(query_match("x-int-hex=16"), vec!["rich.md"]);
        assert_eq!(query_match("x-int-neg=-7"), vec!["rich.md"]);
        assert_eq!(query_match("x-float-dot=0.3"), vec!["rich.md"]);
        assert_eq!(query_match("x-float-whole=1.0"), vec!["rich.md"]);
        assert_eq!(query_match("x-float-inf=.inf"), vec!["rich.md"]);
        assert_eq!(query_match("x-float-ninf=-.inf"), vec!["rich.md"]);
        assert_eq!(query_match("x-float-nan=.nan"), vec!["rich.md"]);
        assert_eq!(query_match("x-date=2026-06-30"), vec!["rich.md"]);
        assert_eq!(
            query_match("x-ts-unquoted=2026-06-30T14:00:00Z"),
            vec!["rich.md"]
        );
        assert_eq!(
            query_match("x-ts-tagged=2026-06-30T14:00:00Z"),
            vec!["rich.md"]
        );

        // Non-empty list matches any matching scalar element; null/empty elements never match.
        assert_eq!(query_match("x-list=alpha"), vec!["rich.md"]);
        assert_eq!(query_match("x-list=42"), vec!["rich.md"]);
        assert_eq!(query_match("x-list=true"), vec!["rich.md"]);
        assert!(query_match("x-list=").is_empty());
        assert!(query_match("x-list=null").is_empty());

        // Absent, null, empty string, empty list, mapping target, and non-mapping traversal fail.
        assert!(query_match("x-empty-str=").is_empty());
        assert!(query_match("x-null=null").is_empty());
        assert!(query_match("x-null=").is_empty());
        assert!(query_match("x-empty-list=[]").is_empty());
        // `generated` is a mapping in `rich.md` (must not match) and a scalar in `plain.md` (matches).
        assert_eq!(query_match("generated=agent/1"), vec!["plain.md"]);
        assert!(query_match("generated.meta=prod").is_empty());
        assert!(query_match("sources.resource=https://example.com/a").is_empty());
        // `--where status=stable` inspects raw frontmatter and does NOT default absent to stable.
        assert!(query_match("status=stable").is_empty());

        // FromStr delegates to WherePredicate::parse.
        let parsed_via_from_str: WherePredicate = "x-owner=team-a".parse().expect("valid");
        assert_eq!(
            parsed_via_from_str,
            WherePredicate::new("x-owner", "team-a").expect("valid")
        );

        // Repeated `--where` combines with AND.
        let both = FindQuery::new()
            .with_where(WherePredicate::parse("x-owner=team-a").expect("valid"))
            .with_where(WherePredicate::parse("generated.by=agent/1").expect("valid"));
        assert_eq!(
            find_concepts(&bundle, &both, default_now()),
            vec!["rich.md"]
        );

        let mismatch = FindQuery::new()
            .with_where(WherePredicate::parse("x-owner=team-a").expect("valid"))
            .with_where(WherePredicate::parse("generated.by=other/1").expect("valid"));
        assert!(find_concepts(&bundle, &mismatch, default_now()).is_empty());
    }

    #[test]
    fn match_substring_and_regex_search_title_description_and_body_independently() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "in-title.md",
            "---\ntype: Behavior\ntitle: Deadlinks Check\ndescription: Inspects links\n---\nBody text.\n",
        );
        bundle.insert_markdown(
            "in-desc.md",
            "---\ntype: Behavior\ntitle: Other\ndescription: Handles \u{00dc}BER validation\n---\nPlain body.\n",
        );
        bundle.insert_markdown(
            "in-body.md",
            "---\ntype: Behavior\ntitle: Alpha\ndescription: Beta\n---\nLiteral a[0-9]+ marker.\n",
        );
        bundle.insert_markdown(
            "only-fm-keys.md",
            "---\ntype: DeadlinkType\ntags: [deadlinks]\nx-note: deadlinks\n---\nUnrelated.\n",
        );

        // Case-insensitive substring across title, description, body (ASCII & Unicode).
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(MatchPattern::substring("DEADLINKS")),
                default_now(),
            ),
            vec!["in-title.md"]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(MatchPattern::substring("\u{00fc}ber")),
                default_now(),
            ),
            vec!["in-desc.md"]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(MatchPattern::substring("A[0-9]+")),
                default_now(),
            ),
            vec!["in-body.md"]
        );

        // Independent field search: never matches across title/description or description/body.
        assert!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(MatchPattern::substring("Alpha Beta")),
                default_now(),
            )
            .is_empty()
        );
        // Frontmatter delimiters `---` are excluded from body search.
        assert!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(MatchPattern::substring("---")),
                default_now(),
            )
            .is_empty()
        );

        // Regex matching: case-sensitive by default, anchored per field, inline `(?i)` supported.
        let anchored = MatchPattern::regex("^Dead[a-z]+").expect("valid regex");
        assert!(anchored.is_regex());
        assert_eq!(anchored.as_str(), "^Dead[a-z]+");
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(anchored),
                default_now()
            ),
            vec!["in-title.md"]
        );

        let wrong_case = MatchPattern::regex("^dead[a-z]+").expect("valid regex");
        assert!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(wrong_case),
                default_now()
            )
            .is_empty()
        );

        let case_insensitive_re = MatchPattern::regex("(?i)^dead[a-z]+").expect("valid regex");
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_match(case_insensitive_re),
                default_now(),
            ),
            vec!["in-title.md"]
        );

        // Direct MatchPattern API checks.
        let sub = MatchPattern::substring("Dead");
        assert!(!sub.is_regex());
        assert_eq!(sub.as_str(), "Dead");
        assert!(sub.is_match("deadlinks"));
        assert_eq!(sub, MatchPattern::substring("Dead"));
        assert_ne!(sub, MatchPattern::regex("Dead").expect("valid regex"));
        assert_eq!(
            MatchPattern::regex("Dead").expect("valid regex"),
            MatchPattern::regex("Dead").expect("valid regex")
        );

        // Invalid regex and `--regex` without `--match`.
        assert!(matches!(
            MatchPattern::regex("(unclosed"),
            Err(FindQueryError::InvalidRegex { pattern, .. }) if pattern == "(unclosed"
        ));
        assert_eq!(
            MatchPattern::from_parts(None, true),
            Err(FindQueryError::RegexWithoutMatch)
        );
        assert_eq!(MatchPattern::from_parts(None, false), Ok(None));
    }

    #[test]
    fn status_filter_applies_default_stable_and_retains_unknown_raw_values() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("absent.md", "---\ntype: Concept\n---\n");
        bundle.insert_markdown("null.md", "---\ntype: Concept\nstatus: null\n---\n");
        bundle.insert_markdown("empty-str.md", "---\ntype: Concept\nstatus: \"\"\n---\n");
        bundle.insert_markdown("empty-list.md", "---\ntype: Concept\nstatus: []\n---\n");
        bundle.insert_markdown(
            "explicit-stable.md",
            "---\ntype: Concept\nstatus: stable\n---\n",
        );
        bundle.insert_markdown("draft.md", "---\ntype: Concept\nstatus: draft\n---\n");
        bundle.insert_markdown(
            "deprecated.md",
            "---\ntype: Concept\nstatus: deprecated\n---\n",
        );
        bundle.insert_markdown("unknown.md", "---\ntype: Concept\nstatus: archived\n---\n");
        bundle.insert_markdown("wrong-case.md", "---\ntype: Concept\nstatus: Stable\n---\n");
        bundle.insert_markdown("non-string.md", "---\ntype: Concept\nstatus: 123\n---\n");

        // Omitted `--status` matches every concept regardless of status.
        assert_eq!(
            find_concepts(&bundle, &FindQuery::new(), default_now()),
            vec![
                "absent.md",
                "deprecated.md",
                "draft.md",
                "empty-list.md",
                "empty-str.md",
                "explicit-stable.md",
                "non-string.md",
                "null.md",
                "unknown.md",
                "wrong-case.md",
            ]
        );

        // Explicit `--status stable` matches explicit stable plus absent/null/empty only.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("stable"),
                default_now()
            ),
            vec![
                "absent.md",
                "empty-list.md",
                "empty-str.md",
                "explicit-stable.md",
                "null.md",
            ]
        );

        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("draft"),
                default_now()
            ),
            vec!["draft.md"]
        );
        // Repeated `--status` values combine with OR.
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("stable").with_status("draft"),
                default_now()
            ),
            vec![
                "absent.md",
                "draft.md",
                "empty-list.md",
                "empty-str.md",
                "explicit-stable.md",
                "null.md",
            ]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new()
                    .with_status("archived")
                    .with_status("Stable"),
                default_now()
            ),
            vec!["unknown.md", "wrong-case.md"]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("deprecated"),
                default_now()
            ),
            vec!["deprecated.md"]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("archived"),
                default_now()
            ),
            vec!["unknown.md"]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_status("Stable"),
                default_now()
            ),
            vec!["wrong-case.md"]
        );

        let non_str = parse_frontmatter_yaml("type: Concept\nstatus: 123\n").expect("valid yaml");
        assert_eq!(effective_status(&non_str), None);
    }

    #[test]
    fn trust_tier_computation_and_filter_obey_okf_v0_3_currency_and_actor_rules() {
        // Parsing, Display, and FromStr for trust tiers.
        assert_eq!("unverified".parse::<TrustTier>(), Ok(TrustTier::Unverified));
        assert_eq!(
            "machine-confirmed".parse::<TrustTier>(),
            Ok(TrustTier::MachineConfirmed)
        );
        assert_eq!(
            "human-reviewed".parse::<TrustTier>(),
            Ok(TrustTier::HumanReviewed)
        );
        assert_eq!(TrustTier::Unverified.to_string(), "unverified");
        assert_eq!(TrustTier::MachineConfirmed.to_string(), "machine-confirmed");
        assert_eq!(TrustTier::HumanReviewed.to_string(), "human-reviewed");
        assert_eq!(
            TrustTier::parse("verified"),
            Err(FindQueryError::InvalidTrustTier {
                value: String::from("verified"),
            })
        );
        assert_eq!(
            TrustTier::parse("Human-Reviewed"),
            Err(FindQueryError::InvalidTrustTier {
                value: String::from("Human-Reviewed"),
            })
        );

        let mut bundle = BundleSnapshot::new();
        // Unverified: no verified key.
        bundle.insert_markdown("u-none.md", "---\ntype: Concept\n---\n");
        // Unverified: null / empty verified.
        bundle.insert_markdown("u-null.md", "---\ntype: Concept\nverified: null\n---\n");
        bundle.insert_markdown("u-empty.md", "---\ntype: Concept\nverified: []\n---\n");
        // Unverified: stale human verification (`verified.at < generated.at`).
        bundle.insert_markdown(
            "u-stale-human.md",
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-06-30T13:59:59Z\"
---
",
        );
        // Unverified: date-only verified (00:00:00Z) older than afternoon generated.at.
        bundle.insert_markdown(
            "u-stale-date-only.md",
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: \"2026-06-30T14:00:00Z\"
verified:
  by: human:alice
  at: 2026-06-30
---
",
        );
        // Unverified: unparseable generated.at blocks all verification events.
        bundle.insert_markdown(
            "u-bad-gen-at.md",
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: \"not-a-timestamp\"
verified:
  - by: human:alice
    at: \"2026-06-30T14:00:00Z\"
---
",
        );
        // Unverified: events missing `by`, missing `at`, invalid `at`, or empty `human:` id.
        bundle.insert_markdown(
            "u-invalid-events.md",
            "\
---
type: Concept
verified:
  - by: human:alice
  - at: \"2026-06-30T14:00:00Z\"
  - by: human:alice
    at: \"2026-06-30T14:00:00\"
  - by: \"human:\"
    at: \"2026-06-30T14:00:00Z\"
---
",
        );

        // Machine-confirmed: team:, process:, <producer>/<version>, unknown scheme, stale human + current agent.
        bundle.insert_markdown(
            "m-team.md",
            "\
---
type: Concept
verified:
  by: team:security
  at: 2026-06-30
---
",
        );
        bundle.insert_markdown(
            "m-agent-after-stale-human.md",
            "\
---
type: Concept
generated:
  by: agent/2.0
  at: \"2026-06-30T12:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-06-29T12:00:00Z\"
  - by: process:ci
    at: \"2026-06-30T21:00:00+09:00\"
---
",
        );
        bundle.insert_markdown(
            "m-unknown-scheme.md",
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: null
verified:
  - by: bot:reviewer-1
    at: \"2026-01-01\"
---
",
        );

        // Human-reviewed: bare mapping, mixed list with invalid + agent + human, exact boundary with timezone offset and verbatim timestamp tag.
        bundle.insert_markdown(
            "h-bare.md",
            "\
---
type: Concept
verified:
  by: human:alice
  at: 2026-06-30
---
",
        );
        bundle.insert_markdown(
            "h-mixed-and-boundary.md",
            "\
---
type: Concept
generated:
  by: agent/1.0
  at: !<tag:yaml.org,2002:timestamp> 2026-06-30T00:00:00Z
verified:
  - by: \"\"
    at: \"2026-07-01T00:00:00Z\"
  - by: agent/1.0
    at: 2026-07-01T00:00:00Z
  - by: human:bob
    at: !<tag:yaml.org,2002:timestamp> 2026-06-30T09:00:00+09:00
---
",
        );

        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_trust(TrustTier::Unverified),
                default_now(),
            ),
            vec![
                "u-bad-gen-at.md",
                "u-empty.md",
                "u-invalid-events.md",
                "u-none.md",
                "u-null.md",
                "u-stale-date-only.md",
                "u-stale-human.md",
            ]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_trust(TrustTier::MachineConfirmed),
                default_now(),
            ),
            vec![
                "m-agent-after-stale-human.md",
                "m-team.md",
                "m-unknown-scheme.md",
            ]
        );
        assert_eq!(
            find_concepts(
                &bundle,
                &FindQuery::new().with_trust(TrustTier::HumanReviewed),
                default_now(),
            ),
            vec!["h-bare.md", "h-mixed-and-boundary.md"]
        );

        // Direct unit check on compute_trust_tier with absent generated.at.
        let no_gen_at = parse_frontmatter_yaml(
            "type: Concept\ngenerated:\n  by: okfq/0.1\nverified:\n  - by: human:carol\n    at: 2020-01-01\n",
        )
        .expect("valid yaml");
        assert_eq!(compute_trust_tier(&no_gen_at), TrustTier::HumanReviewed);
    }

    #[test]
    fn stale_filter_evaluates_explicit_now_boundaries_date_only_utc_and_malformed_values() {
        let mut bundle = BundleSnapshot::new();
        // Not stale: absent, null, empty string, empty list.
        bundle.insert_markdown("absent.md", "---\ntype: Concept\n---\n");
        bundle.insert_markdown("null.md", "---\ntype: Concept\nstale_after: null\n---\n");
        bundle.insert_markdown(
            "empty-str.md",
            "---\ntype: Concept\nstale_after: \"\"\n---\n",
        );
        bundle.insert_markdown(
            "empty-list.md",
            "---\ntype: Concept\nstale_after: []\n---\n",
        );

        // Date-only `2026-06-30` == UTC `2026-06-30T00:00:00Z`.
        bundle.insert_markdown(
            "date-only.md",
            "---\ntype: Concept\nstale_after: 2026-06-30\n---\n",
        );
        // Date-time with timezone offset: `2026-06-30T09:00:00+09:00` == UTC `2026-06-30T00:00:00Z`.
        bundle.insert_markdown(
            "tz-boundary.md",
            "---\ntype: Concept\nstale_after: \"2026-06-30T09:00:00+09:00\"\n---\n",
        );
        // Verbatim YAML timestamp tag and unquoted YAML-native date-time.
        bundle.insert_markdown(
            "tagged-past.md",
            "---\ntype: Concept\nstale_after: !<tag:yaml.org,2002:timestamp> 2026-06-29T23:59:59Z\n---\n",
        );
        bundle.insert_markdown(
            "unquoted-past.md",
            "---\ntype: Concept\nstale_after: 2026-06-29T23:59:59Z\n---\n",
        );
        // Future timestamp.
        bundle.insert_markdown(
            "future.md",
            "---\ntype: Concept\nstale_after: \"2026-07-01T00:00:00Z\"\n---\n",
        );

        // Malformed stale_after values MUST be treated as stale (never fresh).
        bundle.insert_markdown(
            "malformed-text.md",
            "---\ntype: Concept\nstale_after: next-tuesday\n---\n",
        );
        bundle.insert_markdown(
            "malformed-no-tz.md",
            "---\ntype: Concept\nstale_after: \"2026-06-30T14:00:00\"\n---\n",
        );
        bundle.insert_markdown(
            "malformed-calendar.md",
            "---\ntype: Concept\nstale_after: \"2026-02-30\"\n---\n",
        );
        bundle.insert_markdown(
            "malformed-int.md",
            "---\ntype: Concept\nstale_after: 20260630\n---\n",
        );
        bundle.insert_markdown(
            "malformed-list.md",
            "---\ntype: Concept\nstale_after: [2026-07-01]\n---\n",
        );

        let query = FindQuery::new().with_stale(true);

        // One second before 2026-06-30T00:00:00Z: date-only and tz-boundary are still fresh.
        let one_sec_before = utc("2026-06-29T23:59:59Z");
        assert_eq!(
            find_concepts(&bundle, &query, one_sec_before),
            vec![
                "malformed-calendar.md",
                "malformed-int.md",
                "malformed-list.md",
                "malformed-no-tz.md",
                "malformed-text.md",
                "tagged-past.md",
                "unquoted-past.md",
            ]
        );

        // Exact boundary 2026-06-30T00:00:00Z: date-only and tz-boundary become stale (`now >= stale_after`).
        let exact_midnight = utc("2026-06-30T00:00:00Z");
        assert_eq!(
            find_concepts(&bundle, &query, exact_midnight),
            vec![
                "date-only.md",
                "malformed-calendar.md",
                "malformed-int.md",
                "malformed-list.md",
                "malformed-no-tz.md",
                "malformed-text.md",
                "tagged-past.md",
                "tz-boundary.md",
                "unquoted-past.md",
            ]
        );

        // Direct helper check for future boundary crossing.
        let future_fm =
            parse_frontmatter_yaml("type: Concept\nstale_after: 2026-07-01T00:00:00Z\n")
                .expect("valid yaml");
        assert!(!is_concept_stale(&future_fm, exact_midnight));
        assert!(is_concept_stale(&future_fm, utc("2026-07-01T00:00:00Z")));
    }

    #[test]
    fn combined_filters_and_deterministic_lexicographical_ordering() {
        let mut bundle = BundleSnapshot::new();
        // Insert in reverse/scrambled order to prove deterministic Unicode code-point sorting.
        bundle.insert_markdown(
            "z/match.md",
            "\
---
type: Behavior
title: Find Command
description: Query concepts
tags: [okfq, find]
x-owner: team-a
status: stable
verified:
  - by: human:alice
    at: 2026-06-01
stale_after: 2026-06-15
---

# Find
",
        );
        bundle.insert_markdown(
            "a/match.md",
            "\
---
type: Rule
title: Find Rule
tags: [okfq, find, extra]
x-owner: team-a
verified:
  by: human:bob
  at: 2026-06-10
stale_after: 2026-06-20
---

Body mentions QUERY concepts.
",
        );
        bundle.insert_markdown(
            "a-b/match.md",
            "\
---
type: Behavior
title: Hyphen Before Slash
tags: [okfq, find]
x-owner: team-a
verified:
  - by: human:carol
    at: 2026-06-10
stale_after: 2026-06-01
---

Query text here.
",
        );
        bundle.insert_markdown(
            "A/match.md",
            "\
---
type: Behavior
title: Uppercase Path
tags: [okfq, find]
x-owner: team-a
verified:
  - by: human:dan
    at: 2026-06-10
stale_after: 2026-06-01
---

Query text here.
",
        );
        // Missing one condition (draft status).
        bundle.insert_markdown(
            "partial-draft.md",
            "\
---
type: Behavior
title: Query Draft
tags: [okfq, find]
x-owner: team-a
status: draft
verified:
  - by: human:alice
    at: 2026-06-10
stale_after: 2026-06-01
---
",
        );
        // Missing one condition (not stale).
        bundle.insert_markdown(
            "partial-fresh.md",
            "\
---
type: Behavior
title: Query Fresh
tags: [okfq, find]
x-owner: team-a
verified:
  - by: human:alice
    at: 2026-06-10
stale_after: 2026-12-31
---
",
        );

        let query = FindQuery::from_raw(RawFindQuery {
            tags: vec![String::from("okfq"), String::from("find")],
            types: vec![String::from("Behavior"), String::from("Rule")],
            where_predicates: vec![String::from("x-owner=team-a")],
            match_pattern: Some(String::from("query")),
            use_regex: false,
            statuses: vec![String::from("stable")],
            trust: Some(String::from("human-reviewed")),
            stale: true,
        })
        .expect("valid combined query");

        // ASCII code points: 'A' (0x41) < 'a' (0x61), and '-' (0x2D) < '/' (0x2F).
        assert_eq!(
            find_concepts(&bundle, &query, default_now()),
            vec!["A/match.md", "a-b/match.md", "a/match.md", "z/match.md"]
        );

        // Unicode code-point sorting across scrambled insertion order.
        let mut unicode_bundle = BundleSnapshot::new();
        unicode_bundle.insert_markdown("\u{65e5}\u{672c}\u{8a9e}.md", "---\ntype: Concept\n---\n");
        unicode_bundle.insert_markdown("\u{03b1}.md", "---\ntype: Concept\n---\n");
        unicode_bundle.insert_markdown("caf\u{00e9}.md", "---\ntype: Concept\n---\n");
        unicode_bundle.insert_markdown("a.md", "---\ntype: Concept\n---\n");
        assert_eq!(
            find_concepts(&unicode_bundle, &FindQuery::new(), default_now()),
            vec![
                "a.md",
                "caf\u{00e9}.md",
                "\u{03b1}.md",
                "\u{65e5}\u{672c}\u{8a9e}.md",
            ]
        );

        // Adding a non-matching filter yields zero matches.
        let impossible = query.with_tag("nonexistent");
        assert!(find_concepts(&bundle, &impossible, default_now()).is_empty());
    }

    #[test]
    fn from_raw_validates_all_error_kinds_and_formats_actionable_diagnostics() {
        let bad_where = FindQuery::try_from(RawFindQuery {
            where_predicates: vec![String::from("missing_equals")],
            ..RawFindQuery::default()
        })
        .expect_err("invalid --where must fail");
        assert!(bad_where.to_string().contains("--where"));
        assert!(bad_where.to_string().contains("missing_equals"));

        let regex_only = FindQuery::from_raw(RawFindQuery {
            use_regex: true,
            ..RawFindQuery::default()
        })
        .expect_err("--regex without --match must fail");
        assert_eq!(regex_only, FindQueryError::RegexWithoutMatch);
        assert!(regex_only.to_string().contains("--regex"));
        assert!(regex_only.to_string().contains("--match"));

        let bad_regex = FindQuery::from_raw(RawFindQuery {
            match_pattern: Some(String::from("[unclosed")),
            use_regex: true,
            ..RawFindQuery::default()
        })
        .expect_err("invalid regex must fail");
        assert!(bad_regex.to_string().contains("--match"));
        assert!(bad_regex.to_string().contains("--regex"));
        assert!(bad_regex.to_string().contains("[unclosed"));

        let bad_trust = FindQuery::from_raw(RawFindQuery {
            trust: Some(String::from("verified")),
            ..RawFindQuery::default()
        })
        .expect_err("invalid --trust must fail");
        assert_eq!(
            bad_trust,
            FindQueryError::InvalidTrustTier {
                value: String::from("verified"),
            }
        );
        assert!(bad_trust.to_string().contains("--trust"));
        assert!(bad_trust.to_string().contains("verified"));
    }

    #[test]
    fn list_concept_types_sorts_by_code_point_counts_filtered_sets_and_skips_excluded_files() {
        let empty = BundleSnapshot::new();
        assert_eq!(
            evaluate_find(&empty, &FindQuery::new(), default_now()),
            FindReport::default()
        );
        assert!(list_concept_types(&empty, &FindQuery::new(), default_now()).is_empty());

        let mut bundle = BundleSnapshot::new();
        // Valid concepts covering ASCII case, spaces, and Unicode code points.
        bundle.insert_markdown(
            "z.md",
            "---\ntype: Use Case\ntags: [okfq]\nstatus: draft\n---\n",
        );
        bundle.insert_markdown("a.md", "---\ntype: Behavior\ntags: [okfq]\n---\n");
        bundle.insert_markdown("b.md", "---\ntype: Behavior\ntags: [other]\n---\n");
        bundle.insert_markdown("c.md", "---\ntype: behavior\ntags: [okfq]\n---\n");
        bundle.insert_markdown("d.md", "---\ntype: Actor\ntags: [okfq]\n---\n");
        bundle.insert_markdown("e.md", "---\ntype: \u{65e5}\u{672c}\u{8a9e}\n---\n");
        bundle.insert_markdown("f.md", "---\ntype: \u{03b1}\n---\n");

        // Excluded files must never be counted.
        bundle.insert_markdown("index.md", "---\ntype: Secret\ntags: [okfq]\n---\n");
        bundle.insert_markdown("log.md", "---\ntype: Secret\ntags: [okfq]\n---\n");
        bundle.insert_markdown("README.md", "# Plain\n");
        bundle.insert_markdown(".hidden/x.md", "---\ntype: Secret\n---\n");
        bundle.insert_markdown("broken.md", "---\ntype: Secret\ntype: Dup\n---\n");
        bundle.insert_external_symlink("ext.md");

        assert_eq!(
            list_concept_types(&bundle, &FindQuery::new(), default_now()),
            vec![
                TypeCount {
                    concept_type: String::from("Actor"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("Behavior"),
                    count: 2,
                },
                TypeCount {
                    concept_type: String::from("Use Case"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("behavior"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("\u{03b1}"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("\u{65e5}\u{672c}\u{8a9e}"),
                    count: 1,
                },
            ]
        );

        // Combined with filters: counts reflect only the filtered set.
        assert_eq!(
            list_concept_types(&bundle, &FindQuery::new().with_tag("okfq"), default_now()),
            vec![
                TypeCount {
                    concept_type: String::from("Actor"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("Behavior"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("Use Case"),
                    count: 1,
                },
                TypeCount {
                    concept_type: String::from("behavior"),
                    count: 1,
                },
            ]
        );

        // Filtered set with zero matches yields empty type counts.
        assert!(
            list_concept_types(
                &bundle,
                &FindQuery::new().with_tag("missing"),
                default_now()
            )
            .is_empty()
        );
    }

    #[test]
    fn evaluate_find_reports_absent_filter_values_only_when_value_occurs_nowhere_in_bundle() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "behavior.md",
            "---\ntype: Behavior\ntags: [okfq]\nstatus: draft\n---\n",
        );
        bundle.insert_markdown(
            "rule.md",
            "---\ntype: Rule\ntags: [other]\nverified:\n  by: team:ci\n  at: 2026-06-30\n---\n",
        );
        // Excluded files with matching raw values must NOT suppress absent-value detection.
        bundle.insert_markdown(
            "index.md",
            "---\ntype: Use_Case\nstatus: archived\nverified:\n  by: human:alice\n  at: 2026-06-30\n---\n",
        );
        bundle.insert_markdown("broken.md", "---\ntype: Use_Case\ntype: Dup\n---\n");

        // 1. Exact matches yield no absent filter values.
        let exact = evaluate_find(
            &bundle,
            &FindQuery::new()
                .with_type("Behavior")
                .with_status("draft")
                .with_trust(TrustTier::Unverified),
            default_now(),
        );
        assert_eq!(exact.paths, vec!["behavior.md"]);
        assert_eq!(
            exact.type_counts,
            vec![TypeCount {
                concept_type: String::from("Behavior"),
                count: 1,
            }]
        );
        assert!(exact.absent_filter_values.is_empty());

        // 2. Correctly spelled values excluded by other filters yield zero matches AND zero absent
        //    filter values (including default-stable status on `rule.md`).
        let excluded = evaluate_find(
            &bundle,
            &FindQuery::new()
                .with_type("Behavior")
                .with_status("stable")
                .with_trust(TrustTier::MachineConfirmed)
                .with_tag("nonexistent"),
            default_now(),
        );
        assert!(excluded.paths.is_empty());
        assert!(excluded.type_counts.is_empty());
        assert!(excluded.absent_filter_values.is_empty());

        // 3. Absent --type, --status, and --trust values are reported in deterministic order:
        //    distinct absent --type values in argument order, then distinct absent --status
        //    values in argument order, then --trust.
        let all_absent = evaluate_find(
            &bundle,
            &FindQuery::new()
                .with_type("Use_Case")
                .with_type("behavior")
                .with_type("Use_Case")
                .with_status("archived")
                .with_status("missing")
                .with_status("archived")
                .with_trust(TrustTier::HumanReviewed),
            default_now(),
        );
        assert!(all_absent.paths.is_empty());
        assert!(all_absent.type_counts.is_empty());
        assert_eq!(
            all_absent.absent_filter_values,
            vec![
                AbsentFilterValue::Type(String::from("Use_Case")),
                AbsentFilterValue::Type(String::from("behavior")),
                AbsentFilterValue::Status(String::from("archived")),
                AbsentFilterValue::Status(String::from("missing")),
                AbsentFilterValue::Trust(TrustTier::HumanReviewed),
            ]
        );

        // 4. Repeated --type (OR) with one present and one absent matches the present type and
        //    reports only the absent value.
        let mixed_types = evaluate_find(
            &bundle,
            &FindQuery::new().with_type("Behavior").with_type("Use_Case"),
            default_now(),
        );
        assert_eq!(mixed_types.paths, vec!["behavior.md"]);
        assert_eq!(
            mixed_types.type_counts,
            vec![TypeCount {
                concept_type: String::from("Behavior"),
                count: 1,
            }]
        );
        assert_eq!(
            mixed_types.absent_filter_values,
            vec![AbsentFilterValue::Type(String::from("Use_Case"))]
        );

        // 4b. Repeated --status (OR) with one present and one absent matches the present status
        //     and reports only the absent value; two present values match their union.
        let mixed_status = evaluate_find(
            &bundle,
            &FindQuery::new()
                .with_status("draft")
                .with_status("archived"),
            default_now(),
        );
        assert_eq!(mixed_status.paths, vec!["behavior.md"]);
        assert_eq!(
            mixed_status.absent_filter_values,
            vec![AbsentFilterValue::Status(String::from("archived"))]
        );

        let mixed_statuses = evaluate_find(
            &bundle,
            &FindQuery::new().with_status("draft").with_status("stable"),
            default_now(),
        );
        assert_eq!(mixed_statuses.paths, vec!["behavior.md", "rule.md"]);
        assert!(mixed_statuses.absent_filter_values.is_empty());

        // 5. Standard-but-absent status (e.g. `deprecated`) and empty bundle also report absent
        //    values cleanly.
        let absent_std_status = evaluate_find(
            &bundle,
            &FindQuery::new().with_status("deprecated"),
            default_now(),
        );
        assert!(absent_std_status.paths.is_empty());
        assert_eq!(
            absent_std_status.absent_filter_values,
            vec![AbsentFilterValue::Status(String::from("deprecated"))]
        );

        let empty_bundle = BundleSnapshot::new();
        let on_empty = evaluate_find(
            &empty_bundle,
            &FindQuery::new()
                .with_type("Behavior")
                .with_status("stable")
                .with_trust(TrustTier::Unverified),
            default_now(),
        );
        assert!(on_empty.paths.is_empty());
        assert_eq!(
            on_empty.absent_filter_values,
            vec![
                AbsentFilterValue::Type(String::from("Behavior")),
                AbsentFilterValue::Status(String::from("stable")),
                AbsentFilterValue::Trust(TrustTier::Unverified),
            ]
        );
    }
}
