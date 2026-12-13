//! Pure offline JSON Schema Draft 2020-12 registry and raw YAML 1.2 frontmatter validator for
//! OKF v0.3 bundles (`docs/behaviors/validate.md`, `REQ-VAL-07`, `REQ-VAL-08`, `REQ-VAL-09`,
//! `REQ-VAL-10`).
//!
//! All functions in this module operate exclusively on explicit in-memory inputs without
//! performing filesystem, network, environment, process, stdio, or wall-clock I/O.

use core::error::Error;
use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use corvus_json_schema::{
    CompileOptions, Dialect, DocumentResolver, JsonSchemaResultsCollector, ResultsLevel,
    SchemaCompilationError, SchemaCompilationErrorKind, SchemaResult, Validator, compile_from_uri,
    compile_with, encode_pointer_segment,
};
use serde_json::{Map, Number, Value};

use crate::core::bundle::{SchemaEntry, is_json_path};
use crate::core::frontmatter::{SourcePosition, YamlMapping, YamlValue};
use crate::core::timestamp::{is_iso_full_date, is_okf_timestamp};
use crate::core::uri::{has_uri_scheme, percent_decode_segment};
use crate::core::validate::{ValidationFinding, ValidationRule, yaml_kind_name};

/// Canonical JSON Schema Draft 2020-12 meta-schema URI accepted offline when `$schema` is present
/// (`docs/behaviors/validate.md`).
pub const DRAFT_2020_12_META_SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

const SCHEMA_DIR_PREFIX: &str = ".schema/";
const BUNDLE_BASE_PREFIX: &str = "okfq-bundle://bundle/";
const GENERIC_SUBSCHEMA_MESSAGE: &str = "The value was expected to match the subschema.";

/// Returns `true` when `path` is a direct, non-dot `.json` file path under the bundle-root
/// `.schema/` directory (for example `.schema/metric.json`).
///
/// Subdirectory `.schema/` paths (such as `sub/.schema/a.json`), nested paths inside `.schema/`
/// (such as `.schema/nested/a.json`), dot-files inside `.schema/` (such as `.schema/.hidden.json`),
/// and non-`.json` files (such as `.schema/README.md` or `.schema/UPPER.JSON`) return `false`.
#[must_use]
pub fn is_bundle_root_schema_path(path: &str) -> bool {
    let Some(filename) = path.strip_prefix(SCHEMA_DIR_PREFIX) else {
        return false;
    };
    !filename.is_empty()
        && !filename.contains('/')
        && !filename.starts_with('.')
        && is_json_path(filename)
}

/// Lexical resolution outcome for a JSON Schema `$ref`, `$dynamicRef`, or `$recursiveRef` string
/// evaluated relative to a bundle-root `.schema/*.json` file without filesystem or network access.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SchemaRefTarget {
    /// Local reference within the same schema document (for example `#/$defs/tag` or `#`).
    Local,
    /// Relative or bundle-root-relative reference to a direct `.schema/*.json` file inside the
    /// bundle root (for example `.schema/common.json`).
    BundleSchema(String),
}

/// Typed reason a schema `$ref`, `$dynamicRef`, or `$recursiveRef` value was rejected lexically
/// (`docs/behaviors/validate.md`, `docs/designs/bundle-root-path-isolation.md`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SchemaRefError {
    /// Reference carries an RFC 3986 URI scheme (such as `http:`, `https:`, `file:`, or `urn:`) or
    /// a network-path authority (`//...`).
    ExternalUrl,
    /// Relative path escaped above the bundle root via `..`.
    EscapesBundleRoot,
    /// Path resolved lexically inside the bundle root, but outside the direct `.schema/*.json`
    /// scope (for example `../other.json` or `nested/other.json`).
    OutsideSchemaDirectory { resolved: String },
    /// Reference contained malformed percent-encoding, a query string, an empty segment, or a
    /// disallowed decoded character (`/` or NUL).
    InvalidReference { reason: &'static str },
}

impl fmt::Display for SchemaRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExternalUrl => {
                f.write_str("external URL $ref is disallowed (offline validation only)")
            }
            Self::EscapesBundleRoot => f.write_str("$ref resolves outside the bundle root"),
            Self::OutsideSchemaDirectory { resolved } => write!(
                f,
                "$ref resolves to {resolved:?}, outside direct bundle-root .schema/*.json files"
            ),
            Self::InvalidReference { reason } => write!(f, "invalid $ref path: {reason}"),
        }
    }
}

impl Error for SchemaRefError {}

/// Logically resolves `raw_ref` from `source_schema_path` (for example `.schema/metric.json`)
/// without issuing any filesystem or network call (`docs/designs/bundle-root-path-isolation.md`).
///
/// Only same-document local references (`#...` or `""`) and lexical references resolving to a
/// direct bundle-root `.schema/*.json` path are accepted.
///
/// # Errors
///
/// Returns [`SchemaRefError`] when `raw_ref` targets an external URL, escapes above the bundle
/// root, points outside direct `.schema/*.json` files, or has invalid path syntax.
pub fn resolve_schema_ref(
    source_schema_path: &str,
    raw_ref: &str,
) -> Result<SchemaRefTarget, SchemaRefError> {
    if has_uri_scheme(raw_ref) || raw_ref.starts_with("//") {
        return Err(SchemaRefError::ExternalUrl);
    }

    let path_part = match raw_ref.split_once('#') {
        Some((before, _fragment)) => before,
        None => raw_ref,
    };

    if path_part.contains('?') {
        return Err(SchemaRefError::InvalidReference {
            reason: "query strings are not permitted in bundle schema $ref",
        });
    }

    if path_part.is_empty() {
        return Ok(SchemaRefTarget::Local);
    }

    let (mut stack, rest) = if let Some(after_root) = path_part.strip_prefix('/') {
        if after_root.is_empty() {
            return Err(SchemaRefError::OutsideSchemaDirectory {
                resolved: String::new(),
            });
        }
        (Vec::new(), after_root)
    } else {
        (parent_directory_segments(source_schema_path), path_part)
    };

    let (trimmed, ended_with_slash) = match rest.strip_suffix('/') {
        Some(prefix) => (prefix, true),
        None => (rest, false),
    };

    if trimmed.is_empty() {
        return Err(SchemaRefError::InvalidReference {
            reason: "empty path segment",
        });
    }

    for raw_segment in trimmed.split('/') {
        if raw_segment.is_empty() {
            return Err(SchemaRefError::InvalidReference {
                reason: "empty path segment",
            });
        }

        let Ok(decoded) = percent_decode_segment(raw_segment) else {
            return Err(SchemaRefError::InvalidReference {
                reason: "malformed percent-encoding",
            });
        };

        if decoded.contains('/') || decoded.contains('\0') {
            return Err(SchemaRefError::InvalidReference {
                reason: "decoded segment contains '/' or NUL",
            });
        }

        match decoded.as_str() {
            "." => {}
            ".." => {
                if stack.pop().is_none() {
                    return Err(SchemaRefError::EscapesBundleRoot);
                }
            }
            _ => stack.push(decoded),
        }
    }

    let resolved = stack.join("/");
    if !ended_with_slash && is_bundle_root_schema_path(&resolved) {
        Ok(SchemaRefTarget::BundleSchema(resolved))
    } else {
        Err(SchemaRefError::OutsideSchemaDirectory { resolved })
    }
}

/// Typed error reported when a concept's raw YAML 1.2 frontmatter contains a value that cannot be
/// represented in JSON (`REQ-VAL-10`, `docs/behaviors/validate.md`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnrepresentableYamlError {
    /// Frontmatter path where the unrepresentable value or key occurred (for example `frontmatter`,
    /// `score`, `nested.ratio`, or `scores[1]`).
    pub path: String,
    /// Human-readable reason the YAML value cannot be represented in JSON.
    pub cause: String,
}

impl fmt::Display for UnrepresentableYamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.cause)
    }
}

impl Error for UnrepresentableYamlError {}

/// Converts a parsed raw YAML 1.2 [`YamlMapping`] to a [`serde_json::Value`] object without OKF
/// v0.3 Section 11.2 normalization (`REQ-VAL-10`, `docs/behaviors/validate.md`).
///
/// - Single scalar values remain scalars (never wrapped in one-item arrays).
/// - Empty strings (`""`), `null`, and empty lists (`[]`) remain present with their raw values.
/// - Plain YAML 1.2 date/timestamp scalars and explicitly `!!timestamp`-tagged YAML-native
///   dates/timestamps convert to RFC 3339 strings.
/// - Non-string mapping keys, non-finite floats (`.inf`, `-.inf`, `.nan`), invalid `!!timestamp`
///   values, and non-JSON custom YAML tags return typed [`UnrepresentableYamlError`] entries
///   without panicking.
///
/// # Errors
///
/// Returns `Err(Vec<UnrepresentableYamlError>)` containing every unrepresentable key or value
/// encountered during traversal.
pub fn yaml_mapping_to_json(mapping: &YamlMapping) -> Result<Value, Vec<UnrepresentableYamlError>> {
    match yaml_mapping_to_json_with_positions(mapping) {
        Ok(value) => Ok(value),
        Err(positioned) => Err(positioned.into_iter().map(|(err, _, _)| err).collect()),
    }
}

fn yaml_mapping_to_json_with_positions(
    mapping: &YamlMapping,
) -> Result<Value, Vec<(UnrepresentableYamlError, SourcePosition, bool)>> {
    let mut errors = Vec::new();
    let object = convert_mapping_to_json(mapping, "", &mut errors);
    if errors.is_empty() {
        Ok(Value::Object(object))
    } else {
        Err(errors)
    }
}

fn convert_mapping_to_json(
    mapping: &YamlMapping,
    path: &str,
    errors: &mut Vec<(UnrepresentableYamlError, SourcePosition, bool)>,
) -> Map<String, Value> {
    let mut object = Map::with_capacity(mapping.len());
    for (entry_index, (key, value)) in mapping.entries().iter().enumerate() {
        let key_pos = mapping.entry_key_position(entry_index);
        match key {
            YamlValue::String(name) => {
                let child_path = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                if let Some(json_value) =
                    convert_yaml_value_to_json(value, &child_path, key_pos, errors)
                {
                    object.insert(name.clone(), json_value);
                }
            }
            other => {
                let target_path = if path.is_empty() {
                    String::from("frontmatter")
                } else {
                    path.to_owned()
                };
                errors.push((
                    UnrepresentableYamlError {
                        path: target_path,
                        cause: format!(
                            "non-string mapping key ({}) cannot be represented in JSON",
                            yaml_kind_name(other)
                        ),
                    },
                    key_pos,
                    true,
                ));
            }
        }
    }
    object
}

