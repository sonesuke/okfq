//! Pure deterministic OKF v0.3 conformance and warning validator for in-memory bundle snapshots.

use core::fmt;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};

use crate::core::bundle::{BundleSnapshot, has_dot_path_segment, is_markdown_path};
use crate::core::frontmatter::{
    FrontmatterError, FrontmatterSplit, SourcePosition, YamlMapping, YamlValue,
    parse_frontmatter_yaml_with_line_offset, split_frontmatter,
};
use crate::core::reference::LineOffsetIndex;
use crate::core::schema::SchemaRegistry;
use crate::core::timestamp::{is_iso_full_date, is_okf_timestamp};

/// Severity level of an OKF v0.3 validation finding (`REQ-VAL-03`, `REQ-VAL-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValidationSeverity {
    /// Non-conformant OKF v0.3 violation (`SPEC.md` Section 11.1; maps to CLI exit status `1`).
    Error,
    /// Conformant bundle warning (`SPEC.md` Section 11.2; maps to CLI exit status `0` when no
    /// errors are present).
    Warning,
}

impl ValidationSeverity {
    /// Returns the canonical lowercase severity label (`"error"` or `"warning"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }

    /// Returns `true` when this severity is [`ValidationSeverity::Error`].
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(self, Self::Error)
    }

    /// Returns `true` when this severity is [`ValidationSeverity::Warning`].
    #[must_use]
    pub const fn is_warning(self) -> bool {
        matches!(self, Self::Warning)
    }
}

impl fmt::Display for ValidationSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Specific OKF v0.3 frontmatter block, key, or reserved-file rule reported by a validation
/// finding (`REQ-VAL-04`, `docs/behaviors/validate.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValidationRule {
    /// Unclosed `---` delimiter, invalid YAML 1.2 core-schema syntax, or non-mapping frontmatter
    /// root (`SPEC.md` Section 4, Section 11.1).
    InvalidFrontmatter,
    /// Duplicate key in a frontmatter YAML mapping (`SPEC.md` Section 4, Section 11.1).
    DuplicateFrontmatterKey,
    /// Frontmatter block in a subdirectory `index.md` (`SPEC.md` Section 8, Section 11.1).
    InvalidSubdirectoryIndex,
    /// Frontmatter block in a `log.md` file (`SPEC.md` Section 9, Section 11.1).
    InvalidLogFrontmatter,
    /// `##` date heading in a `log.md` file that is not a valid ISO 8601 `YYYY-MM-DD` calendar
    /// date (`SPEC.md` Section 9, Section 11.1).
    InvalidLogDateHeading,
    /// Non-reserved `.md` file without frontmatter or without a non-empty `type` string
    /// (`SPEC.md` Section 3.2, Section 4.1).
    NonConceptMarkdown,
    /// Optional family entry missing a required key (`SPEC.md` Section 5.1, Section 5.2,
    /// Section 10.2, Section 11.2).
    MissingRequiredKey,
    /// Unparseable RFC 3339 timestamp (`SPEC.md` Section 5, Section 5.5, Section 11.2).
    MalformedTimestamp,
    /// Defined frontmatter key with an unexpected YAML shape or scalar type
    /// (`SPEC.md` Section 4, Section 5, Section 8.1, Section 10.2, Section 11.2).
    MalformedFieldShape,
    /// Defined vocabulary field outside its OKF v0.3 vocabulary (`SPEC.md` Section 5.4,
    /// Section 11.2).
    UnknownVocabularyValue,
    /// Direct bundle-root `.schema/*.json` file that is not valid JSON
    /// (`docs/behaviors/validate.md`, `REQ-VAL-09`).
    InvalidJsonSchemaFile,
    /// Direct bundle-root `.schema/*.json` file that is not a valid JSON Schema Draft 2020-12
    /// schema, including invalid or unsupported `$schema` meta-schema declarations
    /// (`docs/behaviors/validate.md`, `REQ-VAL-09`).
    InvalidDraft202012Schema,
    /// Direct bundle-root `.schema/*.json` file lacking `"x-okf-type"` or declaring an empty,
    /// blank, or non-string `"x-okf-type"` value, including boolean schemas
    /// (`docs/behaviors/validate.md`, `REQ-VAL-08`, `REQ-VAL-09`).
    SchemaInvalidOkfType,
    /// Two or more direct bundle-root `.schema/*.json` files declaring the same `"x-okf-type"`
    /// string (`docs/behaviors/validate.md`, `REQ-VAL-09`).
    DuplicateSchemaOkfType,
    /// Direct bundle-root `.schema/*.json` file containing a `$ref` targeting an external URL or
    /// resolving outside the bundle root (`docs/behaviors/validate.md`, `REQ-VAL-09`).
    SchemaExternalRef,
    /// Matching concept whose raw YAML 1.2 frontmatter violates its mapped Draft 2020-12 JSON
    /// Schema (`docs/behaviors/validate.md`, `REQ-VAL-10`).
    FrontmatterSchemaViolation,
    /// Matching concept whose raw YAML 1.2 frontmatter contains a key or value not representable
    /// in JSON, such as a non-string mapping key, `.inf`, `-.inf`, or `.nan`
    /// (`docs/behaviors/validate.md`, `REQ-VAL-10`).
    UnrepresentableYamlValue,
}

impl ValidationRule {
    /// Returns the canonical human-readable rule label matching `docs/behaviors/validate.md`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFrontmatter => "invalid YAML frontmatter",
            Self::DuplicateFrontmatterKey => "duplicate frontmatter keys",
            Self::InvalidSubdirectoryIndex => "invalid subdirectory index.md",
            Self::InvalidLogFrontmatter | Self::InvalidLogDateHeading => "invalid log.md",
            Self::NonConceptMarkdown => "non-concept .md file",
            Self::MissingRequiredKey => "missing required entry key",
            Self::MalformedTimestamp => "malformed timestamp",
            Self::MalformedFieldShape => "malformed field shape",
            Self::UnknownVocabularyValue => "unknown vocabulary value",
            Self::InvalidJsonSchemaFile => "invalid JSON schema file",
            Self::InvalidDraft202012Schema => "invalid Draft 2020-12 schema",
            Self::SchemaInvalidOkfType => "schema missing or invalid x-okf-type",
            Self::DuplicateSchemaOkfType => "duplicate schema x-okf-type",
            Self::SchemaExternalRef => "schema with external or out-of-bundle $ref",
            Self::FrontmatterSchemaViolation => "frontmatter schema violation",
            Self::UnrepresentableYamlValue => "unrepresentable YAML frontmatter value",
        }
    }
}

impl fmt::Display for ValidationRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A deterministic OKF v0.3 conformance, warning, or `.schema/` validation finding
/// (`REQ-VAL-03`, `REQ-VAL-04`, `REQ-VAL-09`, `REQ-VAL-10`, `REQ-VAL-11`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValidationFinding {
    /// Bundle-relative path of the Markdown or `.schema/*.json` file containing the finding.
    pub path: String,
    /// 1-based line number from the beginning of the file (including frontmatter).
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
    /// Finding severity (`Error` or `Warning`).
    pub severity: ValidationSeverity,
    /// Specific OKF v0.3 or `.schema/` validation rule involved.
    pub rule: ValidationRule,
    /// Specific frontmatter block, key path, heading, or failing JSON Schema keyword path involved
    /// (for example `frontmatter`, `stale_after`, `sources[0].resource`, `## 2026-02-30`,
    /// `required`, or `properties/tags/type`).
    pub target: String,
    /// Human-readable diagnostic message describing the violation or warning.
    pub message: String,
}

impl ValidationFinding {
    /// Returns `true` when this finding has [`ValidationSeverity::Error`].
    #[must_use]
    pub const fn is_error(&self) -> bool {
        self.severity.is_error()
    }

    /// Returns `true` when this finding has [`ValidationSeverity::Warning`].
    #[must_use]
    pub const fn is_warning(&self) -> bool {
        self.severity.is_warning()
    }

    pub(crate) fn error(
        path: &str,
        rule: ValidationRule,
        target: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::error_at(path, SourcePosition::START, rule, target, message)
    }

    pub(crate) fn error_at(
        path: &str,
        position: SourcePosition,
        rule: ValidationRule,
        target: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            path: path.to_owned(),
            line: position.line,
            column: position.column,
            severity: ValidationSeverity::Error,
            rule,
            target: target.into(),
            message: message.into(),
        }
    }

    fn warning_at(
        path: &str,
        position: SourcePosition,
        rule: ValidationRule,
        target: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            path: path.to_owned(),
            line: position.line,
            column: position.column,
            severity: ValidationSeverity::Warning,
            rule,
            target: target.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ValidationFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}: {}: {}: {}",
            self.path, self.line, self.severity, self.rule, self.target, self.message
        )
    }
}

