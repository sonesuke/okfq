use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Default)]
pub struct DocsCounts {
    pub markdown: usize,
    pub concepts: usize,
    pub behaviors: usize,
    pub types: BTreeMap<String, usize>,
    pub tagged_types: BTreeMap<String, usize>,
}

// Share only the input loader and YAML parser with the CLI. Tally the repository's
// concepts directly, without calling any command's query or reporting code.
pub static DOCS: LazyLock<DocsCounts> = LazyLock::new(|| {
    let root = okfq::BundleRoot::new(concat!(env!("CARGO_MANIFEST_DIR"), "/docs")).unwrap();
    let bundle = okfq::load_bundle(&root).unwrap();
    let mut counts = DocsCounts::default();
    for (path, content) in bundle.markdown_files() {
        counts.markdown += 1;
        if okfq::is_reserved_filename(path) {
            continue;
        }
        let Some((fields, _)) = okfq::parse_frontmatter(content).unwrap() else {
            continue;
        };
        let Some(kind) = fields.get_non_empty_str("type") else {
            continue;
        };
        counts.concepts += 1;
        counts.behaviors += usize::from(path.starts_with("behaviors/"));
        *counts.types.entry(kind.to_owned()).or_default() += 1;
        if let Some(okfq::YamlValue::Sequence(tags)) = fields.get("tags")
            && tags
                .iter()
                .any(|tag| matches!(tag, okfq::YamlValue::String(s) if s == "okfq"))
        {
            *counts.tagged_types.entry(kind.to_owned()).or_default() += 1;
        }
    }
    counts
});
