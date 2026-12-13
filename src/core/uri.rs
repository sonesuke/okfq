//! Pure logical RFC 3986 URI reference classification, dot-segment normalization,
//! and percent-decoding for OKF v0.3 bundles.

use crate::core::bundle::{has_dot_path_segment, is_dot_path_segment};
use crate::core::reference::ReferenceKind;

/// Logical resolution outcome of an extracted Markdown link or OKF path field reference.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResolvedReference {
    /// Reference carries a URI scheme (for example `https:` or `mailto:`) and is external.
    ExternalUrl,
    /// `sources[].resource` value is a non-followable population or scope descriptor.
    ScopeDescriptor,
    /// Relative path escaped above the bundle root via `..` and is external.
    ExternalPath,
    /// Normalized in-bundle path contains a dot-path segment and has no in-bundle target.
    DotPath { normalized_path: String },
    /// Path contained malformed percent-encoding or non-UTF-8 percent-decoded bytes.
    InvalidPercentEncoding,
    /// Path contained an invalid segment (such as an empty `//` segment or decoded `/` or NUL).
    InvalidPath,
    /// Logical in-bundle target ready for case-sensitive lookup in a [`crate::core::BundleSnapshot`].
    InBundle {
        /// Normalized bundle-relative path (`""` denotes the bundle root directory).
        path: String,
        /// `true` when the target explicitly denotes a directory (trailing `/` or trailing `.`/`..`).
        require_directory: bool,
    },
}

/// Returns `true` when `value` begins with an RFC 3986 Section 3.1 URI scheme
/// (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`).
#[must_use]
pub fn has_uri_scheme(value: &str) -> bool {
    let Some((scheme, _rest)) = value.split_once(':') else {
        return false;
    };
    let mut bytes = scheme.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

/// Returns `true` when `value` conforms to RFC 3986 Section 4.2 relative URI reference syntax
/// (percent-encoded path with optional `?query` and `#fragment`, without unencoded spaces or
/// disallowed characters).
///
/// Used to distinguish followable RFC 3986 relative path references from non-followable
/// free-text population or scope descriptors in `sources[].resource` (`SPEC.md` Section 5.1, Section 6).
#[must_use]
pub fn is_rfc3986_relative_ref(value: &str) -> bool {
    let (before_fragment, fragment) = match value.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (value, None),
    };

    if let Some(frag) = fragment
        && !is_valid_query_or_fragment(frag)
    {
        return false;
    }

    let (path, query) = match before_fragment.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (before_fragment, None),
    };

    if let Some(q) = query
        && !is_valid_query_or_fragment(q)
    {
        return false;
    }

    if path.starts_with('/') {
        is_valid_path_chars(path, true)
    } else {
        // RFC 3986 `path-noscheme`: the first segment before `/` cannot contain `:`.
        match path.split_once('/') {
            Some((first_segment, rest)) => {
                is_valid_path_chars(first_segment, false) && is_valid_path_chars(rest, true)
            }
            None => is_valid_path_chars(path, false),
        }
    }
}

/// Logically resolves `target` from `source_path` per OKF v0.3 Section 6, Section 6.1, Section 6.2 and RFC 3986
/// without performing any filesystem access.
#[must_use]
pub fn resolve_uri_reference(
    source_path: &str,
    kind: ReferenceKind,
    target: &str,
) -> ResolvedReference {
    if has_uri_scheme(target) {
        return ResolvedReference::ExternalUrl;
    }

    if kind == ReferenceKind::SourcesResource && !is_rfc3986_relative_ref(target) {
        return ResolvedReference::ScopeDescriptor;
    }

    // Strip any `#fragment` suffix before path resolution.
    let path_part = match target.split_once('#') {
        Some((before, _fragment)) => before,
        None => target,
    };

    // A `#fragment`-only (or empty) reference resolves to the containing file (RFC 3986 Section 5.2.2).
    if path_part.is_empty() {
        let normalized_source = source_path.trim_matches('/').to_owned();
        if has_dot_path_segment(&normalized_source) {
            return ResolvedReference::DotPath {
                normalized_path: normalized_source,
            };
        }
        return ResolvedReference::InBundle {
            path: normalized_source,
            require_directory: false,
        };
    }

    let (mut stack, rest) = if let Some(after_root) = path_part.strip_prefix('/') {
        if after_root.is_empty() {
            return ResolvedReference::InBundle {
                path: String::new(),
                require_directory: true,
            };
        }
        (Vec::new(), after_root)
    } else {
        (parent_directory_segments(source_path), path_part)
    };

    let (trimmed, mut require_directory) = match rest.strip_suffix('/') {
        Some(prefix) => (prefix, true),
        None => (rest, false),
    };

    // Reject paths such as `//` that yield no segments after stripping the single trailing `/`.
    if trimmed.is_empty() {
        return ResolvedReference::InvalidPath;
    }

    let mut last_was_dot_segment = false;

    for raw_segment in trimmed.split('/') {
        if raw_segment.is_empty() {
            return ResolvedReference::InvalidPath;
        }

        let Ok(decoded) = percent_decode_segment(raw_segment) else {
            return ResolvedReference::InvalidPercentEncoding;
        };

        // Decoded `/` or NUL cannot match any single bundle path segment.
        if decoded.contains('/') || decoded.contains('\0') {
            return ResolvedReference::InvalidPath;
        }

        match decoded.as_str() {
            "." => {
                last_was_dot_segment = true;
            }
            ".." => {
                last_was_dot_segment = true;
                if stack.pop().is_none() {
                    return ResolvedReference::ExternalPath;
                }
            }
            _ => {
                last_was_dot_segment = false;
                stack.push(decoded);
            }
        }
    }

    if last_was_dot_segment {
        require_directory = true;
    }

    if stack.iter().any(|segment| is_dot_path_segment(segment)) {
        return ResolvedReference::DotPath {
            normalized_path: stack.join("/"),
        };
    }

    ResolvedReference::InBundle {
        path: stack.join("/"),
        require_directory,
    }
}

