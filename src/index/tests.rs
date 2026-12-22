//! Unit tests for `src/index/` using in-memory indexes and test-only temporary directories.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tantivy::schema::{STORED, Schema, TEXT};
use tantivy::{Index, IndexSettings, TantivyDocument};

use crate::bundle::BundleRoot;
use crate::core::{
    DEFAULT_SNIPPET_MAX_COLUMNS, ENGLISH_TOKENIZER_NAME, INDEXED_FIELD_SPECS,
    JAPANESE_TOKENIZER_NAME, MatchedField, PassageKind, QueryExplanation, SearchDocument,
    SearchFieldKind, SearchLanguage, SearchMatch, SearchPassage, TokenHitCount, UtcTimestamp,
    display_width, extract_search_document, sha256_hex, strip_snippet_markers,
};
use crate::index::{
    CURRENT_TOKENIZER_SIGNATURE, CachedIndexEntry, INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION,
    IndexCache, IndexDirectory, IndexError, IndexFreshness, IndexMetadata, IndexPathRejection,
    IndexSchema, IndexState, IndexedDocumentMeta, PATH_FIELD_NAME, STORED_BODY_FIELD_NAME,
    STORED_DESCRIPTION_FIELD_NAME, STORED_HEADINGS_FIELD_NAME, STORED_PASSAGES_FIELD_NAME,
    STORED_TITLE_FIELD_NAME, SearchTokenizers, StaleReason, build_index, build_index_in_ram,
    build_index_with_tokenizers, compare_freshness, format_utc_rfc3339_seconds,
    is_utc_rfc3339_seconds, open_index, open_index_with_tokenizers, read_index_metadata,
    search_index,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// RAII temporary directory scoped to a single unit test.
struct TestTempDir {
    path: PathBuf,
}

impl TestTempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after UNIX epoch")
            .as_nanos();
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "okfq-index-test-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create test temp dir");
        Self { path: dir }
    }

    fn path(&self) -> &Path {
        self.path.as_path()
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o755));
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn doc_from_markdown(
    path: &str,
    markdown: &str,
    modified_time: Option<UtcTimestamp>,
) -> SearchDocument {
    extract_search_document(path, markdown, modified_time).expect("valid concept markdown")
}

#[cfg(unix)]
fn running_as_root() -> bool {
    let status = fs::read_to_string("/proc/self/status").ok();
    if let Some(content) = status
        && let Some(uid_line) = content.lines().find(|line| line.starts_with("Uid:"))
    {
        return uid_line
            .split_whitespace()
            .nth(1)
            .is_some_and(|euid| euid == "0");
    }
    // Fall back to testing whether `0o555` actually denies file creation on this host.
    let probe = TestTempDir::new("root-probe");
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(probe.path(), fs::Permissions::from_mode(0o555));
    let can_write = fs::write(probe.path().join("probe"), b"x").is_ok();
    let _ = fs::set_permissions(probe.path(), fs::Permissions::from_mode(0o755));
    can_write
}

#[test]
fn schema_fields_and_offline_tokenizers_register_cleanly() {
    let index_schema = IndexSchema::build();
    let schema = index_schema.schema();

    for spec in INDEXED_FIELD_SPECS {
        let field = schema
            .get_field(spec.field_name)
            .expect("indexed field exists");
        assert_eq!(field, index_schema.indexed_field(spec.kind, spec.language));
        let entry = schema.get_field_entry(field);
        let tantivy::schema::FieldType::Str(opts) = entry.field_type() else {
            panic!("expected text field {}", spec.field_name);
        };
        let indexing = opts
            .get_indexing_options()
            .expect("indexed field has indexing options");
        assert_eq!(indexing.tokenizer(), spec.tokenizer_name);
        assert!(!opts.is_stored());
    }

    for stored_name in [
        PATH_FIELD_NAME,
        STORED_TITLE_FIELD_NAME,
        STORED_DESCRIPTION_FIELD_NAME,
        STORED_HEADINGS_FIELD_NAME,
        STORED_BODY_FIELD_NAME,
        STORED_PASSAGES_FIELD_NAME,
    ] {
        let field = schema.get_field(stored_name).expect("stored field exists");
        let tantivy::schema::FieldType::Str(opts) = schema.get_field_entry(field).field_type()
        else {
            panic!("expected stored text field {stored_name}");
        };
        assert!(opts.is_stored());
    }

    let validated =
        IndexSchema::from_existing(schema, Path::new("/tmp/ok"), Some(INDEX_SCHEMA_VERSION))
            .expect("canonical schema validates");
    assert_eq!(
        validated.indexed_field(SearchFieldKind::Title, SearchLanguage::Japanese),
        index_schema.indexed_field(SearchFieldKind::Title, SearchLanguage::Japanese)
    );

    // Foreign schema missing required fields is rejected with IncompatibleSchema.
    let mut foreign = Schema::builder();
    foreign.add_text_field("title_ja", TEXT | STORED);
    let foreign_schema = foreign.build();
    let err = IndexSchema::from_existing(&foreign_schema, Path::new("/tmp/foreign"), Some(1))
        .expect_err("foreign schema rejected");
    assert!(matches!(err, IndexError::IncompatibleSchema { .. }));
    assert!(err.is_rebuildable());

    // Offline tokenizer registration and tokenization behavior.
    let tokenizers = SearchTokenizers::new().expect("offline Japanese bigram + en_stem init");
    let ram_index = Index::create_in_ram(schema.clone());
    tokenizers.register_on(&ram_index);
    assert!(
        ram_index
            .tokenizers()
            .get(JAPANESE_TOKENIZER_NAME)
            .is_some()
    );
    assert!(ram_index.tokenizers().get(ENGLISH_TOKENIZER_NAME).is_some());

    // Context-independent Japanese CJK bigram/unigram + space/punctuation/NUL handling.
    let ja_compound = tokenizers.tokenize_terms(SearchLanguage::Japanese, "東京特許許可局");
    assert_eq!(
        ja_compound,
        vec!["東京", "京特", "特許", "許許", "許可", "可局"]
    );
    assert_eq!(
        tokenizers.tokenize_terms(SearchLanguage::Japanese, "全文検索"),
        vec!["全文", "文検", "検索"]
    );
    assert_eq!(
        tokenizers.tokenize_terms(SearchLanguage::Japanese, "局"),
        vec!["局"]
    );
    assert_eq!(
        tokenizers.tokenize_terms(SearchLanguage::Japanese, "BM25検索"),
        vec!["bm25", "検索"]
    );

    let ja_mixed = tokenizers.tokenize_terms(SearchLanguage::Japanese, "検索 engine tables");
    assert_eq!(ja_mixed, vec!["検索", "engine", "tables"]);

    let ja_nul = tokenizers.tokenize_terms(SearchLanguage::Japanese, "検索\0engine");
    assert_eq!(ja_nul, vec!["検索", "engine"]);

    // English stemming and stop-word removal.
    assert_eq!(
        tokenizers.tokenize_terms(SearchLanguage::English, "tables"),
        tokenizers.tokenize_terms(SearchLanguage::English, "table")
    );
    assert!(
        tokenizers
            .tokenize_terms(SearchLanguage::English, "the and of in to")
            .is_empty()
    );
    assert!(
        tokenizers
            .tokenize_terms(SearchLanguage::Japanese, "the and of in to")
            .is_empty()
    );
    assert!(
        tokenizers
            .tokenize_terms(SearchLanguage::Japanese, "！？。、--- () []")
            .is_empty()
    );
    assert!(
        tokenizers
            .tokenize_terms(SearchLanguage::English, "！？。、--- () []")
            .is_empty()
    );
}

#[test]
fn japanese_english_stemming_and_mixed_language_queries_match_accurately() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");
    let docs = vec![
        doc_from_markdown(
            "ja/search.md",
            "---\ntype: Concept\ntitle: 全文検索\ndescription: 日本語検索の概要\ntags:\n  - hidden-tag-token\n---\n\n# 概要\n\n日本語の全文検索エンジンで概念を検索する仕組み。\n",
            None,
        ),
        doc_from_markdown(
            "en/tables.md",
            "---\ntype: Concept\ntitle: Formatting Guide\ndescription: Unindexed summary token quartzdesc\n---\n\n# Rules\n\nEach table is formatted consistently.\n",
            None,
        ),
        doc_from_markdown(
            "mixed/hybrid.md",
            "---\ntype: Concept\ntitle: Hybrid Engine\ndescription: Mixed Japanese and English search\n---\n\n# 検索とレイアウト\n\n日本語の検索と英語の table alignment を両方サポートする。\n",
            None,
        ),
    ];

    let index = build_index_in_ram(&docs, &tokenizers).expect("build ram index");

    // Compound Japanese query matches Japanese body/title.
    let ja_hits = index.search("全文検索", 10).expect("search Japanese");
    assert!(!ja_hits.is_empty());
    assert_eq!(ja_hits[0].path, "ja/search.md");

    // Sub-word Japanese query ("検索") matches Japanese concepts.
    let ja_sub_hits = index.search("検索", 10).expect("search 検索");
    let ja_paths: Vec<&str> = ja_sub_hits.iter().map(|h| h.path.as_str()).collect();
    assert!(ja_paths.contains(&"ja/search.md"));
    assert!(ja_paths.contains(&"mixed/hybrid.md"));
    assert!(!ja_paths.contains(&"en/tables.md"));

    // English stemming: "tables" matches document whose body contains singular "table".
    let en_hits = index.search("tables", 10).expect("search tables");
    let en_paths: Vec<&str> = en_hits.iter().map(|h| h.path.as_str()).collect();
    assert!(en_paths.contains(&"en/tables.md"));
    assert!(en_paths.contains(&"mixed/hybrid.md"));

    // Mixed-language query matches all three concepts: `ja/search.md` matches `検索` in its
    // `title: 全文検索` (weight 3.0) and body, outranking `mixed/hybrid.md` (heading `検索` +
    // body `table`), which outranks `en/tables.md` (body `table` only).
    let mixed_hits = index.search("検索 tables", 10).expect("search mixed");
    let mixed_paths: Vec<&str> = mixed_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        mixed_paths,
        vec!["ja/search.md", "mixed/hybrid.md", "en/tables.md"]
    );

    // Frontmatter `tags` and `description` are never indexed.
    let tag_hits = index
        .search("hidden-tag-token", 10)
        .expect("search excluded tag");
    assert!(tag_hits.is_empty());
    let desc_only_hits = index
        .search("quartzdesc", 10)
        .expect("search excluded description-only term");
    assert!(desc_only_hits.is_empty());

    // Special syntax / punctuation / NUL characters never panic or act as query operators.
    let special_hits = index
        .search("title:table \"unclosed ((( ))) [1 TO 5] * +\0", 10)
        .expect("special chars handled as plain text");
    assert!(!special_hits.is_empty());
}

