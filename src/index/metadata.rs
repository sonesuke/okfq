//! Versioned search index metadata and pure freshness comparison (`docs/behaviors/build-index.md`,
//! `docs/behaviors/search.md`, `docs/rules/pure-core-and-io-separation.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use serde_json::{Map, Number, Value};

use crate::core::{SearchDocument, UtcTimestamp, is_rfc3339_date_time};
use crate::index::error::IndexError;

/// Current version of `okfq`'s Tantivy search index schema and metadata format.
///
/// Version 2 adds `bundle_path` (canonical absolute bundle root path) and `built_at` (RFC 3339
/// UTC `YYYY-MM-DDTHH:MM:SSZ`) to `okfq-index-meta.json`; version 1 indexes are treated as stale
/// (`StaleReason::SchemaVersionMismatch`) and automatically rebuilt by `okfq index` and
/// `okfq search`.
pub const INDEX_SCHEMA_VERSION: u32 = 2;

/// Filename of the persisted freshness metadata file stored inside the Tantivy index directory.
pub const INDEX_METADATA_FILENAME: &str = "okfq-index-meta.json";

/// Identifier capturing the active Japanese (context-independent CJK character-bigram/unigram)
/// and English (`en_stem`) tokenizer configuration so index rebuilds trigger cleanly if
/// tokenization rules change.
///
/// Indexes built with the prior `vaporetto:bccwj-suw_c1.0+en_stem:v1` signature trigger
/// [`StaleReason::TokenizerMismatch`] and are automatically rebuilt by `okfq index` and
/// `okfq search` without changing [`INDEX_SCHEMA_VERSION`] (`2`).
pub const CURRENT_TOKENIZER_SIGNATURE: &str = "ja_cjk_bigram:v1+en_stem:v1";

/// Per-concept freshness entry persisted in [`IndexMetadata`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedDocumentMeta {
    /// Bundle-relative concept file path (`.md` suffix, `/` separator, no leading `./` or `/`).
    pub path: String,
    /// Optional concept file modification time recorded when indexed (`None` when not supplied).
    pub modified_time: Option<UtcTimestamp>,
    /// Deterministic 64-character lowercase hexadecimal SHA-256 digest of the concept file bytes.
    pub content_hash: String,
}

/// Formats a [`UtcTimestamp`] as an exact UTC RFC 3339 `YYYY-MM-DDTHH:MM:SSZ` string (truncating
/// sub-second fractional digits), returning `None` if the Gregorian calendar year lies outside
/// `0000..=9999`.
///
/// This function is pure: it performs zero I/O or wall-clock access.
#[must_use]
pub fn format_utc_rfc3339_seconds(ts: UtcTimestamp) -> Option<String> {
    let unix_seconds = ts.unix_seconds();
    let days = unix_seconds.div_euclid(86_400);
    let secs_of_day = unix_seconds.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = if ts.is_leap_second() {
        60
    } else {
        secs_of_day % 60
    };

    // Howard Hinnant's civil-from-days algorithm (exact inverse of `days_from_civil` for
    // proleptic Gregorian years `0000..=9999`).
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    if !(0..=9999).contains(&year) {
        return None;
    }

    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

/// Returns `true` when `text` is an exact UTC RFC 3339 timestamp in `YYYY-MM-DDTHH:MM:SSZ` form
/// with a valid Gregorian calendar date and UTC time.
#[must_use]
pub fn is_utc_rfc3339_seconds(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 20
        && bytes.get(10) == Some(&b'T')
        && bytes.get(19) == Some(&b'Z')
        && is_rfc3339_date_time(text)
}

/// Versioned metadata persisted alongside a Tantivy index (`okfq-index-meta.json`) recording
/// schema version, tokenizer signature, canonical bundle root path, last-built UTC timestamp, and
/// per-concept paths, modification times, and content hashes (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexMetadata {
    /// Schema and metadata format version recorded when the index was built.
    pub schema_version: u32,
    /// Tokenizer configuration signature recorded when the index was built.
    pub tokenizer_signature: String,
    /// Canonical absolute bundle root path recorded when the index was built (`Some` for all
    /// schema-version-2 indexes built via [`crate::index::IndexDirectory`]; `None` for legacy
    /// schema-version-1 metadata or standalone in-memory/engine builds without a bundle root).
    pub bundle_path: Option<String>,
    /// UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) recording when the index was last built (`Some` for
    /// all schema-version-2 indexes built via [`crate::index::IndexDirectory`]; `None` for legacy
    /// schema-version-1 metadata or standalone builds without an explicit timestamp).
    pub built_at: Option<String>,
    /// Indexed concept entries sorted in deterministic ascending lexicographical `path` order.
    pub documents: Vec<IndexedDocumentMeta>,
}