/// Validates an in-memory OKF v0.3 [`BundleSnapshot`] (including optional per-`type` Draft
/// 2020-12 JSON Schema validation from bundle-root `.schema/*.json` entries) and returns all
/// conformance errors and warnings in deterministic order (`REQ-VAL-02` through `REQ-VAL-10`).
///
/// Dot-paths and non-`.md` files are ignored (`SPEC.md` Section 3.2), with the sole exception of
/// direct bundle-root `.schema/*.json` entries stored in [`BundleSnapshot::schema_entries`].
/// Reserved filenames (`index.md` and `log.md`) are validated according to `SPEC.md` Section 8
/// and Section 9 and are never classified as concepts regardless of frontmatter (`SPEC.md`
/// Section 3.1, Section 11.2). Broken links, missing `index.md`, empty directories, unknown
/// non-empty `type` values without a matching schema, and unknown extension keys at any mapping
/// level produce zero findings (`SPEC.md` Section 4.1, Section 6.1, Section 11.2).
#[must_use]
pub fn validate_bundle(snapshot: &BundleSnapshot) -> Vec<ValidationFinding> {
    let (schema_registry, mut findings) = SchemaRegistry::from_entries(snapshot.schema_entries());

    for (path, content) in snapshot.markdown_files() {
        // OKF v0.3 Section 3.2: only non-dot-path `.md` files participate in validation.
        if !is_markdown_path(path) || has_dot_path_segment(path) {
            continue;
        }

        if path == "index.md" {
            validate_root_index(path, content, &mut findings);
        } else if path.ends_with("/index.md") {
            validate_subdirectory_index(path, content, &mut findings);
        } else if path == "log.md" || path.ends_with("/log.md") {
            validate_log_file(path, content, &mut findings);
        } else {
            validate_concept_candidate(path, content, &schema_registry, &mut findings);
        }
    }

    findings
}

fn validate_root_index(path: &str, content: &str, findings: &mut Vec<ValidationFinding>) {
    let mapping = match parse_optional_frontmatter(path, content, findings) {
        Some(mapping) => mapping,
        None => return,
    };

    // OKF v0.3 Section 8.1: optional bundle metadata keys (`okf_version`, `title`, `description`,
    // `license`) and arbitrary extension keys. Never classified as a concept.
    if let Some(value) = mapping.get("okf_version")
        && !is_absent_value(value)
    {
        let pos = mapping.resolve_path_position("okf_version");
        match value {
            YamlValue::String(version) if is_okf_version_string(version) => {}
            YamlValue::String(version) => findings.push(ValidationFinding::warning_at(
                path,
                pos,
                ValidationRule::MalformedFieldShape,
                "okf_version",
                format!("expected <major>.<minor> version string, got {version:?}"),
            )),
            other => findings.push(ValidationFinding::warning_at(
                path,
                pos,
                ValidationRule::MalformedFieldShape,
                "okf_version",
                format!(
                    "expected quoted <major>.<minor> string, got {}",
                    yaml_kind_name(other)
                ),
            )),
        }
    }

    validate_optional_string(path, &mapping, &mapping, "title", "title", findings);
    validate_optional_string(
        path,
        &mapping,
        &mapping,
        "description",
        "description",
        findings,
    );
    validate_optional_string(path, &mapping, &mapping, "license", "license", findings);
}

fn validate_subdirectory_index(path: &str, content: &str, findings: &mut Vec<ValidationFinding>) {
    // OKF v0.3 Section 8: every subdirectory `index.md` MUST have no frontmatter.
    match split_frontmatter(content) {
        FrontmatterSplit::None { .. } => {}
        FrontmatterSplit::Closed { .. } => findings.push(ValidationFinding::error(
            path,
            ValidationRule::InvalidSubdirectoryIndex,
            "frontmatter",
            "subdirectory index.md must not contain a frontmatter block",
        )),
        FrontmatterSplit::Unclosed => findings.push(ValidationFinding::error(
            path,
            ValidationRule::InvalidSubdirectoryIndex,
            "frontmatter",
            "subdirectory index.md must not contain a frontmatter block (unclosed `---` on line 1)",
        )),
    }
}

fn validate_log_file(path: &str, content: &str, findings: &mut Vec<ValidationFinding>) {
    // OKF v0.3 Section 9: every `log.md` MUST have no frontmatter and `##` date headings MUST use
    // valid ISO 8601 `YYYY-MM-DD` calendar dates.
    let split = split_frontmatter(content);
    let body_line_offset = split.body_start_line().saturating_sub(1);
    let body = match split {
        FrontmatterSplit::None { body } => body,
        FrontmatterSplit::Closed { body, .. } => {
            findings.push(ValidationFinding::error(
                path,
                ValidationRule::InvalidLogFrontmatter,
                "frontmatter",
                "log.md must not contain a frontmatter block",
            ));
            body
        }
        FrontmatterSplit::Unclosed => {
            findings.push(ValidationFinding::error(
                path,
                ValidationRule::InvalidLogFrontmatter,
                "frontmatter",
                "log.md must not contain a frontmatter block (unclosed `---` on line 1)",
            ));
            return;
        }
    };

    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    let index = LineOffsetIndex::new(body);
    let parser = Parser::new_ext(body, options).into_offset_iter();

    for (event, range) in parser {
        if let Event::Start(Tag::Heading {
            level: HeadingLevel::H2,
            ..
        }) = event
        {
            let raw_heading = body.get(range.clone()).unwrap_or("");
            let heading_text = extract_h2_heading_text(raw_heading);
            if !is_iso_full_date(heading_text) {
                let pos = index.position_of(range.start, body_line_offset);
                let single_line = sanitize_single_line(heading_text);
                let target = if single_line.is_empty() {
                    String::from("##")
                } else {
                    format!("## {single_line}")
                };
                findings.push(ValidationFinding::error_at(
                    path,
                    pos,
                    ValidationRule::InvalidLogDateHeading,
                    target,
                    format!(
                        "log.md date heading {heading_text:?} is not a valid ISO 8601 YYYY-MM-DD calendar date"
                    ),
                ));
            }
        }
    }
}

fn validate_concept_candidate(
    path: &str,
    content: &str,
    schema_registry: &SchemaRegistry,
    findings: &mut Vec<ValidationFinding>,
) {
    let mapping = match split_frontmatter(content) {
        FrontmatterSplit::None { .. } => {
            findings.push(ValidationFinding::warning_at(
                path,
                SourcePosition::START,
                ValidationRule::NonConceptMarkdown,
                "frontmatter",
                "non-reserved .md file has no frontmatter",
            ));
            return;
        }
        FrontmatterSplit::Unclosed => {
            findings.push(ValidationFinding::error(
                path,
                ValidationRule::InvalidFrontmatter,
                "frontmatter",
                FrontmatterError::UnclosedDelimiter.to_string(),
            ));
            return;
        }
        FrontmatterSplit::Closed { raw_yaml, .. } => {
            match parse_frontmatter_yaml_with_line_offset(raw_yaml, 1) {
                Ok(mapping) => mapping,
                Err(err) => {
                    push_frontmatter_error(path, err, findings);
                    return;
                }
            }
        }
    };

    // OKF v0.3 Section 3.2, Section 4.1, Section 11.2: concept identification requires a non-empty
    // string `type`; null, empty string, and empty list are equivalent to absent.
    let type_pos = mapping.resolve_path_position("type");
    let concept_type = match mapping.get("type") {
        None => {
            findings.push(ValidationFinding::warning_at(
                path,
                SourcePosition::START,
                ValidationRule::NonConceptMarkdown,
                "type",
                "frontmatter is missing concept key `type`",
            ));
            return;
        }
        Some(value) if is_absent_value(value) => {
            findings.push(ValidationFinding::warning_at(
                path,
                type_pos,
                ValidationRule::NonConceptMarkdown,
                "type",
                "concept key `type` is null or empty",
            ));
            return;
        }
        Some(YamlValue::String(value)) if value.trim().is_empty() => {
            findings.push(ValidationFinding::warning_at(
                path,
                type_pos,
                ValidationRule::NonConceptMarkdown,
                "type",
                "concept key `type` is blank",
            ));
            return;
        }
        Some(YamlValue::String(value)) => value.as_str(),
        Some(other) => {
            findings.push(ValidationFinding::warning_at(
                path,
                type_pos,
                ValidationRule::MalformedFieldShape,
                "type",
                format!("expected non-empty string, got {}", yaml_kind_name(other)),
            ));
            findings.push(ValidationFinding::warning_at(
                path,
                type_pos,
                ValidationRule::NonConceptMarkdown,
                "type",
                "non-string `type` does not identify a concept",
            ));
            return;
        }
    };

    validate_concept_frontmatter(path, concept_type, &mapping, findings);
    schema_registry.validate_concept_into(path, concept_type, &mapping, findings);
}

