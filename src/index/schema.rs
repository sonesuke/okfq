//! Versioned Tantivy schema definition and lossless `SearchDocument` <-> `TantivyDocument`
//! conversion (`docs/behaviors/build-index.md`, `docs/behaviors/search.md`).
//!
//! Indexed field names, languages, tokenizer names, and BM25 weights come directly from
//! [`crate::core::INDEXED_FIELD_SPECS`] as the single source of truth.

use std::path::Path;

use serde_json::{Map, Number, Value as JsonValue};
use tantivy::TantivyDocument;
use tantivy::schema::{
    Field, FieldType, IndexRecordOption, STORED, Schema, TextFieldIndexing, TextOptions, Value,
};

use crate::core::{
    INDEXED_FIELD_SPECS, IndexedFieldSpec, PassageKind, SearchDocument, SearchFieldKind,
    SearchLanguage, SearchPassage, indexed_field_spec,
};
use crate::index::error::IndexError;
use crate::index::metadata::INDEX_SCHEMA_VERSION;

/// Stored-only Tantivy field name for the concept's bundle-relative `.md` path.
pub const PATH_FIELD_NAME: &str = "path";

/// Stored-only Tantivy field name for the concept's frontmatter `title` (used for snippet
/// fallback when `description` is absent or empty).
pub const STORED_TITLE_FIELD_NAME: &str = "title";

/// Stored-only Tantivy field name for the concept's optional frontmatter `description` (used for
/// snippet fallback on title-only matches; never indexed for search).
pub const STORED_DESCRIPTION_FIELD_NAME: &str = "description";

/// Stored-only Tantivy field name for the concept's extracted ATX headings text.
pub const STORED_HEADINGS_FIELD_NAME: &str = "headings";

/// Stored-only Tantivy field name for the concept's extracted plain-text Markdown body.
pub const STORED_BODY_FIELD_NAME: &str = "body";

/// Stored-only Tantivy field name for JSON-encoded [`SearchPassage`] metadata so search produces
/// exact snippets from the existing index without re-reading the bundle.
pub const STORED_PASSAGES_FIELD_NAME: &str = "passages_json";

/// Tantivy field handles for `okfq`'s versioned search index schema.
#[derive(Debug, Clone)]
pub struct IndexSchema {
    schema: Schema,
    title_ja: Field,
    title_en: Field,
    headings_ja: Field,
    headings_en: Field,
    body_ja: Field,
    body_en: Field,
    path: Field,
    stored_title: Field,
    stored_description: Field,
    stored_headings: Field,
    stored_body: Field,
    stored_passages: Field,
}

/// Stored fields retrieved from a single Tantivy document for result ordering and snippet
/// selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredSearchDocument {
    pub(crate) path: String,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) headings: String,
    pub(crate) body: String,
    pub(crate) passages: Vec<SearchPassage>,
}