impl IndexMetadata {
    /// Constructs a deterministic [`IndexMetadata`] snapshot for the current schema version and
    /// tokenizer signature from `documents` without bundle-path or timestamp context (used by
    /// standalone or in-memory index builds).
    ///
    /// Entries are ordered by ascending lexicographical bundle-relative `path` (deduplicating any
    /// duplicate path deterministically by keeping the last occurrence).
    #[must_use]
    pub fn from_documents(documents: &[SearchDocument]) -> Self {
        Self::from_documents_with_context(documents, None, None)
    }

    /// Constructs a deterministic [`IndexMetadata`] snapshot for the current schema version and
    /// tokenizer signature from `documents`, recording optional canonical `bundle_path` and
    /// last-built UTC timestamp `built_at` formatted as `YYYY-MM-DDTHH:MM:SSZ`.
    ///
    /// Entries are ordered by ascending lexicographical bundle-relative `path` (deduplicating any
    /// duplicate path deterministically by keeping the last occurrence).
    #[must_use]
    pub fn from_documents_with_context(
        documents: &[SearchDocument],
        bundle_path: Option<&Path>,
        built_at: Option<UtcTimestamp>,
    ) -> Self {
        let mut by_path: BTreeMap<&str, &SearchDocument> = BTreeMap::new();
        for doc in documents {
            by_path.insert(doc.path.as_str(), doc);
        }

        let entries = by_path
            .into_values()
            .map(|doc| IndexedDocumentMeta {
                path: doc.path.clone(),
                modified_time: doc.modified_time,
                content_hash: doc.content_hash.clone(),
            })
            .collect();

        let bundle_path_str = bundle_path
            .map(|path| path.to_string_lossy().into_owned())
            .filter(|text| !text.is_empty());
        let built_at_str = built_at.and_then(format_utc_rfc3339_seconds);

        Self {
            schema_version: INDEX_SCHEMA_VERSION,
            tokenizer_signature: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
            bundle_path: bundle_path_str,
            built_at: built_at_str,
            documents: entries,
        }
    }

