//! Pure deterministic canonical YAML 1.2 frontmatter formatter for in-memory OKF v0.3 documents.

use core::error::Error;
use core::fmt;
use std::borrow::Cow;

use saphyr::Scalar;

use crate::core::frontmatter::{
    FrontmatterError, FrontmatterSplit, YamlMapping, YamlValue, parse_frontmatter_yaml,
    parse_frontmatter_yaml_with_line_offset, split_frontmatter,
};
use crate::core::timestamp::is_okf_timestamp;

/// Canonical indentation width in spaces for YAML 1.2 block collections.
const INDENT_WIDTH: usize = 2;

/// Maximum Unicode scalar length permitted for an implicit YAML 1.2 mapping key (YAML 1.2.2
/// Section 7.4.2 / Section 8.2.2).
const MAX_IMPLICIT_KEY_CHARS: usize = 1024;

/// Specific cause of a formatting error for an in-bundle Markdown document
/// (`docs/behaviors/format.md`, `REQ-FMT-02`, `REQ-FMT-06`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormatErrorCause {
    /// Line 1 began with exact `---`, but EOF was reached without a closing exact `---` line.
    UnclosedDelimiter,
    /// Frontmatter contained invalid YAML 1.2 syntax, multiple YAML documents, or an invalid or
    /// unresolved YAML value.
    InvalidYaml { message: String },
    /// Frontmatter block was empty or did not parse as a YAML mapping (`SPEC.md` Section 4,
    /// Section 11.1).
    NotAMapping,
    /// A YAML mapping in the frontmatter contained a duplicate key (`SPEC.md` Section 4).
    DuplicateKey { message: String },
    /// A subdirectory `index.md` contained a frontmatter block (`SPEC.md` Section 8).
    IllegalSubdirectoryIndexFrontmatter,
    /// A `log.md` file contained a frontmatter block (`SPEC.md` Section 9).
    IllegalLogFrontmatter,
}

impl FormatErrorCause {
    /// Returns the canonical human-readable cause label matching `docs/behaviors/format.md`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::UnclosedDelimiter => "unclosed `---` delimiter",
            Self::InvalidYaml { .. } => "invalid YAML 1.2 syntax",
            Self::NotAMapping => "non-mapping frontmatter root",
            Self::DuplicateKey { .. } => "duplicate frontmatter key",
            Self::IllegalSubdirectoryIndexFrontmatter => {
                "illegal frontmatter on subdirectory index.md"
            }
            Self::IllegalLogFrontmatter => "illegal frontmatter on log.md",
        }
    }
}

impl From<FrontmatterError> for FormatErrorCause {
    fn from(error: FrontmatterError) -> Self {
        match error {
            FrontmatterError::UnclosedDelimiter => Self::UnclosedDelimiter,
            FrontmatterError::DuplicateKey { message, .. } => Self::DuplicateKey { message },
            FrontmatterError::InvalidYaml { message, .. } => Self::InvalidYaml { message },
            FrontmatterError::NotAMapping => Self::NotAMapping,
        }
    }
}

impl fmt::Display for FormatErrorCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnclosedDelimiter => {
                f.write_str("unclosed frontmatter block: missing closing `---` line")
            }
            Self::InvalidYaml { message } => {
                write!(
                    f,
                    "invalid YAML 1.2 frontmatter: {}",
                    sanitize_single_line(message)
                )
            }
            Self::NotAMapping => f.write_str("frontmatter root must be a YAML mapping"),
            Self::DuplicateKey { message } => {
                write!(
                    f,
                    "duplicate key in YAML frontmatter: {}",
                    sanitize_single_line(message)
                )
            }
            Self::IllegalSubdirectoryIndexFrontmatter => {
                f.write_str("subdirectory index.md must not contain a frontmatter block")
            }
            Self::IllegalLogFrontmatter => {
                f.write_str("log.md must not contain a frontmatter block")
            }
        }
    }
}

impl Error for FormatErrorCause {}

/// Typed formatting error for an in-bundle Markdown document, retaining the bundle-relative file
/// path, 1-based source position, and specific cause (`REQ-FMT-02`, `REQ-FMT-06`, `REQ-FMT-08`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FormatError {
    /// Bundle-relative path of the Markdown file that failed formatting.
    pub path: String,
    /// 1-based line number from the beginning of the file.
    pub line: usize,
    /// 1-based column counting Unicode scalar values from the start of the line.
    pub column: usize,
    /// Specific frontmatter or reserved-file formatting error cause.
    pub cause: FormatErrorCause,
}

impl FormatError {
    /// Creates a new [`FormatError`] at line `1`, column `1`, retaining `path` and `cause`.
    #[must_use]
    pub fn new(path: impl Into<String>, cause: FormatErrorCause) -> Self {
        Self::with_position(path, 1, 1, cause)
    }

    /// Creates a new [`FormatError`] at the given 1-based `(line, column)`, retaining `path` and
    /// `cause`.
    #[must_use]
    pub fn with_position(
        path: impl Into<String>,
        line: usize,
        column: usize,
        cause: FormatErrorCause,
    ) -> Self {
        Self {
            path: path.into(),
            line: line.max(1),
            column: column.max(1),
            cause,
        }
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path, self.line, self.cause)
    }
}

impl Error for FormatError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.cause)
    }
}

/// Result of splitting an in-bundle Markdown document into optional canonically formatted YAML 1.2
/// frontmatter and its unmodified Markdown body slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedFrontmatter<'a> {
    /// Canonical YAML 1.2 frontmatter block wrapped in exact opening and closing `---` lines with
    /// LF endings (`"---\n...\n---\n"`), or `None` when the document had no frontmatter.
    pub frontmatter: Option<String>,
    /// Unmodified Markdown body slice following the closing `---` delimiter (or the entire
    /// document when no frontmatter was present).
    pub body: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReservedFrontmatterPolicy {
    Allowed,
    ForbiddenSubdirectoryIndex,
    ForbiddenLog,
}

/// Formats a parsed [`YamlMapping`] as canonical YAML 1.2 block text using 2-space indentation,
/// LF line endings, preserved entry order at every nesting level, and YAML 1.2 core-schema string
/// quoting (`SPEC.md` Section 4, `docs/behaviors/format.md`).
///
/// The returned string always ends with a single LF (`\n`). An empty mapping is emitted as
/// `"{}\n"` so re-parsing yields an empty YAML mapping rather than an empty document.
#[must_use]
pub fn format_yaml_mapping(mapping: &YamlMapping) -> String {
    let mut out = String::new();
    emit_mapping(&mut out, mapping, 0, false);
    out
}

/// Formats a parsed [`YamlMapping`] wrapped in exact `---` opening and closing delimiter lines
/// with LF endings (`"---\n...\n---\n"`).
#[must_use]
pub fn format_frontmatter_block(mapping: &YamlMapping) -> String {
    let body = format_yaml_mapping(mapping);
    let mut out = String::with_capacity(body.len().saturating_add(8));
    out.push_str("---\n");
    out.push_str(&body);
    out.push_str("---\n");
    out
}

/// Parses raw YAML 1.2 frontmatter text (without `---` delimiters) and emits canonical YAML 1.2
/// text ending with a single LF (`\n`).
///
/// # Errors
///
/// Returns [`FrontmatterError`] if `raw_yaml` contains duplicate keys, invalid YAML 1.2 syntax,
/// multiple documents, or a non-mapping root.
pub fn format_frontmatter_yaml(raw_yaml: &str) -> Result<String, FrontmatterError> {
    let mapping = parse_frontmatter_yaml(raw_yaml)?;
    Ok(format_yaml_mapping(&mapping))
}