impl IndexSchema {
    /// Builds the canonical versioned Tantivy [`Schema`] from [`INDEXED_FIELD_SPECS`] plus stored
    /// result/snippet fields.
    #[must_use]
    pub fn build() -> Self {
        let mut builder = Schema::builder();

        let title_ja = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Title, SearchLanguage::Japanese),
        );
        let title_en = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Title, SearchLanguage::English),
        );
        let headings_ja = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::Japanese),
        );
        let headings_en = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::English),
        );
        let body_ja = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Body, SearchLanguage::Japanese),
        );
        let body_en = add_indexed_text_field(
            &mut builder,
            indexed_field_spec(SearchFieldKind::Body, SearchLanguage::English),
        );

        let path = builder.add_text_field(PATH_FIELD_NAME, STORED);
        let stored_title = builder.add_text_field(STORED_TITLE_FIELD_NAME, STORED);
        let stored_description = builder.add_text_field(STORED_DESCRIPTION_FIELD_NAME, STORED);
        let stored_headings = builder.add_text_field(STORED_HEADINGS_FIELD_NAME, STORED);
        let stored_body = builder.add_text_field(STORED_BODY_FIELD_NAME, STORED);
        let stored_passages = builder.add_text_field(STORED_PASSAGES_FIELD_NAME, STORED);

        Self {
            schema: builder.build(),
            title_ja,
            title_en,
            headings_ja,
            headings_en,
            body_ja,
            body_en,
            path,
            stored_title,
            stored_description,
            stored_headings,
            stored_body,
            stored_passages,
        }
    }

    /// Validates an existing Tantivy [`Schema`] loaded from disk against the expected fields,
    /// tokenizers, and storage flags of [`INDEX_SCHEMA_VERSION`].
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::IncompatibleSchema`] if any required field is missing or has an
    /// unexpected field type, tokenizer name, or storage setting.
    pub fn from_existing(
        schema: &Schema,
        index_path: &Path,
        found_version: Option<u32>,
    ) -> Result<Self, IndexError> {
        let title_ja = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Title, SearchLanguage::Japanese),
            index_path,
            found_version,
        )?;
        let title_en = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Title, SearchLanguage::English),
            index_path,
            found_version,
        )?;
        let headings_ja = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::Japanese),
            index_path,
            found_version,
        )?;
        let headings_en = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Headings, SearchLanguage::English),
            index_path,
            found_version,
        )?;
        let body_ja = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Body, SearchLanguage::Japanese),
            index_path,
            found_version,
        )?;
        let body_en = require_indexed_text_field(
            schema,
            indexed_field_spec(SearchFieldKind::Body, SearchLanguage::English),
            index_path,
            found_version,
        )?;

        let path = require_stored_text_field(schema, PATH_FIELD_NAME, index_path, found_version)?;
        let stored_title =
            require_stored_text_field(schema, STORED_TITLE_FIELD_NAME, index_path, found_version)?;
        let stored_description = require_stored_text_field(
            schema,
            STORED_DESCRIPTION_FIELD_NAME,
            index_path,
            found_version,
        )?;
        let stored_headings = require_stored_text_field(
            schema,
            STORED_HEADINGS_FIELD_NAME,
            index_path,
            found_version,
        )?;
        let stored_body =
            require_stored_text_field(schema, STORED_BODY_FIELD_NAME, index_path, found_version)?;
        let stored_passages = require_stored_text_field(
            schema,
            STORED_PASSAGES_FIELD_NAME,
            index_path,
            found_version,
        )?;

        Ok(Self {
            schema: schema.clone(),
            title_ja,
            title_en,
            headings_ja,
            headings_en,
            body_ja,
            body_en,
            path,
            stored_title,
            stored_description,
            stored_headings,
            stored_body,
            stored_passages,
        })
    }

    /// Returns the underlying Tantivy [`Schema`].
    #[must_use]
    pub const fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Returns the Tantivy [`Field`] handle for the given logical field `kind` and `language`.
    #[must_use]
    pub const fn indexed_field(&self, kind: SearchFieldKind, language: SearchLanguage) -> Field {
        match (kind, language) {
            (SearchFieldKind::Title, SearchLanguage::Japanese) => self.title_ja,
            (SearchFieldKind::Title, SearchLanguage::English) => self.title_en,
            (SearchFieldKind::Headings, SearchLanguage::Japanese) => self.headings_ja,
            (SearchFieldKind::Headings, SearchLanguage::English) => self.headings_en,
            (SearchFieldKind::Body, SearchLanguage::Japanese) => self.body_ja,
            (SearchFieldKind::Body, SearchLanguage::English) => self.body_en,
        }
    }

    /// Converts a pure core [`SearchDocument`] into a [`TantivyDocument`] ready for indexing.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CorruptDocument`] if passage metadata serialization unexpectedly
    /// fails.
    pub(crate) fn encode_document(
        &self,
        doc: &SearchDocument,
        index_path: &Path,
    ) -> Result<TantivyDocument, IndexError> {
        let mut tantivy_doc = TantivyDocument::new();

        for spec in INDEXED_FIELD_SPECS {
            let field = self.indexed_field(spec.kind, spec.language);
            let text = doc.field_text(spec.kind);
            if !text.is_empty() {
                tantivy_doc.add_text(field, text);
            }
        }

        tantivy_doc.add_text(self.path, &doc.path);
        tantivy_doc.add_text(self.stored_title, &doc.title);
        if let Some(description) = &doc.description {
            tantivy_doc.add_text(self.stored_description, description);
        }
        tantivy_doc.add_text(self.stored_headings, &doc.headings);
        tantivy_doc.add_text(self.stored_body, &doc.body);

        let passages_json = encode_passages_json(&doc.passages, index_path)?;
        tantivy_doc.add_text(self.stored_passages, &passages_json);

        Ok(tantivy_doc)
    }

    /// Extracts stored concept fields from a retrieved [`TantivyDocument`] without panicking.
    ///
    /// # Errors
    ///
    /// Returns [`IndexError::CorruptDocument`] if any required stored field is missing or
    /// malformed.
    pub(crate) fn decode_document(
        &self,
        doc: &TantivyDocument,
        index_path: &Path,
    ) -> Result<StoredSearchDocument, IndexError> {
        let path = required_str(doc, self.path, PATH_FIELD_NAME, index_path)?;
        let title = required_str(doc, self.stored_title, STORED_TITLE_FIELD_NAME, index_path)?;
        let description = doc
            .get_first(self.stored_description)
            .and_then(|val| val.as_str())
            .map(str::to_owned);
        let headings = required_str(
            doc,
            self.stored_headings,
            STORED_HEADINGS_FIELD_NAME,
            index_path,
        )?;
        let body = required_str(doc, self.stored_body, STORED_BODY_FIELD_NAME, index_path)?;
        let passages_json = required_str(
            doc,
            self.stored_passages,
            STORED_PASSAGES_FIELD_NAME,
            index_path,
        )?;
        let passages = decode_passages_json(&passages_json, index_path)?;

        Ok(StoredSearchDocument {
            path,
            title,
            description,
            headings,
            body,
            passages,
        })
    }
}