    /// Serializes this metadata to deterministic LF-terminated UTF-8 JSON bytes.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CorruptMetadata`] if JSON serialization unexpectedly fails.
    pub fn to_json_bytes(&self, index_path: &Path) -> Result<Vec<u8>, IndexError> {
        let mut root = Map::new();
        root.insert(
            "schema_version".to_owned(),
            Value::Number(Number::from(self.schema_version)),
        );
        root.insert(
            "tokenizer_signature".to_owned(),
            Value::String(self.tokenizer_signature.clone()),
        );
        if self.schema_version >= INDEX_SCHEMA_VERSION || self.bundle_path.is_some() {
            root.insert(
                "bundle_path".to_owned(),
                match &self.bundle_path {
                    Some(path) => Value::String(path.clone()),
                    None => Value::Null,
                },
            );
        }
        if self.schema_version >= INDEX_SCHEMA_VERSION || self.built_at.is_some() {
            root.insert(
                "built_at".to_owned(),
                match &self.built_at {
                    Some(ts) => Value::String(ts.clone()),
                    None => Value::Null,
                },
            );
        }

        let docs = self
            .documents
            .iter()
            .map(|doc| {
                let mut entry = Map::new();
                entry.insert("path".to_owned(), Value::String(doc.path.clone()));
                entry.insert(
                    "modified_time".to_owned(),
                    match doc.modified_time {
                        Some(ts) => {
                            let mut ts_obj = Map::new();
                            ts_obj.insert(
                                "unix_seconds".to_owned(),
                                Value::Number(Number::from(ts.unix_seconds())),
                            );
                            ts_obj.insert(
                                "subsec_nanos".to_owned(),
                                Value::Number(Number::from(ts.subsec_nanos())),
                            );
                            Value::Object(ts_obj)
                        }
                        None => Value::Null,
                    },
                );
                entry.insert(
                    "content_hash".to_owned(),
                    Value::String(doc.content_hash.clone()),
                );
                Value::Object(entry)
            })
            .collect();
        root.insert("documents".to_owned(), Value::Array(docs));

        let mut bytes = serde_json::to_vec(&Value::Object(root)).map_err(|err| {
            IndexError::CorruptMetadata {
                path: index_path.join(INDEX_METADATA_FILENAME),
                detail: format!("failed to serialize index metadata: {err}"),
            }
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Parses and validates [`IndexMetadata`] from raw JSON bytes without panicking.
    ///
    /// Rejects non-UTF-8 bytes, invalid JSON, missing/mistyped fields, invalid timestamps, or
    /// duplicate concept paths with [`IndexError::CorruptMetadata`]. Preserves parsed
    /// `schema_version` and `tokenizer_signature` values so callers can compare freshness or
    /// report [`IndexError::IncompatibleSchema`] explicitly.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CorruptMetadata`] when `bytes` do not represent a valid metadata
    /// document.
    pub fn from_json_bytes(bytes: &[u8], index_path: &Path) -> Result<Self, IndexError> {
        let meta_path = || index_path.join(INDEX_METADATA_FILENAME);
        let corrupt = |detail: String| IndexError::CorruptMetadata {
            path: meta_path(),
            detail,
        };

        let value: Value = serde_json::from_slice(bytes)
            .map_err(|err| corrupt(format!("invalid JSON in {INDEX_METADATA_FILENAME}: {err}")))?;
        let root = value
            .as_object()
            .ok_or_else(|| corrupt("metadata root must be a JSON object".to_owned()))?;

        let schema_version_u64 = root
            .get("schema_version")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                corrupt("metadata field 'schema_version' must be a non-negative integer".to_owned())
            })?;
        let schema_version = u32::try_from(schema_version_u64)
            .map_err(|_| corrupt("metadata field 'schema_version' exceeds u32 range".to_owned()))?;

        let tokenizer_signature = root
            .get("tokenizer_signature")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                corrupt("metadata field 'tokenizer_signature' must be a string".to_owned())
            })?
            .to_owned();

        let require_v2_fields = schema_version == INDEX_SCHEMA_VERSION;
        let bundle_path = parse_optional_bundle_path(root.get("bundle_path"), require_v2_fields)
            .map_err(corrupt)?;
        let built_at =
            parse_optional_built_at(root.get("built_at"), require_v2_fields).map_err(corrupt)?;

        let docs_array = root
            .get("documents")
            .and_then(Value::as_array)
            .ok_or_else(|| corrupt("metadata field 'documents' must be a JSON array".to_owned()))?;

        let mut seen_paths: BTreeSet<String> = BTreeSet::new();
        let mut documents = Vec::with_capacity(docs_array.len());

        for (index, item) in docs_array.iter().enumerate() {
            let obj = item.as_object().ok_or_else(|| {
                corrupt(format!(
                    "metadata entry documents[{index}] must be an object"
                ))
            })?;

            let path = obj
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    corrupt(format!(
                        "metadata entry documents[{index}].path must be a string"
                    ))
                })?
                .to_owned();
            if path.is_empty() {
                return Err(corrupt(format!(
                    "metadata entry documents[{index}].path must not be empty"
                )));
            }
            if !seen_paths.insert(path.clone()) {
                return Err(corrupt(format!(
                    "duplicate concept path '{path}' in metadata"
                )));
            }

            let content_hash = obj
                .get("content_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    corrupt(format!(
                        "metadata entry documents[{index}].content_hash must be a string"
                    ))
                })?
                .to_owned();
            if content_hash.is_empty() {
                return Err(corrupt(format!(
                    "metadata entry documents[{index}].content_hash must not be empty"
                )));
            }

            let modified_time =
                parse_modified_time(obj.get("modified_time"), index).map_err(corrupt)?;

            documents.push(IndexedDocumentMeta {
                path,
                modified_time,
                content_hash,
            });
        }

        documents.sort_by(|left, right| left.path.cmp(&right.path));

        Ok(Self {
            schema_version,
            tokenizer_signature,
            bundle_path,
            built_at,
            documents,
        })
    }
}