fn validate_concept_frontmatter(
    path: &str,
    concept_type: &str,
    mapping: &YamlMapping,
    findings: &mut Vec<ValidationFinding>,
) {
    // Standard optional keys (SPEC.md Section 4.1).
    validate_optional_string(path, mapping, mapping, "title", "title", findings);
    validate_optional_string(
        path,
        mapping,
        mapping,
        "description",
        "description",
        findings,
    );
    validate_optional_string(path, mapping, mapping, "resource", "resource", findings);
    validate_tags(path, mapping, findings);

    // Provenance and credibility signals (SPEC.md Section 5.1).
    validate_sources(path, mapping, findings);
    if let Some(value) = mapping.get("usage_count") {
        validate_usage_count(path, mapping, value, "usage_count", findings);
    }
    if let Some(value) = mapping.get("usage_window") {
        validate_usage_window(path, mapping, value, "usage_window", findings);
    }

    // Generation and verification events (SPEC.md Section 5.2, Section 5.3).
    validate_generated(path, mapping, findings);
    validate_verified(path, mapping, findings);

    // Lifecycle fields (SPEC.md Section 5.4, Section 5.5).
    validate_status(path, mapping, findings);
    validate_optional_string(
        path,
        mapping,
        mapping,
        "superseded_by",
        "superseded_by",
        findings,
    );
    if let Some(value) = mapping.get("stale_after") {
        validate_timestamp(path, mapping, value, "stale_after", true, findings);
    }

    // Attested Computation fields (SPEC.md Section 10.1, Section 10.2).
    validate_runtime(path, concept_type, mapping, findings);
    validate_parameters(path, mapping, findings);
    validate_optional_string(
        path,
        mapping,
        mapping,
        "computation",
        "computation",
        findings,
    );
    validate_executor(path, mapping, findings);
    validate_attester(path, mapping, findings);
}

fn parse_optional_frontmatter(
    path: &str,
    content: &str,
    findings: &mut Vec<ValidationFinding>,
) -> Option<YamlMapping> {
    match split_frontmatter(content) {
        FrontmatterSplit::None { .. } => None,
        FrontmatterSplit::Unclosed => {
            findings.push(ValidationFinding::error(
                path,
                ValidationRule::InvalidFrontmatter,
                "frontmatter",
                FrontmatterError::UnclosedDelimiter.to_string(),
            ));
            None
        }
        FrontmatterSplit::Closed { raw_yaml, .. } => {
            match parse_frontmatter_yaml_with_line_offset(raw_yaml, 1) {
                Ok(mapping) => Some(mapping),
                Err(err) => {
                    push_frontmatter_error(path, err, findings);
                    None
                }
            }
        }
    }
}

fn push_frontmatter_error(
    path: &str,
    error: FrontmatterError,
    findings: &mut Vec<ValidationFinding>,
) {
    let rule = match &error {
        FrontmatterError::DuplicateKey { .. } => ValidationRule::DuplicateFrontmatterKey,
        FrontmatterError::UnclosedDelimiter
        | FrontmatterError::InvalidYaml { .. }
        | FrontmatterError::NotAMapping => ValidationRule::InvalidFrontmatter,
    };
    let pos = SourcePosition::new(error.line(), error.column());
    findings.push(ValidationFinding::error_at(
        path,
        pos,
        rule,
        "frontmatter",
        error.to_string(),
    ));
}

fn validate_optional_string(
    path: &str,
    root: &YamlMapping,
    mapping: &YamlMapping,
    key: &str,
    target: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let Some(value) = mapping.get(key) else {
        return;
    };
    if is_absent_value(value) {
        return;
    }
    if !matches!(value, YamlValue::String(_)) {
        findings.push(ValidationFinding::warning_at(
            path,
            root.resolve_path_position(target),
            ValidationRule::MalformedFieldShape,
            target,
            format!("expected string, got {}", yaml_kind_name(value)),
        ));
    }
}

fn validate_required_string(
    path: &str,
    root: &YamlMapping,
    mapping: &YamlMapping,
    key: &str,
    target: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    let pos = root.resolve_path_position(target);
    match mapping.get(key) {
        None => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MissingRequiredKey,
            target,
            format!("missing required key `{target}`"),
        )),
        Some(value) if is_absent_value(value) => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MissingRequiredKey,
            target,
            format!("missing required key `{target}` (value is null or empty)"),
        )),
        Some(YamlValue::String(text)) if text.trim().is_empty() => {
            findings.push(ValidationFinding::warning_at(
                path,
                pos,
                ValidationRule::MissingRequiredKey,
                target,
                format!("missing required key `{target}` (value is blank)"),
            ));
        }
        Some(YamlValue::String(_)) => {}
        Some(other) => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MalformedFieldShape,
            target,
            format!("expected non-empty string, got {}", yaml_kind_name(other)),
        )),
    }
}

fn validate_tags(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    if let Some(value) = mapping.get("tags") {
        // OKF v0.3 Section 11.2: scalar `tags` is accepted as a single tag without comma splitting.
        validate_string_list(path, mapping, value, "tags", "string tag", findings);
    }
}

fn validate_sources(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    validate_mapping_list(path, mapping, "sources", findings, validate_source_entry);
}

fn validate_source_entry(
    path: &str,
    root: &YamlMapping,
    entry: &YamlMapping,
    prefix: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    validate_required_string(
        path,
        root,
        entry,
        "resource",
        &format!("{prefix}.resource"),
        findings,
    );
    validate_optional_string(path, root, entry, "id", &format!("{prefix}.id"), findings);
    validate_optional_string(
        path,
        root,
        entry,
        "title",
        &format!("{prefix}.title"),
        findings,
    );
    validate_optional_string(
        path,
        root,
        entry,
        "author",
        &format!("{prefix}.author"),
        findings,
    );

    if let Some(value) = entry.get("usage_count") {
        validate_usage_count(
            path,
            root,
            value,
            &format!("{prefix}.usage_count"),
            findings,
        );
    }
    if let Some(value) = entry.get("last_modified") {
        validate_timestamp(
            path,
            root,
            value,
            &format!("{prefix}.last_modified"),
            false,
            findings,
        );
    }
    if let Some(value) = entry.get("usage_window") {
        validate_usage_window(
            path,
            root,
            value,
            &format!("{prefix}.usage_window"),
            findings,
        );
    }
}

fn validate_usage_count(
    path: &str,
    root: &YamlMapping,
    value: &YamlValue,
    target: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if is_absent_value(value) {
        return;
    }
    let pos = root.resolve_path_position(target);
    match value {
        YamlValue::Integer(count) if *count >= 0 => {}
        YamlValue::Integer(count) => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MalformedFieldShape,
            target,
            format!("expected non-negative integer, got {count}"),
        )),
        other => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MalformedFieldShape,
            target,
            format!(
                "expected non-negative integer, got {}",
                yaml_kind_name(other)
            ),
        )),
    }
}

fn validate_usage_window(
    path: &str,
    root: &YamlMapping,
    value: &YamlValue,
    prefix: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if is_absent_value(value) {
        return;
    }
    let YamlValue::Mapping(window) = value else {
        findings.push(ValidationFinding::warning_at(
            path,
            root.resolve_path_position(prefix),
            ValidationRule::MalformedFieldShape,
            prefix,
            format!("expected mapping, got {}", yaml_kind_name(value)),
        ));
        return;
    };

    if let Some(from) = window.get("from") {
        validate_timestamp(path, root, from, &format!("{prefix}.from"), false, findings);
    }
    if let Some(to) = window.get("to") {
        validate_timestamp(path, root, to, &format!("{prefix}.to"), false, findings);
    }
}

fn validate_generated(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    let Some(value) = mapping.get("generated") else {
        return;
    };
    if is_absent_value(value) {
        return;
    }
    let YamlValue::Mapping(generated) = value else {
        findings.push(ValidationFinding::warning_at(
            path,
            mapping.resolve_path_position("generated"),
            ValidationRule::MalformedFieldShape,
            "generated",
            format!("expected mapping, got {}", yaml_kind_name(value)),
        ));
        return;
    };

    validate_required_string(path, mapping, generated, "by", "generated.by", findings);
    if let Some(at) = generated.get("at") {
        validate_timestamp(path, mapping, at, "generated.at", false, findings);
    }
}

fn validate_verified(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    validate_mapping_list(path, mapping, "verified", findings, validate_verified_entry);
}

fn validate_verified_entry(
    path: &str,
    root: &YamlMapping,
    entry: &YamlMapping,
    prefix: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    validate_required_string(path, root, entry, "by", &format!("{prefix}.by"), findings);

    let at_target = format!("{prefix}.at");
    let at_pos = root.resolve_path_position(&at_target);
    match entry.get("at") {
        None => findings.push(ValidationFinding::warning_at(
            path,
            at_pos,
            ValidationRule::MissingRequiredKey,
            at_target.clone(),
            format!("missing required key `{at_target}`"),
        )),
        Some(value) if is_absent_value(value) => findings.push(ValidationFinding::warning_at(
            path,
            at_pos,
            ValidationRule::MissingRequiredKey,
            at_target.clone(),
            format!("missing required key `{at_target}` (value is null or empty)"),
        )),
        Some(value) => validate_timestamp(path, root, value, &at_target, false, findings),
    }
}

