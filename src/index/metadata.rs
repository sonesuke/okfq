//! Versioned search index metadata and pure freshness comparison (`docs/behaviors/build-index.md`,
//! `docs/behaviors/search.md`, `docs/designs/pure-core-and-io-separation.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use serde_json::{Map, Number, Value};

use crate::core::{SearchDocument, UtcTimestamp};
use crate::index::error::IndexError;

/// Current version of `okfq`'s Tantivy search index schema and metadata format.
pub const INDEX_SCHEMA_VERSION: u32 = 1;

/// Filename of the persisted freshness metadata file stored inside the Tantivy index directory.
pub const INDEX_METADATA_FILENAME: &str = "okfq-index-meta.json";

/// Identifier capturing the active Japanese (`vaporetto`) model and English (`en_stem`) tokenizer
/// configuration so index rebuilds trigger cleanly if tokenization rules or models change.
pub const CURRENT_TOKENIZER_SIGNATURE: &str = "vaporetto:bccwj-suw_c1.0+en_stem:v1";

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

/// Versioned metadata persisted alongside a Tantivy index (`okfq-index-meta.json`) recording
/// schema version, tokenizer signature, and per-concept paths, modification times, and content
/// hashes (`docs/behaviors/build-index.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexMetadata {
    /// Schema and metadata format version recorded when the index was built.
    pub schema_version: u32,
    /// Tokenizer configuration signature recorded when the index was built.
    pub tokenizer_signature: String,
    /// Indexed concept entries sorted in deterministic ascending lexicographical `path` order.
    pub documents: Vec<IndexedDocumentMeta>,
}

impl IndexMetadata {
    /// Constructs a deterministic [`IndexMetadata`] snapshot for the current schema version and
    /// tokenizer signature from `documents`.
    ///
    /// Entries are ordered by ascending lexicographical bundle-relative `path` (deduplicating any
    /// duplicate path deterministically by keeping the last occurrence).
    #[must_use]
    pub fn from_documents(documents: &[SearchDocument]) -> Self {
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

        Self {
            schema_version: INDEX_SCHEMA_VERSION,
            tokenizer_signature: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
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
            documents,
        })
    }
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