fn convert_yaml_value_to_json(
    value: &YamlValue,
    path: &str,
    fallback_pos: SourcePosition,
    errors: &mut Vec<(UnrepresentableYamlError, SourcePosition, bool)>,
) -> Option<Value> {
    match value {
        YamlValue::Null => Some(Value::Null),
        YamlValue::Bool(flag) => Some(Value::Bool(*flag)),
        YamlValue::Integer(int_val) => Some(Value::Number(Number::from(*int_val))),
        YamlValue::Float(float_val) => {
            if float_val.is_nan() {
                errors.push((
                    UnrepresentableYamlError {
                        path: path.to_owned(),
                        cause: String::from("NaN float value (.nan) cannot be represented in JSON"),
                    },
                    fallback_pos,
                    false,
                ));
                return None;
            }
            if !float_val.is_finite() {
                let label = if float_val.is_sign_negative() {
                    "negative infinity float value (-.inf)"
                } else {
                    "positive infinity float value (.inf)"
                };
                errors.push((
                    UnrepresentableYamlError {
                        path: path.to_owned(),
                        cause: format!("{label} cannot be represented in JSON"),
                    },
                    fallback_pos,
                    false,
                ));
                return None;
            }
            match Number::from_f64(*float_val) {
                Some(number) => Some(Value::Number(number)),
                None => {
                    errors.push((
                        UnrepresentableYamlError {
                            path: path.to_owned(),
                            cause: String::from("float value cannot be represented in JSON"),
                        },
                        fallback_pos,
                        false,
                    ));
                    None
                }
            }
        }
        YamlValue::String(text) => Some(Value::String(text.clone())),
        YamlValue::Sequence(items) => {
            let mut array = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                if let Some(json_item) =
                    convert_yaml_value_to_json(item, &item_path, fallback_pos, errors)
                {
                    array.push(json_item);
                }
            }
            Some(Value::Array(array))
        }
        YamlValue::Mapping(mapping) => {
            let object = convert_mapping_to_json(mapping, path, errors);
            Some(Value::Object(object))
        }
        YamlValue::Tagged { tag, value: inner } => {
            if matches!(tag.as_str(), "tag:yaml.org,2002:timestamp" | "!!timestamp") {
                if let YamlValue::String(raw_ts) = inner.as_ref()
                    && let Some(rfc3339) = normalize_yaml_timestamp_to_rfc3339(raw_ts)
                {
                    return Some(Value::String(rfc3339));
                }
                errors.push((
                    UnrepresentableYamlError {
                        path: path.to_owned(),
                        cause: format!(
                            "YAML timestamp tag `{tag}` value cannot be converted to an RFC 3339 string"
                        ),
                    },
                    fallback_pos,
                    false,
                ));
                return None;
            }
            errors.push((
                UnrepresentableYamlError {
                    path: path.to_owned(),
                    cause: format!("YAML tag `{tag}` cannot be represented in JSON"),
                },
                fallback_pos,
                false,
            ));
            None
        }
    }
}

/// Converts an explicitly `!!timestamp`-tagged YAML-native date or timestamp string into a
/// canonical RFC 3339 string (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS(.frac)?(Z|[+-]HH:MM)`),
/// validating calendar dates, leap years, and leap seconds via [`is_okf_timestamp`].
fn normalize_yaml_timestamp_to_rfc3339(raw: &str) -> Option<String> {
    if is_iso_full_date(raw) {
        return Some(raw.to_owned());
    }

    let (date_part, rest) = split_timestamp_date_and_time(raw)?;
    let (year, month, day) = parse_yaml_ymd(date_part)?;
    let (hour, minute, second, frac, tz_part) = parse_yaml_hms_and_tz(rest)?;
    let tz = normalize_yaml_tz(tz_part)?;

    let candidate =
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{frac}{tz}");
    is_okf_timestamp(&candidate).then_some(candidate)
}

fn split_timestamp_date_and_time(raw: &str) -> Option<(&str, &str)> {
    let sep_idx = raw.find(['T', 't', ' ', '\t'])?;
    let date_part = raw.get(..sep_idx)?;
    let after_sep = raw.get(sep_idx..)?;
    let sep_byte = after_sep.as_bytes().first().copied()?;
    let time_part = if sep_byte == b'T' || sep_byte == b't' {
        after_sep.get(1..)?
    } else {
        after_sep.trim_start_matches([' ', '\t'])
    };
    if time_part.is_empty() {
        return None;
    }
    Some((date_part, time_part))
}

fn parse_yaml_ymd(date_part: &str) -> Option<(u16, u16, u16)> {
    let mut parts = date_part.split('-');
    let year_str = parts.next()?;
    let month_str = parts.next()?;
    let day_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if year_str.len() != 4
        || !(1..=2).contains(&month_str.len())
        || !(1..=2).contains(&day_str.len())
    {
        return None;
    }
    let year = parse_ascii_u16(year_str)?;
    let month = parse_ascii_u16(month_str)?;
    let day = parse_ascii_u16(day_str)?;
    Some((year, month, day))
}

fn parse_yaml_hms_and_tz(input: &str) -> Option<(u16, u16, u16, &str, &str)> {
    let (hour_str, after_hour) = input.split_once(':')?;
    let (minute_str, after_minute) = after_hour.split_once(':')?;
    if !(1..=2).contains(&hour_str.len()) || minute_str.len() != 2 {
        return None;
    }
    let hour = parse_ascii_u16(hour_str)?;
    let minute = parse_ascii_u16(minute_str)?;

    let second_str = after_minute.get(..2)?;
    let second = parse_ascii_u16(second_str)?;
    let mut rest = after_minute.get(2..)?;

    let frac = if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len == 0 {
            return None;
        }
        let frac_end = 1usize.checked_add(digits_len)?;
        let frac_slice = rest.get(..frac_end)?;
        rest = rest.get(frac_end..)?;
        frac_slice
    } else {
        ""
    };

    let tz_part = rest.trim_start_matches([' ', '\t']);
    Some((hour, minute, second, frac, tz_part))
}

fn normalize_yaml_tz(tz_part: &str) -> Option<String> {
    if tz_part.is_empty() || tz_part == "Z" || tz_part == "z" {
        return Some(String::from("Z"));
    }
    let (sign, rest) = if let Some(r) = tz_part.strip_prefix('+') {
        ('+', r)
    } else {
        ('-', tz_part.strip_prefix('-')?)
    };

    let (off_hour_str, off_min_str) = match rest.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        None => (rest, None),
    };
    if !(1..=2).contains(&off_hour_str.len()) {
        return None;
    }
    let off_hour = parse_ascii_u16(off_hour_str)?;
    let off_min = match off_min_str {
        Some(m) if m.len() == 2 => parse_ascii_u16(m)?,
        Some(_) => return None,
        None => 0,
    };
    Some(format!("{sign}{off_hour:02}:{off_min:02}"))
}

fn parse_ascii_u16(text: &str) -> Option<u16> {
    if text.is_empty() {
        return None;
    }
    let mut value = 0u16;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u16::from(byte - b'0'))?;
    }
    Some(value)
}

/// A compiled Draft 2020-12 schema bound to one exact case-sensitive concept `type`.
struct CompiledTypeSchema {
    schema_path: String,
    validator: Validator,
}

/// Pure offline registry of compiled Draft 2020-12 JSON Schemas keyed by exact case-sensitive
/// `"x-okf-type"` concept `type` strings (`docs/behaviors/validate.md`).
///
/// Built solely from in-memory [`SchemaEntry`] slices without performing any filesystem or network
/// I/O. Invalid or duplicated `.schema/*.json` files are excluded from the registry while other
/// valid, unambiguous schemas remain active.
#[derive(Default)]
pub struct SchemaRegistry {
    by_type: BTreeMap<String, CompiledTypeSchema>,
}

impl fmt::Debug for SchemaRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries: BTreeMap<&str, &str> = self
            .by_type
            .iter()
            .map(|(okf_type, compiled)| (okf_type.as_str(), compiled.schema_path.as_str()))
            .collect();
        f.debug_struct("SchemaRegistry")
            .field("by_type", &entries)
            .finish()
    }
}

struct ParsedSchemaFile {
    path: String,
    doc: Value,
    okf_type: Option<String>,
    bundle_file_refs: Vec<BundleFileRef>,
    embedded_ids: BTreeSet<String>,
    is_valid_draft_doc: bool,
    has_okf_type_error: bool,
    has_ref_error: bool,
}

struct BundleFileRef {
    keyword_path: String,
    raw_ref: String,
    target_path: String,
}

#[derive(Default)]
struct AstInspection {
    bad_schema_decls: Vec<(String, String)>,
    bad_refs: Vec<(String, String)>,
    bundle_file_refs: Vec<BundleFileRef>,
    embedded_ids: BTreeSet<String>,
}