/// Splits an in-bundle `.md` document into optional canonically formatted YAML 1.2 frontmatter
/// and its untouched Markdown body slice, enforcing OKF v0.3 reserved-file frontmatter rules
/// (`SPEC.md` Section 4, Section 8, Section 9, `docs/behaviors/format.md`).
///
/// - Concept `.md` files, non-concept `.md` files, and bundle-root `index.md` with valid
///   frontmatter return `frontmatter: Some("---\n...\n---\n")`.
/// - Files without frontmatter return `frontmatter: None` and the full document as `body`
///   without inventing frontmatter.
/// - Subdirectory `index.md` or any `log.md` containing a frontmatter block, or any `.md` file
///   with an unclosed `---` delimiter, invalid YAML 1.2 syntax, a non-mapping root, or duplicate
///   keys, returns a typed [`FormatError`] retaining `path` and its [`FormatErrorCause`].
///
/// # Errors
///
/// Returns [`FormatError`] when frontmatter is forbidden for `path` or fails delimiter/YAML 1.2
/// parsing.
pub fn extract_and_format_frontmatter<'a>(
    path: &str,
    content: &'a str,
) -> Result<FormattedFrontmatter<'a>, FormatError> {
    let policy = classify_reserved_frontmatter_policy(path);

    match split_frontmatter(content) {
        FrontmatterSplit::None { body } => Ok(FormattedFrontmatter {
            frontmatter: None,
            body,
        }),
        FrontmatterSplit::Unclosed => {
            let cause = match policy {
                ReservedFrontmatterPolicy::Allowed => FormatErrorCause::UnclosedDelimiter,
                ReservedFrontmatterPolicy::ForbiddenSubdirectoryIndex => {
                    FormatErrorCause::IllegalSubdirectoryIndexFrontmatter
                }
                ReservedFrontmatterPolicy::ForbiddenLog => FormatErrorCause::IllegalLogFrontmatter,
            };
            Err(FormatError::new(path, cause))
        }
        FrontmatterSplit::Closed { raw_yaml, body } => match policy {
            ReservedFrontmatterPolicy::ForbiddenSubdirectoryIndex => Err(FormatError::new(
                path,
                FormatErrorCause::IllegalSubdirectoryIndexFrontmatter,
            )),
            ReservedFrontmatterPolicy::ForbiddenLog => Err(FormatError::new(
                path,
                FormatErrorCause::IllegalLogFrontmatter,
            )),
            ReservedFrontmatterPolicy::Allowed => {
                let mapping =
                    parse_frontmatter_yaml_with_line_offset(raw_yaml, 1).map_err(|error| {
                        FormatError::with_position(
                            path,
                            error.line(),
                            error.column(),
                            FormatErrorCause::from(error),
                        )
                    })?;
                Ok(FormattedFrontmatter {
                    frontmatter: Some(format_frontmatter_block(&mapping)),
                    body,
                })
            }
        },
    }
}

/// Formats the optional YAML 1.2 frontmatter of an in-bundle `.md` document while preserving its
/// Markdown body and enforcing OKF v0.3 reserved-file frontmatter rules (`docs/behaviors/format.md`).
///
/// When frontmatter is present, it is emitted between exact `---` lines with 2-space indentation
/// and LF endings, separated from a non-empty Markdown body by a single blank line (`\n`). When
/// no frontmatter is present, `content` is returned verbatim without inventing frontmatter.
///
/// Strictly deterministic and idempotent:
/// `format_frontmatter(path, &format_frontmatter(path, doc)?)? == format_frontmatter(path, doc)?`.
///
/// # Errors
///
/// Returns [`FormatError`] retaining `path` and its [`FormatErrorCause`] when frontmatter is
/// forbidden on a reserved file (`sub/index.md`, `log.md`, `sub/log.md`), unclosed, invalid
/// YAML 1.2, not a mapping, or contains duplicate keys.
pub fn format_frontmatter(path: &str, content: &str) -> Result<String, FormatError> {
    let formatted = extract_and_format_frontmatter(path, content)?;
    Ok(compose_document(formatted.frontmatter, formatted.body))
}

/// Composes an optional canonical frontmatter block (`"---\n...\n---\n"`) and a Markdown body
/// into one document: a single blank line separates the closing `---` from a non-empty body, and
/// leading blank lines of `body` are removed. Without frontmatter, `body` is returned verbatim.
pub(crate) fn compose_document(frontmatter: Option<String>, body: &str) -> String {
    let Some(mut block) = frontmatter else {
        return body.to_owned();
    };

    let body = strip_leading_blank_lines(body);
    if !body.is_empty() {
        block.push('\n');
        block.push_str(body);
    }
    block
}

fn classify_reserved_frontmatter_policy(bundle_relative_path: &str) -> ReservedFrontmatterPolicy {
    let mut trimmed = bundle_relative_path.trim_matches('/');
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }

    if trimmed == "index.md" {
        ReservedFrontmatterPolicy::Allowed
    } else if trimmed.ends_with("/index.md") {
        ReservedFrontmatterPolicy::ForbiddenSubdirectoryIndex
    } else if trimmed == "log.md" || trimmed.ends_with("/log.md") {
        ReservedFrontmatterPolicy::ForbiddenLog
    } else {
        ReservedFrontmatterPolicy::Allowed
    }
}

fn strip_leading_blank_lines(mut text: &str) -> &str {
    loop {
        match text.split_once('\n') {
            Some((line, rest)) => {
                let line_no_cr = line.strip_suffix('\r').unwrap_or(line);
                if line_no_cr.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
                    text = rest;
                } else {
                    return text;
                }
            }
            None => {
                let line_no_cr = text.strip_suffix('\r').unwrap_or(text);
                if line_no_cr.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
                    return "";
                }
                return text;
            }
        }
    }
}

fn sanitize_single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

fn emit_mapping(out: &mut String, mapping: &YamlMapping, indent: usize, first_line_indented: bool) {
    if mapping.is_empty() {
        if !first_line_indented {
            push_indent(out, indent);
        }
        out.push_str("{}\n");
        return;
    }

    for (index, (key, value)) in mapping.entries().iter().enumerate() {
        if index > 0 || !first_line_indented {
            push_indent(out, indent);
        }

        if let Some(implicit_key) = format_implicit_key(key) {
            out.push_str(&implicit_key);
            out.push(':');
            emit_mapping_node(out, value, indent);
        } else {
            out.push('?');
            emit_mapping_node(out, key, indent);
            push_indent(out, indent);
            out.push(':');
            emit_mapping_node(out, value, indent);
        }
    }
}

fn emit_mapping_node(out: &mut String, value: &YamlValue, indent: usize) {
    let child_indent = indent.saturating_add(INDENT_WIDTH);
    match value {
        YamlValue::Sequence(items) if !items.is_empty() => {
            out.push('\n');
            emit_sequence(out, items, child_indent, false);
        }
        YamlValue::Mapping(child) if !child.is_empty() => {
            out.push('\n');
            emit_mapping(out, child, child_indent, false);
        }
        YamlValue::Tagged { tag, value: inner } => {
            out.push(' ');
            emit_tagged_value(out, tag, inner, child_indent);
        }
        _ => {
            out.push(' ');
            emit_inline_value(out, value);
            out.push('\n');
        }
    }
}