#[test]
fn bm25_field_weights_rank_title_above_headings_above_body() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    // Part 1: Realistic English concepts with equal term frequency in title vs heading vs body.
    let en_docs = vec![
        doc_from_markdown(
            "c-body.md",
            "---\ntype: Concept\ntitle: Alpha\n---\n\n# Alpha\n\nquartz appears in this body passage.\n",
            None,
        ),
        doc_from_markdown(
            "b-heading.md",
            "---\ntype: Concept\ntitle: Beta\n---\n\n# quartz\n\nunrelated words appear in this passage.\n",
            None,
        ),
        doc_from_markdown(
            "a-title.md",
            "---\ntype: Concept\ntitle: quartz\n---\n\n# Gamma\n\nunrelated words appear in this passage.\n",
            None,
        ),
    ];

    let en_index = build_index_in_ram(&en_docs, &tokenizers).expect("build en index");
    let en_hits = en_index.search("quartz", 10).expect("search quartz");
    let en_order: Vec<&str> = en_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(en_order, vec!["a-title.md", "b-heading.md", "c-body.md"]);
    assert!(en_hits[0].score > en_hits[1].score);
    assert!(en_hits[1].score > en_hits[2].score);

    // Part 2: Realistic Japanese concepts ranking title > heading > body.
    let ja_docs = vec![
        doc_from_markdown(
            "z-body.md",
            "---\ntype: Concept\ntitle: 基礎\n---\n\n# 基礎\n\nこの本文は磁気共鳴について説明します。\n",
            None,
        ),
        doc_from_markdown(
            "m-heading.md",
            "---\ntype: Concept\ntitle: 解説\n---\n\n# 磁気共鳴\n\nこの本文は別の話題について説明します。\n",
            None,
        ),
        doc_from_markdown(
            "a-title.md",
            "---\ntype: Concept\ntitle: 磁気共鳴\n---\n\n# 解説\n\nこの本文は別の話題について説明します。\n",
            None,
        ),
    ];

    let ja_index = build_index_in_ram(&ja_docs, &tokenizers).expect("build ja index");
    let ja_hits = ja_index.search("磁気共鳴", 10).expect("search 磁気共鳴");
    let ja_order: Vec<&str> = ja_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(ja_order, vec!["a-title.md", "m-heading.md", "z-body.md"]);
    assert!(ja_hits[0].score > ja_hits[1].score);
    assert!(ja_hits[1].score > ja_hits[2].score);

    // Part 3: Strictly isolated equal-length fields verify exact 3.0 > 2.0 > 1.0 BM25 ratios.
    let make_isolated = |path: &str, title: &str, headings: &str, body: &str| SearchDocument {
        path: path.to_owned(),
        concept_id: path.trim_end_matches(".md").to_owned(),
        title: title.to_owned(),
        description: None,
        headings: headings.to_owned(),
        body: body.to_owned(),
        passages: vec![SearchPassage {
            kind: PassageKind::Paragraph,
            text: body.to_owned(),
            body_byte_range: 0..body.len(),
            headings_byte_range: None,
        }],
        modified_time: None,
        content_hash: sha256_hex(path.as_bytes()),
    };
    let isolated_docs = vec![
        make_isolated("1-title.md", "beryl", "filler", "filler"),
        make_isolated("2-heading.md", "filler", "beryl", "filler"),
        make_isolated("3-body.md", "filler", "filler", "beryl"),
    ];
    let isolated_index = build_index_in_ram(&isolated_docs, &tokenizers).expect("isolated index");
    let isolated_hits = isolated_index.search("beryl", 10).expect("search beryl");
    let isolated_order: Vec<&str> = isolated_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        isolated_order,
        vec!["1-title.md", "2-heading.md", "3-body.md"]
    );
    let ratio_title_body = isolated_hits[0].score / isolated_hits[2].score;
    let ratio_heading_body = isolated_hits[1].score / isolated_hits[2].score;
    assert!(
        (ratio_title_body - 3.0).abs() < 1e-4,
        "ratio={ratio_title_body}"
    );
    assert!(
        (ratio_heading_body - 2.0).abs() < 1e-4,
        "ratio={ratio_heading_body}"
    );
}

#[test]
fn tie_breaking_by_ascending_path_and_limit_truncation_are_deterministic() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    // Insert 8 identical-score documents in reverse / scrambled order to verify tie-breaking uses
    // ascending Unicode code point order of `path`, not input or internal DocAddress order.
    let paths = [
        "z/last.md",
        "m/middle.md",
        "a/02.md",
        "b/item.md",
        "a/01.md",
        "A/upper.md",
        "c/item.md",
        "d/item.md",
    ];
    let docs: Vec<SearchDocument> = paths
        .iter()
        .map(|path| {
            doc_from_markdown(
                path,
                "---\ntype: Concept\ntitle: Identical\n---\n\n# Section\n\nShared deterministic token phoenix.\n",
                None,
            )
        })
        .collect();

    let index = build_index_in_ram(&docs, &tokenizers).expect("build tie-break index");

    let all_hits = index.search("phoenix", 20).expect("search all ties");
    let all_paths: Vec<&str> = all_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        all_paths,
        vec![
            "A/upper.md",
            "a/01.md",
            "a/02.md",
            "b/item.md",
            "c/item.md",
            "d/item.md",
            "m/middle.md",
            "z/last.md",
        ]
    );

    // Cutoff tie-breaking with `limit = 3` must return the exact first 3 lexicographical paths.
    let top3 = index.search("phoenix", 3).expect("search top 3");
    let top3_paths: Vec<&str> = top3.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(top3_paths, vec!["A/upper.md", "a/01.md", "a/02.md"]);

    // Repeated execution is identical.
    let top3_repeat = index.search("phoenix", 3).expect("repeat search top 3");
    assert_eq!(top3, top3_repeat);

    // Limit 1 and limit 0 edge cases.
    let top1 = index.search("phoenix", 1).expect("search top 1");
    assert_eq!(top1.len(), 1);
    assert_eq!(top1[0].path, "A/upper.md");
    assert!(index.search("phoenix", 0).expect("limit 0").is_empty());
}

#[test]
fn zero_matches_empty_index_punctuation_and_stopword_queries_return_empty() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    let empty_index = build_index_in_ram(&[], &tokenizers).expect("build empty index");
    assert_eq!(empty_index.doc_count(), 0);
    assert!(
        empty_index
            .search("anything", 20)
            .expect("empty index search")
            .is_empty()
    );

    let docs = vec![doc_from_markdown(
        "doc.md",
        "---\ntype: Concept\ntitle: The Bundle\n---\n\nThe bundle and the index of concepts.\n",
        None,
    )];
    let index = build_index_in_ram(&docs, &tokenizers).expect("build single-doc index");

    for query in [
        "zzz-no-such-term",
        "",
        "   \t\n  ",
        "!!! --- ... 、。()[]",
        "the and of in to with",
    ] {
        let hits = index.search(query, 20).expect("zero-match query succeeds");
        assert!(hits.is_empty(), "expected 0 hits for query {query:?}");
    }
}

