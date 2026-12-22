//! Structured JSON output (`"schema": 1`) and structured stderr JSON error serialization for
//! `--format json` across the eight domain subcommands of `okfq`.
//!
//! All serialization data-transfer structs live in this thin CLI adapter module and map 1:1 from
//! the typed values produced by `okfq::core`, `okfq::bundle`, and `okfq::index` without modifying
//! pure core or panicking on any runtime input (`docs/rules/explicit-error-handling.md`,
//! `docs/rules/pure-core-and-io-separation.md`).

use std::io::{self, Write};
use std::path::Path;

use okfq::core::deadlinks::DeadLinkDiagnostic;
use okfq::{
    CachedIndexEntry, IndexError, IndexState, LinksQueryError, OperationalError, PathField,
    PruneReport, ReachedConcept, SearchHit, TocNode, TocQueryError, TypeCount, ValidationFinding,
};
use serde::Serialize;

use crate::cli::{CliError, FormatFinding};

/// Stable JSON output schema version emitted in `"schema"` on every JSON report and JSON error.
pub const JSON_SCHEMA_VERSION: u32 = 1;

const STATUS_OK: &str = "ok";
const STATUS_FINDINGS: &str = "findings";
const STATUS_ERROR: &str = "error";

#[derive(Serialize)]
struct DeadlinksReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    findings: Vec<DeadlinkJsonFinding<'a>>,
}

#[derive(Serialize)]
struct DeadlinkJsonFinding<'a> {
    path: &'a str,
    line: usize,
    column: usize,
    kind: &'static str,
    message: String,
    detail: &'a str,
}

#[derive(Serialize)]
struct ValidateReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    findings: Vec<ValidateJsonFinding<'a>>,
}

#[derive(Serialize)]
struct ValidateJsonFinding<'a> {
    path: &'a str,
    line: usize,
    column: usize,
    severity: &'static str,
    rule: &'static str,
    message: &'a str,
    detail: &'a str,
}

#[derive(Serialize)]
struct FormatReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    changed: &'a [String],
    unchanged: &'a [String],
    invalid: &'a [String],
    findings: Vec<FormatJsonFinding<'a>>,
}

#[derive(Serialize)]
struct FormatJsonFinding<'a> {
    path: &'a str,
    line: usize,
    column: usize,
    kind: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'static str>,
}

#[derive(Serialize)]
struct PathResult<'a> {
    path: &'a str,
}

#[derive(Serialize)]
struct TypeCountResult<'a> {
    #[serde(rename = "type")]
    concept_type: &'a str,
    count: usize,
}

#[derive(Serialize)]
struct FindPathsReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    results: Vec<PathResult<'a>>,
}

#[derive(Serialize)]
struct FindTypesReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    results: Vec<TypeCountResult<'a>>,
}

#[derive(Serialize)]
struct LinksJsonResult<'a> {
    path: &'a str,
    hops: usize,
    direction: &'static str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
}

#[derive(Serialize)]
struct LinksReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    results: Vec<LinksJsonResult<'a>>,
}

#[derive(Serialize)]
struct TocReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    tree: Vec<TocJsonNode<'a>>,
}

#[derive(Serialize)]
struct TocJsonNode<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    children: Vec<Self>,
}

impl<'a> TocJsonNode<'a> {
    fn from_node(node: &'a TocNode) -> Self {
        match node {
            TocNode::Directory { name, children, .. } => Self {
                name: name.as_str(),
                path: None,
                description: None,
                children: children.iter().map(Self::from_node).collect(),
            },
            TocNode::Concept {
                path,
                title,
                description,
                ..
            } => Self {
                name: title.as_str(),
                path: Some(path.as_str()),
                description: description.as_deref(),
                children: Vec::new(),
            },
        }
    }
}

#[derive(Serialize)]
struct IndexReport {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    indexed: usize,
    index_dir: String,
    rebuilt: bool,
}

#[derive(Serialize)]
struct CachedIndexJsonEntry<'a> {
    bundle: Option<&'a str>,
    bundle_key: &'a str,
    built_at: Option<&'a str>,
    concepts: Option<usize>,
}