fn parse_optional_bundle_path(
    raw: Option<&Value>,
    required: bool,
) -> Result<Option<String>, String> {
    let Some(value) = raw else {
        return if required {
            Err("metadata field 'bundle_path' is missing".to_owned())
        } else {
            Ok(None)
        };
    };
    if value.is_null() {
        return Ok(None);
    }
    let text = value
        .as_str()
        .ok_or_else(|| "metadata field 'bundle_path' must be null or a string".to_owned())?;
    if text.is_empty() {
        return Err("metadata field 'bundle_path' must not be empty".to_owned());
    }
    Ok(Some(text.to_owned()))
}

fn parse_optional_built_at(raw: Option<&Value>, required: bool) -> Result<Option<String>, String> {
    let Some(value) = raw else {
        return if required {
            Err("metadata field 'built_at' is missing".to_owned())
        } else {
            Ok(None)
        };
    };
    if value.is_null() {
        return Ok(None);
    }
    let text = value
        .as_str()
        .ok_or_else(|| "metadata field 'built_at' must be null or a string".to_owned())?;
    if !is_utc_rfc3339_seconds(text) {
        return Err(format!(
            "metadata field 'built_at' ('{text}') must be a UTC RFC 3339 timestamp YYYY-MM-DDTHH:MM:SSZ"
        ));
    }
    Ok(Some(text.to_owned()))
}

fn parse_modified_time(raw: Option<&Value>, index: usize) -> Result<Option<UtcTimestamp>, String> {
    let value =
        raw.ok_or_else(|| format!("metadata entry documents[{index}] is missing 'modified_time'"))?;
    if value.is_null() {
        return Ok(None);
    }
    let obj = value.as_object().ok_or_else(|| {
        format!("metadata entry documents[{index}].modified_time must be null or an object")
    })?;
    let unix_seconds = obj
        .get("unix_seconds")
        .and_then(Value::as_i64)
        .ok_or_else(|| {
            format!(
                "metadata entry documents[{index}].modified_time.unix_seconds must be an integer"
            )
        })?;
    let subsec_nanos_u64 = obj
        .get("subsec_nanos")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            format!(
                "metadata entry documents[{index}].modified_time.subsec_nanos must be an integer"
            )
        })?;
    let subsec_nanos = u32::try_from(subsec_nanos_u64).map_err(|_| {
        format!("metadata entry documents[{index}].modified_time.subsec_nanos exceeds u32 range")
    })?;
    let ts = UtcTimestamp::from_unix_secs_nanos(unix_seconds, subsec_nanos).ok_or_else(|| {
        format!(
            "metadata entry documents[{index}].modified_time.subsec_nanos ({subsec_nanos}) must be < 1_000_000_000"
        )
    })?;
    Ok(Some(ts))
}

/// Specific reason an existing search index is stale relative to the current bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaleReason {
    /// Persisted schema version does not match [`INDEX_SCHEMA_VERSION`].
    SchemaVersionMismatch {
        /// Expected schema version.
        expected: u32,
        /// Schema version recorded in the existing index metadata.
        found: u32,
    },
    /// Persisted tokenizer signature does not match [`CURRENT_TOKENIZER_SIGNATURE`].
    TokenizerMismatch {
        /// Expected tokenizer signature.
        expected: String,
        /// Tokenizer signature recorded in the existing index metadata.
        found: String,
    },
    /// One or more concepts were added, removed, or modified (content hash or modification time).
    DocumentsChanged {
        /// Bundle-relative paths present in the current bundle but absent from the index.
        added: Vec<String>,
        /// Bundle-relative paths present in the index but absent from the current bundle.
        removed: Vec<String>,
        /// Bundle-relative paths present in both whose `content_hash` or `modified_time` differs.
        modified: Vec<String>,
    },
}