#[test]
fn snippet_selection_handles_body_heading_cjk_elision_and_title_only_fallbacks() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    let long_prefix = "This opening context sentence introduces the background carefully before reaching the middle section of the long paragraph. ";
    let long_suffix = " And this trailing explanation continues for many more characters well beyond one hundred and twenty monospace columns.";
    let long_en_body = format!("{long_prefix}Target keyword nebula sits right here.{long_suffix}");

    let long_ja_body = format!(
        "{}ここで検索対象の語彙である望遠鏡が登場します。{}",
        "日本語の非常に長い前置きの文章が続きます。".repeat(4),
        "さらに後続の解説文も長く続きます。".repeat(4)
    );

    let docs = vec![
        doc_from_markdown(
            "body-en.md",
            &format!("---\ntype: Concept\ntitle: Long EN\n---\n\n{long_en_body}\n"),
            None,
        ),
        doc_from_markdown(
            "body-ja.md",
            &format!("---\ntype: Concept\ntitle: Long JA\n---\n\n{long_ja_body}\n"),
            None,
        ),
        doc_from_markdown(
            "heading-match.md",
            "---\ntype: Concept\ntitle: Unrelated\n---\n\n## Constellation Guide\n\nOrdinary text without the keyword.\n",
            None,
        ),
        doc_from_markdown(
            "title-with-desc.md",
            "---\ntype: Concept\ntitle: Solstice\ndescription: Seasonal astronomical description fallback.\n---\n\nCompletely unrelated body text.\n",
            None,
        ),
        doc_from_markdown(
            "title-no-desc.md",
            "---\ntype: Concept\ntitle: Equinox Fallback Title\n---\n\nCompletely unrelated body text.\n",
            None,
        ),
        doc_from_markdown(
            "empty-body-title.md",
            "---\ntype: Concept\ntitle: Aphelion\ndescription: Empty-body concept fallback.\n---\n",
            None,
        ),
    ];

    let index = build_index_in_ram(&docs, &tokenizers).expect("build snippet index");

    // Long English body passage: single-line, <= 120 cols, contains match, has `...` elision.
    let en_hits = index.search("nebula", 5).expect("search nebula");
    assert_eq!(en_hits.len(), 1);
    assert_eq!(en_hits[0].path, "body-en.md");
    assert!(!en_hits[0].matched_spans.is_empty());
    assert!(en_hits[0].snippet.contains("nebula"));
    assert!(en_hits[0].snippet.contains("..."));
    assert!(!en_hits[0].snippet.contains('\n'));
    assert!(display_width(&en_hits[0].snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

    // Long Japanese body passage: single-line, <= 120 UAX #11 display cols, contains match, `...`.
    let ja_hits = index.search("望遠鏡", 5).expect("search 望遠鏡");
    assert_eq!(ja_hits.len(), 1);
    assert_eq!(ja_hits[0].path, "body-ja.md");
    assert!(!ja_hits[0].matched_spans.is_empty());
    assert!(ja_hits[0].snippet.contains("望遠鏡"));
    assert!(ja_hits[0].snippet.contains("..."));
    assert!(!ja_hits[0].snippet.contains('\n'));
    assert!(display_width(&ja_hits[0].snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS);

    // Heading match records MatchedField::Headings span and selects heading passage.
    let heading_hits = index
        .search("constellations", 5)
        .expect("search constellations");
    assert_eq!(heading_hits.len(), 1);
    assert_eq!(heading_hits[0].path, "heading-match.md");
    assert!(
        heading_hits[0]
            .matched_spans
            .iter()
            .any(|s| s.field == MatchedField::Headings)
    );
    assert_eq!(heading_hits[0].snippet, "Constellation Guide");

    // Title-only match with frontmatter `description`: empty matched_spans, falls back to description.
    let desc_hits = index.search("solstice", 5).expect("search solstice");
    assert_eq!(desc_hits.len(), 1);
    assert_eq!(desc_hits[0].path, "title-with-desc.md");
    assert!(desc_hits[0].matched_spans.is_empty());
    assert_eq!(
        desc_hits[0].snippet,
        "Seasonal astronomical description fallback."
    );

    // Title-only match without `description`: falls back to frontmatter `title`.
    let title_hits = index.search("equinox", 5).expect("search equinox");
    assert_eq!(title_hits.len(), 1);
    assert_eq!(title_hits[0].path, "title-no-desc.md");
    assert!(title_hits[0].matched_spans.is_empty());
    assert_eq!(title_hits[0].snippet, "Equinox Fallback Title");

    // Empty-body concept (zero passages) matches title and falls back to description.
    let empty_body_hits = index.search("aphelion", 5).expect("search aphelion");
    assert_eq!(empty_body_hits.len(), 1);
    assert_eq!(empty_body_hits[0].path, "empty-body-title.md");
    assert!(empty_body_hits[0].matched_spans.is_empty());
    assert_eq!(empty_body_hits[0].snippet, "Empty-body concept fallback.");
}

#[test]
fn freshness_comparison_and_metadata_json_detect_all_changes_and_corruption() {
    let t1 = UtcTimestamp::from_unix_secs_nanos(1_700_000_000, 123_456_789).expect("t1");
    let t2 = UtcTimestamp::from_unix_secs_nanos(1_700_000_001, 0).expect("t2");
    let pre_epoch = UtcTimestamp::from_unix_secs_nanos(-42, 500).expect("pre-epoch");

    let doc_a = doc_from_markdown(
        "a.md",
        "---\ntype: Concept\ntitle: A\n---\nBody A\n",
        Some(t1),
    );
    let doc_b = doc_from_markdown(
        "b.md",
        "---\ntype: Concept\ntitle: B\n---\nBody B\n",
        Some(pre_epoch),
    );
    let doc_c = doc_from_markdown("c.md", "---\ntype: Concept\ntitle: C\n---\nBody C\n", None);

    // Build metadata from unsorted input; verify deterministic ascending order and JSON round-trip.
    let meta = IndexMetadata::from_documents(&[doc_b.clone(), doc_a.clone()]);
    assert_eq!(meta.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(meta.tokenizer_signature, CURRENT_TOKENIZER_SIGNATURE);
    assert_eq!(meta.documents.len(), 2);
    assert_eq!(meta.documents[0].path, "a.md");
    assert_eq!(meta.documents[1].path, "b.md");

    let encoded = meta
        .to_json_bytes(Path::new("/tmp/idx"))
        .expect("encode metadata");
    assert!(encoded.ends_with(b"\n"));
    let decoded =
        IndexMetadata::from_json_bytes(&encoded, Path::new("/tmp/idx")).expect("decode metadata");
    assert_eq!(decoded, meta);

    // Up to date (independent of input slice order).
    assert_eq!(
        compare_freshness(&decoded, &[doc_a.clone(), doc_b.clone()]),
        IndexFreshness::UpToDate
    );
    assert!(compare_freshness(&decoded, &[doc_b.clone(), doc_a.clone()]).is_up_to_date());

    // Added concept.
    let added = compare_freshness(&decoded, &[doc_a.clone(), doc_b.clone(), doc_c.clone()]);
    assert!(added.is_stale());
    assert_eq!(
        added,
        IndexFreshness::Stale(StaleReason::DocumentsChanged {
            added: vec!["c.md".to_owned()],
            removed: vec![],
            modified: vec![],
        })
    );

    // Removed concept.
    let removed = compare_freshness(&decoded, std::slice::from_ref(&doc_a));
    assert_eq!(
        removed,
        IndexFreshness::Stale(StaleReason::DocumentsChanged {
            added: vec![],
            removed: vec!["b.md".to_owned()],
            modified: vec![],
        })
    );

    // Modified content (same mtime).
    let doc_a_new_content = doc_from_markdown(
        "a.md",
        "---\ntype: Concept\ntitle: A\n---\nBody A updated\n",
        Some(t1),
    );
    assert_eq!(
        compare_freshness(&decoded, &[doc_a_new_content, doc_b.clone()]),
        IndexFreshness::Stale(StaleReason::DocumentsChanged {
            added: vec![],
            removed: vec![],
            modified: vec!["a.md".to_owned()],
        })
    );

    // Modified mtime (same content).
    let doc_a_new_mtime = doc_from_markdown(
        "a.md",
        "---\ntype: Concept\ntitle: A\n---\nBody A\n",
        Some(t2),
    );
    assert_eq!(
        compare_freshness(&decoded, &[doc_a_new_mtime, doc_b.clone()]),
        IndexFreshness::Stale(StaleReason::DocumentsChanged {
            added: vec![],
            removed: vec![],
            modified: vec!["a.md".to_owned()],
        })
    );

    // Schema version mismatch.
    let old_schema = IndexMetadata {
        schema_version: INDEX_SCHEMA_VERSION + 1,
        ..decoded.clone()
    };
    assert_eq!(
        compare_freshness(&old_schema, &[doc_a.clone(), doc_b.clone()]),
        IndexFreshness::Stale(StaleReason::SchemaVersionMismatch {
            expected: INDEX_SCHEMA_VERSION,
            found: INDEX_SCHEMA_VERSION + 1,
        })
    );

    // Tokenizer signature mismatch.
    let old_tokenizer = IndexMetadata {
        tokenizer_signature: "vaporetto:old+en_stem:v0".to_owned(),
        ..decoded
    };
    assert_eq!(
        compare_freshness(&old_tokenizer, &[doc_a, doc_b]),
        IndexFreshness::Stale(StaleReason::TokenizerMismatch {
            expected: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
            found: "vaporetto:old+en_stem:v0".to_owned(),
        })
    );

    // Malformed metadata JSON cases never panic and return CorruptMetadata.
    let bad_payloads: [&[u8]; 12] = [
        b"{not json",
        b"[]",
        b"{}",
        b"{\"schema_version\":1,\"tokenizer_signature\":\"x\",\"documents\":[{\"path\":\"\",\"modified_time\":null,\"content_hash\":\"abc\"}]}",
        b"{\"schema_version\":1,\"tokenizer_signature\":\"x\",\"documents\":[{\"path\":\"a.md\",\"modified_time\":null,\"content_hash\":\"abc\"},{\"path\":\"a.md\",\"modified_time\":null,\"content_hash\":\"def\"}]}",
        b"{\"schema_version\":1,\"tokenizer_signature\":\"x\",\"documents\":[{\"path\":\"a.md\",\"modified_time\":{\"unix_seconds\":0,\"subsec_nanos\":1000000000},\"content_hash\":\"abc\"}]}",
        b"{\"schema_version\":1,\"tokenizer_signature\":\"x\",\"documents\":[{\"path\":\"a.md\",\"modified_time\":\"bad\",\"content_hash\":\"abc\"}]}",
        b"{\"schema_version\":2,\"tokenizer_signature\":\"x\",\"documents\":[]}",
        b"{\"schema_version\":2,\"tokenizer_signature\":\"x\",\"bundle_path\":\"\",\"built_at\":null,\"documents\":[]}",
        b"{\"schema_version\":2,\"tokenizer_signature\":\"x\",\"bundle_path\":123,\"built_at\":null,\"documents\":[]}",
        b"{\"schema_version\":2,\"tokenizer_signature\":\"x\",\"bundle_path\":\"/abs\",\"built_at\":\"2026-12-13\",\"documents\":[]}",
        b"{\"schema_version\":2,\"tokenizer_signature\":\"x\",\"bundle_path\":\"/abs\",\"built_at\":\"2026-02-29T00:00:00Z\",\"documents\":[]}",
    ];
    for payload in bad_payloads {
        let err = IndexMetadata::from_json_bytes(payload, Path::new("/tmp/idx"))
            .expect_err("corrupt metadata rejected");
        assert!(matches!(err, IndexError::CorruptMetadata { .. }));
        assert!(err.is_rebuildable());
    }

    // Legacy v1 metadata without `bundle_path` / `built_at` parses cleanly and triggers
    // `StaleReason::SchemaVersionMismatch` under `compare_freshness`.
    let legacy_v1 = br#"{"schema_version":1,"tokenizer_signature":"vaporetto:bccwj-suw_c1.0+en_stem:v1","documents":[]}"#;
    let parsed_v1 =
        IndexMetadata::from_json_bytes(legacy_v1, Path::new("/tmp/idx")).expect("parse v1 meta");
    assert_eq!(parsed_v1.schema_version, 1);
    assert_eq!(parsed_v1.bundle_path, None);
    assert_eq!(parsed_v1.built_at, None);
    assert_eq!(
        compare_freshness(&parsed_v1, &[]),
        IndexFreshness::Stale(StaleReason::SchemaVersionMismatch {
            expected: INDEX_SCHEMA_VERSION,
            found: 1,
        })
    );

    // Schema v2 context metadata round-trips `bundle_path` and `built_at`.
    assert_eq!(INDEX_SCHEMA_VERSION, 2);
    let built_ts =
        UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 20, 57, 49).expect("valid UTC instant");
    let ctx_meta = IndexMetadata::from_documents_with_context(
        &[],
        Some(Path::new("/abs/bundle")),
        Some(built_ts),
    );
    assert_eq!(ctx_meta.schema_version, 2);
    assert_eq!(ctx_meta.bundle_path.as_deref(), Some("/abs/bundle"));
    assert_eq!(ctx_meta.built_at.as_deref(), Some("2026-12-13T20:57:49Z"));
    let ctx_encoded = ctx_meta
        .to_json_bytes(Path::new("/tmp/idx"))
        .expect("encode ctx meta");
    let ctx_decoded =
        IndexMetadata::from_json_bytes(&ctx_encoded, Path::new("/tmp/idx")).expect("decode ctx");
    assert_eq!(ctx_decoded, ctx_meta);

    // Pure UTC RFC 3339 seconds formatting and validation edge cases.
    for (ts_str, expected) in [
        ("1970-01-01T00:00:00Z", "1970-01-01T00:00:00Z"),
        ("1969-12-31T23:59:59Z", "1969-12-31T23:59:59Z"),
        ("2000-02-29T12:34:56Z", "2000-02-29T12:34:56Z"),
        ("2024-02-29T23:59:59.999Z", "2024-02-29T23:59:59Z"),
        ("0000-01-01T00:00:00Z", "0000-01-01T00:00:00Z"),
        ("9999-12-31T23:59:59Z", "9999-12-31T23:59:59Z"),
        ("2026-12-13T09:00:00+09:00", "2026-12-13T00:00:00Z"),
    ] {
        let parsed = UtcTimestamp::parse(ts_str).expect("valid ts");
        let formatted = format_utc_rfc3339_seconds(parsed).expect("formattable");
        assert_eq!(formatted, expected);
        assert!(is_utc_rfc3339_seconds(&formatted));
    }
    assert!(!is_utc_rfc3339_seconds("2026-12-13T20:57:49z"));
    assert!(!is_utc_rfc3339_seconds("2026-12-13 20:57:49Z"));
    assert!(!is_utc_rfc3339_seconds("2026-12-13T20:57:49+00:00"));
    assert!(!is_utc_rfc3339_seconds("2026-12-13"));
    assert_eq!(
        format_utc_rfc3339_seconds(
            UtcTimestamp::from_unix_secs_nanos(i64::MAX, 0).expect("max secs")
        ),
        None
    );
    assert_eq!(
        format_utc_rfc3339_seconds(
            UtcTimestamp::from_unix_secs_nanos(i64::MIN, 0).expect("min secs")
        ),
        None
    );
}

#[test]
fn disk_index_build_read_only_search_and_stale_snapshot_work_end_to_end() {
    let temp = TestTempDir::new("disk-e2e");
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    // Empty existing directory reports Ok(None) (absent).
    assert!(
        read_index_metadata(temp.path())
            .expect("empty metadata read")
            .is_none()
    );
    assert!(
        open_index_with_tokenizers(temp.path(), &tokenizers)
            .expect("empty open")
            .is_none()
    );

    // Nonexistent directory reports Ok(None) on read/open.
    let missing = temp.path().join("does-not-exist");
    assert!(
        read_index_metadata(&missing)
            .expect("missing meta")
            .is_none()
    );
    assert!(
        open_index_with_tokenizers(&missing, &tokenizers)
            .expect("missing open")
            .is_none()
    );
    assert!(
        search_index(&missing, "query", 10)
            .expect("missing search")
            .is_none()
    );

    let t1 = UtcTimestamp::from_unix_secs_nanos(1_700_000_100, 0).expect("t1");
    let docs_v1 = vec![
        doc_from_markdown(
            "docs/intro.md",
            "---\ntype: Concept\ntitle: Introduction\ndescription: Original overview.\n---\n\nOriginal indexed passage mentioning lantern.\n",
            Some(t1),
        ),
        doc_from_markdown(
            "docs/ja.md",
            "---\ntype: Concept\ntitle: 設計方針\n---\n\n# 要件\n\n日本語の設計方針を説明する文書。\n",
            Some(t1),
        ),
    ];

    let built_meta =
        build_index_with_tokenizers(temp.path(), &docs_v1, &tokenizers).expect("build disk index");
    assert_eq!(built_meta.documents.len(), 2);

    // Building again into the same non-empty directory returns IndexAlreadyExists.
    let already_err = build_index_with_tokenizers(temp.path(), &docs_v1, &tokenizers)
        .expect_err("second build in non-empty dir fails");
    assert!(matches!(already_err, IndexError::IndexAlreadyExists { .. }));
    assert_eq!(already_err.path(), Some(temp.path()));

    // Snapshot directory entries before read-only search.
    let snapshot_entries = |dir: &Path| -> BTreeMap<String, u64> {
        let mut map = BTreeMap::new();
        for entry in fs::read_dir(dir).expect("read dir") {
            let entry = entry.expect("dir entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let len = entry.metadata().expect("meta").len();
            map.insert(name, len);
        }
        map
    };

    // Remove any writer lock files left by build so we can strictly verify read-only open creates
    // ZERO files (including `.tantivy-meta.lock`).
    for lock_name in [".tantivy-meta.lock", ".tantivy-writer.lock"] {
        let lock_path = temp.path().join(lock_name);
        if lock_path.exists() {
            fs::remove_file(&lock_path).expect("remove lock file after build");
        }
    }
    let before = snapshot_entries(temp.path());

    // Make the index directory read-only (`0o555`) to prove `open_index` and `search` perform
    // zero writes and never create `.tantivy-meta.lock`.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o555))
            .expect("chmod 0555 index dir");
    }

    let read_meta = read_index_metadata(temp.path())
        .expect("read metadata on read-only dir")
        .expect("metadata present");
    assert_eq!(read_meta, built_meta);
    assert!(compare_freshness(&read_meta, &docs_v1).is_up_to_date());

    let opened = open_index_with_tokenizers(temp.path(), &tokenizers)
        .expect("open read-only index")
        .expect("index present");
    assert_eq!(opened.path(), temp.path());
    assert_eq!(opened.doc_count(), 2);
    assert_eq!(opened.metadata(), &built_meta);
    assert_eq!(
        opened
            .schema()
            .indexed_field(SearchFieldKind::Title, SearchLanguage::English),
        IndexSchema::build().indexed_field(SearchFieldKind::Title, SearchLanguage::English)
    );

    let hits = opened
        .search("lantern", 10)
        .expect("search read-only index");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "docs/intro.md");
    assert_eq!(
        hits[0].snippet,
        "Original indexed passage mentioning lantern."
    );

    // Even when the current bundle changes (stale), searching the existing index reflects the
    // existing indexed passage cleanly without re-reading the bundle.
    let docs_v2 = vec![doc_from_markdown(
        "docs/intro.md",
        "---\ntype: Concept\ntitle: Introduction\n---\n\nChanged bundle passage without old word.\n",
        Some(t1),
    )];
    assert!(compare_freshness(opened.metadata(), &docs_v2).is_stale());
    let stale_hits = opened
        .search("lantern", 10)
        .expect("search stale index reflects existing index");
    assert_eq!(stale_hits, hits);

    let after = snapshot_entries(temp.path());
    assert_eq!(
        before, after,
        "read-only search must not create, modify, or delete any file in the index directory"
    );

    // Restore write perms before Drop (and test default convenience `build_index` / `open_index` /
    // `search_index` on a separate fresh temp dir).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755)).expect("restore perms");
    }

    let fresh = TestTempDir::new("convenience-api");
    let meta = build_index(fresh.path(), &docs_v1).expect("build_index convenience");
    assert_eq!(meta.documents.len(), 2);
    let conv_hits = search_index(fresh.path(), "設計方針", 5)
        .expect("search_index convenience")
        .expect("index exists");
    assert_eq!(conv_hits.len(), 1);
    assert_eq!(conv_hits[0].path, "docs/ja.md");
    assert!(
        open_index(fresh.path())
            .expect("open_index convenience")
            .is_some()
    );
}