impl<'a> CachedIndexJsonEntry<'a> {
    fn from_entry(entry: &'a CachedIndexEntry) -> Self {
        Self {
            bundle: entry.bundle.as_deref(),
            bundle_key: entry.bundle_key.as_str(),
            built_at: entry.built_at.as_deref(),
            concepts: entry.concepts,
        }
    }
}

#[derive(Serialize)]
struct IndexListReport<'a> {
    schema: u32,
    command: &'static str,
    status: &'static str,
    indexes: Vec<CachedIndexJsonEntry<'a>>,
}

#[derive(Serialize)]
struct IndexPruneReport<'a> {
    schema: u32,
    command: &'static str,
    status: &'static str,
    pruned: Vec<CachedIndexJsonEntry<'a>>,
    kept: Vec<CachedIndexJsonEntry<'a>>,
}

#[derive(Serialize)]
struct IndexRemoveReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    bundle_key: &'a str,
    index_dir: String,
    removed: bool,
}

#[derive(Serialize)]
struct SearchReport<'a> {
    schema: u32,
    command: &'static str,
    bundle: String,
    status: &'static str,
    results: Vec<SearchJsonResult<'a>>,
    index: SearchIndexStatus<'a>,
}

#[derive(Serialize)]
struct SearchJsonResult<'a> {
    path: &'a str,
    score: f32,
    snippet: &'a str,
    matches: Vec<SearchJsonMatch<'a>>,
}

#[derive(Serialize)]
struct SearchJsonMatch<'a> {
    field: &'static str,
    start: usize,
    end: usize,
    term: &'a str,
}

#[derive(Serialize)]
struct SearchIndexStatus<'a> {
    state: &'static str,
    bundle_key: &'a str,
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    schema: u32,
    command: &'static str,
    status: &'static str,
    error: JsonErrorDetail<'a>,
}

