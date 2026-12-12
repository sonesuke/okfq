//! Pure OKF v0.3 frontmatter delimiter extraction and YAML 1.2 core-schema mapping parser.

use core::error::Error;
use core::fmt;

use saphyr::{LoadableYamlNode, Scalar, Yaml};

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

/// Typed errors returned when extracting or parsing OKF v0.3 YAML 1.2 frontmatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontmatterError {
    /// Line 1 began with exact `---`, but no subsequent exact `---` line closed the block.
    UnclosedDelimiter,
    /// A YAML mapping in the frontmatter contained a duplicate key (`SPEC.md` Section 4).
    DuplicateKey { message: String },
    /// The frontmatter block was not valid YAML 1.2 syntax or contained multiple documents.
    InvalidYaml { message: String },
    /// The frontmatter block did not parse as a YAML mapping (`SPEC.md` Section 4, Section 11.1).
    NotAMapping,
}

impl fmt::Display for FrontmatterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnclosedDelimiter => {
                f.write_str("unclosed frontmatter block: missing closing `---` line")
            }
            Self::DuplicateKey { message } => {
                write!(f, "duplicate key in YAML frontmatter: {message}")
            }
            Self::InvalidYaml { message } => {
                write!(f, "invalid YAML 1.2 frontmatter: {message}")
            }
            Self::NotAMapping => f.write_str("frontmatter root must be a YAML mapping"),
        }
    }
}

impl Error for FrontmatterError {}

/// An ordered YAML 1.2 mapping preserving document entry order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct YamlMapping {
    entries: Vec<(YamlValue, YamlValue)>,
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
/// # Errors
///
/// Returns [`FrontmatterError::DuplicateKey`] if any mapping contains duplicate keys,
/// [`FrontmatterError::InvalidYaml`] if the YAML syntax is malformed or contains multiple
/// documents or unresolved values, or [`FrontmatterError::NotAMapping`] if the parsed root value
/// is empty or not a mapping.
pub fn parse_frontmatter_yaml(raw_yaml: &str) -> Result<YamlMapping, FrontmatterError> {
    let docs = match Yaml::load_from_str(raw_yaml) {
        Ok(docs) => docs,
        Err(err) => {
            if err.info().contains("duplicated key") {
                return Err(FrontmatterError::DuplicateKey {
                    message: err.to_string(),
                });
            }
            return Err(FrontmatterError::InvalidYaml {
                message: err.to_string(),
            });
        }
    };

    let mut iter = docs.into_iter();
    let Some(first_doc) = iter.next() else {
        return Err(FrontmatterError::NotAMapping);
    };

    if iter.next().is_some() {
        return Err(FrontmatterError::InvalidYaml {
            message: String::from("frontmatter must contain a single YAML document"),
        });
    }

    match convert_yaml(first_doc)? {
        YamlValue::Mapping(mapping) => Ok(mapping),
        _ => Err(FrontmatterError::NotAMapping),
    }
}

/// Extracts and parses optional OKF v0.3 frontmatter from a UTF-8 Markdown document.
///
/// Returns `Ok(None)` when the document has no frontmatter block, `Ok(Some((mapping, body)))`
/// when a valid YAML 1.2 mapping frontmatter block is present, or `Err(FrontmatterError)` when
/// the frontmatter block is unclosed, malformed, contains duplicate keys, or is not a mapping.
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
            let mapping = parse_frontmatter_yaml(raw_yaml)?;
            Ok(Some((mapping, body)))
        }
    }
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

fn convert_yaml(node: Yaml<'_>) -> Result<YamlValue, FrontmatterError> {
    match node {
        Yaml::Value(scalar) => Ok(match scalar {
            Scalar::Null => YamlValue::Null,
            Scalar::Boolean(v) => YamlValue::Bool(v),
            Scalar::Integer(v) => YamlValue::Integer(v),
            Scalar::FloatingPoint(v) => YamlValue::Float(v.into_inner()),
            Scalar::String(v) => YamlValue::String(v.into_owned()),
        }),
        Yaml::Sequence(items) => {
            let mut converted = Vec::with_capacity(items.len());
            for item in items {
                converted.push(convert_yaml(item)?);
            }
            Ok(YamlValue::Sequence(converted))
        }
        Yaml::Mapping(map) => {
            let mut entries = Vec::with_capacity(map.len());
            for (k, v) in map {
                entries.push((convert_yaml(k)?, convert_yaml(v)?));
            }
            Ok(YamlValue::Mapping(YamlMapping { entries }))
        }
        Yaml::Tagged(tag, inner) => Ok(YamlValue::Tagged {
            tag: format!("{}{}", tag.handle, tag.suffix),
            value: Box::new(convert_yaml(*inner)?),
        }),
        Yaml::Representation(raw, _, _) => Ok(YamlValue::String(raw.into_owned())),
        Yaml::Alias(_) | Yaml::BadValue => Err(FrontmatterError::InvalidYaml {
            message: String::from("invalid or unresolved YAML value in frontmatter"),
        }),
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
}