#[test]
fn typed_errors_cover_unwritable_corrupt_incompatible_and_invalid_targets_without_panicking() {
    let temp = TestTempDir::new("errors");
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    // 1. Missing directory on build -> DirectoryNotFound.
    let missing = temp.path().join("no-such-dir");
    let err = build_index_with_tokenizers(&missing, &[], &tokenizers)
        .expect_err("missing dir build fails");
    assert!(matches!(err, IndexError::DirectoryNotFound { .. }));
    assert_eq!(err.path(), Some(missing.as_path()));
    assert!(!err.is_rebuildable());
    assert!(err.to_string().contains(&missing.display().to_string()));

    // 2. Regular file path -> NotADirectory on build, read_index_metadata, and open.
    let file_path = temp.path().join("not-a-dir");
    fs::write(&file_path, b"hello").expect("write regular file");
    for err in [
        build_index_with_tokenizers(&file_path, &[], &tokenizers).expect_err("build on file"),
        read_index_metadata(&file_path).expect_err("read metadata on file"),
        open_index_with_tokenizers(&file_path, &tokenizers).expect_err("open on file"),
    ] {
        assert!(matches!(err, IndexError::NotADirectory { .. }));
        assert_eq!(err.path(), Some(file_path.as_path()));
        assert!(!err.is_rebuildable());
    }

    // 3. Unwritable (`0o555`) and unreadable (`0o000`) directories -> IndexError::Io without
    // panicking (and never misclassified as Ok(None)).
    #[cfg(unix)]
    if !running_as_root() {
        use std::os::unix::fs::PermissionsExt;
        let locked = temp.path().join("unwritable");
        fs::create_dir(&locked).expect("create locked dir");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))
            .expect("chmod 0555 locked dir");
        let err = build_index_with_tokenizers(&locked, &[], &tokenizers)
            .expect_err("build on unwritable dir fails");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))
            .expect("restore locked dir");
        assert!(matches!(err, IndexError::Io { .. }), "got {err:?}");
        assert_eq!(err.path(), Some(locked.as_path()));
        assert!(err.source().is_some());
        assert!(!err.is_rebuildable());

        let unreadable = temp.path().join("unreadable");
        fs::create_dir(&unreadable).expect("create unreadable dir");
        let nested_in_unreadable = unreadable.join("child");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000))
            .expect("chmod 0000 unreadable dir");
        let open_unreadable = open_index_with_tokenizers(&unreadable, &tokenizers)
            .expect_err("open on unreadable dir fails with Io");
        let nested_open = open_index_with_tokenizers(&nested_in_unreadable, &tokenizers)
            .expect_err("open inside unreadable parent fails with Io rather than Ok(None)");
        let nested_build = build_index_with_tokenizers(&nested_in_unreadable, &[], &tokenizers)
            .expect_err("build inside unreadable parent fails with Io");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o755))
            .expect("restore unreadable dir");
        for io_err in [open_unreadable, nested_open, nested_build] {
            assert!(matches!(io_err, IndexError::Io { .. }), "got {io_err:?}");
            assert!(io_err.source().is_some());
            assert!(!io_err.is_rebuildable());
        }
    }

    // 4. Tantivy `meta.json` without `okfq-index-meta.json` -> CorruptMetadata.
    let missing_okfq_meta = temp.path().join("missing-okfq-meta");
    fs::create_dir(&missing_okfq_meta).expect("create dir");
    fs::write(missing_okfq_meta.join("meta.json"), b"{}").expect("write meta.json");
    let err = open_index_with_tokenizers(&missing_okfq_meta, &tokenizers)
        .expect_err("missing okfq metadata fails");
    assert!(matches!(err, IndexError::CorruptMetadata { .. }));
    assert!(err.is_rebuildable());

    // 5. `okfq-index-meta.json` without Tantivy `meta.json` -> CorruptMetadata.
    let orphan_meta = temp.path().join("orphan-meta");
    fs::create_dir(&orphan_meta).expect("create dir");
    let valid_meta = IndexMetadata::from_documents(&[])
        .to_json_bytes(&orphan_meta)
        .expect("serialize empty meta");
    fs::write(orphan_meta.join(INDEX_METADATA_FILENAME), &valid_meta).expect("write orphan meta");
    let err = open_index_with_tokenizers(&orphan_meta, &tokenizers)
        .expect_err("orphan okfq metadata fails");
    assert!(matches!(err, IndexError::CorruptMetadata { .. }));
    assert!(err.is_rebuildable());

    // 6. Corrupt `meta.json` alongside valid `okfq-index-meta.json` -> Tantivy error (rebuildable).
    let corrupt_tantivy = temp.path().join("corrupt-tantivy");
    fs::create_dir(&corrupt_tantivy).expect("create dir");
    fs::write(corrupt_tantivy.join("meta.json"), b"{corrupt json").expect("write bad meta.json");
    fs::write(corrupt_tantivy.join(INDEX_METADATA_FILENAME), &valid_meta).expect("write okfq meta");
    let err = open_index_with_tokenizers(&corrupt_tantivy, &tokenizers)
        .expect_err("corrupt tantivy meta.json fails");
    assert!(matches!(err, IndexError::Tantivy { .. }), "got {err:?}");
    assert!(err.source().is_some());
    assert!(err.is_rebuildable());

    // 7. Schema version mismatch on `open_index` -> IncompatibleSchema.
    let wrong_version_dir = temp.path().join("wrong-version");
    fs::create_dir(&wrong_version_dir).expect("create dir");
    build_index_with_tokenizers(&wrong_version_dir, &[], &tokenizers).expect("build base index");
    let future_meta = IndexMetadata {
        schema_version: INDEX_SCHEMA_VERSION + 99,
        tokenizer_signature: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
        bundle_path: None,
        built_at: None,
        documents: Vec::new(),
    };
    fs::write(
        wrong_version_dir.join(INDEX_METADATA_FILENAME),
        future_meta
            .to_json_bytes(&wrong_version_dir)
            .expect("serialize future meta"),
    )
    .expect("overwrite meta with future version");
    // `read_index_metadata` still parses it so pure `compare_freshness` reports Stale.
    let parsed_future = read_index_metadata(&wrong_version_dir)
        .expect("read future meta")
        .expect("meta present");
    assert_eq!(parsed_future.schema_version, INDEX_SCHEMA_VERSION + 99);
    assert!(matches!(
        compare_freshness(&parsed_future, &[]),
        IndexFreshness::Stale(StaleReason::SchemaVersionMismatch { .. })
    ));
    // `open_index` rejects it with IncompatibleSchema.
    let err = open_index_with_tokenizers(&wrong_version_dir, &tokenizers)
        .expect_err("incompatible schema version rejected");
    assert!(matches!(
        err,
        IndexError::IncompatibleSchema {
            found_version: Some(v),
            ..
        } if v == INDEX_SCHEMA_VERSION + 99
    ));
    assert!(err.is_rebuildable());

    // 8. Tokenizer signature mismatch on `open_index` -> IncompatibleSchema.
    let wrong_tok_meta = IndexMetadata {
        schema_version: INDEX_SCHEMA_VERSION,
        tokenizer_signature: "vaporetto:legacy".to_owned(),
        bundle_path: None,
        built_at: None,
        documents: Vec::new(),
    };
    fs::write(
        wrong_version_dir.join(INDEX_METADATA_FILENAME),
        wrong_tok_meta
            .to_json_bytes(&wrong_version_dir)
            .expect("serialize wrong tok meta"),
    )
    .expect("overwrite meta with legacy tokenizer signature");
    let err = open_index_with_tokenizers(&wrong_version_dir, &tokenizers)
        .expect_err("incompatible tokenizer signature rejected");
    assert!(matches!(err, IndexError::IncompatibleSchema { .. }));
    assert!(err.is_rebuildable());

    // 9. Foreign Tantivy schema alongside valid `okfq-index-meta.json` -> IncompatibleSchema.
    let foreign_dir = temp.path().join("foreign-schema");
    fs::create_dir(&foreign_dir).expect("create foreign dir");
    let mut foreign_builder = Schema::builder();
    foreign_builder.add_text_field("unrelated", TEXT | STORED);
    let foreign_index = Index::create_in_dir(&foreign_dir, foreign_builder.build())
        .expect("create foreign tantivy index");
    drop(foreign_index);
    fs::write(foreign_dir.join(INDEX_METADATA_FILENAME), &valid_meta)
        .expect("write okfq meta alongside foreign schema");
    let err = open_index_with_tokenizers(&foreign_dir, &tokenizers)
        .expect_err("foreign tantivy schema rejected");
    assert!(matches!(err, IndexError::IncompatibleSchema { .. }));
    assert!(err.is_rebuildable());

    // 10. Stored document with corrupt `passages_json` -> CorruptDocument on search without panic.
    let corrupt_doc_dir = temp.path().join("corrupt-doc");
    fs::create_dir(&corrupt_doc_dir).expect("create corrupt doc dir");
    let canonical_schema = IndexSchema::build();
    let corrupt_index = Index::create(
        tantivy::directory::MmapDirectory::open(&corrupt_doc_dir).expect("open mmap"),
        canonical_schema.schema().clone(),
        IndexSettings::default(),
    )
    .expect("create corrupt doc index");
    tokenizers.register_on(&corrupt_index);
    let mut writer = corrupt_index
        .writer_with_num_threads::<TantivyDocument>(1, 16 * 1024 * 1024)
        .expect("writer");
    let mut bad_doc = TantivyDocument::new();
    bad_doc.add_text(
        canonical_schema.indexed_field(SearchFieldKind::Body, SearchLanguage::English),
        "brokenpassage",
    );
    bad_doc.add_text(
        canonical_schema
            .schema()
            .get_field(PATH_FIELD_NAME)
            .expect("path field"),
        "broken.md",
    );
    bad_doc.add_text(
        canonical_schema
            .schema()
            .get_field(STORED_TITLE_FIELD_NAME)
            .expect("title field"),
        "Broken",
    );
    bad_doc.add_text(
        canonical_schema
            .schema()
            .get_field(STORED_HEADINGS_FIELD_NAME)
            .expect("headings field"),
        "",
    );
    bad_doc.add_text(
        canonical_schema
            .schema()
            .get_field(STORED_BODY_FIELD_NAME)
            .expect("body field"),
        "brokenpassage",
    );
    bad_doc.add_text(
        canonical_schema
            .schema()
            .get_field(STORED_PASSAGES_FIELD_NAME)
            .expect("passages field"),
        "{not valid json",
    );
    writer.add_document(bad_doc).expect("add bad doc");
    writer.commit().expect("commit bad doc");
    writer.wait_merging_threads().expect("wait merge");
    fs::write(corrupt_doc_dir.join(INDEX_METADATA_FILENAME), &valid_meta)
        .expect("write meta for corrupt doc");
    let opened_corrupt = open_index_with_tokenizers(&corrupt_doc_dir, &tokenizers)
        .expect("open corrupt doc index")
        .expect("index present");
    let err = opened_corrupt
        .search("brokenpassage", 5)
        .expect_err("corrupt passages_json fails cleanly");
    assert!(matches!(err, IndexError::CorruptDocument { .. }));
    assert!(err.is_rebuildable());

    // 11. Cover all remaining IndexError Display/source/path branches.
    let err_cases = [
        IndexError::TokenizerInit {
            tokenizer: JAPANESE_TOKENIZER_NAME,
            message: "bad model".to_owned(),
        },
        IndexError::IncompatibleSchema {
            path: PathBuf::from("/tmp/x"),
            expected_version: 1,
            found_version: None,
            detail: "missing field".to_owned(),
        },
        IndexError::CorruptDocument {
            path: PathBuf::from("/tmp/y"),
            detail: "missing path".to_owned(),
        },
        IndexError::Io {
            path: PathBuf::from("/tmp/z"),
            operation: "write index metadata",
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        },
    ];
    assert!(err_cases[0].path().is_none());
    assert!(!err_cases[0].is_rebuildable());
    assert!(err_cases[1].is_rebuildable());
    assert!(err_cases[2].is_rebuildable());
    assert!(!err_cases[3].is_rebuildable());
    assert!(err_cases[3].source().is_some());
    for err in &err_cases {
        assert!(!err.to_string().is_empty());
    }

    // Touch `IndexedDocumentMeta` directly to verify public struct fields.
    let entry = IndexedDocumentMeta {
        path: "example.md".to_owned(),
        modified_time: None,
        content_hash: "0".repeat(64),
    };
    assert_eq!(entry.path, "example.md");
}

