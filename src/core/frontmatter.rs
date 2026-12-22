//! Pure OKF v0.3 frontmatter delimiter extraction and YAML 1.2 core-schema mapping parser.

use core::error::Error;
use core::fmt;

use saphyr::{LoadableYamlNode, MarkedYaml, Marker, Scalar, YamlData};

/// 1-based `(line, column)` position in a UTF-8 source document.
///
/// `line` counts LF (`\n`) and CRLF (`\r\n`) line endings from the beginning of the file
/// (starting at `1`), and `column` counts Unicode scalar values from the start of the line
/// (starting at `1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SourcePosition {
    pub(crate) line: usize,
    pub(crate) column: usize,
}

impl SourcePosition {
    pub(crate) const START: Self = Self { line: 1, column: 1 };

    pub(crate) const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

impl Default for SourcePosition {
    fn default() -> Self {
        Self::START
    }
}

/// Outcome of scanning a UTF-8 Markdown document for OKF v0.3 `---` frontmatter delimiters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontmatterSplit<'a> {
    /// Line 1 was not exact `---`; the entire file is the Markdown body.
    None { body: &'a str },
    /// Line 1 was exact `---` and a subsequent exact `---` line closed the frontmatter block.
    Closed { raw_yaml: &'a str, body: &'a str },
    /// Line 1 was exact `---`, but EOF was reached before a closing exact `---` line.
    Unclosed,
}

impl FrontmatterSplit<'_> {
    /// Returns the 1-based line number where the Markdown body starts (including frontmatter
    /// delimiter lines).
    #[must_use]
    pub fn body_start_line(&self) -> usize {
        match self {
            Self::None { .. } | Self::Unclosed => 1,
            Self::Closed { raw_yaml, .. } => {
                // Line 1 is opening `---`, followed by the lines inside `raw_yaml`, followed by
                // the closing `---` line; the body begins on the next line.
                let yaml_newlines = raw_yaml.bytes().filter(|&byte| byte == b'\n').count();
                yaml_newlines.saturating_add(3)
            }
        }
    }
}

/// Typed errors returned when extracting or parsing OKF v0.3 YAML 1.2 frontmatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontmatterError {
    /// Line 1 began with exact `---`, but no subsequent exact `---` line closed the block.
    UnclosedDelimiter,
    /// A YAML mapping in the frontmatter contained a duplicate key (`SPEC.md` Section 4).
    DuplicateKey {
        message: String,
        /// 1-based line number of the second (duplicate) key occurrence.
        line: usize,
        /// 1-based Unicode-scalar column of the second (duplicate) key occurrence.
        column: usize,
        /// 1-based line number of the first occurrence of the duplicated key, when resolved.
        first_line: Option<usize>,
    },
    /// The frontmatter block was not valid YAML 1.2 syntax or contained multiple documents.
    InvalidYaml {
        message: String,
        /// 1-based line number where the YAML syntax or document error occurred.
        line: usize,
        /// 1-based Unicode-scalar column where the YAML syntax or document error occurred.
        column: usize,
    },
    /// The frontmatter block did not parse as a YAML mapping (`SPEC.md` Section 4, Section 11.1).
    NotAMapping,
}

impl FrontmatterError {
    /// Returns the 1-based line number associated with this frontmatter error.
    ///
    /// Unclosed `---` delimiters and non-mapping frontmatter roots report line `1`.
    #[must_use]
    pub const fn line(&self) -> usize {
        match self {
            Self::UnclosedDelimiter | Self::NotAMapping => 1,
            Self::DuplicateKey { line, .. } | Self::InvalidYaml { line, .. } => *line,
        }
    }

    /// Returns the 1-based Unicode-scalar column associated with this frontmatter error.
    ///
    /// Unclosed `---` delimiters and non-mapping frontmatter roots report column `1`.
    #[must_use]
    pub const fn column(&self) -> usize {
        match self {
            Self::UnclosedDelimiter | Self::NotAMapping => 1,
            Self::DuplicateKey { column, .. } | Self::InvalidYaml { column, .. } => *column,
        }
    }
}

impl fmt::Display for FrontmatterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnclosedDelimiter => {
                f.write_str("unclosed frontmatter block: missing closing `---` line")
            }
            Self::DuplicateKey { message, .. } => {
                write!(f, "duplicate key in YAML frontmatter: {message}")
            }
            Self::InvalidYaml { message, .. } => {
                write!(f, "invalid YAML 1.2 frontmatter: {message}")
            }
            Self::NotAMapping => f.write_str("frontmatter root must be a YAML mapping"),
        }
    }
}

impl Error for FrontmatterError {}

/// Source-position metadata mirroring a parsed [`YamlValue`] without changing its public variants
/// or semantic equality.
#[derive(Debug, Clone)]
enum ValuePositions {
    Scalar(SourcePosition),
    Sequence {
        pos: SourcePosition,
        items: Vec<Self>,
    },
    Mapping(SourcePosition),
    Tagged {
        pos: SourcePosition,
        inner: Box<Self>,
    },
}

impl ValuePositions {
    const fn start_position(&self) -> SourcePosition {
        match self {
            Self::Scalar(pos)
            | Self::Sequence { pos, .. }
            | Self::Mapping(pos)
            | Self::Tagged { pos, .. } => *pos,
        }
    }
}

/// An ordered YAML 1.2 mapping preserving document entry order and source key/value positions.
///
/// [`PartialEq`] compares semantic YAML 1.2 `(key, value)` entries in order and ignores source
/// positions so formatted round-trip comparisons remain position-independent.
#[derive(Debug, Clone, Default)]
pub struct YamlMapping {
    entries: Vec<(YamlValue, YamlValue)>,
    position: SourcePosition,
    entry_positions: Vec<(SourcePosition, ValuePositions)>,
}

impl PartialEq for YamlMapping {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl YamlMapping {
    /// Returns all `(key, value)` pairs in document order.
    #[must_use]
    pub fn entries(&self) -> &[(YamlValue, YamlValue)] {
        &self.entries
    }

    /// Returns the number of entries in this mapping.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when this mapping has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up the value associated with a string key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&YamlValue> {
        self.entries.iter().find_map(|(k, v)| match k {
            YamlValue::String(name) if name == key => Some(v),
            _ => None,
        })
    }