fn validate_status(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    let Some(value) = mapping.get("status") else {
        return;
    };
    if is_absent_value(value) {
        return;
    }

    let pos = mapping.resolve_path_position("status");
    match value {
        YamlValue::String(status) => {
            if !matches!(status.as_str(), "draft" | "stable" | "deprecated") {
                findings.push(ValidationFinding::warning_at(
                    path,
                    pos,
                    ValidationRule::UnknownVocabularyValue,
                    "status",
                    format!(
                        "unknown status value {status:?} (expected one of: draft, stable, deprecated)"
                    ),
                ));
            }
        }
        other => findings.push(ValidationFinding::warning_at(
            path,
            pos,
            ValidationRule::MalformedFieldShape,
            "status",
            format!("expected string, got {}", yaml_kind_name(other)),
        )),
    }
}

fn validate_runtime(
    path: &str,
    concept_type: &str,
    mapping: &YamlMapping,
    findings: &mut Vec<ValidationFinding>,
) {
    if concept_type == "Attested Computation" {
        validate_required_string(path, mapping, mapping, "runtime", "runtime", findings);
    } else {
        validate_optional_string(path, mapping, mapping, "runtime", "runtime", findings);
    }
}

fn validate_parameters(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    validate_mapping_list(
        path,
        mapping,
        "parameters",
        findings,
        validate_parameter_entry,
    );
}

fn validate_parameter_entry(
    path: &str,
    root: &YamlMapping,
    entry: &YamlMapping,
    prefix: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    validate_required_string(
        path,
        root,
        entry,
        "name",
        &format!("{prefix}.name"),
        findings,
    );
    validate_required_string(
        path,
        root,
        entry,
        "type",
        &format!("{prefix}.type"),
        findings,
    );

    if let Some(required) = entry.get("required")
        && !is_absent_value(required)
        && !matches!(required, YamlValue::Bool(_))
    {
        let target = format!("{prefix}.required");
        findings.push(ValidationFinding::warning_at(
            path,
            root.resolve_path_position(&target),
            ValidationRule::MalformedFieldShape,
            target,
            format!("expected boolean, got {}", yaml_kind_name(required)),
        ));
    }
}

fn validate_executor(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    let Some(value) = mapping.get("executor") else {
        return;
    };
    if is_absent_value(value) {
        return;
    }
    let YamlValue::Mapping(executor) = value else {
        findings.push(ValidationFinding::warning_at(
            path,
            mapping.resolve_path_position("executor"),
            ValidationRule::MalformedFieldShape,
            "executor",
            format!("expected mapping, got {}", yaml_kind_name(value)),
        ));
        return;
    };

    validate_optional_string(
        path,
        mapping,
        executor,
        "resource",
        "executor.resource",
        findings,
    );

    if let Some(receipt) = executor.get("receipt") {
        validate_string_list(
            path,
            mapping,
            receipt,
            "executor.receipt",
            "string entry",
            findings,
        );
    }
}

fn validate_string_list(
    path: &str,
    root: &YamlMapping,
    value: &YamlValue,
    target: &str,
    item_label: &str,
    findings: &mut Vec<ValidationFinding>,
) {
    if is_absent_value(value) {
        return;
    }

    match value {
        YamlValue::String(_) => {}
        YamlValue::Sequence(items) => {
            for (index, item) in items.iter().enumerate() {
                if is_absent_value(item) || matches!(item, YamlValue::String(_)) {
                    continue;
                }
                let item_target = format!("{target}[{index}]");
                findings.push(ValidationFinding::warning_at(
                    path,
                    root.resolve_path_position(&item_target),
                    ValidationRule::MalformedFieldShape,
                    item_target,
                    format!("expected {item_label}, got {}", yaml_kind_name(item)),
                ));
            }
        }
        other => findings.push(ValidationFinding::warning_at(
            path,
            root.resolve_path_position(target),
            ValidationRule::MalformedFieldShape,
            target,
            format!(
                "expected string or list of strings, got {}",
                yaml_kind_name(other)
            ),
        )),
    }
}

fn validate_mapping_list(
    path: &str,
    mapping: &YamlMapping,
    key: &str,
    findings: &mut Vec<ValidationFinding>,
    mut validate_entry: impl FnMut(&str, &YamlMapping, &YamlMapping, &str, &mut Vec<ValidationFinding>),
) {
    let Some(value) = mapping.get(key) else {
        return;
    };
    if is_absent_value(value) {
        return;
    }

    match value {
        // OKF v0.3 Section 11.2: bare mapping is accepted as a one-item list.
        YamlValue::Mapping(entry) => validate_entry(path, mapping, entry, key, findings),
        YamlValue::Sequence(items) => {
            for (index, item) in items.iter().enumerate() {
                let prefix = format!("{key}[{index}]");
                match item {
                    YamlValue::Mapping(entry) => {
                        validate_entry(path, mapping, entry, &prefix, findings);
                    }
                    other => findings.push(ValidationFinding::warning_at(
                        path,
                        mapping.resolve_path_position(&prefix),
                        ValidationRule::MalformedFieldShape,
                        prefix,
                        format!("expected mapping entry, got {}", yaml_kind_name(other)),
                    )),
                }
            }
        }
        other => findings.push(ValidationFinding::warning_at(
            path,
            mapping.resolve_path_position(key),
            ValidationRule::MalformedFieldShape,
            key,
            format!(
                "expected mapping or list of mappings, got {}",
                yaml_kind_name(other)
            ),
        )),
    }
}

fn validate_attester(path: &str, mapping: &YamlMapping, findings: &mut Vec<ValidationFinding>) {
    let Some(value) = mapping.get("attester") else {
        return;
    };
    if is_absent_value(value) {
        return;
    }
    let YamlValue::Mapping(attester) = value else {
        findings.push(ValidationFinding::warning_at(
            path,
            mapping.resolve_path_position("attester"),
            ValidationRule::MalformedFieldShape,
            "attester",
            format!("expected mapping, got {}", yaml_kind_name(value)),
        ));
        return;
    };

    validate_optional_string(
        path,
        mapping,
        attester,
        "resource",
        "attester.resource",
        findings,
    );
}

fn validate_timestamp(
    path: &str,
    root: &YamlMapping,
    value: &YamlValue,
    target: &str,
    is_stale_after: bool,
    findings: &mut Vec<ValidationFinding>,
) {
    if is_absent_value(value) {
        return;
    }

    let pos = root.resolve_path_position(target);
    match value.as_timestamp_str() {
        Some(text) if is_okf_timestamp(text) => {}
        Some(text) => {
            let message = if is_stale_after {
                format!(
                    "malformed RFC 3339 timestamp {text:?} (expected YYYY-MM-DD or date-time with timezone offset); stale_after must not be treated as fresh"
                )
            } else {
                format!(
                    "invalid RFC 3339 timestamp {text:?} (expected YYYY-MM-DD or date-time with timezone offset)"
                )
            };
            findings.push(ValidationFinding::warning_at(
                path,
                pos,
                ValidationRule::MalformedTimestamp,
                target,
                message,
            ));
        }
        None => {
            let kind = yaml_kind_name(value);
            let message = if is_stale_after {
                format!(
                    "malformed RFC 3339 timestamp (got {kind}); stale_after must not be treated as fresh"
                )
            } else {
                format!("expected RFC 3339 timestamp string or YAML timestamp, got {kind}")
            };
            findings.push(ValidationFinding::warning_at(
                path,
                pos,
                ValidationRule::MalformedTimestamp,
                target,
                message,
            ));
        }
    }
}

/// Returns `true` when `value` is treated as equivalent to an absent key (`SPEC.md` Section 11.2):
/// `null`, empty string `""`, or empty sequence `[]`.
fn is_absent_value(value: &YamlValue) -> bool {
    value.is_absent()
}

fn is_okf_version_string(text: &str) -> bool {
    let Some((major, minor)) = text.split_once('.') else {
        return false;
    };
    !major.is_empty()
        && !minor.is_empty()
        && major.bytes().all(|byte| byte.is_ascii_digit())
        && minor.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn yaml_kind_name(value: &YamlValue) -> &'static str {
    match value {
        YamlValue::Null => "null",
        YamlValue::Bool(_) => "boolean",
        YamlValue::Integer(_) => "integer",
        YamlValue::Float(_) => "float",
        YamlValue::String(_) => "string",
        YamlValue::Sequence(_) => "sequence",
        YamlValue::Mapping(_) => "mapping",
        YamlValue::Tagged { .. } => "tagged value",
    }
}