fn snapshot_dir_files_and_mtimes(dir: &Path) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).expect("read index dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().expect("entry metadata");
        if meta.is_file() {
            let bytes = fs::read(entry.path()).expect("read index file");
            let mtime = meta.modified().expect("file mtime");
            out.insert(name, (bytes, mtime));
        }
    }
    out
}

#[test]
fn index_state_labels_and_directory_sync_and_open_or_build_distinguish_built_rebuilt_up_to_date() {
    assert_eq!(IndexState::Built.as_str(), "built");
    assert_eq!(IndexState::Rebuilt.as_str(), "rebuilt");
    assert_eq!(IndexState::UpToDate.as_str(), "up to date");
    assert_eq!(IndexState::Built.to_string(), "built");
    assert_eq!(IndexState::Rebuilt.to_string(), "rebuilt");
    assert_eq!(IndexState::UpToDate.to_string(), "up to date");
    assert!(IndexState::Built.was_written());
    assert!(IndexState::Rebuilt.was_written());
    assert!(!IndexState::UpToDate.was_written());

    let temp = TestTempDir::new("sync-and-open-or-build");
    let bundle_dir = temp.path().join("bundle");
    let cache_dir = temp.path().join("cache");
    fs::create_dir_all(&bundle_dir).expect("create bundle dir");
    let root = BundleRoot::new(&bundle_dir).expect("bundle root validates");
    let index_dir = IndexDirectory::new_in(&cache_dir, &root).expect("index dir resolves");
    let tokenizers = SearchTokenizers::new().expect("tokenizers init");

    let t1 = UtcTimestamp::parse("2026-06-01T00:00:00Z").expect("valid ts");
    let t2 = UtcTimestamp::parse("2026-06-02T00:00:00Z").expect("valid ts");
    let docs_v1 = vec![doc_from_markdown(
        "guide.md",
        "---\ntype: Concept\ntitle: Guide\n---\n\nInitial obsidian token.\n",
        Some(t1),
    )];
    let docs_v1_new_mtime = vec![doc_from_markdown(
        "guide.md",
        "---\ntype: Concept\ntitle: Guide\n---\n\nInitial obsidian token.\n",
        Some(t2),
    )];
    let docs_v2 = vec![doc_from_markdown(
        "guide.md",
        "---\ntype: Concept\ntitle: Guide\n---\n\nUpdated alabaster token.\n",
        Some(t2),
    )];

    // 1. `open_or_build_with_tokenizers` on empty cache builds fresh -> `Built`.
    let (idx1, state1) = index_dir
        .open_or_build_with_tokenizers(&docs_v1, &tokenizers)
        .expect("initial auto-build succeeds");
    assert_eq!(state1, IndexState::Built);
    let hits1 = idx1.search("obsidian", 5).expect("search v1");
    assert_eq!(hits1.len(), 1);
    assert_eq!(hits1[0].path, "guide.md");
    let fp_after_build = snapshot_dir_files_and_mtimes(index_dir.path());

    // 2. Repeat with identical docs -> `UpToDate`, zero writes (files & mtimes untouched).
    let (idx2, state2) = index_dir
        .open_or_build_with_tokenizers(&docs_v1, &tokenizers)
        .expect("up-to-date open succeeds");
    assert_eq!(state2, IndexState::UpToDate);
    assert_eq!(
        idx2.search("obsidian", 5).expect("search v1 again").len(),
        1
    );
    assert_eq!(
        snapshot_dir_files_and_mtimes(index_dir.path()),
        fp_after_build
    );

    // 3. `sync` on unchanged docs without `--force` -> `UpToDate`, zero writes; with `--force` -> `Rebuilt`.
    let (meta_noop, sync_noop) = index_dir.sync(&docs_v1, false).expect("sync noop");
    assert_eq!(sync_noop, IndexState::UpToDate);
    assert_eq!(meta_noop.documents.len(), 1);
    assert_eq!(
        snapshot_dir_files_and_mtimes(index_dir.path()),
        fp_after_build
    );

    let (_meta_force, sync_force) = index_dir.sync(&docs_v1, true).expect("sync force");
    assert_eq!(sync_force, IndexState::Rebuilt);

    // 4. `open_or_build_with_tokenizers` detects mtime-only staleness -> `Rebuilt`.
    let (_idx_mtime, state_mtime) = index_dir
        .open_or_build_with_tokenizers(&docs_v1_new_mtime, &tokenizers)
        .expect("mtime staleness rebuilds");
    assert_eq!(state_mtime, IndexState::Rebuilt);

    // 5. `open_or_build_with_tokenizers` detects content change -> `Rebuilt` and reflects new content.
    let (idx_v2, state_v2) = index_dir
        .open_or_build_with_tokenizers(&docs_v2, &tokenizers)
        .expect("content change rebuilds");
    assert_eq!(state_v2, IndexState::Rebuilt);
    assert!(
        idx_v2
            .search("obsidian", 5)
            .expect("old token gone")
            .is_empty()
    );
    let hits_v2 = idx_v2.search("alabaster", 5).expect("new token found");
    assert_eq!(hits_v2.len(), 1);
    assert_eq!(hits_v2[0].path, "guide.md");

    // 6. Corrupt `okfq-index-meta.json`, incompatible schema, and corrupt Tantivy `meta.json`
    //    all auto-rebuild as `Rebuilt` via `open_or_build`.
    fs::write(index_dir.path().join(INDEX_METADATA_FILENAME), b"{broken").expect("corrupt meta");
    let (idx_repaired_meta, state_repaired_meta) = index_dir
        .open_or_build_with_tokenizers(&docs_v2, &tokenizers)
        .expect("corrupt metadata rebuilds");
    assert_eq!(state_repaired_meta, IndexState::Rebuilt);
    assert_eq!(
        idx_repaired_meta
            .search("alabaster", 5)
            .expect("search")
            .len(),
        1
    );

    fs::write(
        index_dir.path().join(INDEX_METADATA_FILENAME),
        b"{\"schema_version\":999,\"tokenizer_signature\":\"other\",\"documents\":[]}\n",
    )
    .expect("incompatible meta");
    let (_idx_incompat, state_incompat) = index_dir
        .open_or_build_with_tokenizers(&docs_v2, &tokenizers)
        .expect("incompatible schema rebuilds");
    assert_eq!(state_incompat, IndexState::Rebuilt);

    fs::write(index_dir.path().join("meta.json"), b"not tantivy json")
        .expect("corrupt tantivy meta.json");
    let (idx_repaired_tantivy, state_repaired_tantivy) = index_dir
        .open_or_build(&docs_v2)
        .expect("corrupt tantivy meta.json rebuilds");
    assert_eq!(state_repaired_tantivy, IndexState::Rebuilt);
    assert_eq!(
        idx_repaired_tantivy
            .search("alabaster", 5)
            .expect("search")
            .len(),
        1
    );

    // 7. `sync` with `--force` on an empty cache reports `Built` (no prior index existed).
    let fresh_cache = temp.path().join("fresh-cache");
    let fresh_index_dir =
        IndexDirectory::new_in(&fresh_cache, &root).expect("fresh index dir resolves");
    let (meta_fresh_force, state_fresh_force) = fresh_index_dir
        .sync(&docs_v2, true)
        .expect("force on empty cache succeeds");
    assert_eq!(state_fresh_force, IndexState::Built);
    assert_eq!(meta_fresh_force.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(
        meta_fresh_force.bundle_path.as_deref(),
        Some(root.canonical_path().to_string_lossy().as_ref())
    );
    assert!(
        meta_fresh_force
            .built_at
            .as_deref()
            .is_some_and(is_utc_rfc3339_seconds)
    );

    // 8. Legacy v1 index on disk is rebuilt automatically by both `sync` and `open_or_build`.
    let legacy_v1_payload = format!(
        "{{\"schema_version\":1,\"tokenizer_signature\":\"{CURRENT_TOKENIZER_SIGNATURE}\",\"documents\":[{{\"path\":\"guide.md\",\"modified_time\":{{\"unix_seconds\":{},\"subsec_nanos\":0}},\"content_hash\":\"{}\"}}]}}\n",
        t2.unix_seconds(),
        docs_v2[0].content_hash
    );
    fs::write(
        fresh_index_dir.path().join(INDEX_METADATA_FILENAME),
        &legacy_v1_payload,
    )
    .expect("write legacy v1 metadata");
    let (rebuilt_meta, rebuilt_state) = fresh_index_dir
        .sync_at(&docs_v2, false, t2)
        .expect("sync rebuilds v1");
    assert_eq!(rebuilt_state, IndexState::Rebuilt);
    assert_eq!(rebuilt_meta.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(
        rebuilt_meta.built_at.as_deref(),
        Some("2026-06-02T00:00:00Z")
    );

    fs::write(
        fresh_index_dir.path().join(INDEX_METADATA_FILENAME),
        &legacy_v1_payload,
    )
    .expect("rewrite legacy v1 metadata");
    let (_idx_from_v1, search_v1_state) = fresh_index_dir
        .open_or_build_with_tokenizers_at(&docs_v2, &tokenizers, t2)
        .expect("open_or_build rebuilds v1");
    assert_eq!(search_v1_state, IndexState::Rebuilt);
}

#[test]
fn index_cache_lists_orders_and_prunes_missing_corrupt_and_legacy_entries_safely() {
    let temp = TestTempDir::new("index-cache-unit");
    let cache_root = temp.path().join("cache");
    let bundle_z = temp.path().join("z-bundle");
    let bundle_a = temp.path().join("a-bundle");
    fs::create_dir_all(&bundle_a).expect("create bundle_a");
    fs::create_dir_all(&bundle_z).expect("create bundle_z");

    // Empty cache does not create directories on disk.
    let cache = IndexCache::new_in(&cache_root).expect("cache resolves read-only");
    assert_eq!(cache.cache_dir(), cache_root.as_path());
    assert_eq!(cache.index_root(), cache_root.join("index").as_path());
    assert!(cache.list_indexes().expect("list empty").is_empty());
    let empty_prune = cache.prune_indexes().expect("prune empty");
    assert!(empty_prune.pruned.is_empty());
    assert!(empty_prune.kept.is_empty());
    assert!(!cache_root.exists());

    // Build indexes for both bundles with deterministic timestamps.
    let root_a = BundleRoot::new(&bundle_a).expect("root_a");
    let root_z = BundleRoot::new(&bundle_z).expect("root_z");
    let dir_a = IndexDirectory::new_in(&cache_root, &root_a).expect("dir_a");
    let dir_z = IndexDirectory::new_in(&cache_root, &root_z).expect("dir_z");
    let tokenizers = SearchTokenizers::new().expect("tokenizers");
    let ts_a = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 1, 2, 3).expect("ts_a");
    let ts_z = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 4, 5, 6).expect("ts_z");
    let docs_a = vec![
        doc_from_markdown("a.md", "---\ntype: Concept\ntitle: A\n---\nAlpha\n", None),
        doc_from_markdown("b.md", "---\ntype: Concept\ntitle: B\n---\nBeta\n", None),
    ];
    let docs_z = vec![doc_from_markdown(
        "z.md",
        "---\ntype: Concept\ntitle: Z\n---\nZeta\n",
        None,
    )];
    dir_z
        .build_with_tokenizers_at(&docs_z, &tokenizers, ts_z)
        .expect("build z");
    dir_a
        .build_with_tokenizers_at(&docs_a, &tokenizers, ts_a)
        .expect("build a");

    // Add stray file (ignored), corrupt index dir, and legacy v1 index dir.
    fs::write(cache.index_root().join(".DS_Store"), b"ignored").expect("write stray file");
    let corrupt_dir = cache.index_root().join("0000corrupt00000");
    fs::create_dir_all(&corrupt_dir).expect("create corrupt dir");
    fs::write(corrupt_dir.join(INDEX_METADATA_FILENAME), b"not json").expect("write corrupt");

    let legacy_dir = cache.index_root().join("1111legacy111111");
    fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    build_index_with_tokenizers(&legacy_dir, &docs_z, &tokenizers).expect("build raw base");
    let legacy_v1 = format!(
        "{{\"schema_version\":1,\"tokenizer_signature\":\"{CURRENT_TOKENIZER_SIGNATURE}\",\"documents\":[{{\"path\":\"z.md\",\"modified_time\":null,\"content_hash\":\"{}\"}}]}}\n",
        docs_z[0].content_hash
    );
    fs::write(legacy_dir.join(INDEX_METADATA_FILENAME), legacy_v1).expect("write v1");

    let listed = cache.list_indexes().expect("list populated");
    assert_eq!(
        listed,
        vec![
            CachedIndexEntry {
                bundle: Some(root_a.canonical_path().to_string_lossy().into_owned()),
                bundle_key: dir_a.bundle_key().to_owned(),
                built_at: Some("2026-12-13T01:02:03Z".to_owned()),
                concepts: Some(2),
            },
            CachedIndexEntry {
                bundle: Some(root_z.canonical_path().to_string_lossy().into_owned()),
                bundle_key: dir_z.bundle_key().to_owned(),
                built_at: Some("2026-12-13T04:05:06Z".to_owned()),
                concepts: Some(1),
            },
            CachedIndexEntry {
                bundle: None,
                bundle_key: "0000corrupt00000".to_owned(),
                built_at: None,
                concepts: None,
            },
            CachedIndexEntry {
                bundle: None,
                bundle_key: "1111legacy111111".to_owned(),
                built_at: None,
                concepts: Some(1),
            },
        ]
    );

    // Remove `bundle_z`, snapshot kept `dir_a` files & mtimes, and prune.
    let kept_before = snapshot_dir_files_and_mtimes(dir_a.path());
    fs::remove_dir_all(&bundle_z).expect("remove bundle_z");
    let report = cache.prune_indexes().expect("prune succeeds");
    assert_eq!(report.kept.len(), 1);
    assert_eq!(report.kept[0].bundle_key, dir_a.bundle_key());
    assert_eq!(
        report
            .pruned
            .iter()
            .map(|e| e.bundle_key.as_str())
            .collect::<Vec<_>>(),
        vec![dir_z.bundle_key(), "0000corrupt00000", "1111legacy111111"]
    );
    assert!(!dir_z.path().exists());
    assert!(!corrupt_dir.exists());
    assert!(!legacy_dir.exists());
    assert_eq!(snapshot_dir_files_and_mtimes(dir_a.path()), kept_before);

    // Invalid cache root rejection matches IndexDirectory.
    assert!(matches!(
        IndexCache::new_in("relative/cache"),
        Err(IndexError::BoundaryViolation {
            reason: IndexPathRejection::InvalidCacheRoot,
            ..
        })
    ));
}