fn add_indexed_text_field(
    builder: &mut tantivy::schema::SchemaBuilder,
    spec: IndexedFieldSpec,
) -> Field {
    let indexing = TextFieldIndexing::default()
        .set_tokenizer(spec.tokenizer_name)
        .set_index_option(IndexRecordOption::WithFreqsAndPositions);
    let options = TextOptions::default().set_indexing_options(indexing);
    builder.add_text_field(spec.field_name, options)
}

fn require_indexed_text_field(
    schema: &Schema,
    spec: IndexedFieldSpec,
    index_path: &Path,
    found_version: Option<u32>,
) -> Result<Field, IndexError> {
    let field = schema
        .get_field(spec.field_name)
        .map_err(|_| IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("missing indexed text field '{}'", spec.field_name),
        })?;
    let entry = schema.get_field_entry(field);
    let FieldType::Str(text_options) = entry.field_type() else {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("field '{}' is not a text field", spec.field_name),
        });
    };
    let Some(indexing) = text_options.get_indexing_options() else {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("field '{}' is not indexed", spec.field_name),
        });
    };
    if indexing.tokenizer() != spec.tokenizer_name {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!(
                "field '{}' uses tokenizer '{}' instead of '{}'",
                spec.field_name,
                indexing.tokenizer(),
                spec.tokenizer_name
            ),
        });
    }
    Ok(field)
}

fn require_stored_text_field(
    schema: &Schema,
    name: &'static str,
    index_path: &Path,
    found_version: Option<u32>,
) -> Result<Field, IndexError> {
    let field = schema
        .get_field(name)
        .map_err(|_| IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("missing stored text field '{name}'"),
        })?;
    let entry = schema.get_field_entry(field);
    let FieldType::Str(text_options) = entry.field_type() else {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("field '{name}' is not a text field"),
        });
    };
    if !text_options.is_stored() {
        return Err(IndexError::IncompatibleSchema {
            path: index_path.to_path_buf(),
            expected_version: INDEX_SCHEMA_VERSION,
            found_version,
            detail: format!("field '{name}' is not stored"),
        });
    }
    Ok(field)
}

fn required_str(
    doc: &TantivyDocument,
    field: Field,
    name: &'static str,
    index_path: &Path,
) -> Result<String, IndexError> {
    doc.get_first(field)
        .and_then(|val| val.as_str())
        .map(str::to_owned)
        .ok_or_else(|| IndexError::CorruptDocument {
            path: index_path.to_path_buf(),
            detail: format!("stored document is missing text field '{name}'"),
        })
}