fn sanitize_single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// Extracts the raw heading text from a CommonMark level-2 heading slice (ATX `## ...` or
/// Setext `...\n---`) without unescaping backslashes or stripping inline markup.
fn extract_h2_heading_text(raw_heading: &str) -> &str {
    if let Some(atx) = extract_atx_h2_text(raw_heading) {
        return atx;
    }

    // Setext H2 heading: strip trailing newline and the final `---` underline line.
    let without_trailing_nl = raw_heading.trim_end_matches(['\r', '\n']);
    let without_underline = match without_trailing_nl.rsplit_once('\n') {
        Some((before, _underline)) => before.trim_end_matches('\r'),
        None => without_trailing_nl,
    };
    without_underline.trim_matches([' ', '\t'])
}

fn extract_atx_h2_text(raw_heading: &str) -> Option<&str> {
    let line = raw_heading.trim_end_matches('\n').trim_end_matches('\r');
    let trimmed_start = line.trim_start_matches(' ');
    let leading_spaces = line.len().saturating_sub(trimmed_start.len());
    if leading_spaces > 3 {
        return None;
    }

    let after_hashes = trimmed_start.strip_prefix("##")?;
    if !after_hashes.is_empty() && !after_hashes.starts_with(' ') && !after_hashes.starts_with('\t')
    {
        return None;
    }

    let trimmed = after_hashes.trim_matches([' ', '\t']);
    let without_closing_hashes = trimmed.trim_end_matches('#');
    let content = if without_closing_hashes.len() < trimmed.len() {
        if without_closing_hashes.is_empty() {
            ""
        } else if without_closing_hashes.ends_with(' ') || without_closing_hashes.ends_with('\t') {
            without_closing_hashes.trim_end_matches([' ', '\t'])
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    Some(content)
}

#[cfg(test)]
mod tests {
    use super::{ValidationFinding, ValidationRule, ValidationSeverity, validate_bundle};
    use crate::core::bundle::BundleSnapshot;

    #[test]
    fn conformant_bundle_with_all_valid_families_yields_no_findings() {
        let empty = BundleSnapshot::new();
        assert!(validate_bundle(&empty).is_empty());

        let mut bundle = BundleSnapshot::new();
        bundle.insert_directory("empty-dir");
        bundle.insert_file("assets/diagram.png");
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: \"0.3\"
title: Example Bundle
description: Conformant OKF v0.3 bundle
license: MIT
---

# Example Bundle
",
        );
        bundle.insert_markdown("sub/index.md", "# Subdirectory\n\nNo frontmatter here.\n");
        bundle.insert_markdown(
            "log.md",
            "\
# Log

## 2026-12-12

- Initial release.

## 2024-02-29 ##

### Subheading

```markdown
## Not a real date heading inside fenced code block
```

~~~text
## Also ignored in tilde fenced block
~~~

    ## Ignored in indented code block
",
        );
        bundle.insert_markdown(
            "sub/log.md",
            "# Sub Log\r\n\r\n## 2000-02-29\r\n\r\n- Leap century date.\r\n",
        );
        bundle.insert_markdown(
            "concepts/metric.md",
            "\
---
type: Metric
title: Revenue
description: Daily gross revenue
resource: /assets/diagram.png
tags: [finance, kpi]
sources:
  - resource: https://example.com/warehouse
    id: rev-src
    title: Revenue Table
    author: human:alice
    usage_count: 42
    last_modified: 2026-06-30T14:00:00Z
    usage_window:
      from: 2026-01-01
      to: \"2026-06-30T23:59:59+09:00\"
usage_count: 0
usage_window:
  from: 2026-01-01T00:00:00Z
  to: 2026-06-30 12:30:00-05:00
generated:
  by: okfq/0.1
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: human:alice
    at: 2026-06-30
  - by: team:data
    at: \"2026-06-30T15:00:00+00:00\"
status: stable
stale_after: 2026-12-31
---

# Revenue
",
        );
        bundle.insert_markdown(
            "concepts/deprecated.md",
            "\
---
type: Metric
status: deprecated
superseded_by: ./metric.md
---

# Old Revenue
",
        );
        bundle.insert_markdown(
            "concepts/draft.md",
            "\
---
type: Metric
status: draft
---

# Draft Metric
",
        );
        bundle.insert_markdown(
            "concepts/compute.md",
            "\
---
type: Attested Computation
runtime: duckdb/1.2
computation: /assets/query.sql
parameters:
  - name: start_date
    type: date
    required: true
  - name: limit
    type: integer
    required: false
executor:
  resource: /runners/duckdb.md
  receipt:
    - output_hash
    - executed_at
attester:
  resource: /actors/auditor.md
---

# Compute
",
        );

        assert!(validate_bundle(&bundle).is_empty());

        // Missing root index.md is conformant.
        let mut without_index = BundleSnapshot::new();
        without_index.insert_markdown("concepts/item.md", "---\ntype: Concept\n---\n\n# Item\n");
        assert!(validate_bundle(&without_index).is_empty());
    }

    #[test]
    fn conformant_with_unknown_type_extension_keys_broken_links_dot_paths_and_external_symlinks() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: \"0.4\"
title: Extended Bundle
x-vendor-bundle-id: 999
custom_root_key:
  nested: true
---

# Extended Bundle
",
        );
        bundle.insert_markdown(
            "concepts/custom.md",
            "\
---
type: Completely Custom Domain Type
x-custom-flag: true
custom_top_level: [1, 2, 3]
resource: /does/not/exist.sql
computation: /also/missing.sql
superseded_by: ./missing-v2.md
sources:
  - resource: /missing/source.md
    x-source-extra: 123
    usage_window:
      from: 2026-01-01
      x-window-note: quarterly
generated:
  by: custom-scheme:worker-1
  x-gen-model: custom
verified:
  - by: bot:verifier
    at: 2026-06-30
    x-confidence: 0.99
executor:
  resource: /missing/executor.md
  x-executor-env: prod
attester:
  resource: /missing/attester.md
  x-attester-key: ed25519
---

See [broken link](/nowhere/at/all.md).
",
        );
        // Dot-path entries with invalid frontmatter and invalid reserved files are excluded.
        bundle.insert_markdown(".hidden/invalid.md", "---\ntype: [unclosed\n---\n");
        bundle.insert_markdown(".hidden/index.md", "---\ntitle: Forbidden\n---\n");
        bundle.insert_markdown("sub/.draft/log.md", "---\ntitle: Bad\n---\n## Not a date\n");
        // Non-`.md` file inserted directly into markdown_files is skipped.
        bundle.insert_markdown("assets/raw.txt", "---\ntype: [unclosed\n");
        // External-target symlinks are never read.
        bundle.insert_external_symlink("external-invalid.md");
        bundle.insert_external_symlink("sub/ext-dir");

        assert!(validate_bundle(&bundle).is_empty());
    }

    #[test]
    fn consumer_tolerance_null_empty_normalization_single_item_lists_and_reserved_non_concepts() {
        let mut bundle = BundleSnapshot::new();
        // Reserved files with concept-like frontmatter are NEVER classified as concepts.
        // Root `index.md` with `type: Attested Computation` and no `runtime` triggers no warning.
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: \"0.3\"
type: Attested Computation
status: not-a-concept-status
title: \"\"
description: null
license: []
---

# Bundle Index
",
        );
        // Null, empty string, and empty list are equivalent to absent keys; single-item values for
        // list fields (`tags`, `sources`, `verified`, `parameters`) are accepted as one-item lists;
        // scalar `tags` is a single tag without splitting at commas.
        bundle.insert_markdown(
            "concepts/tolerant.md",
            "\
---
type: Concept
title: null
description: \"\"
resource: []
tags: \"alpha, beta, gamma\"
sources:
  resource: ./upstream.md
  title: null
  author: \"\"
  usage_count: null
  last_modified: \"\"
  usage_window: []
generated: null
verified:
  by: human:alice
  at: 2026-06-30
status: \"\"
superseded_by: null
stale_after: \"\"
runtime: null
parameters:
  name: region
  type: string
  required: null
computation: \"\"
executor: []
attester: null
usage_window: \"\"
---

# Tolerant
",
        );
        bundle.insert_markdown(
            "concepts/empty-lists.md",
            "\
---
type: Concept
tags: []
sources: []
verified: []
parameters: []
stale_after: null
generated: \"\"
executor:
  resource: \"\"
  receipt: single-claim
attester: {}
usage_window: {}
---

# Empty Lists
",
        );

        assert!(validate_bundle(&bundle).is_empty());
    }

    #[test]
    fn warns_on_non_concept_markdown_files_without_failing_conformance() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("README.md", "# Plain readme without frontmatter\n");
        bundle.insert_markdown("missing-type.md", "---\ntitle: No Type\n---\n# Body\n");
        bundle.insert_markdown("null-type.md", "---\ntype: null\n---\n# Body\n");
        bundle.insert_markdown("empty-type.md", "---\ntype: \"\"\n---\n# Body\n");
        bundle.insert_markdown("blank-type.md", "---\ntype: \"   \"\n---\n# Body\n");
        bundle.insert_markdown("empty-list-type.md", "---\ntype: []\n---\n# Body\n");
        bundle.insert_markdown("empty-map.md", "---\n{}\n---\n# Body\n");
        // Case-sensitive reserved filenames: `Index.md` and `LOG.md` are non-reserved `.md` files.
        bundle.insert_markdown("Index.md", "# Not reserved index.md\n");
        bundle.insert_markdown("LOG.md", "# Not reserved log.md\n");

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 9);
        assert!(findings.iter().all(ValidationFinding::is_warning));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::NonConceptMarkdown)
        );
        let paths: Vec<&str> = findings.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "Index.md",
                "LOG.md",
                "README.md",
                "blank-type.md",
                "empty-list-type.md",
                "empty-map.md",
                "empty-type.md",
                "missing-type.md",
                "null-type.md",
            ]
        );
    }

    #[test]
    fn warns_on_every_missing_required_entry_key() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/missing-keys.md",
            "\
---
type: Attested Computation
sources:
  - title: Missing resource
  - resource: \"\"