    /// Looks up a string-valued entry by string key.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(YamlValue::String(value)) => Some(value.as_str()),
            _ => None,
        }
    }

    /// Looks up a non-empty string-valued entry by string key (`SPEC.md` Section 11.2 treats `""` and
    /// `null` as absent).
    #[must_use]
    pub fn get_non_empty_str(&self, key: &str) -> Option<&str> {
        self.get_str(key).filter(|value| !value.is_empty())
    }

    /// Returns the 1-based `(line, column)` position of the key for `key`, if present.
    #[must_use]
    pub(crate) fn key_position(&self, key: &str) -> Option<SourcePosition> {
        self.find_entry_index(key)
            .and_then(|index| self.entry_positions.get(index))
            .map(|(key_pos, _)| *key_pos)
    }

    /// Returns the 1-based `(line, column)` position of the key at entry index `index`, falling
    /// back to this mapping's start position when out of bounds.
    #[must_use]
    pub(crate) fn entry_key_position(&self, index: usize) -> SourcePosition {
        self.entry_positions
            .get(index)
            .map_or(self.position, |(key_pos, _)| *key_pos)
    }

    /// Resolves a dotted/indexed frontmatter key path (such as `stale_after`, `sources[0].resource`,
    /// `sources.resource`, `sources[0].usage_window.from`, `parameters[0].required`, or `tags[1]`)
    /// to its 1-based `(line, column)` position.
    ///
    /// When the target key is missing inside an existing mapping or sequence entry, returns the
    /// enclosing mapping/key position; when the path cannot be tied to a key (such as `frontmatter`
    /// or a missing top-level key), returns frontmatter start line `1`, column `1`.
    #[must_use]
    pub(crate) fn resolve_path_position(&self, dotted_path: &str) -> SourcePosition {
        if dotted_path.is_empty() || dotted_path == "frontmatter" {
            return SourcePosition::START;
        }

        let mut current_pos = SourcePosition::START;
        let mut current_mapping: Option<&Self> = Some(self);

        for segment in dotted_path.split('.') {
            let Some(mapping) = current_mapping else {
                break;
            };
            let (key_name, seq_index) = parse_path_segment(segment);
            let Some(entry_idx) = mapping.find_entry_index(key_name) else {
                return current_pos;
            };
            let Some((_, value)) = mapping.entries.get(entry_idx) else {
                return current_pos;
            };
            let Some((key_pos, val_pos)) = mapping.entry_positions.get(entry_idx) else {
                return current_pos;
            };

            current_pos = *key_pos;
            let (unwrapped_val, unwrapped_pos) = unwrap_tagged(value, val_pos);

            if let Some(index) = seq_index {
                match (unwrapped_val, unwrapped_pos) {
                    (
                        YamlValue::Sequence(items),
                        ValuePositions::Sequence {
                            items: pos_items, ..
                        },
                    ) => {
                        let Some(item) = items.get(index) else {
                            return current_pos;
                        };
                        let Some(item_pos) = pos_items.get(index) else {
                            return current_pos;
                        };
                        current_pos = item_pos.start_position();
                        let (inner_item, _) = unwrap_tagged(item, item_pos);
                        current_mapping = match inner_item {
                            YamlValue::Mapping(sub) => Some(sub),
                            _ => None,
                        };
                    }
                    _ => return current_pos,
                }
            } else {
                current_mapping = match unwrapped_val {
                    YamlValue::Mapping(sub) => Some(sub),
                    _ => None,
                };
            }
        }

        current_pos
    }

    /// Resolves an RFC 6901 JSON Pointer (such as `""`, `"/tags"`, `"/tags/1"`, or
    /// `"/sources/0/resource"`) against this frontmatter mapping to its 1-based `(line, column)`
    /// position, falling back to frontmatter start line `1`, column `1` at the root.
    #[must_use]
    pub(crate) fn resolve_json_pointer_position(&self, pointer: &str) -> SourcePosition {
        let Some(rest) = pointer.strip_prefix('/') else {
            return SourcePosition::START;
        };
        if rest.is_empty() {
            return SourcePosition::START;
        }

        enum NodeCursor<'a> {
            Mapping(&'a YamlMapping),
            Sequence(&'a [YamlValue], &'a [ValuePositions]),
            Leaf,
        }

        let mut current_pos = SourcePosition::START;
        let mut cursor = NodeCursor::Mapping(self);

        for raw_token in rest.split('/') {
            let token = decode_json_pointer_token(raw_token);
            match cursor {
                NodeCursor::Mapping(mapping) => {
                    let Some(entry_idx) = mapping.find_entry_index(&token) else {
                        return current_pos;
                    };
                    let Some((_, value)) = mapping.entries.get(entry_idx) else {
                        return current_pos;
                    };
                    let Some((key_pos, val_pos)) = mapping.entry_positions.get(entry_idx) else {
                        return current_pos;
                    };
                    current_pos = *key_pos;
                    let (unwrapped_val, unwrapped_pos) = unwrap_tagged(value, val_pos);
                    cursor = match (unwrapped_val, unwrapped_pos) {
                        (YamlValue::Mapping(sub), _) => NodeCursor::Mapping(sub),
                        (
                            YamlValue::Sequence(items),
                            ValuePositions::Sequence {
                                items: pos_items, ..
                            },
                        ) => NodeCursor::Sequence(items, pos_items),
                        _ => NodeCursor::Leaf,
                    };
                }
                NodeCursor::Sequence(items, pos_items) => {
                    let Ok(index) = token.parse::<usize>() else {
                        return current_pos;
                    };
                    let Some(item) = items.get(index) else {
                        return current_pos;
                    };
                    let Some(item_pos) = pos_items.get(index) else {
                        return current_pos;
                    };
                    current_pos = item_pos.start_position();
                    let (unwrapped_val, unwrapped_pos) = unwrap_tagged(item, item_pos);
                    cursor = match (unwrapped_val, unwrapped_pos) {
                        (YamlValue::Mapping(sub), _) => NodeCursor::Mapping(sub),
                        (
                            YamlValue::Sequence(sub_items),
                            ValuePositions::Sequence {
                                items: sub_pos_items,
                                ..
                            },
                        ) => NodeCursor::Sequence(sub_items, sub_pos_items),
                        _ => NodeCursor::Leaf,
                    };
                }
                NodeCursor::Leaf => return current_pos,
            }
        }

        current_pos
    }

    fn find_entry_index(&self, key: &str) -> Option<usize> {
        self.entries.iter().position(|(k, _)| match k {
            YamlValue::String(name) => name == key,
            _ => false,
        })
    }
}