impl SchemaRegistry {
    /// Creates an empty schema registry with no type mappings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a pure offline [`SchemaRegistry`] from in-memory `.schema/*.json` entries and
    /// returns the compiled registry alongside all schema definition `error`-severity findings in
    /// deterministic sorted path order (`docs/behaviors/validate.md`, `REQ-VAL-07`, `REQ-VAL-08`,
    /// `REQ-VAL-09`).
    ///
    /// Entries outside direct bundle-root `.schema/*.json` paths are ignored. Invalid JSON files,
    /// invalid Draft 2020-12 schemas (including unsupported `$schema` URIs), schemas missing or
    /// declaring empty/non-string `"x-okf-type"` (including boolean schemas), duplicated
    /// `"x-okf-type"` declarations, and schemas containing external or out-of-bundle `$ref`
    /// targets emit `error`-severity [`ValidationFinding`] values and are excluded from validating
    /// concepts, while other valid, unambiguous schemas continue to compile and validate.
    #[must_use]
    pub fn from_entries(entries: &[SchemaEntry]) -> (Self, Vec<ValidationFinding>) {
        // Filter to direct bundle-root `.schema/*.json` entries in deterministic sorted order.
        let mut ordered_entries: BTreeMap<&str, &str> = BTreeMap::new();
        for entry in entries {
            if is_bundle_root_schema_path(&entry.path) {
                ordered_entries.insert(entry.path.as_str(), entry.content.as_str());
            }
        }

        if ordered_entries.is_empty() {
            return (Self::new(), Vec::new());
        }

        let mut findings = Vec::new();
        let meta_validator = match compile_draft202012_metaschema() {
            Ok(validator) => validator,
            Err(err) => {
                for path in ordered_entries.keys() {
                    findings.push(ValidationFinding::error(
                        path,
                        ValidationRule::InvalidDraft202012Schema,
                        "schema",
                        format!("Draft 2020-12 meta-schema unavailable: {err}"),
                    ));
                }
                return (Self::new(), findings);
            }
        };

        let all_entry_paths: BTreeSet<String> = ordered_entries
            .keys()
            .map(|path| (*path).to_owned())
            .collect();

        // Pass 1: JSON parsing, `$schema` & Draft 2020-12 meta-schema validation, `x-okf-type`,
        // and static lexical `$ref` checks.
        let mut parsed_files: Vec<ParsedSchemaFile> = Vec::with_capacity(ordered_entries.len());
        let mut per_file_findings: BTreeMap<String, Vec<ValidationFinding>> = BTreeMap::new();

        for (path, content) in &ordered_entries {
            let file_findings = per_file_findings.entry((*path).to_owned()).or_default();
            let doc: Value = match serde_json::from_str(content) {
                Ok(value) => value,
                Err(err) => {
                    file_findings.push(ValidationFinding::error_at(
                        path,
                        SourcePosition::new(err.line().max(1), err.column().max(1)),
                        ValidationRule::InvalidJsonSchemaFile,
                        "json",
                        format!("invalid JSON: {err}"),
                    ));
                    continue;
                }
            };

            if !doc.is_object() && !doc.is_boolean() {
                file_findings.push(ValidationFinding::error(
                    path,
                    ValidationRule::InvalidDraft202012Schema,
                    "schema",
                    format!(
                        "Draft 2020-12 schema root must be a JSON object or boolean, got {}",
                        json_kind_name(&doc)
                    ),
                ));
                continue;
            }

            let mut inspection = AstInspection::default();
            inspect_schema_ast(path, &doc, "", false, &mut inspection);

            let mut is_valid_draft_doc = true;
            let mut reported_bad_schema_pointers: BTreeSet<String> = BTreeSet::new();
            for (kw_path, reason) in &inspection.bad_schema_decls {
                is_valid_draft_doc = false;
                reported_bad_schema_pointers.insert(format!("/{kw_path}"));
                file_findings.push(ValidationFinding::error(
                    path,
                    ValidationRule::InvalidDraft202012Schema,
                    kw_path.clone(),
                    reason.clone(),
                ));
            }

            let meta_violations = validate_against_metaschema(&meta_validator, &doc);
            for (instance_pointer, message) in meta_violations {
                if reported_bad_schema_pointers.contains(&instance_pointer) {
                    continue;
                }
                is_valid_draft_doc = false;
                let target = pointer_to_keyword_path(&instance_pointer);
                file_findings.push(ValidationFinding::error(
                    path,
                    ValidationRule::InvalidDraft202012Schema,
                    target,
                    format!("violates Draft 2020-12 meta-schema: {message}"),
                ));
            }

            let (okf_type, has_okf_type_error) = match &doc {
                Value::Bool(_) => {
                    file_findings.push(ValidationFinding::error(
                        path,
                        ValidationRule::SchemaInvalidOkfType,
                        "x-okf-type",
                        "boolean schema does not declare a non-empty string \"x-okf-type\"",
                    ));
                    (None, true)
                }
                Value::Object(map) => match map.get("x-okf-type") {
                    None => {
                        file_findings.push(ValidationFinding::error(
                            path,
                            ValidationRule::SchemaInvalidOkfType,
                            "x-okf-type",
                            "missing required \"x-okf-type\" string keyword",
                        ));
                        (None, true)
                    }
                    Some(Value::String(value)) if value.trim().is_empty() => {
                        file_findings.push(ValidationFinding::error(
                            path,
                            ValidationRule::SchemaInvalidOkfType,
                            "x-okf-type",
                            "\"x-okf-type\" must be a non-empty string",
                        ));
                        (None, true)
                    }
                    Some(Value::String(value)) => (Some(value.clone()), false),
                    Some(other) => {
                        file_findings.push(ValidationFinding::error(
                            path,
                            ValidationRule::SchemaInvalidOkfType,
                            "x-okf-type",
                            format!(
                                "\"x-okf-type\" must be a non-empty string, got {}",
                                json_kind_name(other)
                            ),
                        ));
                        (None, true)
                    }
                },
                _ => (None, true),
            };

            let mut has_ref_error = false;
            for (kw_path, message) in &inspection.bad_refs {
                has_ref_error = true;
                file_findings.push(ValidationFinding::error(
                    path,
                    ValidationRule::SchemaExternalRef,
                    kw_path.clone(),
                    message.clone(),
                ));
            }

            parsed_files.push(ParsedSchemaFile {
                path: (*path).to_owned(),
                doc,
                okf_type,
                bundle_file_refs: inspection.bundle_file_refs,
                embedded_ids: inspection.embedded_ids,
                is_valid_draft_doc,
                has_okf_type_error,
                has_ref_error,
            });
        }

        // Pass 2a: Detect duplicate `"x-okf-type"` declarations (exact case-sensitive match).
        let mut paths_by_type: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in &parsed_files {
            if let Some(okf_type) = &file.okf_type {
                paths_by_type
                    .entry(okf_type.clone())
                    .or_default()
                    .push(file.path.clone());
            }
        }

        let mut duplicated_types: BTreeSet<String> = BTreeSet::new();
        for (okf_type, paths) in &paths_by_type {
            if let Some((first_path, duplicate_paths)) = paths.split_first()
                && !duplicate_paths.is_empty()
            {
                duplicated_types.insert(okf_type.clone());
                for dup_path in duplicate_paths {
                    per_file_findings
                        .entry(dup_path.clone())
                        .or_default()
                        .push(ValidationFinding::error(
                            dup_path,
                            ValidationRule::DuplicateSchemaOkfType,
                            "x-okf-type",
                            format!(
                                "duplicate \"x-okf-type\" value {okf_type:?} also declared in {first_path}"
                            ),
                        ));
                }
            }
        }

        // Pass 2b: Verify cross-file `.schema/*.json` `$ref` targets exist and are valid Draft
        // 2020-12 documents without disallowed `$ref`s (transitive fixed-point check).
        let mut resolvable_paths: BTreeSet<String> = parsed_files
            .iter()
            .filter(|file| file.is_valid_draft_doc && !file.has_ref_error)
            .map(|file| file.path.clone())
            .collect();

        for file in &mut parsed_files {
            let file_findings = per_file_findings.entry(file.path.clone()).or_default();
            for dep in &file.bundle_file_refs {
                if file.embedded_ids.contains(&dep.target_path) {
                    continue;
                }
                if !all_entry_paths.contains(&dep.target_path) {
                    file.has_ref_error = true;
                    resolvable_paths.remove(&file.path);
                    file_findings.push(ValidationFinding::error(
                        &file.path,
                        ValidationRule::SchemaExternalRef,
                        dep.keyword_path.clone(),
                        format!(
                            "$ref {:?} resolves to {:?}, which is not an in-bundle .schema/*.json file (missing or excluded outside the bundle root)",
                            dep.raw_ref, dep.target_path
                        ),
                    ));
                }
            }
        }

        // Fixed-point pruning for transitive references to invalid `.schema/*.json` documents.
        let mut reported_invalid_targets: BTreeSet<(String, String)> = BTreeSet::new();
        loop {
            let mut removed_any = false;
            for file in &mut parsed_files {
                if !resolvable_paths.contains(&file.path) {
                    continue;
                }
                for dep in &file.bundle_file_refs {
                    if file.embedded_ids.contains(&dep.target_path) {
                        continue;
                    }
                    if !resolvable_paths.contains(&dep.target_path) {
                        file.is_valid_draft_doc = false;
                        resolvable_paths.remove(&file.path);
                        removed_any = true;
                        let key = (file.path.clone(), dep.keyword_path.clone());
                        if reported_invalid_targets.insert(key) {
                            per_file_findings
                                .entry(file.path.clone())
                                .or_default()
                                .push(ValidationFinding::error(
                                    &file.path,
                                    ValidationRule::InvalidDraft202012Schema,
                                    dep.keyword_path.clone(),
                                    format!(
                                        "$ref {:?} targets invalid schema {:?}",
                                        dep.raw_ref, dep.target_path
                                    ),
                                ));
                        }
                    }
                }
            }
            if !removed_any {
                break;
            }
        }

        // Pass 3: Compile valid, unambiguous schemas with a strictly offline bundle-confined
        // document resolver.
        let docs_by_path: Arc<BTreeMap<String, Value>> = Arc::new(
            parsed_files
                .iter()
                .filter(|file| resolvable_paths.contains(&file.path))
                .map(|file| (file.path.clone(), file.doc.clone()))
                .collect(),
        );
        let resolver: DocumentResolver = Arc::new(move |uri: &str| {
            let path = decode_bundle_schema_uri(uri)?;
            docs_by_path.get(&path).cloned()
        });

        let mut registry = Self::new();
        for file in &parsed_files {
            if !file.is_valid_draft_doc || file.has_okf_type_error || file.has_ref_error {
                continue;
            }
            let Some(okf_type) = &file.okf_type else {
                continue;
            };
            if duplicated_types.contains(okf_type) {
                continue;
            }

            let options = CompileOptions {
                default_dialect: Dialect::Draft202012,
                assert_format: Some(false),
                resolve_document: Some(Arc::clone(&resolver)),
                base_uri: Some(bundle_schema_uri(&file.path)),
                ..CompileOptions::default()
            };

            match compile_with(&file.doc, &options) {
                Ok(validator) => {
                    registry.by_type.insert(
                        okf_type.clone(),
                        CompiledTypeSchema {
                            schema_path: file.path.clone(),
                            validator,
                        },
                    );
                }
                Err(err) => {
                    per_file_findings
                        .entry(file.path.clone())
                        .or_default()
                        .push(ValidationFinding::error(
                            &file.path,
                            ValidationRule::InvalidDraft202012Schema,
                            compilation_error_target(&err),
                            format!("failed to compile Draft 2020-12 schema: {err}"),
                        ));
                }
            }
        }

        for (_, mut file_findings) in per_file_findings {
            findings.append(&mut file_findings);
        }

        (registry, findings)
    }