#[test]
fn search_populates_marked_snippets_field_matches_and_explain_query() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");
    let docs = vec![
        doc_from_markdown(
            "en/tables.md",
            "---\ntype: Concept\ntitle: Table Layout [v1]\n---\n\n# Table Formatting\n\nEach table aligns [cells] consistently.\n",
            None,
        ),
        doc_from_markdown(
            "ja/search.md",
            "---\ntype: Concept\ntitle: 全文検索\ndescription: 概要説明\n---\n\n# 検索エンジン\n\n日本語の全文検索で概念を検索する。\n",
            None,
        ),
        doc_from_markdown(
            "title-only-no-desc.md",
            "---\ntype: Concept\ntitle: Quartz [Guide]\n---\n\nUnrelated prose.\n",
            None,
        ),
        doc_from_markdown(
            "title-only-with-desc.md",
            "---\ntype: Concept\ntitle: Quartz Summary\ndescription: Description with [brackets].\n---\n\nUnrelated prose.\n",
            None,
        ),
    ];
    let doc_by_path: BTreeMap<&str, &SearchDocument> =
        docs.iter().map(|doc| (doc.path.as_str(), doc)).collect();

    let index = build_index_in_ram(&docs, &tokenizers).expect("build ram index");

    // 1. Stemmed English match (`tables` -> `table`/`Table`) produces matches across title,
    //    headings, and body with exact byte offsets into each stored field, unmarked `snippet`,
    //    and marked `marked_snippet` with literal `[` / `]` escaped.
    let en_hits = index.search("tables", 10).expect("search tables");
    assert_eq!(en_hits.len(), 1);
    let en_hit = &en_hits[0];
    assert_eq!(en_hit.path, "en/tables.md");
    assert_eq!(en_hit.snippet, "Table Formatting");
    assert_eq!(en_hit.marked_snippet, "[[Table]] Formatting");
    assert_eq!(
        strip_snippet_markers(&en_hit.marked_snippet),
        en_hit.snippet
    );

    let en_doc = doc_by_path["en/tables.md"];
    assert_eq!(
        en_hit.matches,
        vec![
            SearchMatch {
                field: SearchFieldKind::Title,
                start: 0,
                end: "Table".len(),
                term: "Table".to_owned(),
            },
            SearchMatch {
                field: SearchFieldKind::Headings,
                start: 0,
                end: "Table".len(),
                term: "Table".to_owned(),
            },
            SearchMatch {
                field: SearchFieldKind::Body,
                start: 0,
                end: "Table".len(),
                term: "Table".to_owned(),
            },
            SearchMatch {
                field: SearchFieldKind::Body,
                start: en_doc.body.find("table").expect("body table"),
                end: en_doc.body.find("table").expect("body table") + "table".len(),
                term: "table".to_owned(),
            },
        ]
    );
    for m in &en_hit.matches {
        assert_eq!(
            en_doc.field_text(m.field).get(m.start..m.end),
            Some(m.term.as_str()),
            "match offset must slice exact term bytes: {m:?}"
        );
    }

    // Body passage containing literal `[cells]` escapes brackets and wraps `[[aligns]]`.
    let align_hits = index.search("aligns", 10).expect("search aligns");
    assert_eq!(align_hits.len(), 1);
    assert_eq!(
        align_hits[0].snippet,
        "Each table aligns [cells] consistently."
    );
    assert_eq!(
        align_hits[0].marked_snippet,
        "Each table [[aligns]] [\\[cells[\\]] consistently."
    );
    assert_eq!(
        strip_snippet_markers(&align_hits[0].marked_snippet),
        align_hits[0].snippet
    );

    // 2. Japanese multi-term query (`全文 検索`) merges touching matched tokens (`全文` + `検索`)
    //    into `[[全文検索]]` and reports exact UTF-8 byte offsets for every matched token across
    //    title, headings, and body.
    let ja_hits = index.search("全文 検索", 10).expect("search 全文 検索");
    assert_eq!(ja_hits.len(), 1);
    let ja_hit = &ja_hits[0];
    assert_eq!(ja_hit.path, "ja/search.md");
    assert_eq!(ja_hit.snippet, "日本語の全文検索で概念を検索する。");
    assert_eq!(
        ja_hit.marked_snippet,
        "日本語の[[全文検索]]で概念を[[検索]]する。"
    );
    assert_eq!(
        strip_snippet_markers(&ja_hit.marked_snippet),
        ja_hit.snippet
    );
    let ja_doc = doc_by_path["ja/search.md"];
    assert!(!ja_hit.matches.is_empty());
    assert!(
        ja_hit
            .matches
            .iter()
            .any(|m| m.field == SearchFieldKind::Title && m.term == "全文")
    );
    assert!(
        ja_hit
            .matches
            .iter()
            .any(|m| m.field == SearchFieldKind::Headings && m.term == "検索")
    );
    assert!(
        ja_hit
            .matches
            .iter()
            .any(|m| m.field == SearchFieldKind::Body && m.term == "検索")
    );
    for m in &ja_hit.matches {
        assert_eq!(
            ja_doc.field_text(m.field).get(m.start..m.end),
            Some(m.term.as_str()),
            "Japanese match offset must slice exact UTF-8 bytes: {m:?}"
        );
    }

    // 3. Title-only fallbacks: `title` fallback wraps matched title term and escapes `[` / `]`;
    //    `description` fallback escapes `[` / `]` without wrapping match markers.
    let quartz_hits = index.search("quartz", 10).expect("search quartz");
    assert_eq!(quartz_hits.len(), 2);
    let no_desc = quartz_hits
        .iter()
        .find(|h| h.path == "title-only-no-desc.md")
        .expect("no-desc hit");
    assert_eq!(no_desc.snippet, "Quartz [Guide]");
    assert_eq!(no_desc.marked_snippet, "[[Quartz]] [\\[Guide[\\]]");
    assert!(no_desc.matched_spans.is_empty());
    assert_eq!(
        no_desc.matches,
        vec![SearchMatch {
            field: SearchFieldKind::Title,
            start: 0,
            end: "Quartz".len(),
            term: "Quartz".to_owned(),
        }]
    );

    let with_desc = quartz_hits
        .iter()
        .find(|h| h.path == "title-only-with-desc.md")
        .expect("with-desc hit");
    assert_eq!(with_desc.snippet, "Description with [brackets].");
    assert_eq!(
        with_desc.marked_snippet,
        "Description with [\\[brackets[\\]]."
    );
    assert!(with_desc.matched_spans.is_empty());
    assert_eq!(with_desc.matches.len(), 1);
    assert_eq!(with_desc.matches[0].field, SearchFieldKind::Title);

    // 4. `explain_query` reports deduplicated Japanese & English tokens with distinct-concept
    //    hit counts across all three indexed fields (a concept matching in title + heading + body
    //    counts once, not three times), surfacing context-independent CJK bigram tokenization.
    assert_eq!(
        index.explain_query("全文 検索").expect("explain ja spaced"),
        QueryExplanation {
            japanese: vec![
                TokenHitCount {
                    token: "全文".to_owned(),
                    hits: 1,
                },
                TokenHitCount {
                    token: "検索".to_owned(),
                    hits: 1,
                },
            ],
            english: vec![
                TokenHitCount {
                    token: "全文".to_owned(),
                    hits: 0,
                },
                TokenHitCount {
                    token: "検索".to_owned(),
                    hits: 0,
                },
            ],
        }
    );
    assert_eq!(
        index
            .explain_query("全文検索")
            .expect("explain ja compound"),
        QueryExplanation {
            japanese: vec![
                TokenHitCount {
                    token: "全文".to_owned(),
                    hits: 1,
                },
                TokenHitCount {
                    token: "文検".to_owned(),
                    hits: 1,
                },
                TokenHitCount {
                    token: "検索".to_owned(),
                    hits: 1,
                },
            ],
            english: vec![TokenHitCount {
                token: "全文検索".to_owned(),
                hits: 1,
            }],
        }
    );
    assert_eq!(
        index.explain_query("tables").expect("explain en"),
        QueryExplanation {
            japanese: vec![TokenHitCount {
                token: "tables".to_owned(),
                hits: 0,
            }],
            english: vec![TokenHitCount {
                token: "tabl".to_owned(),
                hits: 1,
            }],
        }
    );
    assert_eq!(
        index.explain_query("quartz").expect("explain multi-doc"),
        QueryExplanation {
            japanese: vec![TokenHitCount {
                token: "quartz".to_owned(),
                hits: 2,
            }],
            english: vec![TokenHitCount {
                token: "quartz".to_owned(),
                hits: 2,
            }],
        }
    );
    assert_eq!(
        index.explain_query("missingtoken").expect("explain zero"),
        QueryExplanation {
            japanese: vec![TokenHitCount {
                token: "missingtoken".to_owned(),
                hits: 0,
            }],
            english: vec![TokenHitCount {
                token: "missingtoken".to_owned(),
                hits: 0,
            }],
        }
    );
    assert_eq!(
        index.explain_query("!!! --- ???").expect("explain punct"),
        QueryExplanation {
            japanese: Vec::new(),
            english: Vec::new(),
        }
    );
    assert_eq!(
        index
            .explain_query("the and of")
            .expect("explain stopwords"),
        QueryExplanation {
            japanese: Vec::new(),
            english: Vec::new(),
        }
    );
}