/// Owned YAML 1.2 core-schema value parsed from OKF frontmatter.
#[derive(Debug, Clone, PartialEq)]
pub enum YamlValue {
    /// YAML 1.2 core-schema null (`null`, `Null`, `NULL`, `~`, or empty scalar).
    Null,
    /// YAML 1.2 core-schema boolean (`true`/`True`/`TRUE`, `false`/`False`/`FALSE`).
    Bool(bool),
    /// YAML 1.2 core-schema integer.
    Integer(i64),
    /// YAML 1.2 core-schema floating-point value.
    Float(f64),
    /// YAML 1.2 core-schema string (including YAML 1.2 plain scalars such as `yes`/`no` and
    /// unquoted RFC 3339 timestamps/dates).
    String(String),
    /// YAML sequence.
    Sequence(Vec<Self>),
    /// YAML mapping.
    Mapping(YamlMapping),
    /// Explicitly tagged YAML node with a non-core-schema tag.
    Tagged { tag: String, value: Box<Self> },
}

impl YamlValue {
    /// Returns `true` when this value is equivalent to an absent key per OKF v0.3 Section 11.2:
    /// `null`, empty string `""`, or empty sequence `[]`.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        match self {
            Self::Null => true,
            Self::String(text) => text.is_empty(),
            Self::Sequence(items) => items.is_empty(),
            _ => false,
        }
    }

    /// Extracts raw timestamp text from a YAML string or YAML timestamp-tagged scalar
    /// (`tag:yaml.org,2002:timestamp` or `!!timestamp`) without validating RFC 3339 syntax.
    #[must_use]
    pub fn as_timestamp_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text.as_str()),
            Self::Tagged { tag, value: inner }
                if matches!(tag.as_str(), "tag:yaml.org,2002:timestamp" | "!!timestamp") =>
            {
                match inner.as_ref() {
                    Self::String(text) => Some(text.as_str()),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// Splits an OKF v0.3 frontmatter block from `content`.
///
/// Per OKF v0.3 Section 4, frontmatter MUST begin on line 1 with exact `---` and end at the next line
/// that is exact `---`. Both LF (`\n`) and CRLF (`\r\n`) line endings are accepted.
#[must_use]
pub fn split_frontmatter(content: &str) -> FrontmatterSplit<'_> {
    let (first_line, rest_after_open) = match content.split_once('\n') {
        Some((line, rest)) => (line, Some(rest)),
        None => (content, None),
    };

    if strip_trailing_cr(first_line) != "---" {
        return FrontmatterSplit::None { body: content };
    }

    let Some(after_open) = rest_after_open else {
        return FrontmatterSplit::Unclosed;
    };

    let mut remaining = after_open;
    let mut yaml_end: usize = 0;

    loop {
        let (line, next_remaining) = match remaining.split_once('\n') {
            Some((line, rest)) => (line, Some(rest)),
            None => (remaining, None),
        };

        if strip_trailing_cr(line) == "---" {
            let raw_yaml = after_open.get(..yaml_end).unwrap_or("");
            let body = next_remaining.unwrap_or("");
            return FrontmatterSplit::Closed { raw_yaml, body };
        }

        match next_remaining {
            Some(rest) => {
                yaml_end = after_open.len().saturating_sub(rest.len());
                remaining = rest;
            }
            None => return FrontmatterSplit::Unclosed,
        }
    }
}

/// Parses raw YAML frontmatter text as a single YAML 1.2 core-schema mapping while rejecting
/// duplicate keys at every mapping level.
///
/// Line numbers recorded on parsed keys and returned errors are 1-based relative to `raw_yaml`.
/// Use [`parse_frontmatter`] when parsing a complete Markdown document starting with `---` so
/// positions include the opening delimiter line.
///
/// # Errors
///
/// Returns [`FrontmatterError::DuplicateKey`] if any mapping contains duplicate keys (with the
/// second occurrence position and the first occurrence line mentioned in the message),
/// [`FrontmatterError::InvalidYaml`] if the YAML syntax is malformed or contains multiple
/// documents or unresolved values, or [`FrontmatterError::NotAMapping`] if the parsed root value
/// is empty or not a mapping.
pub fn parse_frontmatter_yaml(raw_yaml: &str) -> Result<YamlMapping, FrontmatterError> {
    parse_frontmatter_yaml_with_line_offset(raw_yaml, 0)
}

/// Parses raw YAML frontmatter text with a 0-based `line_offset` added to every 1-based YAML line
/// number (pass `1` when `raw_yaml` immediately follows a line-1 `---` delimiter).
pub(crate) fn parse_frontmatter_yaml_with_line_offset(
    raw_yaml: &str,
    line_offset: usize,
) -> Result<YamlMapping, FrontmatterError> {
    let docs = match MarkedYaml::load_from_str(raw_yaml) {
        Ok(docs) => docs,
        Err(err) => {
            let pos = marker_to_position(*err.marker(), line_offset);
            if err.info().contains("duplicated key") {
                let dup_info = resolve_duplicate_key_info(raw_yaml, *err.marker(), line_offset);
                let message = match (dup_info.key_label, dup_info.first_line) {
                    (Some(label), Some(first_line)) => {
                        format!("duplicated key {label} (first defined on line {first_line})")
                    }
                    (None, Some(first_line)) => {
                        format!("duplicated key in mapping (first defined on line {first_line})")
                    }
                    (Some(label), None) => format!("duplicated key {label} in mapping"),
                    (None, None) => err.info().to_owned(),
                };
                return Err(FrontmatterError::DuplicateKey {
                    message,
                    line: pos.line,
                    column: pos.column,
                    first_line: dup_info.first_line,
                });
            }
            return Err(FrontmatterError::InvalidYaml {
                message: err.info().to_owned(),
                line: pos.line,
                column: pos.column,
            });
        }
    };

    let mut iter = docs.into_iter();
    let Some(first_doc) = iter.next() else {
        return Err(FrontmatterError::NotAMapping);
    };

    if let Some(second_doc) = iter.next() {
        let pos = marker_to_position(second_doc.span.start, line_offset);
        return Err(FrontmatterError::InvalidYaml {
            message: String::from("frontmatter must contain a single YAML document"),
            line: pos.line,
            column: pos.column,
        });
    }

    match convert_marked_yaml(first_doc, line_offset)? {
        (YamlValue::Mapping(mapping), _) => Ok(mapping),
        _ => Err(FrontmatterError::NotAMapping),
    }
}

/// Extracts and parses optional OKF v0.3 frontmatter from a UTF-8 Markdown document.
///
/// Returns `Ok(None)` when the document has no frontmatter block, `Ok(Some((mapping, body)))`
/// when a valid YAML 1.2 mapping frontmatter block is present (with 1-based file positions
/// accounting for the opening `---` on line 1), or `Err(FrontmatterError)` when the frontmatter
/// block is unclosed, malformed, contains duplicate keys, or is not a mapping.
///
/// # Errors
///
/// Returns [`FrontmatterError`] if line 1 starts with `---` and the frontmatter block is unclosed
/// or fails YAML 1.2 core-schema mapping parsing.
pub fn parse_frontmatter(content: &str) -> Result<Option<(YamlMapping, &str)>, FrontmatterError> {
    match split_frontmatter(content) {
        FrontmatterSplit::None { .. } => Ok(None),
        FrontmatterSplit::Unclosed => Err(FrontmatterError::UnclosedDelimiter),
        FrontmatterSplit::Closed { raw_yaml, body } => {
            let mapping = parse_frontmatter_yaml_with_line_offset(raw_yaml, 1)?;
            Ok(Some((mapping, body)))
        }
    }
}

/// Returns `true` when the frontmatter block of `content` is a valid YAML 1.2 mapping that
/// declares the optional OKF v0.3 bundle metadata key `okf_version` (any value).
///
/// Returns `false` when `content` has no frontmatter block or its frontmatter is malformed; a
/// malformed ancestor `index.md` is not a usable hint for a bundle root.
#[must_use]
pub fn declares_okf_version(content: &str) -> bool {
    matches!(
        parse_frontmatter(content),
        Ok(Some((mapping, _))) if mapping.get("okf_version").is_some()
    )
}

/// Returns `true` when `mapping` contains a non-empty string `type` key (`SPEC.md` Section 3.2, Section 4.1).
///
/// Callers must separately check that the file ends in `.md`, is not a reserved filename
/// (`index.md` or `log.md`), and is not excluded as a dot-path.
#[must_use]
pub fn is_concept_frontmatter(mapping: &YamlMapping) -> bool {
    mapping
        .get_str("type")
        .is_some_and(|value| !value.trim().is_empty())
}

fn strip_trailing_cr(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

fn marker_to_position(marker: Marker, line_offset: usize) -> SourcePosition {
    let base_line = marker.line().max(1);
    SourcePosition::new(
        base_line.saturating_add(line_offset),
        marker.col().saturating_add(1),
    )
}

fn parse_path_segment(segment: &str) -> (&str, Option<usize>) {
    let Some((name, rest)) = segment.split_once('[') else {
        return (segment, None);
    };
    let Some(idx_str) = rest.strip_suffix(']') else {
        return (segment, None);
    };
    match idx_str.parse::<usize>() {
        Ok(index) => (name, Some(index)),
        Err(_) => (segment, None),
    }
}

fn decode_json_pointer_token(token: &str) -> String {
    if !token.contains('~') {
        return token.to_owned();
    }
    token.replace("~1", "/").replace("~0", "~")
}

fn unwrap_tagged<'a>(
    mut value: &'a YamlValue,
    mut pos: &'a ValuePositions,
) -> (&'a YamlValue, &'a ValuePositions) {
    while let (
        YamlValue::Tagged { value: inner_v, .. },
        ValuePositions::Tagged { inner: inner_p, .. },
    ) = (value, pos)
    {
        value = inner_v;
        pos = inner_p;
    }
    (value, pos)
}

fn convert_marked_yaml(
    node: MarkedYaml<'_>,
    line_offset: usize,
) -> Result<(YamlValue, ValuePositions), FrontmatterError> {
    let pos = marker_to_position(node.span.start, line_offset);
    match node.data {
        YamlData::Value(scalar) => {
            let value = match scalar {
                Scalar::Null => YamlValue::Null,
                Scalar::Boolean(v) => YamlValue::Bool(v),
                Scalar::Integer(v) => YamlValue::Integer(v),
                Scalar::FloatingPoint(v) => YamlValue::Float(v.into_inner()),
                Scalar::String(v) => YamlValue::String(v.into_owned()),
            };
            Ok((value, ValuePositions::Scalar(pos)))
        }
        YamlData::Sequence(items) => {
            let mut converted = Vec::with_capacity(items.len());
            let mut item_positions = Vec::with_capacity(items.len());
            for item in items {
                let (val, val_pos) = convert_marked_yaml(item, line_offset)?;
                converted.push(val);
                item_positions.push(val_pos);
            }
            Ok((
                YamlValue::Sequence(converted),
                ValuePositions::Sequence {
                    pos,
                    items: item_positions,
                },
            ))
        }
        YamlData::Mapping(map) => {
            let mut entries = Vec::with_capacity(map.len());
            let mut entry_positions = Vec::with_capacity(map.len());
            for (k, v) in map {
                let key_pos = marker_to_position(k.span.start, line_offset);
                let (key_val, _) = convert_marked_yaml(k, line_offset)?;
                let (val, val_pos) = convert_marked_yaml(v, line_offset)?;
                entries.push((key_val, val));
                entry_positions.push((key_pos, val_pos));
            }
            Ok((
                YamlValue::Mapping(YamlMapping {
                    entries,
                    position: pos,
                    entry_positions,
                }),
                ValuePositions::Mapping(pos),
            ))
        }
        YamlData::Tagged(tag, inner) => {
            let (inner_val, inner_pos) = convert_marked_yaml(*inner, line_offset)?;
            Ok((
                YamlValue::Tagged {
                    tag: format!("{}{}", tag.handle, tag.suffix),
                    value: Box::new(inner_val),
                },
                ValuePositions::Tagged {
                    pos,
                    inner: Box::new(inner_pos),
                },
            ))
        }
        YamlData::Representation(raw, _, _) => Ok((
            YamlValue::String(raw.into_owned()),
            ValuePositions::Scalar(pos),
        )),
        YamlData::Alias(_) | YamlData::BadValue => Err(FrontmatterError::InvalidYaml {
            message: String::from("invalid or unresolved YAML value in frontmatter"),
            line: pos.line,
            column: pos.column,
        }),
    }
}

struct DuplicateKeyInfo {
    key_label: Option<String>,
    first_line: Option<usize>,
}

const MAX_DUPLICATE_KEY_PROBES: usize = 64;

/// Resolves the duplicated key label and the 1-based file line of its first occurrence in the same
/// YAML mapping by replacing the duplicate key token at `second_marker` with a unique sentinel and
/// locating the matching entry in that exact mapping.
fn resolve_duplicate_key_info(
    raw_yaml: &str,
    second_marker: Marker,
    line_offset: usize,
) -> DuplicateKeyInfo {
    let Some(start_byte) = char_index_to_byte_offset(raw_yaml, second_marker.index()) else {
        return DuplicateKeyInfo {
            key_label: None,
            first_line: None,
        };
    };
    let Some((key_start, key_end)) = extract_yaml_key_byte_range(raw_yaml, start_byte) else {
        return DuplicateKeyInfo {
            key_label: None,
            first_line: None,
        };
    };
    let raw_key = raw_yaml.get(key_start..key_end).unwrap_or("");
    let Some(target_key) = parse_yaml_key_value(raw_key) else {
        return DuplicateKeyInfo {
            key_label: None,
            first_line: None,
        };
    };
    let key_label = format_yaml_key_label(&target_key, raw_key);

    let primary_sentinel = pick_unique_sentinel(raw_yaml, 0);
    let Some(mut probe_yaml) = replace_byte_range(
        raw_yaml,
        key_start,
        key_end,
        &format!("\"{primary_sentinel}\""),
    ) else {
        return DuplicateKeyInfo {
            key_label,
            first_line: None,
        };
    };

    for attempt in 1..=MAX_DUPLICATE_KEY_PROBES {
        match MarkedYaml::load_from_str(&probe_yaml) {
            Ok(docs) => {
                let first_line = docs.first().and_then(|doc| {
                    find_first_occurrence_line(doc, &primary_sentinel, &target_key, line_offset)
                });
                return DuplicateKeyInfo {
                    key_label,
                    first_line,
                };
            }
            Err(next_err) => {
                if !next_err.info().contains("duplicated key") {
                    // A later syntax error may follow the duplicate key; try truncating at that
                    // later error line so earlier mappings still parse.
                    let next_byte =
                        char_index_to_byte_offset(&probe_yaml, next_err.marker().index());
                    if let Some(err_byte) = next_byte
                        && err_byte > key_start
                        && let Some(truncated) = probe_yaml.get(..err_byte)
                        && let Ok(docs) = MarkedYaml::load_from_str(truncated)
                    {
                        let first_line = docs.first().and_then(|doc| {
                            find_first_occurrence_line(
                                doc,
                                &primary_sentinel,
                                &target_key,
                                line_offset,
                            )
                        });
                        return DuplicateKeyInfo {
                            key_label,
                            first_line,
                        };
                    }
                    break;
                }

                let Some(next_start_byte) =
                    char_index_to_byte_offset(&probe_yaml, next_err.marker().index())
                else {
                    break;
                };
                let Some((next_key_start, next_key_end)) =
                    extract_yaml_key_byte_range(&probe_yaml, next_start_byte)
                else {
                    break;
                };
                let next_sentinel = pick_unique_sentinel(&probe_yaml, attempt);
                let Some(updated) = replace_byte_range(
                    &probe_yaml,
                    next_key_start,
                    next_key_end,
                    &format!("\"{next_sentinel}\""),
                ) else {
                    break;
                };
                if updated == probe_yaml {
                    break;
                }
                probe_yaml = updated;
            }
        }
    }

    DuplicateKeyInfo {
        key_label,
        first_line: None,
    }
}

fn char_index_to_byte_offset(text: &str, char_index: usize) -> Option<usize> {
    text.char_indices()
        .nth(char_index)
        .map(|(byte_offset, _)| byte_offset)
        .or_else(|| (char_index == text.chars().count()).then_some(text.len()))
}

fn replace_byte_range(text: &str, start: usize, end: usize, replacement: &str) -> Option<String> {
    let before = text.get(..start)?;
    let after = text.get(end..)?;
    let mut out = String::with_capacity(
        before
            .len()
            .saturating_add(replacement.len())
            .saturating_add(after.len()),
    );
    out.push_str(before);
    out.push_str(replacement);
    out.push_str(after);
    Some(out)
}

fn pick_unique_sentinel(source: &str, seed: usize) -> String {
    let mut counter = seed;
    loop {
        let candidate = format!("__okfq_dup_probe_{counter}__");
        if !source.contains(&candidate) {
            return candidate;
        }
        counter = counter.saturating_add(1);
    }
}

fn extract_yaml_key_byte_range(raw_yaml: &str, start_byte: usize) -> Option<(usize, usize)> {
    let slice = raw_yaml.get(start_byte..)?;
    let first_ch = slice.chars().next()?;

    match first_ch {
        '"' => {
            let mut escaped = false;
            for (rel_byte, ch) in slice.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return Some((
                        start_byte,
                        start_byte.saturating_add(rel_byte.saturating_add(1)),
                    ));
                }
            }
            None
        }
        '\'' => {
            let mut chars = slice.char_indices().skip(1).peekable();
            while let Some((rel_byte, ch)) = chars.next() {
                if ch == '\'' {
                    if chars.peek().is_some_and(|&(_, next_ch)| next_ch == '\'') {
                        chars.next();
                    } else {
                        return Some((
                            start_byte,
                            start_byte.saturating_add(rel_byte.saturating_add(1)),
                        ));
                    }
                }
            }
            None
        }
        ':' => Some((start_byte, start_byte)),
        _ => {
            for (rel_byte, ch) in slice.char_indices() {
                if ch == ':' {
                    let after_colon = slice
                        .get(rel_byte.saturating_add(1)..)
                        .and_then(|rest| rest.chars().next());
                    if after_colon.is_none()
                        || matches!(
                            after_colon,
                            Some(' ' | '\t' | '\r' | '\n' | ',' | '}' | ']')
                        )
                    {
                        let trimmed = slice
                            .get(..rel_byte)
                            .unwrap_or("")
                            .trim_end_matches([' ', '\t']);
                        return Some((start_byte, start_byte.saturating_add(trimmed.len())));
                    }
                } else if matches!(ch, '\r' | '\n' | ',' | '}' | ']') {
                    let trimmed = slice
                        .get(..rel_byte)
                        .unwrap_or("")
                        .trim_end_matches([' ', '\t']);
                    return Some((start_byte, start_byte.saturating_add(trimmed.len())));
                }
            }
            let trimmed = slice.trim_end_matches([' ', '\t']);
            Some((start_byte, start_byte.saturating_add(trimmed.len())))
        }
    }
}