generated:
  at: 2026-06-30
verified:
  - at: 2026-06-30
  - by: human:alice
  - by: human:bob
    at: null
parameters:
  - type: string
  - name: limit
---

# Missing Required Entry Keys
",
        );
        bundle.insert_markdown(
            "concepts/bare-missing.md",
            "\
---
type: Attested Computation
runtime: \"\"
sources:
  title: Bare source missing resource
verified:
  by: \"\"
  at: \"\"
parameters:
  required: true
---

# Bare Missing
",
        );

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_warning));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::MissingRequiredKey)
        );

        let pairs: Vec<(&str, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.target.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("concepts/bare-missing.md", "sources.resource"),
                ("concepts/bare-missing.md", "verified.by"),
                ("concepts/bare-missing.md", "verified.at"),
                ("concepts/bare-missing.md", "runtime"),
                ("concepts/bare-missing.md", "parameters.name"),
                ("concepts/bare-missing.md", "parameters.type"),
                ("concepts/missing-keys.md", "sources[0].resource"),
                ("concepts/missing-keys.md", "sources[1].resource"),
                ("concepts/missing-keys.md", "generated.by"),
                ("concepts/missing-keys.md", "verified[0].by"),
                ("concepts/missing-keys.md", "verified[1].at"),
                ("concepts/missing-keys.md", "verified[2].at"),
                ("concepts/missing-keys.md", "runtime"),
                ("concepts/missing-keys.md", "parameters[0].name"),
                ("concepts/missing-keys.md", "parameters[1].type"),
            ]
        );
    }

    #[test]
    fn warns_on_malformed_timestamps_including_stale_after_and_tzless_datetime() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/bad-timestamps.md",
            "\
---
type: Concept
stale_after: \"2026-06-30T14:00:00\"
generated:
  by: okfq/0.1
  at: not-a-timestamp
verified:
  - by: human:alice
    at: 2026-02-29
sources:
  - resource: ./src.md
    last_modified: \"2026-06-30 14:00:00\"
    usage_window:
      from: 2026-13-01
      to: 12345
usage_window:
  from: \"2026-06-30T14:00:00+0900\"
  to: \"2026-04-31\"
---

# Bad Timestamps
",
        );
        bundle.insert_markdown(
            "concepts/bad-stale-nonstring.md",
            "\
---
type: Concept
stale_after: 20260630
---

# Non-string stale_after
",
        );

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_warning));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::MalformedTimestamp)
        );

        let pairs: Vec<(&str, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.target.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("concepts/bad-stale-nonstring.md", "stale_after"),
                ("concepts/bad-timestamps.md", "sources[0].last_modified"),
                ("concepts/bad-timestamps.md", "sources[0].usage_window.from"),
                ("concepts/bad-timestamps.md", "sources[0].usage_window.to"),
                ("concepts/bad-timestamps.md", "usage_window.from"),
                ("concepts/bad-timestamps.md", "usage_window.to"),
                ("concepts/bad-timestamps.md", "generated.at"),
                ("concepts/bad-timestamps.md", "verified[0].at"),
                ("concepts/bad-timestamps.md", "stale_after"),
            ]
        );

        // Verify stale_after diagnostics explicitly note it must not be treated as fresh.
        for finding in findings.iter().filter(|f| f.target == "stale_after") {
            assert!(
                finding.message.contains("malformed")
                    && finding.message.contains("not be treated as fresh"),
                "stale_after diagnostic should state malformed and not fresh: {}",
                finding.message
            );
        }
    }

    #[test]
    fn warns_on_malformed_defined_field_shapes() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "\
---
okf_version: 0.3
title: 123
description: true
license: [MIT]
---

# Root Index With Malformed Metadata
",
        );
        bundle.insert_markdown(
            "concepts/bad-shapes.md",
            "\
---
type: Attested Computation
title: 42
description: false
resource: [a]
tags: [valid, 123]
sources:
  - resource: ./a.md
    usage_count: \"many\"
  - resource: ./b.md
    usage_count: -1
  - \"not-a-mapping\"
usage_count: 3.14
usage_window: \"2026-01-01/2026-06-30\"
generated: \"okfq/0.1\"
verified: true
superseded_by: 99
runtime: true
parameters:
  - name: p
    type: string
    required: \"yes\"
computation: 7
executor: \"not-a-mapping\"
attester: [not-a-mapping]
---

# Bad Shapes
",
        );
        bundle.insert_markdown(
            "concepts/bad-nested.md",
            "\
---
type: Concept
tags: 99
executor:
  resource: 123
  receipt:
    - ok
    - 456
attester:
  resource: false
status: true
---

# Bad Nested
",
        );
        bundle.insert_markdown(
            "concepts/non-string-type.md",
            "\
---
type: 123
---

# Non-string type
",
        );

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_warning));

        let triples: Vec<(&str, ValidationRule, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.rule, f.target.as_str()))
            .collect();
        assert_eq!(
            triples,
            vec![
                (
                    "concepts/bad-nested.md",
                    ValidationRule::MalformedFieldShape,
                    "tags"
                ),
                (
                    "concepts/bad-nested.md",
                    ValidationRule::MalformedFieldShape,
                    "status"
                ),
                (
                    "concepts/bad-nested.md",
                    ValidationRule::MalformedFieldShape,
                    "executor.resource"
                ),
                (
                    "concepts/bad-nested.md",
                    ValidationRule::MalformedFieldShape,
                    "executor.receipt[1]"
                ),
                (
                    "concepts/bad-nested.md",
                    ValidationRule::MalformedFieldShape,
                    "attester.resource"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "title"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "description"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "resource"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "tags[1]"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "sources[0].usage_count"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "sources[1].usage_count"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "sources[2]"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "usage_count"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "usage_window"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "generated"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "verified"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "superseded_by"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "runtime"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "parameters[0].required"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "computation"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "executor"
                ),
                (
                    "concepts/bad-shapes.md",
                    ValidationRule::MalformedFieldShape,
                    "attester"
                ),
                (
                    "concepts/non-string-type.md",
                    ValidationRule::MalformedFieldShape,
                    "type"
                ),
                (
                    "concepts/non-string-type.md",
                    ValidationRule::NonConceptMarkdown,
                    "type"
                ),
                (
                    "index.md",
                    ValidationRule::MalformedFieldShape,
                    "okf_version"
                ),
                ("index.md", ValidationRule::MalformedFieldShape, "title"),
                (
                    "index.md",
                    ValidationRule::MalformedFieldShape,
                    "description"
                ),
                ("index.md", ValidationRule::MalformedFieldShape, "license"),
            ]
        );
    }

    #[test]
    fn warns_on_unknown_vocabulary_value() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/archived.md",
            "---\ntype: Metric\nstatus: archived\n---\n# Archived\n",
        );
        bundle.insert_markdown(
            "concepts/wrong-case.md",
            "---\ntype: Metric\nstatus: Stable\n---\n# Wrong Case\n",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(ValidationFinding::is_warning));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::UnknownVocabularyValue && f.target == "status")
        );
        assert!(findings[0].message.contains("archived"));
        assert!(findings[1].message.contains("Stable"));
    }

    #[test]
    fn errors_on_invalid_yaml_frontmatter_and_duplicate_keys() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("index.md", "---\n- not-a-mapping\n---\n# Root\n");
        bundle.insert_markdown("concepts/unclosed.md", "---\ntype: Concept\n# Body\n");
        bundle.insert_markdown("concepts/bad-syntax.md", "---\ntype: [unclosed\n---\n");
        bundle.insert_markdown("concepts/scalar-root.md", "---\njust a string\n---\n");
        bundle.insert_markdown("concepts/empty-fm.md", "---\n---\n");
        bundle.insert_markdown(
            "concepts/dup-root.md",
            "---\ntype: Concept\ntype: Duplicate\n---\n",
        );
        bundle.insert_markdown(
            "concepts/dup-nested.md",
            "\
---
type: Concept
sources:
  - resource: ./a.md
    resource: ./b.md
---
",
        );
        bundle.insert_markdown(
            "concepts/dup-flow.md",
            "---\ntype: Concept\nextra: { a: 1, a: 2 }\n---\n",
        );

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_error));

        let pairs: Vec<(&str, ValidationRule)> =
            findings.iter().map(|f| (f.path.as_str(), f.rule)).collect();
        assert_eq!(
            pairs,
            vec![
                ("concepts/bad-syntax.md", ValidationRule::InvalidFrontmatter),
                (
                    "concepts/dup-flow.md",
                    ValidationRule::DuplicateFrontmatterKey
                ),
                (
                    "concepts/dup-nested.md",
                    ValidationRule::DuplicateFrontmatterKey
                ),
                (
                    "concepts/dup-root.md",
                    ValidationRule::DuplicateFrontmatterKey
                ),
                ("concepts/empty-fm.md", ValidationRule::InvalidFrontmatter),
                (
                    "concepts/scalar-root.md",
                    ValidationRule::InvalidFrontmatter
                ),
                ("concepts/unclosed.md", ValidationRule::InvalidFrontmatter),
                ("index.md", ValidationRule::InvalidFrontmatter),
            ]
        );
    }

    #[test]
    fn errors_on_duplicate_keys_in_root_index() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: \"0.3\"\nokf_version: \"0.3\"\n---\n# Root\n",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].severity, ValidationSeverity::Error);
        assert_eq!(findings[0].rule, ValidationRule::DuplicateFrontmatterKey);
        assert_eq!(findings[0].path, "index.md");
    }

    #[test]
    fn errors_on_invalid_subdirectory_index() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown("actors/index.md", "---\ntitle: Actors\n---\n\n# Actors\n");
        bundle.insert_markdown("a/b/index.md", "---\n# unclosed\n");

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::InvalidSubdirectoryIndex)
        );
        assert_eq!(findings[0].path, "a/b/index.md");
        assert_eq!(findings[1].path, "actors/index.md");
    }

    #[test]
    fn errors_on_invalid_log_files_at_root_and_subdirectory() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "log.md",
            "\
---
title: Forbidden Log Frontmatter
---