    /// Returns `true` when no valid, unambiguous schemas are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_type.is_empty()
    }

    /// Returns the number of compiled schemas registered by unique `"x-okf-type"`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_type.len()
    }

    /// Returns the bundle-relative `.schema/*.json` path registered for exact case-sensitive
    /// `concept_type`, if present.
    #[must_use]
    pub fn schema_path_for_type(&self, concept_type: &str) -> Option<&str> {
        self.by_type
            .get(concept_type)
            .map(|compiled| compiled.schema_path.as_str())
    }

    /// Validates a concept's raw YAML 1.2 frontmatter mapping against the schema whose
    /// `"x-okf-type"` exactly matches `concept_type` (case-sensitive) and returns any
    /// `error`-severity findings (`REQ-VAL-08`, `REQ-VAL-10`).
    ///
    /// Concepts whose `concept_type` has no matching schema return an empty `Vec`.
    #[must_use]
    pub fn validate_concept(
        &self,
        concept_path: &str,
        concept_type: &str,
        mapping: &YamlMapping,
    ) -> Vec<ValidationFinding> {
        let mut findings = Vec::new();
        self.validate_concept_into(concept_path, concept_type, mapping, &mut findings);
        findings
    }

    /// Appends any schema validation findings for a concept into `findings`.
    pub(crate) fn validate_concept_into(
        &self,
        concept_path: &str,
        concept_type: &str,
        mapping: &YamlMapping,
        findings: &mut Vec<ValidationFinding>,
    ) {
        let Some(compiled) = self.by_type.get(concept_type) else {
            return;
        };

        let json_data = match yaml_mapping_to_json_with_positions(mapping) {
            Ok(data) => data,
            Err(unrepresentable_errors) => {
                for (err, key_pos, is_non_string_key) in unrepresentable_errors {
                    let pos = if is_non_string_key {
                        key_pos
                    } else {
                        let resolved = mapping.resolve_path_position(&err.path);
                        if resolved == SourcePosition::START {
                            key_pos
                        } else {
                            resolved
                        }
                    };
                    findings.push(ValidationFinding::error_at(
                        concept_path,
                        pos,
                        ValidationRule::UnrepresentableYamlValue,
                        err.path,
                        format!("schema {}: {}", compiled.schema_path, err.cause),
                    ));
                }
                return;
            }
        };

        let mut collector = JsonSchemaResultsCollector::new(ResultsLevel::Detailed);
        match compiled.validator.try_evaluate(&json_data, &mut collector) {
            Ok(true) => {}
            Ok(false) => {
                let violations = extract_leaf_violations(collector.results());
                if violations.is_empty() {
                    findings.push(ValidationFinding::error(
                        concept_path,
                        ValidationRule::FrontmatterSchemaViolation,
                        "schema",
                        format!(
                            "schema {}: frontmatter does not satisfy schema",
                            compiled.schema_path
                        ),
                    ));
                    return;
                }

                for violation in violations {
                    let pos = mapping
                        .resolve_json_pointer_position(&violation.document_evaluation_location);
                    let keyword_path = pointer_to_keyword_path(&violation.evaluation_location);
                    let message = if violation.document_evaluation_location.is_empty() {
                        format!("schema {}: {}", compiled.schema_path, violation.message)
                    } else {
                        format!(
                            "schema {} at {}: {}",
                            compiled.schema_path,
                            violation.document_evaluation_location,
                            violation.message
                        )
                    };
                    findings.push(ValidationFinding::error_at(
                        concept_path,
                        pos,
                        ValidationRule::FrontmatterSchemaViolation,
                        keyword_path,
                        message,
                    ));
                }
            }
            Err(eval_err) => {
                findings.push(ValidationFinding::error(
                    concept_path,
                    ValidationRule::FrontmatterSchemaViolation,
                    "schema",
                    format!(
                        "schema {}: evaluation failed: {eval_err}",
                        compiled.schema_path
                    ),
                ));
            }
        }
    }
}

fn compile_draft202012_metaschema() -> Result<Validator, SchemaCompilationError> {
    let options = CompileOptions {
        default_dialect: Dialect::Draft202012,
        assert_format: Some(false),
        ..CompileOptions::default()
    };
    compile_from_uri(DRAFT_2020_12_META_SCHEMA_URI, &options)
}

/// Validates a parsed JSON Schema document against the embedded Draft 2020-12 meta-schema and
/// returns deduplicated `(instance_pointer, message)` pairs in deterministic order.
fn validate_against_metaschema(meta_validator: &Validator, doc: &Value) -> Vec<(String, String)> {
    let mut collector = JsonSchemaResultsCollector::new(ResultsLevel::Detailed);
    match meta_validator.try_evaluate(doc, &mut collector) {
        Ok(true) => Vec::new(),
        Ok(false) => {
            let leaves = extract_leaf_violations(collector.results());
            let mut by_instance: BTreeMap<String, String> = BTreeMap::new();
            for leaf in leaves {
                by_instance
                    .entry(leaf.document_evaluation_location)
                    .or_insert(leaf.message);
            }
            if by_instance.is_empty() {
                return vec![(
                    String::new(),
                    String::from("schema does not conform to Draft 2020-12 meta-schema"),
                )];
            }
            by_instance.into_iter().collect()
        }
        Err(eval_err) => vec![(String::new(), eval_err.to_string())],
    }
}

struct LeafViolation {
    evaluation_location: String,
    document_evaluation_location: String,
    message: String,
}

/// Filters `JsonSchemaResultsCollector` rows to leaf violation rows (dropping redundant parent
/// subschema summary wrappers) in deterministic sorted order.
fn extract_leaf_violations(results: &[SchemaResult]) -> Vec<LeafViolation> {
    let failures: Vec<&SchemaResult> = results.iter().filter(|row| !row.is_match).collect();
    let mut deduplicated: BTreeMap<(String, String), String> = BTreeMap::new();

    for (idx, row) in failures.iter().enumerate() {
        let has_deeper_child = failures.iter().enumerate().any(|(other_idx, other)| {
            other_idx != idx
                && is_strict_pointer_descendant(
                    &row.evaluation_location,
                    &other.evaluation_location,
                )
                && is_same_or_pointer_descendant(
                    &row.document_evaluation_location,
                    &other.document_evaluation_location,
                )
        });
        if has_deeper_child {
            continue;
        }

        let key = (
            row.evaluation_location.clone(),
            row.document_evaluation_location.clone(),
        );
        let candidate_msg = if row.message.is_empty() {
            if row.evaluation_location.ends_with("/additionalProperties") {
                String::from("additional property is not allowed")
            } else {
                String::from("value is disallowed by schema")
            }
        } else {
            row.message.clone()
        };

        deduplicated
            .entry(key)
            .and_modify(|existing| {
                if existing == GENERIC_SUBSCHEMA_MESSAGE
                    && candidate_msg != GENERIC_SUBSCHEMA_MESSAGE
                {
                    *existing = candidate_msg.clone();
                }
            })
            .or_insert(candidate_msg);
    }

    deduplicated
        .into_iter()
        .map(
            |((evaluation_location, document_evaluation_location), message)| LeafViolation {
                evaluation_location,
                document_evaluation_location,
                message,
            },
        )
        .collect()
}