#[test]
fn japanese_verbatim_substrings_match_all_tokens_rank_compounds_and_rebuild_legacy_signature() {
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    let docs = vec![
        doc_from_markdown(
            "concepts/search-index.md",
            "---\ntype: Concept\ntitle: 検索インデックス\n---\n\n検索インデックスは概念を索引化する。全文検索では第12章と2026年と〳〵を扱う。図書館長やデータ構造論、BM25検索、多くの人々、期待値を調べる。\n",
            None,
        ),
        doc_from_markdown(
            "concepts/fragment-only.md",
            "---\ntype: Concept\ntitle: 全文の記録\n---\n\n全文だけを含む別の概念で、ほかの語は含まない。\n",
            None,
        ),
        doc_from_markdown(
            "concepts/verify-only.md",
            "---\ntype: Concept\ntitle: 検証と索引\n---\n\n検証と索引だけを扱う概念。\n",
            None,
        ),
    ];

    let index = build_index_in_ram(&docs, &tokenizers).expect("build ram index");

    // Issue #268 verbatim example: every Japanese query token matches `concepts/search-index.md`
    // and the full compound highlights `[[全文検索]]` while outranking the fragment-only concept.
    let compound_explain = index.explain_query("全文検索").expect("explain 全文検索");
    assert_eq!(
        compound_explain.japanese,
        vec![
            TokenHitCount {
                token: "全文".to_owned(),
                hits: 2,
            },
            TokenHitCount {
                token: "文検".to_owned(),
                hits: 1,
            },
            TokenHitCount {
                token: "検索".to_owned(),
                hits: 1,
            },
        ]
    );
    let compound_hits = index.search("全文検索", 10).expect("search 全文検索");
    let compound_paths: Vec<&str> = compound_hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        compound_paths,
        vec!["concepts/search-index.md", "concepts/fragment-only.md"]
    );
    assert!(compound_hits[0].score > compound_hits[1].score);
    assert!(compound_hits[0].marked_snippet.contains("[[全文検索]]"));
    assert!(compound_hits[0].marked_snippet.contains("[[検索]]"));

    // Every verbatim Japanese CJK substring (1-char, 2-char, 3-char, 4-char, katakana, hiragana,
    // kanji+okurigana, iteration/repeat marks including `〳`/`〳〵`, and queries whose non-CJK runs
    // align with complete runs such as `第12章`, `2026年`, `BM25検索`) yields nonzero hits for every
    // emitted `tokens(ja)` token.
    for verbatim_query in [
        "検",
        "値",
        "〳",
        "〳〵",
        "検索",
        "全文",
        "図書館",
        "全文検索",
        "全文検索では",
        "第12章",
        "2026年",
        "インデックス",
        "データ",
        "データ構造論",
        "調べる",
        "人々",
        "BM25検索",
    ] {
        let explanation = index
            .explain_query(verbatim_query)
            .expect("explain verbatim query");
        assert!(
            !explanation.japanese.is_empty(),
            "expected Japanese tokens for {verbatim_query:?}"
        );
        for entry in &explanation.japanese {
            assert!(
                entry.hits >= 1,
                "verbatim query {verbatim_query:?} produced zero-hit token {entry:?}"
            );
        }
        let hits = index.search(verbatim_query, 10).expect("search verbatim");
        assert!(
            hits.iter().any(|h| h.path == "concepts/search-index.md"),
            "expected concepts/search-index.md to match verbatim query {verbatim_query:?}"
        );
    }

    // Documented non-CJK whole-word boundary: queries that split a multi-character number mid-run
    // (`第1` inside `第12章`, `26年` inside `2026年`) match their Japanese CJK token (`第`, `年`)
    // while the partial non-CJK token (`1`, `26`) does not match the longer whole-word token
    // (`12`, `2026`).
    assert_eq!(
        index.explain_query("第1").expect("explain 第1").japanese,
        vec![
            TokenHitCount {
                token: "第".to_owned(),
                hits: 1,
            },
            TokenHitCount {
                token: "1".to_owned(),
                hits: 0,
            },
        ]
    );
    assert_eq!(
        index.explain_query("26年").expect("explain 26年").japanese,
        vec![
            TokenHitCount {
                token: "26".to_owned(),
                hits: 0,
            },
            TokenHitCount {
                token: "年".to_owned(),
                hits: 1,
            },
        ]
    );

    // Supplementary Japanese CJK ranges: Kana Extended-B (`U+1AFF0`..`U+1AFF1`), CJK Unified
    // Ideographs Extension J (`U+323B0`..`U+323B1`), Kanbun (`U+3192`..`U+3193`), and CJK
    // Compatibility Ideographs Supplement (`U+2F800`..`U+2F801`) match single-character and
    // bigram verbatim queries inside multi-character runs.
    let ext_docs = vec![doc_from_markdown(
        "concepts/cjk-extensions.md",
        "---\ntype: Concept\ntitle: CJK Extensions\n---\n\n\u{1AFF0}\u{1AFF1}と\u{323B0}\u{323B1}と\u{3192}\u{3193}と\u{2F800}\u{2F801}。\n",
        None,
    )];
    let ext_index = build_index_in_ram(&ext_docs, &tokenizers).expect("build ext ram index");
    for ext_query in [
        "\u{1AFF0}",
        "\u{1AFF0}\u{1AFF1}",
        "\u{323B0}",
        "\u{323B0}\u{323B1}",
        "\u{3192}",
        "\u{3192}\u{3193}",
        "\u{2F800}",
        "\u{2F800}\u{2F801}",
    ] {
        let explanation = ext_index
            .explain_query(ext_query)
            .expect("explain extended CJK query");
        assert_eq!(
            explanation.japanese,
            vec![TokenHitCount {
                token: ext_query.to_owned(),
                hits: 1,
            }],
            "expected nonzero hit for extended CJK query {ext_query:?}"
        );
        let hits = ext_index
            .search(ext_query, 10)
            .expect("search extended CJK query");
        assert_eq!(hits.len(), 1, "expected 1 hit for {ext_query:?}");
        assert_eq!(hits[0].path, "concepts/cjk-extensions.md");
    }

    // Legacy schema-v2 metadata with the prior Vaporetto tokenizer signature is treated as stale
    // (`TokenizerMismatch`) and automatically rebuilt while keeping `INDEX_SCHEMA_VERSION == 2`.
    let temp = TestTempDir::new("legacy-tokenizer-rebuild");
    let bundle_dir = temp.path().join("bundle");
    fs::create_dir_all(&bundle_dir).expect("create bundle dir");
    let cache_root = temp.path().join("cache");
    let root = BundleRoot::new(&bundle_dir).expect("bundle root");
    let idx_dir = IndexDirectory::new_in(&cache_root, &root).expect("index dir");
    let built_meta = idx_dir
        .build_with_tokenizers(&docs, &tokenizers)
        .expect("build initial index");
    assert_eq!(built_meta.schema_version, 2);
    assert_eq!(built_meta.tokenizer_signature, CURRENT_TOKENIZER_SIGNATURE);

    let legacy_meta = IndexMetadata {
        tokenizer_signature: "vaporetto:bccwj-suw_c1.0+en_stem:v1".to_owned(),
        ..built_meta.clone()
    };
    assert_eq!(
        compare_freshness(&legacy_meta, &docs),
        IndexFreshness::Stale(StaleReason::TokenizerMismatch {
            expected: CURRENT_TOKENIZER_SIGNATURE.to_owned(),
            found: "vaporetto:bccwj-suw_c1.0+en_stem:v1".to_owned(),
        })
    );
    let legacy_bytes = legacy_meta
        .to_json_bytes(idx_dir.path())
        .expect("encode legacy meta");
    fs::write(idx_dir.path().join(INDEX_METADATA_FILENAME), legacy_bytes)
        .expect("write legacy meta");

    let open_err = idx_dir
        .open_with_tokenizers(&tokenizers)
        .expect_err("open rejects legacy tokenizer signature");
    assert!(matches!(open_err, IndexError::IncompatibleSchema { .. }));
    assert!(open_err.is_rebuildable());

    let (rebuilt_index, state) = idx_dir
        .open_or_build_with_tokenizers(&docs, &tokenizers)
        .expect("auto-rebuild from legacy tokenizer signature");
    assert_eq!(state, IndexState::Rebuilt);
    assert_eq!(rebuilt_index.metadata().schema_version, 2);
    assert_eq!(
        rebuilt_index.metadata().tokenizer_signature,
        CURRENT_TOKENIZER_SIGNATURE
    );
}