/// Outcome of purely comparing recorded [`IndexMetadata`] against the current bundle's
/// [`SearchDocument`]s (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexFreshness {
    /// Schema version, tokenizer signature, and every concept's path, modification time, and
    /// content hash match the existing index exactly.
    UpToDate,
    /// The existing index does not match the current bundle or schema/tokenizer version.
    Stale(StaleReason),
}

impl IndexFreshness {
    /// Returns `true` when the index is up to date and requires no rebuild.
    #[must_use]
    pub const fn is_up_to_date(&self) -> bool {
        matches!(self, Self::UpToDate)
    }

    /// Returns `true` when the index is stale relative to the current bundle.
    #[must_use]
    pub const fn is_stale(&self) -> bool {
        matches!(self, Self::Stale(_))
    }
}

/// Observed state of the per-bundle search index after synchronizing or inspecting it
/// (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndexState {
    /// No prior index existed and a fresh index was built.
    Built,
    /// An existing index was stale, corrupt, or incompatible (or `--force` was set on `index`)
    /// and was rebuilt from scratch.
    Rebuilt,
    /// An existing valid index already matched the current bundle; no rewrite was performed.
    UpToDate,
}

impl IndexState {
    /// Returns the canonical CLI summary and JSON `"index.state"` label for this state.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Built => "built",
            Self::Rebuilt => "rebuilt",
            Self::UpToDate => "up to date",
        }
    }

    /// Returns `true` when the index was built or rebuilt (`Built` or `Rebuilt`) and `false` when
    /// it was already `UpToDate` (no rewrite performed).
    #[must_use]
    pub const fn was_written(self) -> bool {
        matches!(self, Self::Built | Self::Rebuilt)
    }
}

impl fmt::Display for IndexState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Purely compares persisted [`IndexMetadata`] against the current bundle's `current_documents`
/// (paths, modification times, and content hashes) to determine whether an existing index is
/// [`IndexFreshness::UpToDate`] or [`IndexFreshness::Stale`] (`docs/behaviors/build-index.md`,
/// `docs/behaviors/search.md`).
///
/// Performs zero I/O, environment, or clock access and returns all path lists in deterministic
/// ascending lexicographical order.
#[must_use]
pub fn compare_freshness(
    metadata: &IndexMetadata,
    current_documents: &[SearchDocument],
) -> IndexFreshness {
    if metadata.schema_version != INDEX_SCHEMA_VERSION {
        return IndexFreshness::Stale(StaleReason::SchemaVersionMismatch {
            expected: INDEX_SCHEMA_VERSION,
            found: metadata.schema_version,
        });
    }

    if metadata.tokenizer_signature != CURRENT_TOKENIZER_SIGNATURE {
        return IndexFreshness::Stale(StaleReason::TokenizerMismatch {
            expected: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
            found: metadata.tokenizer_signature.clone(),
        });
    }

    let mut recorded: BTreeMap<&str, &IndexedDocumentMeta> = BTreeMap::new();
    for entry in &metadata.documents {
        recorded.insert(entry.path.as_str(), entry);
    }

    let mut current: BTreeMap<&str, &SearchDocument> = BTreeMap::new();
    for doc in current_documents {
        current.insert(doc.path.as_str(), doc);
    }

    let mut added = Vec::new();
    let mut modified = Vec::new();
    for (path, doc) in &current {
        match recorded.get(path) {
            None => added.push((*path).to_owned()),
            Some(entry) => {
                if entry.content_hash != doc.content_hash
                    || entry.modified_time != doc.modified_time
                {
                    modified.push((*path).to_owned());
                }
            }
        }
    }

    let mut removed = Vec::new();
    for path in recorded.keys() {
        if !current.contains_key(path) {
            removed.push((*path).to_owned());
        }
    }

    if added.is_empty() && removed.is_empty() && modified.is_empty() {
        IndexFreshness::UpToDate
    } else {
        IndexFreshness::Stale(StaleReason::DocumentsChanged {
            added,
            removed,
            modified,
        })
    }
}