fn emit_sequence(out: &mut String, items: &[YamlValue], indent: usize, first_line_indented: bool) {
    if items.is_empty() {
        if !first_line_indented {
            push_indent(out, indent);
        }
        out.push_str("[]\n");
        return;
    }

    let child_indent = indent.saturating_add(INDENT_WIDTH);

    for (index, item) in items.iter().enumerate() {
        if index > 0 || !first_line_indented {
            push_indent(out, indent);
        }

        match item {
            YamlValue::Mapping(child) if !child.is_empty() => {
                let first_is_implicit = child
                    .entries()
                    .first()
                    .is_some_and(|(first_key, _)| format_implicit_key(first_key).is_some());
                if first_is_implicit {
                    out.push_str("- ");
                    emit_mapping(out, child, child_indent, true);
                } else {
                    out.push_str("-\n");
                    emit_mapping(out, child, child_indent, false);
                }
            }
            YamlValue::Sequence(child) if !child.is_empty() => {
                out.push_str("- ");
                emit_sequence(out, child, child_indent, true);
            }
            YamlValue::Tagged { tag, value: inner } => {
                out.push_str("- ");
                emit_tagged_value(out, tag, inner, child_indent);
            }
            _ => {
                out.push_str("- ");
                emit_inline_value(out, item);
                out.push('\n');
            }
        }
    }
}

fn emit_tagged_value(out: &mut String, tag: &str, inner: &YamlValue, child_indent: usize) {
    emit_tag_token(out, tag);
    match inner {
        YamlValue::Sequence(items) if !items.is_empty() => {
            out.push('\n');
            emit_sequence(out, items, child_indent, false);
        }
        YamlValue::Mapping(child) if !child.is_empty() => {
            out.push('\n');
            emit_mapping(out, child, child_indent, false);
        }
        YamlValue::Tagged {
            tag: nested_tag,
            value: nested_inner,
        } => {
            out.push(' ');
            emit_tagged_value(out, nested_tag, nested_inner, child_indent);
        }
        _ => {
            out.push(' ');
            emit_inline_value(out, inner);
            out.push('\n');
        }
    }
}

fn emit_tag_token(out: &mut String, tag: &str) {
    if let Some(suffix) = tag.strip_prefix('!')
        && !suffix.is_empty()
        && suffix.bytes().all(is_unencoded_yaml_tag_byte)
    {
        out.push_str(tag);
    } else {
        out.push_str("!<");
        for byte in tag.bytes() {
            if is_unencoded_yaml_uri_byte(byte) {
                out.push(char::from(byte));
            } else {
                push_percent_encoded_byte(out, byte);
            }
        }
        out.push('>');
    }
}

fn is_unencoded_yaml_uri_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'#' | b';'
                | b'/'
                | b'?'
                | b':'
                | b'@'
                | b'&'
                | b'='
                | b'+'
                | b'$'
                | b','
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')'
                | b'['
                | b']'
                | b'-'
        )
}

fn is_unencoded_yaml_tag_byte(byte: u8) -> bool {
    is_unencoded_yaml_uri_byte(byte) && !matches!(byte, b'!' | b',' | b'[' | b']')
}

fn push_percent_encoded_byte(out: &mut String, byte: u8) {
    const HEX_UPPER: [u8; 16] = *b"0123456789ABCDEF";
    out.push('%');
    let hi = usize::from(byte >> 4);
    let lo = usize::from(byte & 0x0f);
    if let Some(&digit) = HEX_UPPER.get(hi) {
        out.push(char::from(digit));
    }
    if let Some(&digit) = HEX_UPPER.get(lo) {
        out.push(char::from(digit));
    }
}

fn format_implicit_key(key: &YamlValue) -> Option<String> {
    match key {
        YamlValue::Null
        | YamlValue::Bool(_)
        | YamlValue::Integer(_)
        | YamlValue::Float(_)
        | YamlValue::String(_) => {
            let mut rendered = String::new();
            emit_inline_value(&mut rendered, key);
            (rendered.chars().count() <= MAX_IMPLICIT_KEY_CHARS).then_some(rendered)
        }
        YamlValue::Sequence(_) | YamlValue::Mapping(_) | YamlValue::Tagged { .. } => None,
    }
}

fn emit_inline_value(out: &mut String, value: &YamlValue) {
    match value {
        YamlValue::Null => out.push_str("null"),
        YamlValue::Bool(true) => out.push_str("true"),
        YamlValue::Bool(false) => out.push_str("false"),
        YamlValue::Integer(n) => out.push_str(&n.to_string()),
        YamlValue::Float(f) => emit_float(out, *f),
        YamlValue::String(s) => emit_string(out, s),
        YamlValue::Sequence(_) => out.push_str("[]"),
        YamlValue::Mapping(_) => out.push_str("{}"),
        YamlValue::Tagged { tag, value: inner } => {
            emit_tag_token(out, tag);
            out.push(' ');
            emit_inline_value(out, inner);
        }
    }
}

pub(crate) fn emit_float(out: &mut String, value: f64) {
    if value.is_nan() {
        out.push_str(".nan");
    } else if value.is_infinite() {
        if value.is_sign_negative() {
            out.push_str("-.inf");
        } else {
            out.push_str(".inf");
        }
    } else {
        let formatted = format!("{value:?}");
        out.push_str(&formatted);
        if !formatted.contains('.') && !formatted.contains(['e', 'E']) {
            out.push_str(".0");
        }
    }
}

fn emit_string(out: &mut String, s: &str) {
    if needs_quoting(s) {
        emit_double_quoted(out, s);
    } else {
        out.push_str(s);
    }
}

fn emit_double_quoted(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\x0c' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            ch if is_disallowed_in_plain_scalar(ch) => push_unicode_escape_bmp(out, ch),
            ch => out.push(ch),
        }
    }
    out.push('"');
}

fn push_unicode_escape_bmp(out: &mut String, ch: char) {
    const HEX: [u8; 16] = *b"0123456789abcdef";
    let code = u32::from(ch);
    out.push_str("\\u");
    for shift in [12u32, 8, 4, 0] {
        let nibble = ((code >> shift) & 0x0f) as usize;
        if let Some(&digit) = HEX.get(nibble) {
            out.push(char::from(digit));
        }
    }
}

fn needs_quoting(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }

    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return true;
    }

    if s == "..." || s.starts_with("... ") || s.starts_with("...\t") {
        return true;
    }

    if let Some(first) = s.chars().next()
        && matches!(
            first,
            '-' | '?'
                | ':'
                | ','
                | '['
                | ']'
                | '{'
                | '}'
                | '#'
                | '&'
                | '*'
                | '!'
                | '|'
                | '>'
                | '\''
                | '"'
                | '%'
                | '@'
                | '`'
        )
    {
        return true;
    }

    if s.chars().any(is_disallowed_in_plain_scalar) {
        return true;
    }

    if has_plain_scalar_syntax_trigger(s) {
        return true;
    }

    looks_like_yaml_1_2_non_string(s) || is_okf_timestamp(s) || looks_like_iso_timestamp(s)
}

fn is_disallowed_in_plain_scalar(ch: char) -> bool {
    matches!(
        ch,
        '\0'..='\x1f'
            | '\x7f'
            | '\u{0080}'..='\u{009f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{feff}'
            | '\u{fffe}'
            | '\u{ffff}'
    )
}

fn has_plain_scalar_syntax_trigger(s: &str) -> bool {
    if s.ends_with(':') {
        return true;
    }

    let mut prev: Option<char> = None;
    for ch in s.chars() {
        if ch == '#' && matches!(prev, Some(' ' | '\t')) {
            return true;
        }
        if matches!(ch, ' ' | '\t') && prev == Some(':') {
            return true;
        }
        prev = Some(ch);
    }
    false
}