fn is_strict_pointer_descendant(ancestor: &str, candidate: &str) -> bool {
    if ancestor.is_empty() {
        !candidate.is_empty()
    } else {
        candidate
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

fn is_same_or_pointer_descendant(ancestor: &str, candidate: &str) -> bool {
    ancestor == candidate || is_strict_pointer_descendant(ancestor, candidate)
}

fn pointer_to_keyword_path(pointer: &str) -> String {
    let trimmed = pointer.strip_prefix('/').unwrap_or(pointer);
    if trimmed.is_empty() {
        String::from("schema")
    } else {
        trimmed.to_owned()
    }
}

fn compilation_error_target(err: &SchemaCompilationError) -> &'static str {
    match err.kind() {
        SchemaCompilationErrorKind::InvalidPattern
        | SchemaCompilationErrorKind::PatternTooLarge(_)
        | SchemaCompilationErrorKind::PatternMatchLimit(_) => "pattern",
        _ => {
            if err.message().contains("reference") || err.message().contains("$ref") {
                "$ref"
            } else {
                "schema"
            }
        }
    }
}

/// Recursively inspects a Draft 2020-12 schema AST to enforce:
/// - `$schema` (when present) must be the exact Draft 2020-12 meta-schema URI;
/// - `$ref`, `$dynamicRef`, and `$recursiveRef` must never target external URLs or paths outside
///   direct bundle-root `.schema/*.json` files.
fn inspect_schema_ast(
    schema_path: &str,
    node: &Value,
    pointer: &str,
    enclosing_external_base: bool,
    out: &mut AstInspection,
) {
    let Value::Object(map) = node else {
        return;
    };

    let mut current_external_base = enclosing_external_base;

    if let Some(id_val) = map.get("$id")
        && let Value::String(id_str) = id_val
    {
        let id_without_fragment = match id_str.split_once('#') {
            Some((before, _)) => before,
            None => id_str.as_str(),
        };
        if !id_without_fragment.is_empty() {
            match resolve_schema_ref(schema_path, id_without_fragment) {
                Ok(SchemaRefTarget::BundleSchema(resolved)) => {
                    out.embedded_ids.insert(resolved);
                    current_external_base = false;
                }
                Ok(SchemaRefTarget::Local) => {}
                Err(_) => {
                    current_external_base = true;
                }
            }
        }
    }

    if let Some(schema_val) = map.get("$schema") {
        let kw_path = join_keyword_path(pointer, "$schema");
        match schema_val {
            Value::String(uri) if uri == DRAFT_2020_12_META_SCHEMA_URI => {}
            Value::String(uri) => out.bad_schema_decls.push((
                kw_path,
                format!(
                    "unsupported $schema {uri:?} (only Draft 2020-12 {DRAFT_2020_12_META_SCHEMA_URI:?} is supported offline)"
                ),
            )),
            other => out.bad_schema_decls.push((
                kw_path,
                format!(
                    "$schema must be string {DRAFT_2020_12_META_SCHEMA_URI:?}, got {}",
                    json_kind_name(other)
                ),
            )),
        }
    }

    for ref_kw in ["$ref", "$dynamicRef", "$recursiveRef"] {
        if let Some(Value::String(raw_ref)) = map.get(ref_kw) {
            let kw_path = join_keyword_path(pointer, ref_kw);
            match resolve_schema_ref(schema_path, raw_ref) {
                Ok(SchemaRefTarget::Local) => {}
                Ok(SchemaRefTarget::BundleSchema(target_path)) => {
                    if current_external_base {
                        out.bad_refs.push((
                            kw_path,
                            format!(
                                "{ref_kw} {raw_ref:?}: relative reference resolves against external $id URI"
                            ),
                        ));
                    } else {
                        out.bundle_file_refs.push(BundleFileRef {
                            keyword_path: kw_path,
                            raw_ref: raw_ref.clone(),
                            target_path,
                        });
                    }
                }
                Err(err) => out
                    .bad_refs
                    .push((kw_path, format!("{ref_kw} {raw_ref:?}: {err}"))),
            }
        }
    }

    for (key, value) in map {
        match key.as_str() {
            // Single subschema keywords in Draft 2020-12.
            "additionalProperties"
            | "not"
            | "items"
            | "contains"
            | "propertyNames"
            | "if"
            | "then"
            | "else"
            | "unevaluatedProperties"
            | "unevaluatedItems"
            | "contentSchema" => {
                if value.is_object() || value.is_boolean() {
                    let child_ptr = join_keyword_path(pointer, key);
                    inspect_schema_ast(schema_path, value, &child_ptr, current_external_base, out);
                }
            }
            // Array-of-subschemas keywords in Draft 2020-12.
            "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                if let Value::Array(items) = value {
                    let array_ptr = join_keyword_path(pointer, key);
                    for (index, item) in items.iter().enumerate() {
                        if item.is_object() || item.is_boolean() {
                            let item_ptr = format!("{array_ptr}/{index}");
                            inspect_schema_ast(
                                schema_path,
                                item,
                                &item_ptr,
                                current_external_base,
                                out,
                            );
                        }
                    }
                }
            }
            // Map-of-subschemas keywords in Draft 2020-12 (plus legacy `definitions` / `dependencies`).
            "$defs" | "definitions" | "properties" | "patternProperties" | "dependentSchemas"
            | "dependencies" => {
                if let Value::Object(entries) = value {
                    let map_ptr = join_keyword_path(pointer, key);
                    for (entry_key, entry_val) in entries {
                        if entry_val.is_object() || entry_val.is_boolean() {
                            let entry_ptr = join_keyword_path(&map_ptr, entry_key);
                            inspect_schema_ast(
                                schema_path,
                                entry_val,
                                &entry_ptr,
                                current_external_base,
                                out,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn join_keyword_path(parent: &str, segment: &str) -> String {
    let encoded = encode_pointer_segment(segment);
    if parent.is_empty() {
        encoded.into_owned()
    } else {
        format!("{parent}/{encoded}")
    }
}

fn parent_directory_segments(path: &str) -> Vec<String> {
    let trimmed = path.trim_matches('/');
    match trimmed.rsplit_once('/') {
        Some((dir, _file)) => dir
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    }
}

fn bundle_schema_uri(bundle_relative_path: &str) -> String {
    let mut uri = String::from(BUNDLE_BASE_PREFIX);
    for (index, segment) in bundle_relative_path.split('/').enumerate() {
        if index > 0 {
            uri.push('/');
        }
        percent_encode_segment(segment, &mut uri);
    }
    uri
}

fn decode_bundle_schema_uri(uri: &str) -> Option<String> {
    let raw_rel = uri.strip_prefix(BUNDLE_BASE_PREFIX)?;
    if raw_rel.is_empty() {
        return None;
    }
    let mut segments = Vec::new();
    for raw_segment in raw_rel.split('/') {
        if raw_segment.is_empty() {
            return None;
        }
        let Ok(decoded) = percent_decode_segment(raw_segment) else {
            return None;
        };
        if decoded.contains('/') || decoded.contains('\0') {
            return None;
        }
        segments.push(decoded);
    }
    let path = segments.join("/");
    is_bundle_root_schema_path(&path).then_some(path)
}

fn percent_encode_segment(segment: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            let hi = usize::from(byte >> 4);
            let lo = usize::from(byte & 0x0f);
            if let (Some(&hi_ch), Some(&lo_ch)) = (HEX.get(hi), HEX.get(lo)) {
                out.push(char::from(hi_ch));
                out.push(char::from(lo_ch));
            }
        }
    }
}

fn json_kind_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        DRAFT_2020_12_META_SCHEMA_URI, SchemaRefError, SchemaRefTarget, SchemaRegistry,
        is_bundle_root_schema_path, resolve_schema_ref, yaml_mapping_to_json,
    };
    use crate::core::bundle::{BundleSnapshot, SchemaEntry};
    use crate::core::frontmatter::parse_frontmatter_yaml;
    use crate::core::validate::{
        ValidationFinding, ValidationRule, ValidationSeverity, validate_bundle,
    };

    #[test]
    fn bundle_root_schema_path_matches_only_direct_non_dot_json_files() {
        assert!(is_bundle_root_schema_path(".schema/metric.json"));
        assert!(is_bundle_root_schema_path(".schema/Metric.v2.json"));
        assert!(is_bundle_root_schema_path(".schema/my schema.json"));

        assert!(!is_bundle_root_schema_path(".schema/.hidden.json"));
        assert!(!is_bundle_root_schema_path(".schema/.json"));
        assert!(!is_bundle_root_schema_path(".schema/README.md"));
        assert!(!is_bundle_root_schema_path(".schema/UPPER.JSON"));
        assert!(!is_bundle_root_schema_path(".schema/nested/a.json"));
        assert!(!is_bundle_root_schema_path("sub/.schema/a.json"));
        assert!(!is_bundle_root_schema_path(".SCHEMA/a.json"));
        assert!(!is_bundle_root_schema_path("metric.json"));
        assert!(!is_bundle_root_schema_path(""));
    }

    #[test]
    fn lexical_schema_ref_resolution_accepts_local_and_sibling_schema_and_rejects_external() {
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "#/$defs/tag"),
            Ok(SchemaRefTarget::Local)
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "#"),
            Ok(SchemaRefTarget::Local)
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", ""),
            Ok(SchemaRefTarget::Local)
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "common.json"),
            Ok(SchemaRefTarget::BundleSchema(".schema/common.json".into()))
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "./common.json#/$defs/tag"),
            Ok(SchemaRefTarget::BundleSchema(".schema/common.json".into()))
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "/.schema/common.json#/$defs/tag"),
            Ok(SchemaRefTarget::BundleSchema(".schema/common.json".into()))
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "../.schema/common.json"),
            Ok(SchemaRefTarget::BundleSchema(".schema/common.json".into()))
        );
        assert_eq!(
            resolve_schema_ref(".schema/metric.json", "my%20common.json#/$defs/x"),
            Ok(SchemaRefTarget::BundleSchema(
                ".schema/my common.json".into()
            ))
        );

        // External URLs (any URI scheme or network-path authority).
        for ext in [
            "https://example.com/schema.json",
            "http://example.com/schema.json#/$defs/a",
            "HTTPS://json-schema.org/draft/2020-12/schema",
            "file:///etc/passwd",
            "urn:example:schema",
            "//example.com/schema.json",
        ] {
            assert_eq!(
                resolve_schema_ref(".schema/metric.json", ext),
                Err(SchemaRefError::ExternalUrl),
                "{ext} must be rejected as external URL"
            );
        }

        // Escaping above bundle root.
        for escaping in [
            "../../outside.json",
            "/../outside.json",
            "%2e%2e/%2e%2e/outside.json",
            "a/../../../outside.json",
        ] {
            assert_eq!(
                resolve_schema_ref(".schema/metric.json", escaping),
                Err(SchemaRefError::EscapesBundleRoot),
                "{escaping} must be rejected as escaping bundle root"
            );
        }

        // Inside bundle root but outside direct `.schema/*.json`.
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "../outside.json"),
            Err(SchemaRefError::OutsideSchemaDirectory { resolved }) if resolved == "outside.json"
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "/other.json"),
            Err(SchemaRefError::OutsideSchemaDirectory { resolved }) if resolved == "other.json"
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "nested/sub.json"),
            Err(SchemaRefError::OutsideSchemaDirectory { resolved }) if resolved == ".schema/nested/sub.json"
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", ".hidden.json"),
            Err(SchemaRefError::OutsideSchemaDirectory { resolved }) if resolved == ".schema/.hidden.json"
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "notes.txt"),
            Err(SchemaRefError::OutsideSchemaDirectory { resolved }) if resolved == ".schema/notes.txt"
        ));

        // Malformed references.
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "bad%ZZ.json"),
            Err(SchemaRefError::InvalidReference { .. })
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "common.json?v=1"),
            Err(SchemaRefError::InvalidReference { .. })
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "a//b.json"),
            Err(SchemaRefError::InvalidReference { .. })
        ));
        assert!(matches!(
            resolve_schema_ref(".schema/metric.json", "a%2Fb.json"),
            Err(SchemaRefError::InvalidReference { .. })
        ));
    }

    #[test]
    fn raw_yaml_to_json_preserves_scalars_empty_values_and_converts_timestamps() {
        let yaml = "\
type: Metric
title: \"\"
description: null
tags: single-tag
empty_tags: []
count: 42
ratio: 0.5
active: true
plain_date: 2026-06-30
plain_datetime: 2026-06-30T14:00:00Z
plain_space_dt: 2026-06-30 14:00:00+09:00
tagged_date: !<tag:yaml.org,2002:timestamp> 2026-06-30
tagged_datetime: !<tag:yaml.org,2002:timestamp> 2026-06-30T14:00:00Z
tagged_space_dt: !<tag:yaml.org,2002:timestamp> 2026-06-30 2:59:43.10 -5
tagged_naive_dt: !<tag:yaml.org,2002:timestamp> 2026-06-30T14:00:00
verbatim_ts: !<tag:yaml.org,2002:timestamp> 2024-02-29
sources:
  resource: ./upstream.md
";
        let mapping = parse_frontmatter_yaml(yaml).expect("valid YAML 1.2 mapping");
        let json_val = yaml_mapping_to_json(&mapping).expect("valid JSON conversion");

        assert_eq!(
            json_val,
            json!({
                "type": "Metric",
                "title": "",
                "description": null,
                "tags": "single-tag",
                "empty_tags": [],
                "count": 42,
                "ratio": 0.5,
                "active": true,
                "plain_date": "2026-06-30",
                "plain_datetime": "2026-06-30T14:00:00Z",
                "plain_space_dt": "2026-06-30 14:00:00+09:00",
                "tagged_date": "2026-06-30",
                "tagged_datetime": "2026-06-30T14:00:00Z",
                "tagged_space_dt": "2026-06-30T02:59:43.10-05:00",
                "tagged_naive_dt": "2026-06-30T14:00:00Z",
                "verbatim_ts": "2024-02-29",
                "sources": { "resource": "./upstream.md" },
            })
        );
    }

    #[test]
    fn raw_yaml_to_json_reports_unrepresentable_values_without_panicking() {
        let yaml = "\
type: Metric
123: numeric-key
pos_inf: .inf
neg_inf: -.inf
not_a_number: .nan
nested:
  true: bool-key
  items:
    - 1
    - .nan
bad_ts: !<tag:yaml.org,2002:timestamp> 2023-02-29
custom_tag: !custom hello
";
        let mapping = parse_frontmatter_yaml(yaml).expect("valid YAML 1.2 mapping");
        let errors =
            yaml_mapping_to_json(&mapping).expect_err("must report unrepresentable values");

        let paths: Vec<&str> = errors.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "frontmatter",
                "pos_inf",
                "neg_inf",
                "not_a_number",
                "nested",
                "nested.items[1]",
                "bad_ts",
                "custom_tag",
            ]
        );
        assert!(errors[0].cause.contains("non-string mapping key"));
        assert!(errors[1].cause.contains(".inf"));
        assert!(errors[2].cause.contains("-.inf"));
        assert!(errors[3].cause.contains(".nan"));
        assert!(errors[4].cause.contains("non-string mapping key"));
        assert!(errors[5].cause.contains(".nan"));
        assert!(errors[6].cause.contains("RFC 3339"));
        assert!(errors[7].cause.contains("!custom"));
    }

    #[test]
    fn no_schema_entries_leaves_validate_bundle_behavior_unchanged() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_markdown(
            "concepts/metric.md",
            "---\ntype: Metric\ntags: scalar-tag\ntitle: \"\"\n---\n\n# Metric\n",
        );
        bundle.insert_markdown("README.md", "# Plain readme\n");

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].path, "README.md");
        assert_eq!(findings[0].severity, ValidationSeverity::Warning);
        assert_eq!(findings[0].rule, ValidationRule::NonConceptMarkdown);
    }

    #[test]
    fn valid_schema_accepts_conforming_concepts_and_passes_through_unmatched_types() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/metric.json",
            format!(
                r#"{{
  "$schema": "{DRAFT_2020_12_META_SCHEMA_URI}",
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["type", "title", "tags"],
  "properties": {{
    "type": {{ "const": "Metric" }},
    "title": {{ "type": "string", "minLength": 1 }},
    "tags": {{ "type": "array", "items": {{ "type": "string", "minLength": 1 }}, "minItems": 1 }},
    "stale_after": {{ "type": "string", "pattern": "^[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}$" }}
  }}
}}"#
            ),
        );
        // Ignored entries outside direct `.schema/*.json` must not interfere.
        bundle.insert_schema("sub/.schema/broken.json", "{not json");
        bundle.insert_schema(".schema/README.md", "not json");
        bundle.insert_schema(".schema/nested/broken.json", "{not json");

        bundle.insert_markdown(
            "concepts/revenue.md",
            "\
---
type: Metric
title: Revenue
tags:
  - finance
  - kpi
stale_after: 2026-12-31
---

# Revenue
",
        );
        // Exact case-sensitive match: `metric` (lowercase) and `Actor` pass through unmatched even
        // when they lack `title`/`tags` or contain `.nan`.
        bundle.insert_markdown(
            "concepts/lowercase-type.md",
            "---\ntype: metric\nweird: .nan\n---\n\n# Lowercase\n",
        );
        bundle.insert_markdown("concepts/actor.md", "---\ntype: Actor\n---\n\n# Actor\n");
        // Reserved root index.md with `type: Metric` is never matched as a concept.
        bundle.insert_markdown(
            "index.md",
            "---\nokf_version: \"0.3\"\ntype: Metric\n---\n\n# Root\n",
        );

        assert!(validate_bundle(&bundle).is_empty());
    }

    #[test]
    fn valid_schema_reports_violations_with_concept_path_schema_path_and_keyword_path() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/metric.json",
            r#"{
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["title", "tags"],
  "properties": {
    "type": { "const": "Metric" },
    "title": { "type": "string", "minLength": 1 },
    "tags": {
      "type": "array",
      "items": { "type": "string", "minLength": 1 },
      "minItems": 1
    }
  },
  "additionalProperties": false
}"#,
        );
        // Violates `required` (missing `title`) and `properties/tags/type` (raw scalar `tags`
        // MUST stay scalar without OKF Section 11.2 normalization).
        bundle.insert_markdown(
            "concepts/bad-scalar.md",
            "---\ntype: Metric\ntags: finance\n---\n\n# Bad\n",
        );
        // Violates `properties/title/minLength` (empty string stays empty, NOT normalized absent),
        // `properties/tags/minItems` (empty list stays empty), and `additionalProperties`.
        bundle.insert_markdown(
            "concepts/bad-empty.md",
            "---\ntype: Metric\ntitle: \"\"\ntags: []\nextra: 123\n---\n\n# Empty\n",
        );

        let findings = validate_bundle(&bundle);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::FrontmatterSchemaViolation)
        );
        assert!(
            findings
                .iter()
                .all(|f| f.message.contains(".schema/metric.json"))
        );

        let pairs: Vec<(&str, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.target.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("concepts/bad-empty.md", "additionalProperties"),
                ("concepts/bad-empty.md", "properties/tags/minItems"),
                ("concepts/bad-empty.md", "properties/title/minLength"),
                ("concepts/bad-scalar.md", "properties/tags/type"),
                ("concepts/bad-scalar.md", "required"),
            ]
        );
    }

    #[test]
    fn raw_null_empty_and_timestamp_fields_validated_accurately() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/event.json",
            r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Event",
  "type": "object",
  "required": ["type", "occurred_on", "recorded_at"],
  "properties": {
    "type": { "const": "Event" },
    "title": { "type": "string", "minLength": 1 },
    "occurred_on": { "type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$" },
    "recorded_at": { "type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$" }
  }
}"#,
        );
        // Valid YAML-native unquoted date and explicitly timestamp-tagged datetime.
        bundle.insert_markdown(
            "concepts/ok-event.md",
            "\
---
type: Event
occurred_on: 2026-06-30
recorded_at: !<tag:yaml.org,2002:timestamp> 2026-06-30 14:00:00Z
---

# OK Event
",
        );
        // Null `title` stays null (not treated as absent per Section 11.2), failing `properties/title/type`.
        bundle.insert_markdown(
            "concepts/null-title.md",
            "\
---
type: Event
title: null
occurred_on: 2026-06-30
recorded_at: 2026-06-30T14:00:00Z
---

# Null Title
",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].path, "concepts/null-title.md");
        assert_eq!(findings[0].severity, ValidationSeverity::Error);
        assert_eq!(findings[0].rule, ValidationRule::FrontmatterSchemaViolation);
        assert_eq!(findings[0].target, "properties/title/type");
        assert!(findings[0].message.contains(".schema/event.json"));
    }

    #[test]
    fn reports_missing_empty_blank_non_string_and_boolean_x_okf_type() {
        let entries = vec![
            SchemaEntry::new(".schema/missing.json", r#"{"type": "object"}"#),
            SchemaEntry::new(
                ".schema/empty.json",
                r#"{"x-okf-type": "", "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/blank.json",
                r#"{"x-okf-type": "   ", "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/num.json",
                r#"{"x-okf-type": 42, "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/null.json",
                r#"{"x-okf-type": null, "type": "object"}"#,
            ),
            SchemaEntry::new(".schema/bool-schema.json", "true"),
        ];

        let (registry, findings) = SchemaRegistry::from_entries(&entries);
        assert!(registry.is_empty());
        assert_eq!(findings.len(), 6);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::SchemaInvalidOkfType && f.target == "x-okf-type")
        );
        let paths: Vec<&str> = findings.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".schema/blank.json",
                ".schema/bool-schema.json",
                ".schema/empty.json",
                ".schema/missing.json",
                ".schema/null.json",
                ".schema/num.json",
            ]
        );
    }

    #[test]
    fn rejects_duplicate_x_okf_type_naming_both_files_while_other_valid_schemas_still_run() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/a-metric.json",
            r#"{"x-okf-type": "Metric", "type": "object", "required": ["title"]}"#,
        );
        bundle.insert_schema(
            ".schema/b-metric.json",
            r#"{"x-okf-type": "Metric", "type": "object", "required": ["description"]}"#,
        );
        bundle.insert_schema(
            ".schema/actor.json",
            r#"{"x-okf-type": "Actor", "type": "object", "required": ["title"]}"#,
        );
        // Duplicated `Metric` schemas must NOT validate `concepts/metric.md`.
        bundle.insert_markdown("concepts/metric.md", "---\ntype: Metric\n---\n\n# Metric\n");
        // Unambiguous valid `Actor` schema MUST still validate `concepts/actor.md`.
        bundle.insert_markdown("concepts/actor.md", "---\ntype: Actor\n---\n\n# Actor\n");

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(ValidationFinding::is_error));

        assert_eq!(findings[0].path, ".schema/b-metric.json");
        assert_eq!(findings[0].rule, ValidationRule::DuplicateSchemaOkfType);
        assert_eq!(findings[0].target, "x-okf-type");
        assert!(findings[0].message.contains("Metric"));
        assert!(findings[0].message.contains(".schema/a-metric.json"));

        assert_eq!(findings[1].path, "concepts/actor.md");
        assert_eq!(findings[1].rule, ValidationRule::FrontmatterSchemaViolation);
        assert_eq!(findings[1].target, "required");
        assert!(findings[1].message.contains(".schema/actor.json"));
    }

    #[test]
    fn rejects_invalid_json_and_invalid_draft_2020_12_schemas() {
        let entries = vec![
            SchemaEntry::new(".schema/a-bad-json.json", "{not valid json"),
            SchemaEntry::new(".schema/b-non-object-root.json", "[1, 2, 3]"),
            SchemaEntry::new(
                ".schema/c-draft07.json",
                r#"{"$schema": "http://json-schema.org/draft-07/schema#", "x-okf-type": "Draft7", "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/d-custom-meta.json",
                r#"{"$schema": "https://example.com/custom-meta", "x-okf-type": "CustomMeta", "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/e-bad-type.json",
                r#"{"x-okf-type": "BadType", "type": "not-a-json-type"}"#,
            ),
            SchemaEntry::new(
                ".schema/f-bad-required.json",
                r#"{"x-okf-type": "BadReq", "required": "title"}"#,
            ),
            SchemaEntry::new(
                ".schema/g-bad-regex.json",
                r#"{"x-okf-type": "BadRegex", "properties": {"name": {"type": "string", "pattern": "[unclosed"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/h-bad-local-ref.json",
                r##"{"x-okf-type": "BadLocalRef", "properties": {"name": {"$ref": "#/$defs/missing"}}}"##,
            ),
        ];

        let (registry, findings) = SchemaRegistry::from_entries(&entries);
        assert!(registry.is_empty());
        assert!(findings.iter().all(ValidationFinding::is_error));

        let summary: Vec<(&str, ValidationRule)> =
            findings.iter().map(|f| (f.path.as_str(), f.rule)).collect();
        assert_eq!(
            summary,
            vec![
                (
                    ".schema/a-bad-json.json",
                    ValidationRule::InvalidJsonSchemaFile
                ),
                (
                    ".schema/b-non-object-root.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/c-draft07.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/d-custom-meta.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/e-bad-type.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/f-bad-required.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/g-bad-regex.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/h-bad-local-ref.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
            ]
        );
    }

    #[test]
    fn rejects_external_url_and_out_of_bundle_refs_without_network_access() {
        let entries = vec![
            SchemaEntry::new(
                ".schema/a-https.json",
                r#"{"x-okf-type": "A", "$ref": "https://example.com/schema.json"}"#,
            ),
            SchemaEntry::new(
                ".schema/b-meta-url-ref.json",
                r#"{"x-okf-type": "B", "$ref": "https://json-schema.org/draft/2020-12/schema"}"#,
            ),
            SchemaEntry::new(
                ".schema/c-file-url.json",
                r#"{"x-okf-type": "C", "properties": {"x": {"$ref": "file:///etc/passwd"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/d-escape-root.json",
                r#"{"x-okf-type": "D", "properties": {"x": {"$ref": "../../outside.json"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/e-escape-schema-dir.json",
                r#"{"x-okf-type": "E", "properties": {"x": {"$ref": "../outside.json"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/f-unused-def-ext.json",
                r#"{"x-okf-type": "F", "type": "object", "$defs": {"evil": {"$ref": "http://127.0.0.1/evil.json"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/g-missing-or-symlink.json",
                r#"{"x-okf-type": "G", "properties": {"x": {"$ref": "skipped-ext-symlink.json"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/h-dynamic-ref-ext.json",
                r#"{"x-okf-type": "H", "$dynamicRef": "https://example.com/dyn.json"}"#,
            ),
            SchemaEntry::new(
                ".schema/i-ext-id-rel-ref.json",
                r#"{"x-okf-type": "I", "$id": "https://example.com/base.json", "$ref": "sibling.json"}"#,
            ),
        ];

        let (registry, findings) = SchemaRegistry::from_entries(&entries);
        assert!(registry.is_empty());
        assert_eq!(findings.len(), 9);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(
            findings
                .iter()
                .all(|f| f.rule == ValidationRule::SchemaExternalRef)
        );
    }

    #[test]
    fn supports_local_defs_refs_and_relative_bundle_schema_refs_offline() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/common.json",
            r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "_Common",
  "$defs": {
    "slug": {
      "type": "string",
      "pattern": "^[a-z0-9-]+$"
    }
  }
}"#,
        );
        bundle.insert_schema(
            ".schema/metric.json",
            r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["title", "tags"],
  "properties": {
    "title": { "$ref": "#/$defs/nonEmpty" },
    "tags": {
      "type": "array",
      "items": { "$ref": "common.json#/$defs/slug" },
      "minItems": 1
    },
    "$ref": { "type": "string" }
  },
  "$defs": {
    "nonEmpty": { "type": "string", "minLength": 1 }
  }
}"##,
        );

        bundle.insert_markdown(
            "concepts/ok.md",
            "\
---
type: Metric
title: Revenue
tags:
  - finance-kpi
  - daily-revenue
$ref: literal-frontmatter-key
---

# Revenue
",
        );
        bundle.insert_markdown(
            "concepts/bad.md",
            "\
---
type: Metric
title: \"\"
tags:
  - good-tag
  - BAD TAG!
---

# Bad
",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(findings.iter().all(|f| f.path == "concepts/bad.md"
            && f.rule == ValidationRule::FrontmatterSchemaViolation
            && f.message.contains(".schema/metric.json")));

        let targets: Vec<&str> = findings.iter().map(|f| f.target.as_str()).collect();
        assert_eq!(
            targets,
            vec![
                "properties/tags/items/$ref/pattern",
                "properties/title/$ref/minLength",
            ]
        );
    }

    #[test]
    fn unrepresentable_yaml_values_on_matching_concept_yield_error_findings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/metric.json",
            r#"{"x-okf-type": "Metric", "type": "object"}"#,
        );
        bundle.insert_markdown(
            "concepts/unrepresentable.md",
            "\
---
type: Metric
1: int-key
limit: .inf
ratio: .nan
---

# Unrepresentable
",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 3);
        assert!(findings.iter().all(ValidationFinding::is_error));
        assert!(
            findings
                .iter()
                .all(|f| f.path == "concepts/unrepresentable.md"
                    && f.rule == ValidationRule::UnrepresentableYamlValue
                    && f.message.contains(".schema/metric.json"))
        );
        let targets: Vec<&str> = findings.iter().map(|f| f.target.as_str()).collect();
        assert_eq!(targets, vec!["frontmatter", "limit", "ratio"]);
    }

    #[test]
    fn schema_errors_coexist_with_okf_warnings() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/metric.json",
            r#"{"x-okf-type": "Metric", "type": "object", "required": ["title"]}"#,
        );
        bundle.insert_schema(".schema/broken.json", "{not-json");
        bundle.insert_markdown("README.md", "# Non-concept warning\n");
        bundle.insert_markdown(
            "concepts/metric.md",
            "\
---
type: Metric
status: archived
stale_after: 2026-06-30T14:00:00
---

# Metric Missing Title With OKF Warnings
",
        );

        let findings = validate_bundle(&bundle);
        let errors: Vec<&ValidationFinding> = findings.iter().filter(|f| f.is_error()).collect();
        let warnings: Vec<&ValidationFinding> =
            findings.iter().filter(|f| f.is_warning()).collect();

        assert_eq!(errors.len(), 2);
        assert_eq!(warnings.len(), 3);

        let summary: Vec<(&str, ValidationSeverity, ValidationRule, &str)> = findings
            .iter()
            .map(|f| (f.path.as_str(), f.severity, f.rule, f.target.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    ".schema/broken.json",
                    ValidationSeverity::Error,
                    ValidationRule::InvalidJsonSchemaFile,
                    "json",
                ),
                (
                    "README.md",
                    ValidationSeverity::Warning,
                    ValidationRule::NonConceptMarkdown,
                    "frontmatter",
                ),
                (
                    "concepts/metric.md",
                    ValidationSeverity::Warning,
                    ValidationRule::UnknownVocabularyValue,
                    "status",
                ),
                (
                    "concepts/metric.md",
                    ValidationSeverity::Warning,
                    ValidationRule::MalformedTimestamp,
                    "stale_after",
                ),
                (
                    "concepts/metric.md",
                    ValidationSeverity::Error,
                    ValidationRule::FrontmatterSchemaViolation,
                    "required",
                ),
            ]
        );
    }

    #[test]
    fn format_keyword_is_annotation_only_in_draft_2020_12() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/contact.json",
            r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Contact",
  "type": "object",
  "properties": {
    "email": { "type": "string", "format": "email" }
  }
}"#,
        );
        // Under Draft 2020-12 default behavior (`format-annotation`), `format` is an annotation and
        // does not fail validation.
        bundle.insert_markdown(
            "concepts/contact.md",
            "---\ntype: Contact\nemail: not-an-email\n---\n\n# Contact\n",
        );

        assert!(validate_bundle(&bundle).is_empty());
    }

    #[test]
    fn transitive_invalid_relative_ref_and_cyclic_valid_refs_behave_deterministically() {
        // Transitive invalid ref: `a.json` -> `b.json` -> `missing.json`.
        let invalid_entries = vec![
            SchemaEntry::new(
                ".schema/a.json",
                r#"{"x-okf-type": "A", "properties": {"x": {"$ref": "b.json#/$defs/x"}}}"#,
            ),
            SchemaEntry::new(
                ".schema/b.json",
                r#"{"x-okf-type": "B", "$defs": {"x": {"$ref": "missing.json"}}}"#,
            ),
        ];
        let (invalid_registry, invalid_findings) = SchemaRegistry::from_entries(&invalid_entries);
        assert!(invalid_registry.is_empty());
        assert_eq!(invalid_findings.len(), 2);
        assert_eq!(invalid_findings[0].path, ".schema/a.json");
        assert_eq!(
            invalid_findings[0].rule,
            ValidationRule::InvalidDraft202012Schema
        );
        assert_eq!(invalid_findings[1].path, ".schema/b.json");
        assert_eq!(invalid_findings[1].rule, ValidationRule::SchemaExternalRef);

        // Valid recursive `$defs` and cyclic cross-file `$ref` compile cleanly offline.
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/node.json",
            r##"{
  "x-okf-type": "Node",
  "type": "object",
  "properties": {
    "child": { "$ref": "child.json" }
  }
}"##,
        );
        bundle.insert_schema(
            ".schema/child.json",
            r##"{
  "x-okf-type": "Child",
  "type": "object",
  "properties": {
    "label": { "type": "string" },
    "next": { "$ref": "node.json" }
  }
}"##,
        );
        bundle.insert_markdown(
            "concepts/tree.md",
            "\
---
type: Node
child:
  label: first
  next:
    child:
      label: 123
---

# Tree
",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].path, "concepts/tree.md");
        assert_eq!(findings[0].rule, ValidationRule::FrontmatterSchemaViolation);
        assert!(findings[0].target.ends_with("label/type"));
        assert!(findings[0].message.contains(".schema/node.json"));
    }

    #[test]
    fn compound_schema_with_relative_embedded_id_and_percent_encoded_sibling_ref_work() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/my common.json",
            r#"{
  "x-okf-type": "_MyCommon",
  "$defs": {
    "tag": { "type": "string", "minLength": 2 }
  }
}"#,
        );
        bundle.insert_schema(
            ".schema/item.json",
            r##"{
  "x-okf-type": "Item",
  "type": "object",
  "properties": {
    "name": { "$ref": "embedded.json" },
    "tag": { "$ref": "my%20common.json#/$defs/tag" }
  },
  "$defs": {
    "embedded": {
      "$id": "embedded.json",
      "type": "string",
      "minLength": 3
    }
  }
}"##,
        );
        bundle.insert_markdown(
            "concepts/ok.md",
            "---\ntype: Item\nname: abc\ntag: ok\n---\n\n# OK\n",
        );
        bundle.insert_markdown(
            "concepts/bad.md",
            "---\ntype: Item\nname: a\ntag: x\n---\n\n# Bad\n",
        );

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert!(
            findings.iter().all(|f| f.path == "concepts/bad.md"
                && f.rule == ValidationRule::FrontmatterSchemaViolation)
        );
    }

    #[test]
    fn invalid_yaml_frontmatter_and_duplicate_keys_are_not_matched_against_schema() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/metric.json",
            r#"{"x-okf-type": "Metric", "type": "object", "required": ["title"]}"#,
        );
        bundle.insert_markdown("concepts/dup.md", "---\ntype: Metric\ntype: Metric\n---\n");
        bundle.insert_markdown("concepts/bad.md", "---\ntype: [unclosed\n---\n");

        let findings = validate_bundle(&bundle);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].path, "concepts/bad.md");
        assert_eq!(findings[0].rule, ValidationRule::InvalidFrontmatter);
        assert_eq!(findings[1].path, "concepts/dup.md");
        assert_eq!(findings[1].rule, ValidationRule::DuplicateFrontmatterKey);
    }

    #[test]
    fn schema_registry_direct_api_determinism_and_error_display() {
        let empty = SchemaRegistry::new();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.schema_path_for_type("Metric"), None);
        assert!(format!("{empty:?}").contains("SchemaRegistry"));

        // Unsorted input entries produce deterministic sorted findings and exact case-sensitive
        // type lookup (`Metric` vs `metric` are distinct, not duplicates).
        let entries = vec![
            SchemaEntry::new(
                ".schema/z-lower.json",
                r#"{"x-okf-type": "metric", "type": "object", "required": ["lower_req"]}"#,
            ),
            SchemaEntry::new(
                ".schema/a-upper.json",
                r#"{"x-okf-type": "Metric", "type": "object", "required": ["upper_req"]}"#,
            ),
            SchemaEntry::new(
                ".schema/b-dup-1.json",
                r#"{"x-okf-type": "Dup", "type": "not-valid"}"#,
            ),
            SchemaEntry::new(
                ".schema/c-dup-2.json",
                r#"{"x-okf-type": "Dup", "type": "object"}"#,
            ),
            SchemaEntry::new(
                ".schema/d-dup-3.json",
                r#"{"x-okf-type": "Dup", "type": "object"}"#,
            ),
        ];

        let (registry, findings) = SchemaRegistry::from_entries(&entries);
        assert!(!registry.is_empty());
        assert_eq!(registry.len(), 2);
        assert_eq!(
            registry.schema_path_for_type("Metric"),
            Some(".schema/a-upper.json")
        );
        assert_eq!(
            registry.schema_path_for_type("metric"),
            Some(".schema/z-lower.json")
        );
        assert_eq!(registry.schema_path_for_type("Dup"), None);

        // `b-dup-1.json` has invalid Draft 2020-12 schema, while `c-dup-2.json` and `d-dup-3.json`
        // both report duplicate `x-okf-type` naming `b-dup-1.json` and none of the three activate.
        let summary: Vec<(&str, ValidationRule)> =
            findings.iter().map(|f| (f.path.as_str(), f.rule)).collect();
        assert_eq!(
            summary,
            vec![
                (
                    ".schema/b-dup-1.json",
                    ValidationRule::InvalidDraft202012Schema
                ),
                (
                    ".schema/c-dup-2.json",
                    ValidationRule::DuplicateSchemaOkfType
                ),
                (
                    ".schema/d-dup-3.json",
                    ValidationRule::DuplicateSchemaOkfType
                ),
            ]
        );
        assert!(findings[1].message.contains(".schema/b-dup-1.json"));
        assert!(findings[2].message.contains(".schema/b-dup-1.json"));

        // Direct `validate_concept` matches case-sensitively and passes through unmatched types.
        let mapping = parse_frontmatter_yaml("type: Metric\n").expect("valid mapping");
        let direct = registry.validate_concept("concepts/m.md", "Metric", &mapping);
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].target, "required");
        assert!(direct[0].message.contains(".schema/a-upper.json"));
        assert!(
            registry
                .validate_concept("concepts/u.md", "Unmatched", &mapping)
                .is_empty()
        );

        // Display formatting for typed error enums/structs.
        assert!(SchemaRefError::ExternalUrl.to_string().contains("external"));
        assert!(
            SchemaRefError::EscapesBundleRoot
                .to_string()
                .contains("outside the bundle root")
        );
        assert!(
            SchemaRefError::OutsideSchemaDirectory {
                resolved: "other.json".into()
            }
            .to_string()
            .contains("other.json")
        );
        assert!(
            SchemaRefError::InvalidReference { reason: "bad" }
                .to_string()
                .contains("bad")
        );
        let unrep = super::UnrepresentableYamlError {
            path: "score".into(),
            cause: "NaN".into(),
        };
        assert_eq!(unrep.to_string(), "score: NaN");
    }

    #[test]
    fn draft_2020_12_keywords_relative_ref_variants_and_external_id_local_ref_work() {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(
            ".schema/shared.json",
            r#"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "_Shared",
  "$defs": {
    "nonEmpty": { "type": "string", "minLength": 1 }
  }
}"#,
        );
        // Exercises all relative `.schema/` ref forms (`./shared.json`, `/.schema/shared.json`,
        // `../.schema/shared.json`), plus Draft 2020-12 `if`/`then`, `not`, `oneOf`, `allOf`,
        // `dependentRequired`, `prefixItems`, `unevaluatedProperties`, and literal `$schema`
        // property name / `const` data containing `$ref`.
        bundle.insert_schema(
            ".schema/rich.json",
            r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "x-okf-type": "Rich",
  "type": "object",
  "allOf": [
    {
      "properties": {
        "type": { "const": "Rich" },
        "a": { "$ref": "./shared.json#/$defs/nonEmpty" },
        "b": { "$ref": "/.schema/shared.json#/$defs/nonEmpty" },
        "c": { "$ref": "../.schema/shared.json#/$defs/nonEmpty" },
        "status": { "type": "string" },
        "superseded_by": { "type": "string" },
        "pair": {
          "type": "array",
          "prefixItems": [{ "type": "string" }, { "type": "integer" }]
        },
        "$schema": { "type": "string" },
        "meta_example": { "const": { "$ref": "https://data-not-a-keyword.example/x" } }
      }
    }
  ],
  "if": {
    "properties": { "status": { "const": "deprecated" } },
    "required": ["status"]
  },
  "then": {
    "required": ["superseded_by"]
  },
  "not": {
    "required": ["forbidden"]
  },
  "dependentRequired": {
    "b": ["c"]
  },
  "unevaluatedProperties": false
}"##,
        );
        // External `$id` with local fragment-only `#/$defs/...` is valid and stays offline.
        bundle.insert_schema(
            ".schema/ext-id-local.json",
            r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://example.com/schemas/ext-id-local.json",
  "x-okf-type": "ExtIdLocal",
  "type": "object",
  "properties": {
    "name": { "$ref": "#/$defs/name" }
  },
  "$defs": {
    "name": { "type": "string", "minLength": 2 }
  }
}"##,
        );

        bundle.insert_markdown(
            "concepts/ok-rich.md",
            "\
---
type: Rich
a: alpha
b: beta
c: gamma
status: deprecated
superseded_by: ./v2.md
pair:
  - first
  - 2
$schema: literal-value
---

# OK Rich
",
        );
        bundle.insert_markdown(
            "concepts/bad-rich.md",
            "\
---
type: Rich
a: \"\"
b: beta
status: deprecated
forbidden: true
pair:
  - first
  - wrong-type
extra_key: nope
---

# Bad Rich
",
        );
        bundle.insert_markdown(
            "concepts/ok-ext-id.md",
            "---\ntype: ExtIdLocal\nname: ok\n---\n",
        );
        bundle.insert_markdown(
            "concepts/bad-ext-id.md",
            "---\ntype: ExtIdLocal\nname: x\n---\n",
        );

        let first = validate_bundle(&bundle);
        let second = validate_bundle(&bundle);
        assert_eq!(first, second, "validation must be strictly deterministic");

        assert!(first.iter().all(ValidationFinding::is_error));
        assert!(
            first
                .iter()
                .all(|f| f.rule == ValidationRule::FrontmatterSchemaViolation)
        );

        let pairs: Vec<(&str, &str)> = first
            .iter()
            .map(|f| (f.path.as_str(), f.target.as_str()))
            .collect();
        assert!(
            pairs.contains(&("concepts/bad-ext-id.md", "properties/name/$ref/minLength")),
            "expected local ref under external $id to fail minLength, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&(
                "concepts/bad-rich.md",
                "allOf/0/properties/a/$ref/minLength"
            )),
            "expected relative ./shared.json ref violation, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&(
                "concepts/bad-rich.md",
                "allOf/0/properties/pair/prefixItems/1/type"
            )),
            "expected prefixItems violation, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&("concepts/bad-rich.md", "dependentRequired")),
            "expected dependentRequired violation, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&("concepts/bad-rich.md", "not")),
            "expected not violation, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&("concepts/bad-rich.md", "then/required")),
            "expected if/then required violation, got {pairs:#?}"
        );
        assert!(
            pairs.contains(&("concepts/bad-rich.md", "unevaluatedProperties")),
            "expected unevaluatedProperties violation, got {pairs:#?}"
        );
    }

    #[test]
    fn schema_findings_record_exact_line_and_column_for_json_errors_violations_and_unrepresentable_yaml()
     {
        let mut bundle = BundleSnapshot::new();
        bundle.insert_schema(".schema/broken.json", "{\n  \"x-okf-type\": ,\n}\n");
        bundle.insert_schema(
            ".schema/metric.json",
            r#"{
  "x-okf-type": "Metric",
  "type": "object",
  "required": ["title"],
  "properties": {
    "title": { "type": "string" },
    "tags": { "type": "array", "items": { "type": "string" } },
    "sources": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "resource": { "type": "string", "minLength": 5 }
        }
      }
    }
  }
}"#,
        );
        bundle.insert_markdown(
            "concepts/bad.md",
            "\
---
type: Metric
tags: scalar-not-array
sources:
  - resource: a.md
---
",
        );
        bundle.insert_markdown(
            "concepts/unrep.md",
            "\
---
type: Metric
title: Ratio
nested:
  true: bad-key
score: .nan
---
",
        );

        let findings = validate_bundle(&bundle);
        let find_one = |path: &str, target: &str| {
            findings
                .iter()
                .find(|f| f.path == path && f.target == target)
                .unwrap_or_else(|| panic!("missing finding {path} / {target}: {findings:#?}"))
        };

        // Invalid JSON syntax on line 2 of `.schema/broken.json`.
        let json_err = find_one(".schema/broken.json", "json");
        assert_eq!(json_err.line, 2);
        assert!(json_err.column >= 1);

        // Frontmatter schema violations map to frontmatter key lines (root required -> line 1).
        let req_err = find_one("concepts/bad.md", "required");
        assert_eq!((req_err.line, req_err.column), (1, 1));
        let tags_err = find_one("concepts/bad.md", "properties/tags/type");
        assert_eq!((tags_err.line, tags_err.column), (3, 1));
        let src_err = find_one(
            "concepts/bad.md",
            "properties/sources/items/properties/resource/minLength",
        );
        assert_eq!((src_err.line, src_err.column), (5, 5));

        // Unrepresentable YAML values map to exact non-string key line (5) and `.nan` key line (6).
        let key_err = find_one("concepts/unrep.md", "nested");
        assert_eq!((key_err.line, key_err.column), (5, 3));
        let nan_err = find_one("concepts/unrep.md", "score");
        assert_eq!((nan_err.line, nan_err.column), (6, 1));
    }
}