# Log

## 2026-12-12

- Valid entry.

## 2026-02-29

- Invalid non-leap year.

## 1900-02-29

- Invalid non-leap century.

## 2026-12-12 - Release Notes

- Extra trailing text on heading.

## `2026-12-12`

- Inline code markup is not plain YYYY-MM-DD.

##
",
        );
        bundle.insert_markdown(
            "sub/log.md",
            "\
# Sub Log

## December 12, 2026

- Not ISO 8601.

Not A Date Setext
---
",
        );
        bundle.insert_markdown("other/log.md", "---\ntitle: Unclosed\n");

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_error));

        let triples: Vec<(&str, ValidationRule, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.rule, f.target.as_str()))
            .collect();
        assert_eq!(
            triples,
            vec![
                (
                    "log.md",
                    ValidationRule::InvalidLogFrontmatter,
                    "frontmatter"
                ),
                (
                    "log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## 2026-02-29"
                ),
                (
                    "log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## 1900-02-29"
                ),
                (
                    "log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## 2026-12-12 - Release Notes"
                ),
                (
                    "log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## `2026-12-12`"
                ),
                ("log.md", ValidationRule::InvalidLogDateHeading, "##"),
                (
                    "other/log.md",
                    ValidationRule::InvalidLogFrontmatter,
                    "frontmatter"
                ),
                (
                    "sub/log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## December 12, 2026"
                ),
                (
                    "sub/log.md",
                    ValidationRule::InvalidLogDateHeading,
                    "## Not A Date Setext"
                ),
            ]
        );
    }

    #[test]
    fn reports_conformance_errors_and_warnings_simultaneously_and_deterministically() {
        let build_bundle = |reverse: bool| {
            let mut bundle = BundleSnapshot::new();
            let entries = [
                ("README.md", "# Non-concept readme\n"),
                (
                    "concepts/bad-status.md",
                    "---\ntype: Metric\nstatus: retired\nstale_after: invalid\n---\n# Metric\n",
                ),
                (
                    "concepts/dup.md",
                    "---\ntype: Concept\ntype: Duplicate\n---\n# Dup\n",
                ),
                ("sub/index.md", "---\ntitle: Forbidden\n---\n# Sub\n"),
                ("log.md", "# Log\n\n## 2026-04-31\n"),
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

        let first = validate_bundle(&build_bundle(false));
        let second = validate_bundle(&build_bundle(true));
        assert_eq!(first, second);

        assert!(first.iter().any(ValidationFinding::is_error));
        assert!(first.iter().any(ValidationFinding::is_warning));

        let summary: Vec<(&str, ValidationSeverity, ValidationRule, &str)> = first
            .iter()
            .map(|f| (f.path.as_str(), f.severity, f.rule, f.target.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "README.md",
                    ValidationSeverity::Warning,
                    ValidationRule::NonConceptMarkdown,
                    "frontmatter"
                ),
                (
                    "concepts/bad-status.md",
                    ValidationSeverity::Warning,
                    ValidationRule::UnknownVocabularyValue,
                    "status"
                ),
                (
                    "concepts/bad-status.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedTimestamp,
                    "stale_after"
                ),
                (
                    "concepts/dup.md",
                    ValidationSeverity::Error,
                    ValidationRule::DuplicateFrontmatterKey,
                    "frontmatter"
                ),
                (
                    "log.md",
                    ValidationSeverity::Error,
                    ValidationRule::InvalidLogDateHeading,
                    "## 2026-04-31"
                ),
                (
                    "sub/index.md",
                    ValidationSeverity::Error,
                    ValidationRule::InvalidSubdirectoryIndex,
                    "frontmatter"
                ),
            ]
        );

        assert_eq!(
            first[0].to_string(),
            "README.md:1: warning: non-concept .md file: frontmatter: non-reserved .md file has no frontmatter"
        );
        assert_eq!(
            first[4].to_string(),
            "log.md:3: error: invalid log.md: ## 2026-04-31: log.md date heading \"2026-04-31\" is not a valid ISO 8601 YYYY-MM-DD calendar date"
        );
    }

    #[test]
    fn okf_version_rejects_malformed_version_strings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: \"v0.3\"\n---\n# Bad Version Format\n",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].severity, ValidationSeverity::Warning);
        assert_eq!(findings[0].rule, ValidationRule::MalformedFieldShape);
        assert_eq!(findings[0].target, "okf_version");
    }

    #[test]
    fn handles_reserved_thematic_breaks_multiline_setext_tags_and_empty_mappings() {
        let mut valid_bundle = BundleSnapshot::new();
        valid_bundle.insert_markdown("index.md", "# Plain Root Index Without Frontmatter\n");
        valid_bundle.insert_markdown(
            "sub/index.md",
            "# Sub\n\n---\n\nThematic break is allowed.\n",
        );
        valid_bundle.insert_markdown(
            "log.md",
            "# Log\n\n---\n\n## 2026-12-12\n\n### Details\n\n## 2026-12-13",
        );
        valid_bundle.insert_markdown(
            "concepts/verbatim-ts.md",
            "---\ntype: Concept\nstale_after: !<tag:yaml.org,2002:timestamp> 2026-06-30\n---\n",
        );
        assert!(validate_bundle(&valid_bundle).is_empty());

        let mut root_empty_map = BundleSnapshot::new();
        root_empty_map.insert_markdown("index.md", "---\n{}\n---\n# Empty Mapping Root\n");
        assert!(validate_bundle(&root_empty_map).is_empty());

        let mut root_unclosed = BundleSnapshot::new();
        root_unclosed.insert_markdown("index.md", "---\nokf_version: \"0.3\"\n");
        let root_findings = validate_bundle(&root_unclosed);
        assert_eq!(root_findings.len(), 1);
        assert_eq!(root_findings[0].severity, ValidationSeverity::Error);
        assert_eq!(root_findings[0].rule, ValidationRule::InvalidFrontmatter);

        let mut edge_bundle = BundleSnapshot::new();
        edge_bundle.insert_markdown("log.md", "Line one\nLine two\n---\n");
        edge_bundle.insert_markdown(
            "concepts/edge-shapes.md",
            "\
---
type: Concept
sources: {}
generated: {}
verified:
  - not-a-mapping
parameters:
  - not-a-mapping
executor:
  receipt: true
stale_after: !custom 2026-06-30
---
",
        );
        edge_bundle.insert_markdown(
            "concepts/bad-containers.md",
            "\
---
type: Concept
sources: not-a-list
parameters: 42
---
",
        );

        let findings = validate_bundle(&edge_bundle);
        assert!(
            findings
                .iter()
                .all(|f| !f.to_string().contains('\n') && !f.to_string().contains('\r')),
            "every formatted finding must be single-line"
        );
        let summary: Vec<(&str, ValidationSeverity, ValidationRule, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.severity, f.rule, f.target.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "concepts/bad-containers.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedFieldShape,
                    "sources"
                ),
                (
                    "concepts/bad-containers.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedFieldShape,
                    "parameters"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MissingRequiredKey,
                    "sources.resource"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MissingRequiredKey,
                    "generated.by"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedFieldShape,
                    "verified[0]"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedTimestamp,
                    "stale_after"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedFieldShape,
                    "parameters[0]"
                ),
                (
                    "concepts/edge-shapes.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedFieldShape,
                    "executor.receipt"
                ),
                (
                    "log.md",
                    ValidationSeverity::Error,
                    ValidationRule::InvalidLogDateHeading,
                    "## Line one Line two"
                ),
            ]
        );
    }

    #[test]
    fn severity_and_rule_display_labels_match_specification() {
        assert_eq!(ValidationSeverity::Error.to_string(), "error");
        assert_eq!(ValidationSeverity::Warning.to_string(), "warning");
        assert!(ValidationSeverity::Error.is_error());
        assert!(!ValidationSeverity::Error.is_warning());
        assert!(ValidationSeverity::Warning.is_warning());
        assert!(!ValidationSeverity::Warning.is_error());

        assert_eq!(
            ValidationRule::InvalidFrontmatter.to_string(),
            "invalid YAML frontmatter"
        );
        assert_eq!(
            ValidationRule::DuplicateFrontmatterKey.to_string(),
            "duplicate frontmatter keys"
        );
        assert_eq!(
            ValidationRule::InvalidSubdirectoryIndex.to_string(),
            "invalid subdirectory index.md"
        );
        assert_eq!(
            ValidationRule::InvalidLogFrontmatter.to_string(),
            "invalid log.md"
        );
        assert_eq!(
            ValidationRule::InvalidLogDateHeading.to_string(),
            "invalid log.md"
        );
        assert_eq!(
            ValidationRule::NonConceptMarkdown.to_string(),
            "non-concept .md file"
        );
        assert_eq!(
            ValidationRule::MissingRequiredKey.to_string(),
            "missing required entry key"
        );
        assert_eq!(
            ValidationRule::MalformedTimestamp.to_string(),
            "malformed timestamp"
        );
        assert_eq!(
            ValidationRule::MalformedFieldShape.to_string(),
            "malformed field shape"
        );
        assert_eq!(
            ValidationRule::UnknownVocabularyValue.to_string(),
            "unknown vocabulary value"
        );
        assert_eq!(
            ValidationRule::InvalidJsonSchemaFile.to_string(),
            "invalid JSON schema file"
        );
        assert_eq!(
            ValidationRule::InvalidDraft202012Schema.to_string(),
            "invalid Draft 2020-12 schema"
        );
        assert_eq!(
            ValidationRule::SchemaInvalidOkfType.to_string(),
            "schema missing or invalid x-okf-type"
        );
        assert_eq!(
            ValidationRule::DuplicateSchemaOkfType.to_string(),
            "duplicate schema x-okf-type"
        );
        assert_eq!(
            ValidationRule::SchemaExternalRef.to_string(),
            "schema with external or out-of-bundle $ref"
        );
        assert_eq!(
            ValidationRule::FrontmatterSchemaViolation.to_string(),
            "frontmatter schema violation"
        );
        assert_eq!(
            ValidationRule::UnrepresentableYamlValue.to_string(),
            "unrepresentable YAML frontmatter value"
        );
    }

    #[test]
    fn reports_exact_line_and_column_across_frontmatter_key_paths_duplicates_unclosed_and_log_headings()
     {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/paths.md",
            "\
---
type: Attested Computation
title: 123
tags:
  - valid
  - 456
sources:
  - title: Missing Resource
    last_modified: bad-ts
    usage_window:
      from: bad-from
      to: bad-to
usage_count: -1
usage_window:
  from: bad-root-from
generated:
  at: bad-gen-at
verified:
  - by: human:alice
    at: bad-ver-at
status: archived
stale_after: not-a-date
parameters:
  - name: p
    type: string
    required: \"yes\"
executor: { \u{540d}\u{524d}: \u{5024}, resource: 99 }
attester:
  resource: false
---

# Paths
",
        );
        bundle.insert_markdown(
            "concepts/dup.md",
            "\
---
type: Concept
sources:
  - resource: ./a.md
  - resource: ./b.md
    resource: ./c.md
---
",
        );
        bundle.insert_markdown("concepts/unclosed.md", "---\ntype: Concept\n");
        bundle.insert_markdown("concepts/nonmap.md", "---\n- seq\n---\n");
        bundle.insert_markdown(
            "log.md",
            "---\r\ntitle: Bad\r\n---\r\n\r\n# Log\r\n\r\n## 2026-02-29\r\n",
        );

        let findings = validate_bundle(&bundle);
        let find_one = |path: &str, target: &str| {
            findings
                .iter()
                .find(|f| f.path == path && f.target == target)
                .unwrap_or_else(|| panic!("missing finding for {path} / {target}: {findings:#?}"))
        };

        // Top-level and nested dotted/indexed key paths.
        assert_eq!(
            (
                find_one("concepts/paths.md", "title").line,
                find_one("concepts/paths.md", "title").column
            ),
            (3, 1)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "tags[1]").line,
                find_one("concepts/paths.md", "tags[1]").column
            ),
            (6, 5)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "sources[0].resource").line,
                find_one("concepts/paths.md", "sources[0].resource").column
            ),
            (8, 5)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "sources[0].last_modified").line,
                find_one("concepts/paths.md", "sources[0].last_modified").column
            ),
            (9, 5)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "sources[0].usage_window.from").line,
                find_one("concepts/paths.md", "sources[0].usage_window.from").column
            ),
            (11, 7)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "sources[0].usage_window.to").line,
                find_one("concepts/paths.md", "sources[0].usage_window.to").column
            ),
            (12, 7)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "usage_count").line,
                find_one("concepts/paths.md", "usage_count").column
            ),
            (13, 1)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "usage_window.from").line,
                find_one("concepts/paths.md", "usage_window.from").column
            ),
            (15, 3)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "generated.by").line,
                find_one("concepts/paths.md", "generated.by").column
            ),
            (16, 1)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "generated.at").line,
                find_one("concepts/paths.md", "generated.at").column
            ),
            (17, 3)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "verified[0].at").line,
                find_one("concepts/paths.md", "verified[0].at").column
            ),
            (20, 5)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "status").line,
                find_one("concepts/paths.md", "status").column
            ),
            (21, 1)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "stale_after").line,
                find_one("concepts/paths.md", "stale_after").column
            ),
            (22, 1)
        );
        // Missing top-level `runtime` on `Attested Computation` uses frontmatter start line 1.
        assert_eq!(
            (
                find_one("concepts/paths.md", "runtime").line,
                find_one("concepts/paths.md", "runtime").column
            ),
            (1, 1)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "parameters[0].required").line,
                find_one("concepts/paths.md", "parameters[0].required").column
            ),
            (26, 5)
        );
        // Full-width CJK characters before `resource` in flow mapping: col 20.
        assert_eq!(
            (
                find_one("concepts/paths.md", "executor.resource").line,
                find_one("concepts/paths.md", "executor.resource").column
            ),
            (27, 20)
        );
        assert_eq!(
            (
                find_one("concepts/paths.md", "attester.resource").line,
                find_one("concepts/paths.md", "attester.resource").column
            ),
            (29, 3)
        );

        // Duplicate key reports second occurrence line 6, col 5 and mentions first line 5 in message.
        let dup = find_one("concepts/dup.md", "frontmatter");
        assert_eq!((dup.line, dup.column), (6, 5));
        assert!(
            dup.message.contains("line 5"),
            "unexpected dup msg: {:?}",
            dup.message
        );
        assert!(
            dup.to_string()
                .starts_with("concepts/dup.md:6: error: duplicate frontmatter keys:")
        );

        // Unclosed delimiter and non-mapping root both report line 1, col 1.
        let unclosed = find_one("concepts/unclosed.md", "frontmatter");
        assert_eq!((unclosed.line, unclosed.column), (1, 1));
        let nonmap = find_one("concepts/nonmap.md", "frontmatter");
        assert_eq!((nonmap.line, nonmap.column), (1, 1));

        // CRLF log.md with forbidden frontmatter (line 1) + bad heading (line 7).
        let log_fm = find_one("log.md", "frontmatter");
        assert_eq!((log_fm.line, log_fm.column), (1, 1));
        let log_h2 = find_one("log.md", "## 2026-02-29");
        assert_eq!((log_h2.line, log_h2.column), (7, 1));
    }
}