fn encode_passages_json(
    passages: &[SearchPassage],
    index_path: &Path,
) -> Result<String, IndexError> {
    let entries = passages
        .iter()
        .map(|passage| {
            let mut obj = Map::new();
            match passage.kind {
                PassageKind::Heading { level } => {
                    obj.insert("k".to_owned(), JsonValue::String("h".to_owned()));
                    obj.insert("l".to_owned(), JsonValue::Number(Number::from(level)));
                }
                PassageKind::Paragraph => {
                    obj.insert("k".to_owned(), JsonValue::String("p".to_owned()));
                }
                PassageKind::CodeBlock => {
                    obj.insert("k".to_owned(), JsonValue::String("c".to_owned()));
                }
            }
            obj.insert("t".to_owned(), JsonValue::String(passage.text.clone()));
            obj.insert(
                "bs".to_owned(),
                JsonValue::Number(Number::from(passage.body_byte_range.start)),
            );
            obj.insert(
                "be".to_owned(),
                JsonValue::Number(Number::from(passage.body_byte_range.end)),
            );
            if let Some(range) = &passage.headings_byte_range {
                obj.insert(
                    "hs".to_owned(),
                    JsonValue::Number(Number::from(range.start)),
                );
                obj.insert("he".to_owned(), JsonValue::Number(Number::from(range.end)));
            }
            JsonValue::Object(obj)
        })
        .collect();

    serde_json::to_string(&JsonValue::Array(entries)).map_err(|err| IndexError::CorruptDocument {
        path: index_path.to_path_buf(),
        detail: format!("failed to serialize stored passages: {err}"),
    })
}

fn decode_passages_json(raw: &str, index_path: &Path) -> Result<Vec<SearchPassage>, IndexError> {
    let corrupt = |detail: String| IndexError::CorruptDocument {
        path: index_path.to_path_buf(),
        detail,
    };

    let value: JsonValue = serde_json::from_str(raw).map_err(|err| {
        corrupt(format!(
            "invalid JSON in {STORED_PASSAGES_FIELD_NAME}: {err}"
        ))
    })?;
    let array = value
        .as_array()
        .ok_or_else(|| corrupt(format!("{STORED_PASSAGES_FIELD_NAME} must be a JSON array")))?;

    let mut passages = Vec::with_capacity(array.len());
    for (idx, item) in array.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| corrupt(format!("stored passage[{idx}] must be a JSON object")))?;

        let kind_str = obj
            .get("k")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| corrupt(format!("stored passage[{idx}] is missing kind 'k'")))?;
        let kind = match kind_str {
            "h" => {
                let level_u64 = obj.get("l").and_then(JsonValue::as_u64).ok_or_else(|| {
                    corrupt(format!(
                        "stored heading passage[{idx}] is missing level 'l'"
                    ))
                })?;
                let level = u8::try_from(level_u64).map_err(|_| {
                    corrupt(format!("stored heading passage[{idx}] level out of range"))
                })?;
                if !(1..=6).contains(&level) {
                    return Err(corrupt(format!(
                        "stored heading passage[{idx}] level {level} must be 1..=6"
                    )));
                }
                PassageKind::Heading { level }
            }
            "p" => PassageKind::Paragraph,
            "c" => PassageKind::CodeBlock,
            other => {
                return Err(corrupt(format!(
                    "stored passage[{idx}] has unknown kind '{other}'"
                )));
            }
        };

        let text = obj
            .get("t")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| corrupt(format!("stored passage[{idx}] is missing text 't'")))?
            .to_owned();
        let body_start = parse_usize_field(obj, "bs", idx).map_err(corrupt)?;
        let body_end = parse_usize_field(obj, "be", idx).map_err(corrupt)?;

        let headings_byte_range = match (obj.get("hs"), obj.get("he")) {
            (None, None) => None,
            (Some(_), Some(_)) => {
                let hs = parse_usize_field(obj, "hs", idx).map_err(corrupt)?;
                let he = parse_usize_field(obj, "he", idx).map_err(corrupt)?;
                Some(hs..he)
            }
            _ => {
                return Err(corrupt(format!(
                    "stored passage[{idx}] must specify both 'hs' and 'he' or neither"
                )));
            }
        };

        passages.push(SearchPassage {
            kind,
            text,
            body_byte_range: body_start..body_end,
            headings_byte_range,
        });
    }

    Ok(passages)
}

fn parse_usize_field(obj: &Map<String, JsonValue>, key: &str, idx: usize) -> Result<usize, String> {
    let raw = obj
        .get(key)
        .and_then(JsonValue::as_u64)
        .ok_or_else(|| format!("stored passage[{idx}] is missing integer field '{key}'"))?;
    usize::try_from(raw)
        .map_err(|_| format!("stored passage[{idx}] field '{key}' exceeds usize range"))
}