fn looks_like_yaml_1_2_non_string(s: &str) -> bool {
    if matches!(
        s,
        "~" | "null"
            | "Null"
            | "NULL"
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | ".inf"
            | ".Inf"
            | ".INF"
            | "+.inf"
            | "+.Inf"
            | "+.INF"
            | "-.inf"
            | "-.Inf"
            | "-.INF"
            | ".nan"
            | ".NaN"
            | ".NAN"
    ) {
        return true;
    }

    if let Some(octal) = s.strip_prefix("0o")
        && !octal.is_empty()
        && octal.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
    {
        return true;
    }

    if let Some(hex) = s.strip_prefix("0x")
        && !hex.is_empty()
        && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return true;
    }

    if is_yaml_1_2_decimal_number(s) {
        return true;
    }

    !matches!(Scalar::parse_from_cow(Cow::Borrowed(s)), Scalar::String(_))
}

fn is_yaml_1_2_decimal_number(s: &str) -> bool {
    let unsigned = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if unsigned.is_empty() {
        return false;
    }

    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((m, exp)) => (m, Some(exp)),
        None => (unsigned, None),
    };

    let valid_mantissa = match mantissa.split_once('.') {
        Some((int_part, frac_part)) => {
            let int_ok = int_part.bytes().all(|byte| byte.is_ascii_digit());
            let frac_ok = frac_part.bytes().all(|byte| byte.is_ascii_digit());
            int_ok && frac_ok && (!int_part.is_empty() || !frac_part.is_empty())
        }
        None => !mantissa.is_empty() && mantissa.bytes().all(|byte| byte.is_ascii_digit()),
    };

    if !valid_mantissa {
        return false;
    }

    match exponent {
        None => true,
        Some(exp) => {
            let exp_digits = exp
                .strip_prefix('+')
                .or_else(|| exp.strip_prefix('-'))
                .unwrap_or(exp);
            !exp_digits.is_empty() && exp_digits.bytes().all(|byte| byte.is_ascii_digit())
        }
    }
}

/// Returns `true` when `s` matches a YAML / ISO 8601 date (`YYYY-M(M)?-D(D)?`) or date-time
/// (`YYYY-M(M)?-D(D)?([Tt]|[ \t]+)H(H)?:MM:SS(.frac)?(tz)?`) shape, so timestamp-like strings
/// remain quoted even when timezone-less or calendar-invalid.
fn looks_like_iso_timestamp(s: &str) -> bool {
    let (date_part, time_part) = match s.split_once(['T', 't']) {
        Some((date, rest)) => (date, Some((rest, false))),
        None => match s.split_once([' ', '\t']) {
            Some((date, rest)) => (date, Some((rest, true))),
            None => (s, None),
        },
    };

    if !is_iso_date_shape(date_part) {
        return false;
    }

    let Some((raw_time, allow_leading_ws)) = time_part else {
        return true;
    };

    let time_str = if allow_leading_ws {
        raw_time.trim_start_matches([' ', '\t'])
    } else {
        raw_time
    };

    let Some((hour, after_hour)) = time_str.split_once(':') else {
        return false;
    };
    let Some((minute, after_minute)) = after_hour.split_once(':') else {
        return false;
    };

    if !is_ascii_digit_len(hour, 1, 2) || !is_ascii_digit_len(minute, 2, 2) {
        return false;
    }

    let second_digits = after_minute.bytes().take_while(u8::is_ascii_digit).count();
    if second_digits != 2 {
        return false;
    }
    let Some(mut rest) = after_minute.get(2..) else {
        return false;
    };

    if let Some(after_dot) = rest.strip_prefix('.') {
        let frac_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if frac_len == 0 {
            return false;
        }
        let Some(after_frac) = after_dot.get(frac_len..) else {
            return false;
        };
        rest = after_frac;
    }

    if rest.is_empty() {
        return true;
    }

    let tz = rest.trim_start_matches([' ', '\t']);
    if matches!(tz, "Z" | "z") {
        return true;
    }

    let Some(offset) = tz.strip_prefix('+').or_else(|| tz.strip_prefix('-')) else {
        return false;
    };

    match offset.split_once(':') {
        Some((tz_hour, tz_min)) => {
            is_ascii_digit_len(tz_hour, 1, 2) && is_ascii_digit_len(tz_min, 2, 2)
        }
        None => is_ascii_digit_len(offset, 2, 2) || is_ascii_digit_len(offset, 4, 4),
    }
}

fn is_iso_date_shape(text: &str) -> bool {
    let Some((year, rest)) = text.split_once('-') else {
        return false;
    };
    let Some((month, day)) = rest.split_once('-') else {
        return false;
    };
    is_ascii_digit_len(year, 4, 4)
        && is_ascii_digit_len(month, 1, 2)
        && is_ascii_digit_len(day, 1, 2)
}