fn parent_directory_segments(source_path: &str) -> Vec<String> {
    let trimmed = source_path.trim_matches('/');
    match trimmed.rsplit_once('/') {
        Some((dir, _file)) => dir
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    }
}

fn is_unencoded_pchar(byte: u8, allow_colon: bool) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b'@'
        )
        || (allow_colon && byte == b':')
}

fn is_valid_path_chars(text: &str, allow_colon: bool) -> bool {
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            if !matches!(
                (bytes.next(), bytes.next()),
                (Some(hi), Some(lo)) if hi.is_ascii_hexdigit() && lo.is_ascii_hexdigit()
            ) {
                return false;
            }
        } else if byte == b'/' {
            // Slashes separate path segments.
        } else if !is_unencoded_pchar(byte, allow_colon) {
            return false;
        }
    }
    true
}

fn is_valid_query_or_fragment(text: &str) -> bool {
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            if !matches!(
                (bytes.next(), bytes.next()),
                (Some(hi), Some(lo)) if hi.is_ascii_hexdigit() && lo.is_ascii_hexdigit()
            ) {
                return false;
            }
        } else if !matches!(byte, b'/' | b'?') && !is_unencoded_pchar(byte, true) {
            return false;
        }
    }
    true
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn percent_decode_segment(segment: &str) -> Result<String, ()> {
    let mut output = Vec::with_capacity(segment.len());
    let mut bytes = segment.bytes();

    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let (Some(hi), Some(lo)) = (bytes.next(), bytes.next()) else {
                return Err(());
            };
            let (Some(hi_val), Some(lo_val)) = (hex_nibble(hi), hex_nibble(lo)) else {
                return Err(());
            };
            output.push((hi_val << 4) | lo_val);
        } else {
            output.push(byte);
        }
    }

    String::from_utf8(output).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::{
        ResolvedReference, has_uri_scheme, is_rfc3986_relative_ref, resolve_uri_reference,
    };
    use crate::core::reference::ReferenceKind;

    #[test]
    fn recognizes_rfc3986_uri_schemes() {
        assert!(has_uri_scheme("https://example.com/doc"));
        assert!(has_uri_scheme("http://localhost:8080/a"));
        assert!(has_uri_scheme("mailto:alice@example.com"));
        assert!(has_uri_scheme("urn:isbn:0451450523"));
        assert!(has_uri_scheme("custom+v1.0-a:opaque"));

        assert!(!has_uri_scheme("/actors/developer.md"));
        assert!(!has_uri_scheme("./file:name.md"));
        assert!(!has_uri_scheme("../file:name.md"));
        assert!(!has_uri_scheme("dir/file:name.md"));
        assert!(!has_uri_scheme("#sec:1"));
        assert!(!has_uri_scheme("all queries: project X"));
        assert!(!has_uri_scheme("123:foo"));
        assert!(!has_uri_scheme(":leading-colon"));
    }

    #[test]
    fn distinguishes_rfc3986_relative_refs_from_scope_descriptors() {
        assert!(is_rfc3986_relative_ref("/tables/orders.md"));
        assert!(is_rfc3986_relative_ref("../tables/orders.md#summary"));
        assert!(is_rfc3986_relative_ref("my%20concept.md"));
        assert!(is_rfc3986_relative_ref("./my:file.md"));
        assert!(is_rfc3986_relative_ref("#fragment"));

        assert!(!is_rfc3986_relative_ref(
            "all queries in BigQuery project X"
        ));
        assert!(!is_rfc3986_relative_ref(
            "production Postgres <orders> table"
        ));
        assert!(!is_rfc3986_relative_ref("100% of production traffic"));
        assert!(!is_rfc3986_relative_ref("bad%ZZ.md"));
        assert!(!is_rfc3986_relative_ref("123:not-a-scheme"));
    }

    #[test]
    fn resolves_root_relative_file_relative_fragment_and_directory_paths() {
        assert_eq!(
            resolve_uri_reference(
                "use-cases/check-deadlinks.md",
                ReferenceKind::MarkdownLink,
                "/actors/developer.md#actor",
            ),
            ResolvedReference::InBundle {
                path: "actors/developer.md".into(),
                require_directory: false,
            }
        );

        assert_eq!(
            resolve_uri_reference(
                "use-cases/check-deadlinks.md",
                ReferenceKind::MarkdownLink,
                "../actors/developer.md",
            ),
            ResolvedReference::InBundle {
                path: "actors/developer.md".into(),
                require_directory: false,
            }
        );

        assert_eq!(
            resolve_uri_reference(
                "use-cases/check-deadlinks.md",
                ReferenceKind::MarkdownLink,
                "#requirements",
            ),
            ResolvedReference::InBundle {
                path: "use-cases/check-deadlinks.md".into(),
                require_directory: false,
            }
        );

        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "actors/"),
            ResolvedReference::InBundle {
                path: "actors".into(),
                require_directory: true,
            }
        );

        assert_eq!(
            resolve_uri_reference("actors/index.md", ReferenceKind::MarkdownLink, "/"),
            ResolvedReference::InBundle {
                path: String::new(),
                require_directory: true,
            }
        );

        assert_eq!(
            resolve_uri_reference("actors/index.md", ReferenceKind::MarkdownLink, ".."),
            ResolvedReference::InBundle {
                path: String::new(),
                require_directory: true,
            }
        );

        assert_eq!(
            resolve_uri_reference("actors/index.md", ReferenceKind::MarkdownLink, "."),
            ResolvedReference::InBundle {
                path: "actors".into(),
                require_directory: true,
            }
        );
    }

    #[test]
    fn classifies_external_urls_scope_descriptors_and_escaping_paths() {
        assert_eq!(
            resolve_uri_reference(
                "index.md",
                ReferenceKind::MarkdownLink,
                "https://example.com/doc#frag",
            ),
            ResolvedReference::ExternalUrl
        );

        assert_eq!(
            resolve_uri_reference(
                "concept.md",
                ReferenceKind::SourcesResource,
                "all queries in BigQuery project X",
            ),
            ResolvedReference::ScopeDescriptor
        );

        // Free-text outside `sources[].resource` is not a scope descriptor.
        assert_eq!(
            resolve_uri_reference(
                "concept.md",
                ReferenceKind::Resource,
                "all queries in BigQuery project X",
            ),
            ResolvedReference::InBundle {
                path: "all queries in BigQuery project X".into(),
                require_directory: false,
            }
        );

        // Escaping above bundle root classifies as ExternalPath.
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "../outside.md"),
            ResolvedReference::ExternalPath
        );
        assert_eq!(
            resolve_uri_reference("a/b/c.md", ReferenceKind::Resource, "../../../outside.md",),
            ResolvedReference::ExternalPath
        );
        assert_eq!(
            resolve_uri_reference("a/b/c.md", ReferenceKind::MarkdownLink, "/../outside.md"),
            ResolvedReference::ExternalPath
        );
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "%2e%2e/outside.md",),
            ResolvedReference::ExternalPath
        );
    }

    #[test]
    fn handles_percent_decoding_dot_paths_and_invalid_segments() {
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "my%20concept.md"),
            ResolvedReference::InBundle {
                path: "my concept.md".into(),
                require_directory: false,
            }
        );

        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "caf%C3%A9.md"),
            ResolvedReference::InBundle {
                path: "caf\u{00e9}.md".into(),
                require_directory: false,
            }
        );

        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "/.hidden/note.md",),
            ResolvedReference::DotPath {
                normalized_path: ".hidden/note.md".into(),
            }
        );

        assert_eq!(
            resolve_uri_reference(
                "index.md",
                ReferenceKind::MarkdownLink,
                "/%2Ehidden/note.md",
            ),
            ResolvedReference::DotPath {
                normalized_path: ".hidden/note.md".into(),
            }
        );

        // Percent-encoded slash inside a segment must not act as a directory separator.
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "a%2Fb.md"),
            ResolvedReference::InvalidPath
        );

        // Double slashes must not collapse to valid targets.
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "//example.com/a"),
            ResolvedReference::InvalidPath
        );
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "a//b.md"),
            ResolvedReference::InvalidPath
        );

        // Malformed percent-encoding and invalid UTF-8 bytes fail cleanly without panicking.
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "bad%ZZ.md"),
            ResolvedReference::InvalidPercentEncoding
        );
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "bad%FF.md"),
            ResolvedReference::InvalidPercentEncoding
        );
        assert_eq!(
            resolve_uri_reference("index.md", ReferenceKind::MarkdownLink, "bad%2"),
            ResolvedReference::InvalidPercentEncoding
        );
    }
}