#[derive(Serialize)]
struct JsonErrorDetail<'a> {
    kind: &'static str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    already_written: Option<&'a [String]>,
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Serializes `okfq deadlinks --format json` stdout payload as compact single-line JSON.
///
/// Each finding object carries the `message` of its [`DeadLinkDiagnostic`], which ends with the
/// case mismatch hint when the target differs from an existing in-bundle entry only in letter
/// case (`REQ-DL-11`).
pub(crate) fn serialize_deadlinks(
    bundle: &Path,
    diagnostics: &[DeadLinkDiagnostic],
) -> Result<String, serde_json::Error> {
    let status = if diagnostics.is_empty() {
        STATUS_OK
    } else {
        STATUS_FINDINGS
    };
    let report = DeadlinksReport {
        schema: JSON_SCHEMA_VERSION,
        command: "deadlinks",
        bundle: path_to_string(bundle),
        status,
        findings: diagnostics
            .iter()
            .map(|diagnostic| DeadlinkJsonFinding {
                path: diagnostic.finding.source_path.as_str(),
                line: diagnostic.finding.line,
                column: diagnostic.finding.column,
                kind: diagnostic.finding.kind.as_str(),
                message: diagnostic.message(),
                detail: diagnostic.finding.target.as_str(),
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq validate --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_validate(
    bundle: &Path,
    findings: &[ValidationFinding],
    has_blocking_findings: bool,
) -> Result<String, serde_json::Error> {
    let status = if has_blocking_findings {
        STATUS_FINDINGS
    } else {
        STATUS_OK
    };
    let report = ValidateReport {
        schema: JSON_SCHEMA_VERSION,
        command: "validate",
        bundle: path_to_string(bundle),
        status,
        findings: findings
            .iter()
            .map(|finding| ValidateJsonFinding {
                path: finding.path.as_str(),
                line: finding.line,
                column: finding.column,
                severity: finding.severity.as_str(),
                rule: finding.rule.as_str(),
                message: finding.message.as_str(),
                detail: finding.target.as_str(),
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq format --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_format(
    bundle: &Path,
    changed: &[String],
    unchanged: &[String],
    invalid: &[String],
    findings: &[FormatFinding],
) -> Result<String, serde_json::Error> {
    let status = if findings.is_empty() {
        STATUS_OK
    } else {
        STATUS_FINDINGS
    };
    let report = FormatReport {
        schema: JSON_SCHEMA_VERSION,
        command: "format",
        bundle: path_to_string(bundle),
        status,
        changed,
        unchanged,
        invalid,
        findings: findings
            .iter()
            .map(|finding| match finding {
                FormatFinding::Unformatted(unformatted) => FormatJsonFinding {
                    path: unformatted.path.as_str(),
                    line: unformatted.line,
                    column: unformatted.column,
                    kind: "unformatted",
                    message: unformatted.reason.as_str().to_owned(),
                    detail: None,
                },
                FormatFinding::Error(error) => FormatJsonFinding {
                    path: error.path.as_str(),
                    line: error.line,
                    column: error.column,
                    kind: "invalid",
                    message: error.cause.to_string(),
                    detail: Some(error.cause.label()),
                },
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq find --format json` (path mode) stdout payload as compact single-line JSON.
pub(crate) fn serialize_find_paths(
    bundle: &Path,
    paths: &[String],
) -> Result<String, serde_json::Error> {
    let report = FindPathsReport {
        schema: JSON_SCHEMA_VERSION,
        command: "find",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        results: paths
            .iter()
            .map(|path| PathResult {
                path: path.as_str(),
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq find --list-types --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_find_types(
    bundle: &Path,
    counts: &[TypeCount],
) -> Result<String, serde_json::Error> {
    let report = FindTypesReport {
        schema: JSON_SCHEMA_VERSION,
        command: "find",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        results: counts
            .iter()
            .map(|entry| TypeCountResult {
                concept_type: entry.concept_type.as_str(),
                count: entry.count,
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq links --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_links(
    bundle: &Path,
    results: &[ReachedConcept],
) -> Result<String, serde_json::Error> {
    let report = LinksReport {
        schema: JSON_SCHEMA_VERSION,
        command: "links",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        results: results
            .iter()
            .map(|entry| LinksJsonResult {
                path: entry.path.as_str(),
                hops: entry.hops,
                direction: entry.direction.as_str(),
                kind: entry.edge.kind().as_str(),
                field: entry.edge.field().map(PathField::as_str),
            })
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq toc --format json` stdout payload as compact single-line JSON containing a
/// nested `"tree"` array (`Issue #147` owner decision 12).
pub(crate) fn serialize_toc(bundle: &Path, nodes: &[TocNode]) -> Result<String, serde_json::Error> {
    let report = TocReport {
        schema: JSON_SCHEMA_VERSION,
        command: "toc",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        tree: nodes.iter().map(TocJsonNode::from_node).collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq index --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_index(
    bundle: &Path,
    indexed: usize,
    index_dir: &Path,
    rebuilt: bool,
) -> Result<String, serde_json::Error> {
    let report = IndexReport {
        schema: JSON_SCHEMA_VERSION,
        command: "index",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        indexed,
        index_dir: path_to_string(index_dir),
        rebuilt,
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq index --list --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_index_list(
    entries: &[CachedIndexEntry],
) -> Result<String, serde_json::Error> {
    let report = IndexListReport {
        schema: JSON_SCHEMA_VERSION,
        command: "index",
        status: STATUS_OK,
        indexes: entries
            .iter()
            .map(CachedIndexJsonEntry::from_entry)
            .collect(),
    };
    serde_json::to_string(&report)
}

/// Serializes `okfq index --prune --format json` stdout payload as compact single-line JSON.
pub(crate) fn serialize_index_prune(report: &PruneReport) -> Result<String, serde_json::Error> {
    let payload = IndexPruneReport {
        schema: JSON_SCHEMA_VERSION,
        command: "index",
        status: STATUS_OK,
        pruned: report
            .pruned
            .iter()
            .map(CachedIndexJsonEntry::from_entry)
            .collect(),
        kept: report
            .kept
            .iter()
            .map(CachedIndexJsonEntry::from_entry)
            .collect(),
    };
    serde_json::to_string(&payload)
}

/// Serializes `okfq index --remove <bundle> --format json` stdout payload as compact single-line
/// JSON.
pub(crate) fn serialize_index_remove(
    bundle: &Path,
    bundle_key: &str,
    index_dir: &Path,
    removed: bool,
) -> Result<String, serde_json::Error> {
    let payload = IndexRemoveReport {
        schema: JSON_SCHEMA_VERSION,
        command: "index",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        bundle_key,
        index_dir: path_to_string(index_dir),
        removed,
    };
    serde_json::to_string(&payload)
}

/// Serializes `okfq search --format json` stdout payload as compact single-line JSON with raw
/// unmarked, unescaped snippets, per-result `"matches"` byte offsets into stored `"title"`,
/// `"headings"`, and `"body"` text, and index state metadata (`"built"`, `"rebuilt"`, or
/// `"up to date"`).
pub(crate) fn serialize_search(
    bundle: &Path,
    hits: &[SearchHit],
    index_state: IndexState,
    bundle_key: &str,
) -> Result<String, serde_json::Error> {
    let report = SearchReport {
        schema: JSON_SCHEMA_VERSION,
        command: "search",
        bundle: path_to_string(bundle),
        status: STATUS_OK,
        results: hits
            .iter()
            .map(|hit| SearchJsonResult {
                path: hit.path.as_str(),
                score: if hit.score.is_finite() {
                    hit.score
                } else {
                    0.0
                },
                snippet: hit.snippet.as_str(),
                matches: hit
                    .matches
                    .iter()
                    .map(|m| SearchJsonMatch {
                        field: m.field.base_name(),
                        start: m.start,
                        end: m.end,
                        term: m.term.as_str(),
                    })
                    .collect(),
            })
            .collect(),
        index: SearchIndexStatus {
            state: index_state.as_str(),
            bundle_key,
        },
    };
    serde_json::to_string(&report)
}

/// Writes a structured JSON error object for `error` to `stderr`, terminated by LF.
pub(crate) fn write_cli_error<WErr: Write>(
    command: &'static str,
    error: &CliError,
    stderr: &mut WErr,
) -> Result<(), io::Error> {
    let (kind, message, path, already_written) = classify_cli_error(error);
    write_error_envelope_with_written(command, kind, &message, path, already_written, stderr)
}

/// Writes a structured JSON error object for an operational I/O or serialization error to
/// `stderr`, terminated by LF.
pub(crate) fn write_error_envelope<WErr: Write>(
    command: &'static str,
    kind: &'static str,
    message: &str,
    path: Option<String>,
    stderr: &mut WErr,
) -> Result<(), io::Error> {
    write_error_envelope_with_written(command, kind, message, path, None, stderr)
}

fn write_error_envelope_with_written<WErr: Write>(
    command: &'static str,
    kind: &'static str,
    message: &str,
    path: Option<String>,
    already_written: Option<&[String]>,
    stderr: &mut WErr,
) -> Result<(), io::Error> {
    let envelope = ErrorEnvelope {
        schema: JSON_SCHEMA_VERSION,
        command,
        status: STATUS_ERROR,
        error: JsonErrorDetail {
            kind,
            message,
            path,
            already_written,
        },
    };
    match serde_json::to_string(&envelope) {
        Ok(json) => writeln!(stderr, "{json}")?,
        Err(ser_err) => writeln!(
            stderr,
            "error: {message} (JSON error encoding failed: {ser_err})"
        )?,
    }
    stderr.flush()
}

fn classify_cli_error(
    error: &CliError,
) -> (&'static str, String, Option<String>, Option<&[String]>) {
    match error {
        CliError::Usage(usage) => ("usage", usage.to_string(), None, None),
        CliError::FindQuery(query_err) => ("invalid_query", query_err.to_string(), None, None),
        CliError::LinksQuery(query_err) => match query_err {
            LinksQueryError::UnknownConcept { concept, .. } => (
                "unknown_concept",
                query_err.to_string(),
                Some(concept.clone()),
                None,
            ),
            LinksQueryError::InvalidDepth { .. }
            | LinksQueryError::InvalidDirection { .. }
            | LinksQueryError::InvalidEdge { .. } => {
                ("invalid_query", query_err.to_string(), None, None)
            }
        },
        CliError::LinksOutsideBundle {
            concept,
            bundle_root,
        } => (
            "outside_bundle_root",
            format!(
                "invalid <concept> '{concept}': path resolves outside the bundle root '{}'",
                bundle_root.display()
            ),
            Some(concept.clone()),
            None,
        ),
        CliError::TocQuery(query_err) => match query_err {
            TocQueryError::InvalidSubdir { subdir, .. } => (
                "invalid_subdir",
                query_err.to_string(),
                Some(subdir.clone()),
                None,
            ),
            TocQueryError::InvalidDepth { .. } => {
                ("invalid_query", query_err.to_string(), None, None)
            }
        },
        CliError::TocOutsideBundle {
            subdir,
            bundle_root,
        } => (
            "outside_bundle_root",
            format!(
                "invalid <subdir> '{subdir}': path resolves outside the bundle root '{}'",
                bundle_root.display()
            ),
            Some(subdir.clone()),
            None,
        ),
        CliError::SystemClock(clock_err) => (
            "system_clock",
            format!("cannot read current UTC time: {clock_err}"),
            None,
            None,
        ),
        CliError::CurrentDirUnresolvable { path: None, source } => (
            "current_dir_unresolvable",
            format!(
                "cannot resolve current working directory for --bundle path (default '.'): {source}"
            ),
            None,
            None,
        ),
        CliError::CurrentDirUnresolvable {
            path: Some(path),
            source,
        } => (
            "current_dir_unresolvable",
            format!(
                "cannot resolve or read current working directory '{}' for --bundle path (default '.'): {source}",
                path.display()
            ),
            Some(path_to_string(path)),
            None,
        ),
        CliError::Bundle(op_err) => (
            operational_error_kind(op_err),
            op_err.to_string(),
            Some(path_to_string(op_err.path())),
            None,
        ),
        CliError::BundleWrite(write_err) => (
            operational_error_kind(write_err.error()),
            write_err.to_string(),
            Some(path_to_string(write_err.path())),
            if write_err.already_written().is_empty() {
                None
            } else {
                Some(write_err.already_written())
            },
        ),
        CliError::Index(index_err) => (
            index_error_kind(index_err),
            index_err.to_string(),
            index_err.path().map(path_to_string),
            None,
        ),
        CliError::IndexMissingOrStale { index_path } => (
            "index_missing_or_stale",
            "index is missing or stale; run 'okfq index' or drop --no-index".to_owned(),
            Some(path_to_string(index_path)),
            None,
        ),
    }
}

const fn operational_error_kind(error: &OperationalError) -> &'static str {
    match error {
        OperationalError::BundleRootNotFound { .. } => "bundle_not_found",
        OperationalError::BundleRootNotDirectory { .. } => "bundle_not_directory",
        OperationalError::BundleRootUnreadable { .. } => "bundle_unreadable",
        OperationalError::DirectoryUnreadable { .. } => "directory_unreadable",
        OperationalError::EntryUnreadable { .. } => "entry_unreadable",
        OperationalError::FileUnreadable { .. } => "file_unreadable",
        OperationalError::FileNotUtf8 { .. } => "file_not_utf8",
        OperationalError::WriteTargetRejected { .. } => "write_target_rejected",
        OperationalError::FileUnwritable { .. } => "file_unwritable",
    }
}

const fn index_error_kind(error: &IndexError) -> &'static str {
    match error {
        IndexError::CacheDirUnavailable { .. } => "cache_dir_unavailable",
        IndexError::BoundaryViolation { .. } => "index_boundary_violation",
        IndexError::TokenizerInit { .. } => "tokenizer_init",
        IndexError::NotADirectory { .. } => "index_not_directory",
        IndexError::DirectoryNotFound { .. } => "index_not_found",
        IndexError::IndexAlreadyExists { .. } => "index_already_exists",
        IndexError::Io { .. } => "index_io",
        IndexError::IncompatibleSchema { .. } => "index_incompatible",
        IndexError::CorruptMetadata { .. } | IndexError::CorruptDocument { .. } => "index_corrupt",
        IndexError::Tantivy { .. } => "index_error",
    }
}