fn parse_yaml_key_value(raw_key: &str) -> Option<YamlValue> {
    if raw_key.is_empty() {
        return Some(YamlValue::Null);
    }
    let docs = MarkedYaml::load_from_str(raw_key).ok()?;
    let first = docs.into_iter().next()?;
    let (val, _) = convert_marked_yaml(first, 0).ok()?;
    Some(val)
}

fn format_yaml_key_label(key: &YamlValue, raw_key: &str) -> Option<String> {
    match key {
        YamlValue::String(text) => Some(format!("{text:?}")),
        YamlValue::Null => Some(String::from("null")),
        YamlValue::Bool(flag) => Some(flag.to_string()),
        YamlValue::Integer(num) => Some(num.to_string()),
        YamlValue::Float(num) => Some(num.to_string()),
        _ => {
            let trimmed = raw_key.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
    }
}

fn find_first_occurrence_line(
    node: &MarkedYaml<'_>,
    sentinel: &str,
    target_key: &YamlValue,
    line_offset: usize,
) -> Option<usize> {
    match &node.data {
        YamlData::Mapping(map) => {
            let contains_sentinel = map.keys().any(|key| {
                matches!(
                    &key.data,
                    YamlData::Value(Scalar::String(name)) if name.as_ref() == sentinel
                )
            });
            if contains_sentinel {
                for key in map.keys() {
                    if matches!(
                        &key.data,
                        YamlData::Value(Scalar::String(name)) if name.as_ref() == sentinel
                    ) {
                        continue;
                    }
                    if let Ok((key_val, _)) = convert_marked_yaml(key.clone(), line_offset)
                        && yaml_key_eq(&key_val, target_key)
                    {
                        return Some(marker_to_position(key.span.start, line_offset).line);
                    }
                }
                return None;
            }

            for (key, value) in map {
                if let Some(line) =
                    find_first_occurrence_line(key, sentinel, target_key, line_offset)
                {
                    return Some(line);
                }
                if let Some(line) =
                    find_first_occurrence_line(value, sentinel, target_key, line_offset)
                {
                    return Some(line);
                }
            }
            None
        }
        YamlData::Sequence(items) => {
            for item in items {
                if let Some(line) =
                    find_first_occurrence_line(item, sentinel, target_key, line_offset)
                {
                    return Some(line);
                }
            }
            None
        }
        YamlData::Tagged(_, inner) => {
            find_first_occurrence_line(inner, sentinel, target_key, line_offset)
        }
        _ => None,
    }
}

fn yaml_key_eq(left: &YamlValue, right: &YamlValue) -> bool {
    match (left, right) {
        (YamlValue::Float(a), YamlValue::Float(b)) => {
            if a.is_nan() && b.is_nan() {
                true
            } else {
                a == b
            }
        }
        (YamlValue::Sequence(a), YamlValue::Sequence(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| yaml_key_eq(x, y))
        }
        (YamlValue::Mapping(a), YamlValue::Mapping(b)) => {
            a.entries().len() == b.entries().len()
                && a.entries()
                    .iter()
                    .zip(b.entries().iter())
                    .all(|((ak, av), (bk, bv))| yaml_key_eq(ak, bk) && yaml_key_eq(av, bv))
        }
        (YamlValue::Tagged { tag: ta, value: va }, YamlValue::Tagged { tag: tb, value: vb }) => {
            ta == tb && yaml_key_eq(va, vb)
        }
        _ => left == right,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FrontmatterError, FrontmatterSplit, YamlValue, is_concept_frontmatter, parse_frontmatter,
        parse_frontmatter_yaml, split_frontmatter,
    };

    #[test]
    fn split_frontmatter_handles_absent_closed_crlf_and_unclosed() {
        assert_eq!(
            split_frontmatter("# Heading\nBody"),
            FrontmatterSplit::None {
                body: "# Heading\nBody",
            }
        );

        // Trailing space on line 1 is not exact `---`.
        assert_eq!(
            split_frontmatter("--- \ntype: Concept\n---\nBody"),
            FrontmatterSplit::None {
                body: "--- \ntype: Concept\n---\nBody",
            }
        );

        assert_eq!(
            split_frontmatter("---\ntype: Actor\n---\n# Body\n"),
            FrontmatterSplit::Closed {
                raw_yaml: "type: Actor\n",
                body: "# Body\n",
            }
        );

        assert_eq!(
            split_frontmatter("---\r\ntype: Actor\r\n---\r\n# Body\r\n"),
            FrontmatterSplit::Closed {
                raw_yaml: "type: Actor\r\n",
                body: "# Body\r\n",
            }
        );

        // Closing delimiter at EOF without trailing newline.
        assert_eq!(
            split_frontmatter("---\ntype: Actor\n---"),
            FrontmatterSplit::Closed {
                raw_yaml: "type: Actor\n",
                body: "",
            }
        );

        // Line with trailing space does not close frontmatter; next exact `---` does.
        assert_eq!(
            split_frontmatter("---\ntype: Actor\n--- \n---\nBody"),
            FrontmatterSplit::Closed {
                raw_yaml: "type: Actor\n--- \n",
                body: "Body",
            }
        );

        // Unclosed frontmatter.
        assert_eq!(
            split_frontmatter("---\ntype: Actor\n"),
            FrontmatterSplit::Unclosed
        );
        assert_eq!(split_frontmatter("---"), FrontmatterSplit::Unclosed);
        assert_eq!(split_frontmatter("---\n"), FrontmatterSplit::Unclosed);
    }

    #[test]
    fn yaml_1_2_core_schema_types_and_scalars() {
        let yaml = "\
type: yes
flag_true: True
flag_false: FALSE
empty_null: null
tilde_null: ~
unquoted_no: no
unquoted_on: on
unquoted_off: off
version_num: 0.3
version_str: \"0.3\"
count: 42
date_val: 2026-06-30
datetime_val: 2026-06-30T14:00:00Z
";
        let mapping = parse_frontmatter_yaml(yaml).expect("valid YAML 1.2 mapping");
        assert_eq!(mapping.get("type"), Some(&YamlValue::String("yes".into())));
        assert_eq!(mapping.get("flag_true"), Some(&YamlValue::Bool(true)));
        assert_eq!(mapping.get("flag_false"), Some(&YamlValue::Bool(false)));
        assert_eq!(mapping.get("empty_null"), Some(&YamlValue::Null));
        assert_eq!(mapping.get("tilde_null"), Some(&YamlValue::Null));
        assert_eq!(
            mapping.get("unquoted_no"),
            Some(&YamlValue::String("no".into()))
        );
        assert_eq!(
            mapping.get("unquoted_on"),
            Some(&YamlValue::String("on".into()))
        );
        assert_eq!(
            mapping.get("unquoted_off"),
            Some(&YamlValue::String("off".into()))
        );
        assert_eq!(mapping.get("version_num"), Some(&YamlValue::Float(0.3)));
        assert_eq!(
            mapping.get("version_str"),
            Some(&YamlValue::String("0.3".into()))
        );
        assert_eq!(mapping.get("count"), Some(&YamlValue::Integer(42)));
        assert_eq!(
            mapping.get("date_val"),
            Some(&YamlValue::String("2026-06-30".into()))
        );
        assert_eq!(
            mapping.get("datetime_val"),
            Some(&YamlValue::String("2026-06-30T14:00:00Z".into()))
        );
        assert!(is_concept_frontmatter(&mapping));
    }

    #[test]
    fn duplicate_keys_rejected_at_root_and_nested_levels() {
        let root_dup = "type: Concept\ntype: Duplicate\n";
        assert!(matches!(
            parse_frontmatter_yaml(root_dup),
            Err(FrontmatterError::DuplicateKey { .. })
        ));

        let quoted_dup = "type: Concept\n\"type\": Duplicate\n";
        assert!(matches!(
            parse_frontmatter_yaml(quoted_dup),
            Err(FrontmatterError::DuplicateKey { .. })
        ));

        let nested_dup = "\
type: Concept
executor:
  resource: ./a.md
  resource: ./b.md
";
        assert!(matches!(
            parse_frontmatter_yaml(nested_dup),
            Err(FrontmatterError::DuplicateKey { .. })
        ));
    }

    #[test]
    fn rejects_non_mapping_empty_invalid_and_multi_doc_frontmatter() {
        assert_eq!(
            parse_frontmatter_yaml(""),
            Err(FrontmatterError::NotAMapping)
        );
        assert_eq!(
            parse_frontmatter_yaml("# comment only\n"),
            Err(FrontmatterError::NotAMapping)
        );
        assert_eq!(
            parse_frontmatter_yaml("- item1\n- item2\n"),
            Err(FrontmatterError::NotAMapping)
        );
        assert_eq!(
            parse_frontmatter_yaml("just a scalar\n"),
            Err(FrontmatterError::NotAMapping)
        );
        assert!(matches!(
            parse_frontmatter_yaml("type: [unclosed\n"),
            Err(FrontmatterError::InvalidYaml { .. })
        ));
        assert!(matches!(
            parse_frontmatter_yaml("type: A\n...\ntype: B\n"),
            Err(FrontmatterError::InvalidYaml { .. })
        ));
        assert!(matches!(
            parse_frontmatter_yaml("type: Concept\nbad: *missing_anchor\n"),
            Err(FrontmatterError::InvalidYaml { .. })
        ));
        assert_eq!(
            parse_frontmatter("---\ntype: Concept\n"),
            Err(FrontmatterError::UnclosedDelimiter)
        );
    }

    #[test]
    fn concept_identification_requires_non_empty_string_type() {
        let empty_map = parse_frontmatter_yaml("{}").expect("empty mapping");
        assert!(!is_concept_frontmatter(&empty_map));

        let empty_str = parse_frontmatter_yaml("type: \"\"").expect("empty string type");
        assert!(!is_concept_frontmatter(&empty_str));

        let whitespace_str = parse_frontmatter_yaml("type: \"   \"").expect("whitespace type");
        assert!(!is_concept_frontmatter(&whitespace_str));

        let null_type = parse_frontmatter_yaml("type: null").expect("null type");
        assert!(!is_concept_frontmatter(&null_type));

        let int_type = parse_frontmatter_yaml("type: 123").expect("int type");
        assert!(!is_concept_frontmatter(&int_type));

        let bool_type = parse_frontmatter_yaml("type: true").expect("bool type");
        assert!(!is_concept_frontmatter(&bool_type));

        let valid_type = parse_frontmatter_yaml("type: Behavior").expect("valid type");
        assert!(is_concept_frontmatter(&valid_type));
    }

    #[test]
    fn split_frontmatter_body_start_line_counts_lf_and_crlf() {
        assert_eq!(split_frontmatter("# Heading\nBody").body_start_line(), 1);
        assert_eq!(split_frontmatter("---\ntype: A\n").body_start_line(), 1);
        assert_eq!(split_frontmatter("---\n---\nBody\n").body_start_line(), 3);
        assert_eq!(
            split_frontmatter("---\ntype: A\ntitle: B\n---\nBody\n").body_start_line(),
            5
        );
        assert_eq!(
            split_frontmatter("---\r\ntype: A\r\ntitle: B\r\n---\r\nBody\r\n").body_start_line(),
            5
        );
        assert_eq!(
            split_frontmatter("---\ntype: A\n--- \n---\nBody\n").body_start_line(),
            5
        );
    }

    #[test]
    fn resolve_path_position_tracks_nested_indexed_bare_crlf_and_fullwidth_keys() {
        let doc = "\
---
type: Attested Computation
resource: /assets/a.sql
tags:
  - okfq
  - 123
sources:
  - title: First
    resource: ./first.md
    usage_window:
      from: bad-from
      to: bad-to
  - title: Missing resource
executor: { \u{540d}\u{524d}: \u{5024}, resource: /exec.md }
attester:
  resource: /attester.md
parameters:
  - name: p
    type: string
    required: \"yes\"
---

# Body
";
        let (mapping, _) = parse_frontmatter(doc)
            .expect("valid frontmatter")
            .expect("has frontmatter");

        assert_eq!(
            mapping.resolve_path_position("frontmatter"),
            super::SourcePosition::new(1, 1)
        );
        assert_eq!(
            mapping.resolve_path_position("type"),
            super::SourcePosition::new(2, 1)
        );
        assert_eq!(
            mapping.resolve_path_position("resource"),
            super::SourcePosition::new(3, 1)
        );
        assert_eq!(
            mapping.resolve_path_position("tags[1]"),
            super::SourcePosition::new(6, 5)
        );
        assert_eq!(
            mapping.resolve_path_position("sources[0].resource"),
            super::SourcePosition::new(9, 5)
        );
        assert_eq!(
            mapping.resolve_path_position("sources[0].usage_window.from"),
            super::SourcePosition::new(11, 7)
        );
        assert_eq!(
            mapping.resolve_path_position("sources[0].usage_window.to"),
            super::SourcePosition::new(12, 7)
        );
        // Missing `resource` inside `sources[1]` resolves to `sources[1]` entry start line.
        assert_eq!(
            mapping.resolve_path_position("sources[1].resource"),
            super::SourcePosition::new(13, 5)
        );
        // Full-width CJK characters before `resource` count Unicode scalar values:
        // "executor: { 名前: 値, " = 19 Unicode scalar values -> column 20.
        assert_eq!(
            mapping.resolve_path_position("executor.resource"),
            super::SourcePosition::new(14, 20)
        );
        assert_eq!(
            mapping.resolve_path_position("attester.resource"),
            super::SourcePosition::new(16, 3)
        );
        assert_eq!(
            mapping.resolve_path_position("parameters[0].required"),
            super::SourcePosition::new(20, 5)
        );
        // Missing top-level key falls back to frontmatter start line 1.
        assert_eq!(
            mapping.resolve_path_position("runtime"),
            super::SourcePosition::new(1, 1)
        );

        // JSON Pointer resolution mirrors dotted paths.
        assert_eq!(
            mapping.resolve_json_pointer_position(""),
            super::SourcePosition::new(1, 1)
        );
        assert_eq!(
            mapping.resolve_json_pointer_position("/tags/1"),
            super::SourcePosition::new(6, 5)
        );
        assert_eq!(
            mapping.resolve_json_pointer_position("/sources/0/resource"),
            super::SourcePosition::new(9, 5)
        );

        // Bare single-item mapping `sources` and CRLF line endings.
        let crlf_doc =
            "---\r\ntype: Metric\r\nsources:\r\n  title: Bare\r\n  resource: ./bare.md\r\n---\r\n";
        let (crlf_map, _) = parse_frontmatter(crlf_doc)
            .expect("valid CRLF frontmatter")
            .expect("has frontmatter");
        assert_eq!(
            crlf_map.resolve_path_position("sources.resource"),
            super::SourcePosition::new(5, 3)
        );
    }

    #[test]
    fn duplicate_key_reports_second_line_and_mentions_first_line_in_message() {
        // Root duplicate key (lines 2 and 4 in full document).
        let root_doc = "---\ntype: Concept\ntitle: Demo\ntype: Duplicate\n---\n";
        let err = parse_frontmatter(root_doc).expect_err("duplicate key must fail");
        assert_eq!(err.line(), 4);
        assert_eq!(err.column(), 1);
        match &err {
            FrontmatterError::DuplicateKey {
                message,
                line,
                column,
                first_line,
            } => {
                assert_eq!(*line, 4);
                assert_eq!(*column, 1);
                assert_eq!(*first_line, Some(2));
                assert!(
                    message.contains("line 2"),
                    "duplicate message must mention first line 2: {message:?}"
                );
            }
            other => panic!("expected DuplicateKey, got {other:?}"),
        }

        // Quoted duplicate key.
        let quoted_doc = "---\ntype: Concept\n\"type\": Duplicate\n---\n";
        let err = parse_frontmatter(quoted_doc).expect_err("quoted duplicate key must fail");
        assert_eq!(err.line(), 3);
        assert_eq!(err.column(), 1);
        assert!(err.to_string().contains("line 2"));

        // Sibling mapping with the same key name earlier must NOT confuse first-occurrence lookup!
        let sibling_doc = "\
---
type: Concept
sources:
  - resource: ./a.md
  - resource: ./b.md
    title: Middle
    resource: ./c.md
---
";
        let err = parse_frontmatter(sibling_doc).expect_err("nested duplicate must fail");
        assert_eq!(err.line(), 7);
        assert_eq!(err.column(), 5);
        match &err {
            FrontmatterError::DuplicateKey {
                message,
                first_line,
                ..
            } => {
                assert_eq!(*first_line, Some(5));
                assert!(
                    message.contains("line 5"),
                    "expected first line 5 (not sibling line 4): {message:?}"
                );
            }
            other => panic!("expected DuplicateKey, got {other:?}"),
        }

        // Flow mapping with full-width characters before duplicate key (CRLF).
        let flow_doc = "---\r\ntype: Concept\r\nexecutor: { \u{540d}\u{524d}: \u{5024}, resource: ./a.md, resource: ./b.md }\r\n---\r\n";
        let err = parse_frontmatter(flow_doc).expect_err("flow duplicate must fail");
        assert_eq!(err.line(), 3);
        // "executor: { 名前: 値, resource: ./a.md, " = 37 Unicode scalar values -> column 38.
        assert_eq!(err.column(), 38);
        assert!(err.to_string().contains("line 3"));

        // Unclosed delimiter and non-mapping root always report line 1, column 1.
        let unclosed = parse_frontmatter("---\ntype: Concept\n").expect_err("unclosed");
        assert_eq!(unclosed.line(), 1);
        assert_eq!(unclosed.column(), 1);

        let non_map = parse_frontmatter("---\n- seq\n---\n").expect_err("not a mapping");
        assert_eq!(non_map.line(), 1);
        assert_eq!(non_map.column(), 1);
    }

    #[test]
    fn declares_okf_version_requires_a_valid_mapping_with_the_key() {
        assert!(super::declares_okf_version(
            "---\nokf_version: '0.3'\ntitle: Bundle\n---\n# Bundle\n"
        ));
        assert!(super::declares_okf_version("---\nokf_version:\n---\n"));
        assert!(super::declares_okf_version(
            "---\r\nokf_version: \"0.3\"\r\n---\r\n"
        ));
        // Nested `okf_version` and the key in the body do not count.
        assert!(!super::declares_okf_version(
            "---\nmeta:\n  okf_version: '0.3'\n---\n"
        ));
        assert!(!super::declares_okf_version("# okf_version: '0.3'\n"));
        // No frontmatter, a non-mapping, duplicate keys, or an unclosed block do not count.
        assert!(!super::declares_okf_version(""));
        assert!(!super::declares_okf_version("# Title\n"));
        assert!(!super::declares_okf_version("---\n- okf_version\n---\n"));
        assert!(!super::declares_okf_version(
            "---\nokf_version: '0.3'\nokf_version: '0.3'\n---\n"
        ));
        assert!(!super::declares_okf_version("---\nokf_version: '0.3'\n"));
    }
}