fn is_ascii_digit_len(text: &str, min_len: usize, max_len: usize) -> bool {
    let len = text.len();
    len >= min_len && len <= max_len && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use core::error::Error;

    use super::{
        FormatError, FormatErrorCause, FormattedFrontmatter, extract_and_format_frontmatter,
        format_frontmatter, format_frontmatter_block, format_frontmatter_yaml, format_yaml_mapping,
    };
    use crate::core::bundle::BundleSnapshot;
    use crate::core::frontmatter::{
        FrontmatterError, YamlValue, parse_frontmatter, parse_frontmatter_yaml,
    };
    use crate::core::validate::validate_bundle;

    fn assert_idempotent_doc(path: &str, input: &str) -> String {
        let once = format_frontmatter(path, input).expect("first format_frontmatter should pass");
        let twice = format_frontmatter(path, &once).expect("second format_frontmatter should pass");
        assert_eq!(twice, once, "format_frontmatter must be idempotent");
        once
    }

    fn assert_yaml_round_trip_and_idempotent(raw_yaml: &str) -> String {
        let original = parse_frontmatter_yaml(raw_yaml).expect("input YAML must parse");
        let formatted = format_frontmatter_yaml(raw_yaml).expect("YAML formatting must pass");
        let reparsed = parse_frontmatter_yaml(&formatted).expect("formatted YAML must re-parse");
        assert_eq!(
            reparsed, original,
            "formatted YAML must preserve exact YAML 1.2 data model:\n{formatted}"
        );
        let formatted_twice =
            format_frontmatter_yaml(&formatted).expect("second YAML formatting must pass");
        assert_eq!(
            formatted_twice, formatted,
            "format_frontmatter_yaml must be idempotent"
        );
        formatted
    }

    #[test]
    fn formats_valid_concept_frontmatter_and_preserves_body() {
        let input = "\
---
type:    Behavior
title: 'format'
description: \"Expected behavior of okfq format for UAX #11 tables.\"
tags: [okfq, behavior, format]
---
# format

Body content remains untouched.
";
        let expected = "\
---
type: Behavior
title: format
description: \"Expected behavior of okfq format for UAX #11 tables.\"
tags:
  - okfq
  - behavior
  - format
---

# format

Body content remains untouched.
";

        let formatted = assert_idempotent_doc("behaviors/format.md", input);
        assert_eq!(formatted, expected);

        // `extract_and_format_frontmatter` returns the canonical frontmatter block and raw body.
        let extracted = extract_and_format_frontmatter("behaviors/format.md", input)
            .expect("extract_and_format_frontmatter should pass");
        assert_eq!(
            extracted,
            FormattedFrontmatter {
                frontmatter: Some(String::from(
                    "\
---
type: Behavior
title: format
description: \"Expected behavior of okfq format for UAX #11 tables.\"
tags:
  - okfq
  - behavior
  - format
---
"
                )),
                body: "# format\n\nBody content remains untouched.\n",
            }
        );
    }

    #[test]
    fn formats_bundle_root_index_frontmatter_preserving_okf_version_quoting() {
        let input = "\
---
okf_version: '0.3'
title:   okfq Specification
description: Specification bundle for okfq, covering OKF v0.3.
license: MIT
---



# okfq Specification
";
        let expected = "\
---
okf_version: \"0.3\"
title: okfq Specification
description: Specification bundle for okfq, covering OKF v0.3.
license: MIT
---

# okfq Specification
";

        let formatted = assert_idempotent_doc("index.md", input);
        assert_eq!(formatted, expected);

        // Also accept leading `/` or `./` on root `index.md`.
        assert_eq!(assert_idempotent_doc("/index.md", input), expected);
        assert_eq!(assert_idempotent_doc("./index.md", input), expected);

        let (parsed, _body) = parse_frontmatter(&formatted)
            .expect("formatted root index must parse")
            .expect("root index must have frontmatter");
        assert_eq!(
            parsed.get("okf_version"),
            Some(&YamlValue::String(String::from("0.3")))
        );
    }

    #[test]
    fn formats_nested_okf_mappings_and_lists_with_two_space_indentation() {
        let input = "\
---
type: Attested Computation
title: Revenue Query
runtime: duckdb/1.2
computation: /assets/query.sql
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
- resource: ../tables/orders.md
  title: Orders
generated: {by: okfq/0.1, at: \"2026-06-30T14:00:00Z\"}
verified:
- by: human:alice
  at: 2026-06-30
- by: team:data
  at: \"2026-06-30T15:00:00+00:00\"
parameters:
- name: start_date
  type: date
  required: true
- name: limit
  type: integer
  required: false
executor:
  resource: /runners/duckdb.md
  receipt: [output_hash, executed_at]
attester:
  resource: /actors/auditor.md
---

# Revenue Query
";
        let expected = "\
---
type: Attested Computation
title: Revenue Query
runtime: duckdb/1.2
computation: /assets/query.sql
sources:
  - resource: https://example.com/warehouse
    id: rev-src
    title: Revenue Table
    author: human:alice
    usage_count: 42
    last_modified: \"2026-06-30T14:00:00Z\"
    usage_window:
      from: \"2026-01-01\"
      to: \"2026-06-30T23:59:59+09:00\"
  - resource: ../tables/orders.md
    title: Orders
generated:
  by: okfq/0.1
  at: \"2026-06-30T14:00:00Z\"
verified:
  - by: human:alice
    at: \"2026-06-30\"
  - by: team:data
    at: \"2026-06-30T15:00:00+00:00\"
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

# Revenue Query
";

        let formatted = assert_idempotent_doc("concepts/revenue.md", input);
        assert_eq!(formatted, expected);
    }

    #[test]
    fn preserves_unknown_and_extension_keys_and_exact_key_order_at_every_level() {
        let input = "\
---
z_unknown_first: alpha
x-vendor-top: \"0.3\"
type: Custom Concept
custom_middle:
  z_key: 1
  a_key: 2
  x-nested-ext:
    second: true
    first: false
sources:
  - x-source-id: src-1
    resource: ./a.md
    x-extra-map:
      omega: last-in-alpha
      alpha: second-in-doc
    title: Source A
executor:
  x-runner-tier: gold
  resource: /runners/default.md
attester:
  x-sig-alg: ed25519
  resource: /actors/auditor.md
a_unknown_last: omega
---

# Custom Concept
";
        let expected = "\
---
z_unknown_first: alpha
x-vendor-top: \"0.3\"
type: Custom Concept
custom_middle:
  z_key: 1
  a_key: 2
  x-nested-ext:
    second: true
    first: false
sources:
  - x-source-id: src-1
    resource: ./a.md
    x-extra-map:
      omega: last-in-alpha
      alpha: second-in-doc
    title: Source A
executor:
  x-runner-tier: gold
  resource: /runners/default.md
attester:
  x-sig-alg: ed25519
  resource: /actors/auditor.md
a_unknown_last: omega
---

# Custom Concept
";

        let formatted = assert_idempotent_doc("concepts/custom.md", input);
        assert_eq!(formatted, expected);

        let (parsed, _) = parse_frontmatter(&formatted)
            .expect("must parse")
            .expect("must have frontmatter");
        let top_keys: Vec<&str> = parsed
            .entries()
            .iter()
            .filter_map(|(k, _)| match k {
                YamlValue::String(name) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            top_keys,
            vec![
                "z_unknown_first",
                "x-vendor-top",
                "type",
                "custom_middle",
                "sources",
                "executor",
                "attester",
                "a_unknown_last",
            ]
        );
    }

    #[test]
    fn preserves_string_quoting_for_yaml_1_2_core_schema_tokens_and_timestamps() {
        let raw_yaml = "\
okf_version: \"0.3\"
num_int_str: \"42\"
num_neg_str: \"-7\"
num_pos_str: \"+7\"
num_big_int_str: \"999999999999999999999999\"
num_oct_str: \"0o755\"
num_hex_str: \"0x1A\"
num_float_str: \"1.5\"
num_leading_dot_str: \".5\"
num_trailing_dot_str: \"1.\"
num_sci_str: \"1e5\"
num_inf_str: \".inf\"
num_pos_inf_str: \"+.Inf\"
num_neg_inf_str: \"-.INF\"
num_nan_str: \".nan\"
bool_true_lower: \"true\"
bool_true_title: \"True\"
bool_true_upper: \"TRUE\"
bool_false_lower: \"false\"
bool_false_title: \"False\"
bool_false_upper: \"FALSE\"
null_lower: \"null\"
null_title: \"Null\"
null_upper: \"NULL\"
null_tilde: \"~\"
empty_str: \"\"
date_quoted: \"2026-06-30\"
date_unquoted: 2026-06-30
datetime_utc: \"2026-06-30T14:00:00Z\"
datetime_offset: \"2026-06-30T14:00:00.123+09:00\"
datetime_space: \"2026-06-30 14:00:00-05:00\"
datetime_tzless: \"2026-06-30T14:00:00\"
yaml_1_2_plain_yes: yes
yaml_1_2_plain_no: no
yaml_1_2_plain_on: on
yaml_1_2_plain_off: off
real_bool_true: True
real_bool_false: FALSE
real_null_tilde: ~
real_null_empty:
real_int_hex: 0x10
real_int_oct: 0o10
real_int_neg: -42
real_float_dot: 0.3
real_float_whole: 1.0
real_float_inf: +.INF
real_float_neg_inf: -.Inf
";
        let formatted = assert_yaml_round_trip_and_idempotent(raw_yaml);
        let expected = "\
okf_version: \"0.3\"
num_int_str: \"42\"
num_neg_str: \"-7\"
num_pos_str: \"+7\"
num_big_int_str: \"999999999999999999999999\"
num_oct_str: \"0o755\"
num_hex_str: \"0x1A\"
num_float_str: \"1.5\"
num_leading_dot_str: \".5\"
num_trailing_dot_str: \"1.\"
num_sci_str: \"1e5\"
num_inf_str: \".inf\"
num_pos_inf_str: \"+.Inf\"
num_neg_inf_str: \"-.INF\"
num_nan_str: \".nan\"
bool_true_lower: \"true\"
bool_true_title: \"True\"
bool_true_upper: \"TRUE\"
bool_false_lower: \"false\"
bool_false_title: \"False\"
bool_false_upper: \"FALSE\"
null_lower: \"null\"
null_title: \"Null\"
null_upper: \"NULL\"
null_tilde: \"~\"
empty_str: \"\"
date_quoted: \"2026-06-30\"
date_unquoted: \"2026-06-30\"
datetime_utc: \"2026-06-30T14:00:00Z\"
datetime_offset: \"2026-06-30T14:00:00.123+09:00\"
datetime_space: \"2026-06-30 14:00:00-05:00\"
datetime_tzless: \"2026-06-30T14:00:00\"
yaml_1_2_plain_yes: yes
yaml_1_2_plain_no: no
yaml_1_2_plain_on: on
yaml_1_2_plain_off: off
real_bool_true: true
real_bool_false: false
real_null_tilde: null
real_null_empty: null
real_int_hex: 16
real_int_oct: 8
real_int_neg: -42
real_float_dot: 0.3
real_float_whole: 1.0
real_float_inf: .inf
real_float_neg_inf: -.inf
";
        assert_eq!(formatted, expected);
    }

    #[test]
    fn handles_special_floats_nan_signed_zero_extremes_and_i64_bounds() {
        let raw_yaml = "\
nan_val: .NaN
zero_pos: 0.0
zero_neg: -0.0
sci_large: 1e20
sci_small: 1e-20
int_min: -9223372036854775808
int_max: 9223372036854775807
";
        let formatted = format_frontmatter_yaml(raw_yaml).expect("must format");
        let reparsed = parse_frontmatter_yaml(&formatted).expect("must re-parse");
        let formatted_twice = format_frontmatter_yaml(&formatted).expect("must format twice");
        assert_eq!(formatted_twice, formatted);

        assert!(matches!(reparsed.get("nan_val"), Some(YamlValue::Float(v)) if v.is_nan()));
        assert!(
            matches!(reparsed.get("zero_pos"), Some(YamlValue::Float(v)) if *v == 0.0 && v.is_sign_positive())
        );
        assert!(
            matches!(reparsed.get("zero_neg"), Some(YamlValue::Float(v)) if *v == 0.0 && v.is_sign_negative())
        );
        assert_eq!(reparsed.get("sci_large"), Some(&YamlValue::Float(1e20)));
        assert_eq!(reparsed.get("sci_small"), Some(&YamlValue::Float(1e-20)));
        assert_eq!(reparsed.get("int_min"), Some(&YamlValue::Integer(i64::MIN)));
        assert_eq!(reparsed.get("int_max"), Some(&YamlValue::Integer(i64::MAX)));
    }

    #[test]
    fn quotes_yaml_syntax_triggers_controls_escapes_and_preserves_unicode() {
        let raw_yaml = concat!(
            "colon_space: \"key: value\"\n",
            "trailing_colon: \"foo:\"\n",
            "leading_colon: \":foo\"\n",
            "space_hash: \"UAX #11\"\n",
            "inline_hash: https://example.com/spec#links\n",
            "doc_start_str: \"---\"\n",
            "doc_end_str: \"...\"\n",
            "doc_end_space: \"... more\"\n",
            "leading_dash: \"- item\"\n",
            "leading_bracket: \"[a, b]\"\n",
            "leading_brace: \"{a: 1}\"\n",
            "leading_space: \" padded\"\n",
            "trailing_space: \"padded \"\n",
            "multiline: \"line1\\n---\\nline3\\twith\\r\\n\\\"quotes\\\" and \\\\slash\"\n",
            "controls: \"\\u0000\\u0007\\b\\f\\u001b\\u007f\\u0085\\u2028\\u2029\\ufeff\"\n",
            "japanese: \"\u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30b9}\u{30c8} \u{00a7}4 \u{2014} OKF\"\n",
            "japanese_quoted_hash: \"\u{65e5}\u{672c}\u{8a9e} #1\"\n",
            "relative_path: ../actors/developer.md\n",
            "dot_relative_path: ./metric.md\n",
            "semver: 1.2.3\n",
        );

        let formatted = assert_yaml_round_trip_and_idempotent(raw_yaml);
        assert!(formatted.contains("colon_space: \"key: value\"\n"));
        assert!(formatted.contains("trailing_colon: \"foo:\"\n"));
        assert!(formatted.contains("leading_colon: \":foo\"\n"));
        assert!(formatted.contains("space_hash: \"UAX #11\"\n"));
        assert!(formatted.contains("inline_hash: https://example.com/spec#links\n"));
        assert!(formatted.contains("doc_start_str: \"---\"\n"));
        assert!(formatted.contains("doc_end_str: \"...\"\n"));
        assert!(formatted.contains("doc_end_space: \"... more\"\n"));
        assert!(formatted.contains("leading_dash: \"- item\"\n"));
        assert!(formatted.contains("leading_bracket: \"[a, b]\"\n"));
        assert!(formatted.contains("leading_brace: \"{a: 1}\"\n"));
        assert!(formatted.contains("leading_space: \" padded\"\n"));
        assert!(formatted.contains("trailing_space: \"padded \"\n"));
        assert!(formatted.contains(
            "multiline: \"line1\\n---\\nline3\\twith\\r\\n\\\"quotes\\\" and \\\\slash\"\n"
        ));
        assert!(formatted.contains(
            "controls: \"\\u0000\\u0007\\b\\f\\u001b\\u007f\\u0085\\u2028\\u2029\\ufeff\"\n"
        ));
        assert!(formatted.contains(
            "japanese: \u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30b9}\u{30c8} \u{00a7}4 \u{2014} OKF\n"
        ));
        assert!(formatted.contains("japanese_quoted_hash: \"\u{65e5}\u{672c}\u{8a9e} #1\"\n"));
        assert!(formatted.contains("relative_path: ../actors/developer.md\n"));
        assert!(formatted.contains("dot_relative_path: ./metric.md\n"));
        assert!(formatted.contains("semver: 1.2.3\n"));

        // Multiline string containing `---` must never break `split_frontmatter` when wrapped.
        let doc = format!("---\n{raw_yaml}---\n\n# Body\n");
        let formatted_doc = assert_idempotent_doc("concepts/special.md", &doc);
        let (parsed, body) = parse_frontmatter(&formatted_doc)
            .expect("must parse")
            .expect("must have frontmatter");
        assert_eq!(
            parsed.get_str("multiline"),
            Some("line1\n---\nline3\twith\r\n\"quotes\" and \\slash")
        );
        assert_eq!(body, "\n# Body\n");
    }

    #[test]
    fn handles_empty_collections_nested_sequences_complex_keys_long_keys_and_tags() {
        let empty_doc = "---\n{}\n---\n\n# Empty Frontmatter Mapping\n";
        assert_eq!(
            assert_idempotent_doc("concepts/empty.md", empty_doc),
            "---\n{}\n---\n\n# Empty Frontmatter Mapping\n"
        );

        let raw_yaml = "\
empty_list: []
empty_map: {}
list_of_empties:
  - []
  - {}
matrix:
  - [1, 2]
  - [3, 4]
deep_seq_map:
  - - a: 1
      b: 2
tagged_scalar: !custom 42
tagged_str: !custom \"42\"
tagged_null: !custom ~
tagged_empty_seq: !custom []
tagged_empty_map: !custom {}
tagged_seq: !custom [x, y]
tagged_map: !custom {k: v}
verbatim_tag: !<tag:example.com,2026:item> hello
verbatim_ts: !<tag:yaml.org,2002:timestamp> 2026-06-30
1: int-key
true: bool-key
\"true\": str-bool-key
null: null-key
\"a: b\": colon-key
\"a:b:\": trailing-colon-key
a:b: interior-colon-key
.hidden: dot-key
foo#bar: hash-key
a,b: comma-key
a[0]: bracket-key
a{0}: brace-key
a'b: single-quote-key
a\"b: double-quote-key
a\\b: backslash-key
? [k1, k2]
: seq-key-val
? {m1: v1, m2: v2}
: map-key-val
? !tag-key [t1, t2]
: tagged-seq-key-val
";
        let formatted_complex = assert_yaml_round_trip_and_idempotent(raw_yaml);
        assert!(
            formatted_complex
                .contains("verbatim_ts: !<tag:yaml.org,2002:timestamp> \"2026-06-30\"")
        );

        // Mapping inside a sequence whose first key is a complex key.
        let seq_with_complex_key = "\
items:
  - ? [a, b]
    : value
    normal: ok
";
        assert_yaml_round_trip_and_idempotent(seq_with_complex_key);

        // Key exceeding YAML 1.2's 1024-character implicit key limit uses explicit `?` syntax.
        let long_key = "k".repeat(1100);
        let long_key_yaml = format!("? {long_key}\n: long-value\n");
        let formatted_long = assert_yaml_round_trip_and_idempotent(&long_key_yaml);
        assert!(formatted_long.starts_with("? "));
    }

    #[test]
    fn round_trips_verbatim_and_local_tags_with_bangs_and_percent_encoded_uri_chars() {
        let raw_yaml = "\
local_bang_mid: !<!foo!bar> hello
local_bang_end: !<!foo!> hello
local_single_bang: !<!> hello
verbatim_space: !<tag:example.com,2026:foo%20bar> hello
verbatim_lt_gt: !<tag:example.com,2026:foo%3Cbar%3Ebaz> hello
verbatim_braces: !<tag:example.com,2026:foo%7Bbar%7Dbaz> hello
verbatim_percent: !<tag:example.com,2026:foo%25bar> hello
verbatim_quote_slash: !<tag:example.com,2026:foo%22bar%5Cbaz> hello
local_encoded_space: !foo%20bar hello
local_encoded_bang: !foo%21bar hello
local_simple: !custom-tag_v1.2 hello
";
        let formatted = assert_yaml_round_trip_and_idempotent(raw_yaml);
        let expected = "\
local_bang_mid: !<!foo!bar> hello
local_bang_end: !<!foo!> hello
local_single_bang: !<!> hello
verbatim_space: !<tag:example.com,2026:foo%20bar> hello
verbatim_lt_gt: !<tag:example.com,2026:foo%3Cbar%3Ebaz> hello
verbatim_braces: !<tag:example.com,2026:foo%7Bbar%7Dbaz> hello
verbatim_percent: !<tag:example.com,2026:foo%25bar> hello
verbatim_quote_slash: !<tag:example.com,2026:foo%22bar%5Cbaz> hello
local_encoded_space: !<!foo%20bar> hello
local_encoded_bang: !<!foo!bar> hello
local_simple: !custom-tag_v1.2 hello
";
        assert_eq!(formatted, expected);

        let doc = format!("---\n{raw_yaml}---\n\n# Tagged\n");
        let formatted_doc = assert_idempotent_doc("concepts/tags.md", &doc);
        assert_eq!(formatted_doc, format!("---\n{expected}---\n\n# Tagged\n"));

        // Non-ASCII UTF-8 bytes in verbatim tags are percent-encoded byte-by-byte as uppercase hex.
        let mut utf8_tag = String::new();
        super::emit_tag_token(
            &mut utf8_tag,
            "tag:example.com,2026:\u{65e5}\u{672c}\u{8a9e}",
        );
        assert_eq!(
            utf8_tag,
            "!<tag:example.com,2026:%E6%97%A5%E6%9C%AC%E8%AA%9E>"
        );
    }

    #[test]
    fn formatted_documents_remain_conformant_under_validate_bundle() {
        let mut bundle = BundleSnapshot::new();

        let root_index = assert_idempotent_doc(
            "index.md",
            "---\nokf_version: '0.3'\ntitle: Demo Bundle\nlicense: MIT\nx-vendor: 1\n---\n# Demo\n",
        );
        let concept = assert_idempotent_doc(
            "concepts/calc.md",
            "\
---
type: Attested Computation
title: Daily Revenue
description: Computes daily revenue for UAX #11 checks, safely.
tags: [finance, revenue]
sources:
  - resource: https://example.com/warehouse
    last_modified: 2026-06-30T14:00:00Z
    usage_window: {from: 2026-01-01, to: 2026-06-30}
generated: {by: okfq/0.1, at: 2026-06-30T14:00:00Z}
verified: [{by: human:alice, at: 2026-06-30}]
stale_after: !<tag:yaml.org,2002:timestamp> 2026-12-31
runtime: duckdb/1.2
parameters: [{name: day, type: date, required: true}]
executor: {resource: /runners/duckdb.md, receipt: [hash]}
attester: {resource: /actors/auditor.md}
x-custom-ext: \"0.3\"
---
# Daily Revenue
",
        );
        let sub_index = assert_idempotent_doc("concepts/index.md", "# Concepts\n");
        let log_file = assert_idempotent_doc("log.md", "# Log\n\n## 2026-12-12\n\n- Added.\n");

        bundle.insert_markdown("index.md", root_index);
        bundle.insert_markdown("concepts/calc.md", concept);
        bundle.insert_markdown("concepts/index.md", sub_index);
        bundle.insert_markdown("log.md", log_file);

        assert!(validate_bundle(&bundle).is_empty());
    }

    #[test]
    fn leaves_frontmatter_less_files_without_frontmatter() {
        let cases = [
            ("README.md", "# Plain Readme\n\nNo frontmatter.\n"),
            ("index.md", "# Root Index Without Frontmatter\n"),
            ("actors/index.md", "# Actors\n\n---\n\nThematic break.\n"),
            ("log.md", "# Log\n\n## 2026-12-12\n\n- Entry.\n"),
            ("sub/log.md", "# Sub Log\r\n\r\n## 2026-12-12\r\n"),
            // Trailing space on line 1 is not exact `---` per SPEC.md Section 4.
            ("notes.md", "--- \ntype: Concept\n---\n"),
            ("empty.md", ""),
        ];

        for (path, content) in cases {
            let extracted = extract_and_format_frontmatter(path, content)
                .expect("frontmatter-less file must succeed");
            assert_eq!(extracted.frontmatter, None, "must never invent frontmatter");
            assert_eq!(extracted.body, content);

            let formatted = assert_idempotent_doc(path, content);
            assert_eq!(formatted, content);
        }
    }

    #[test]
    fn normalizes_crlf_delimiters_and_blank_line_separator_while_preserving_body_indent() {
        // CRLF frontmatter + no blank line before body.
        let crlf_input = "---\r\ntype: Actor\r\ntitle: Developer\r\n---\r\n# Developer\r\n";
        assert_eq!(
            assert_idempotent_doc("actors/developer.md", crlf_input),
            "---\ntype: Actor\ntitle: Developer\n---\n\n# Developer\r\n"
        );

        // Frontmatter with empty body or whitespace-only body emits only the frontmatter block.
        assert_eq!(
            assert_idempotent_doc("concepts/only-fm.md", "---\ntype: Concept\n---"),
            "---\ntype: Concept\n---\n"
        );
        assert_eq!(
            assert_idempotent_doc(
                "concepts/blank-body.md",
                "---\ntype: Concept\n---\n  \n\t\n"
            ),
            "---\ntype: Concept\n---\n"
        );

        // Leading indentation of the first non-blank body line (e.g. indented code block) is preserved.
        let indented_body = "---\ntype: Concept\n---\n   \n    indented code\n";
        assert_eq!(
            assert_idempotent_doc("concepts/code.md", indented_body),
            "---\ntype: Concept\n---\n\n    indented code\n"
        );
    }

    #[test]
    fn rejects_invalid_yaml_unclosed_non_mapping_and_duplicate_keys_with_typed_errors() {
        // Unclosed delimiter.
        let unclosed = format_frontmatter("concepts/unclosed.md", "---\ntype: Concept\n# Body\n")
            .expect_err("unclosed frontmatter must fail");
        assert_eq!(unclosed.path, "concepts/unclosed.md");
        assert_eq!(unclosed.cause, FormatErrorCause::UnclosedDelimiter);
        assert_eq!(unclosed.cause.label(), "unclosed `---` delimiter");
        assert!(unclosed.source().is_some());
        assert!(unclosed.to_string().contains("concepts/unclosed.md"));

        // Invalid YAML 1.2 syntax.
        let bad_syntax = format_frontmatter("concepts/bad.md", "---\ntype: [unclosed\n---\n")
            .expect_err("invalid YAML syntax must fail");
        assert_eq!(bad_syntax.path, "concepts/bad.md");
        assert!(matches!(
            bad_syntax.cause,
            FormatErrorCause::InvalidYaml { .. }
        ));
        assert_eq!(bad_syntax.cause.label(), "invalid YAML 1.2 syntax");

        // Multi-document YAML inside frontmatter.
        let multi_doc =
            format_frontmatter("concepts/multi.md", "---\ntype: A\n...\ntype: B\n---\n")
                .expect_err("multi-doc YAML must fail");
        assert_eq!(multi_doc.path, "concepts/multi.md");
        assert!(matches!(
            multi_doc.cause,
            FormatErrorCause::InvalidYaml { .. }
        ));

        // Unresolved alias.
        let bad_alias = format_frontmatter("concepts/alias.md", "---\ntype: *missing\n---\n")
            .expect_err("unresolved alias must fail");
        assert_eq!(bad_alias.path, "concepts/alias.md");
        assert!(matches!(
            bad_alias.cause,
            FormatErrorCause::InvalidYaml { .. }
        ));

        // Non-mapping roots: empty, sequence, scalar, comment-only, and on root `index.md`.
        for (path, doc) in [
            ("concepts/empty-fm.md", "---\n---\n"),
            ("concepts/comment-only.md", "---\n# just a comment\n---\n"),
            ("concepts/seq-root.md", "---\n- a\n- b\n---\n"),
            ("concepts/scalar-root.md", "---\njust a scalar\n---\n"),
            ("index.md", "---\n- not-a-mapping\n---\n"),
        ] {
            let err = format_frontmatter(path, doc).expect_err("non-mapping root must fail");
            assert_eq!(err.path, path);
            assert_eq!(err.cause, FormatErrorCause::NotAMapping);
            assert_eq!(err.cause.label(), "non-mapping frontmatter root");
        }

        // Duplicate keys at root, nested, flow, quoted-vs-unquoted, and root `index.md`.
        for (path, doc) in [
            (
                "concepts/dup-root.md",
                "---\ntype: Concept\ntype: Duplicate\n---\n",
            ),
            (
                "concepts/dup-quoted.md",
                "---\ntype: Concept\n\"type\": Duplicate\n---\n",
            ),
            (
                "concepts/dup-nested.md",
                "---\ntype: Concept\nexecutor:\n  resource: ./a.md\n  resource: ./b.md\n---\n",
            ),
            (
                "concepts/dup-flow.md",
                "---\ntype: Concept\nextra: {a: 1, a: 2}\n---\n",
            ),
            (
                "index.md",
                "---\nokf_version: \"0.3\"\nokf_version: \"0.3\"\n---\n",
            ),
        ] {
            let err = format_frontmatter(path, doc).expect_err("duplicate keys must fail");
            assert_eq!(err.path, path);
            assert!(matches!(err.cause, FormatErrorCause::DuplicateKey { .. }));
            assert_eq!(err.cause.label(), "duplicate frontmatter key");
            assert!(!err.to_string().contains('\n'));
        }

        // Direct `format_frontmatter_yaml` error propagation.
        assert_eq!(
            format_frontmatter_yaml("- item\n"),
            Err(FrontmatterError::NotAMapping)
        );
    }

    #[test]
    fn rejects_illegal_frontmatter_on_subdirectory_index_and_any_log_file() {
        for (path, doc) in [
            ("actors/index.md", "---\ntitle: Actors\n---\n\n# Actors\n"),
            ("a/b/index.md", "---\ntitle: Unclosed\n"),
            ("actors/index.md", "---\n[invalid\n---\n"),
        ] {
            let err =
                format_frontmatter(path, doc).expect_err("subdirectory index frontmatter fails");
            assert_eq!(err.path, path);
            assert_eq!(
                err.cause,
                FormatErrorCause::IllegalSubdirectoryIndexFrontmatter
            );
            assert_eq!(
                err.cause.label(),
                "illegal frontmatter on subdirectory index.md"
            );
            assert!(err.to_string().contains(path));
        }

        for (path, doc) in [
            ("log.md", "---\ntitle: Log\n---\n\n# Log\n"),
            ("sub/log.md", "---\ntitle: Sub Log\n---\n\n# Sub Log\n"),
            ("log.md", "---\nunclosed\n"),
            ("a/b/log.md", "---\n- not-a-mapping\n---\n"),
        ] {
            let err = format_frontmatter(path, doc).expect_err("log.md frontmatter must fail");
            assert_eq!(err.path, path);
            assert_eq!(err.cause, FormatErrorCause::IllegalLogFrontmatter);
            assert_eq!(err.cause.label(), "illegal frontmatter on log.md");
            assert!(err.to_string().contains(path));
        }

        // Case sensitivity: `sub/Index.md` and `LOG.md` are non-reserved `.md` files.
        assert_eq!(
            assert_idempotent_doc(
                "sub/Index.md",
                "---\ntype: Concept\n---\n\n# Non-reserved\n"
            ),
            "---\ntype: Concept\n---\n\n# Non-reserved\n"
        );
        assert_eq!(
            assert_idempotent_doc("LOG.md", "---\ntype: Concept\n---\n\n# Non-reserved\n"),
            "---\ntype: Concept\n---\n\n# Non-reserved\n"
        );
    }

    #[test]
    fn direct_mapping_and_block_helpers_are_deterministic() {
        let mapping = parse_frontmatter_yaml("title: Demo\ntype: Concept\ntags: [b, a]\n")
            .expect("valid mapping");
        let yaml = format_yaml_mapping(&mapping);
        assert_eq!(yaml, "title: Demo\ntype: Concept\ntags:\n  - b\n  - a\n");
        assert_eq!(
            format_frontmatter_block(&mapping),
            "---\ntitle: Demo\ntype: Concept\ntags:\n  - b\n  - a\n---\n"
        );

        let err = FormatError::new(
            "docs/bad.md",
            FormatErrorCause::from(FrontmatterError::UnclosedDelimiter),
        );
        assert_eq!(
            err.to_string(),
            "docs/bad.md:1: unclosed frontmatter block: missing closing `---` line"
        );
    }
}
