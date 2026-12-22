//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq search [--bundle <path> | <bundle>] <query> [--limit <n>] [--no-index] [--quiet] [--format <fmt>]`.
//!
//! Verifies every expected-value row in `docs/behaviors/search.md`, every scenario and requirement
//! (`REQ-SRCH-01` through `REQ-SRCH-09`) in `docs/use-cases/search-concepts.md`, automatic
//! per-bundle index building (`built`) and refreshing (`rebuilt`), zero-write up-to-date queries
//! (`up to date`, including file/mtime preservation and `0o555` index dirs), `--no-index`
//! strictly read-only opt-out, multilingual Japanese (CJK bigram) + English (`en_stem`)
//! tokenization, weighted BM25 ranking (`title` 3.0 > ATX headings 2.0 > Markdown body 1.0),
//! deterministic path tie-breaking, single-line UAX #11 120-column snippet elision and
//! `description`/`title` fallbacks, `--limit` truncation, corrupt/inaccessible/unwritable
//! diagnostics, `--format json`, `--quiet`, byte-for-byte repeatability, broken stdout handling
//! without panicking, and `docs/` dogfooding.

mod common;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use okfq::{
    BundleRoot, DEFAULT_SNIPPET_MAX_COLUMNS, INDEX_CACHE_SUBDIR, INDEX_METADATA_FILENAME,
    SearchDocument, SearchFieldKind, derive_bundle_key, display_width, extract_search_document,
    strip_snippet_markers,
};

use crate::common::{
    TempDir, counted, create_dir, expected_ancestor_note, fingerprint_tree,
    write_ancestor_bundle_fixture, write_file,
};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

/// Serialises every `fork` performed by this test binary.
///
/// `std::io::pipe()` creates its descriptors with a non-atomic `pipe()` + `fcntl(FD_CLOEXEC)` on
/// macOS, so a child spawned by another test thread that is between `fork` and `exec` while the
/// read end of a pipe exists can inherit that read end. For the broken-stdout tests this turns the
/// "broken" pipe into a live one (the child then exits 0). Holding this lock from pipe creation
/// until the spawn has forked makes the leak impossible: no other thread can be inside `fork` while
/// a pipe read end is being created or dropped (#175). Every `Command` spawn in this file must go
/// through `output_under_lock` or `spawn_under_lock` so that all `fork` calls happen under this
/// lock.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

fn lock_spawn() -> std::sync::MutexGuard<'static, ()> {
    SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `spawn` while holding `SPAWN_LOCK` and returns whatever `spawn` returns.
///
/// The lock is released as soon as the child has forked; waiting for the child happens outside the
/// lock so that tests still overlap while their processes run.
fn spawn_under_lock<T>(spawn: impl FnOnce() -> T) -> T {
    let _guard = lock_spawn();
    spawn()
}

/// Runs `Command::output()` while holding `SPAWN_LOCK` and returns its `io::Result`.
///
/// Unlike `spawn_under_lock`, this holds the lock for the child's whole run (fork, wait, pipe
/// drain): `Command::output()` only returns once the child has exited. That is intentional and
/// acceptable for these tests — every spawn here is a short-lived `okfq`/`sh` run — and it keeps
/// the serialisation simple: no `fork` can interleave with a broken-stdout critical section.
fn output_under_lock(command: &mut Command) -> io::Result<Output> {
    spawn_under_lock(|| command.output())
}

/// RAII guard that sets a directory to read-only (`0o555`) and restores `0o755` on drop.
#[cfg(unix)]
struct ReadOnlyDirGuard {
    path: PathBuf,
}

#[cfg(unix)]
impl ReadOnlyDirGuard {
    fn new(path: PathBuf) -> Self {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o555))
            .expect("directory must be settable to 0o555");
        Self { path }
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyDirGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o755)) {
            eprintln!(
                "failed to restore permissions on {}: {error}",
                self.path.display()
            );
        }
    }
}

/// Isolated per-test child-process cache environment (`HOME` and `XDG_CACHE_HOME`).
struct IsolatedCache {
    home_dir: PathBuf,
    xdg_cache_dir: PathBuf,
}

impl IsolatedCache {
    fn new(temp: &TempDir) -> Self {
        let home_dir = temp.child("fake-home");
        let xdg_cache_dir = temp.child("fake-xdg-cache");
        create_dir(&home_dir);
        Self {
            home_dir,
            xdg_cache_dir,
        }
    }

    fn app_cache_dir(&self) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            self.home_dir.join("Library/Caches/org.sonesuke.okfq")
        }
        #[cfg(target_os = "linux")]
        {
            self.xdg_cache_dir.join("okfq")
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            self.xdg_cache_dir.join("okfq")
        }
    }

    fn expected_index_dir(&self, bundle_dir: &Path) -> PathBuf {
        let root = BundleRoot::new(bundle_dir).expect("bundle directory must validate");
        let key = derive_bundle_key(&root);
        self.app_cache_dir().join(INDEX_CACHE_SUBDIR).join(key)
    }

    fn apply(&self, command: &mut Command) {
        command.env("HOME", &self.home_dir);
        command.env("XDG_CACHE_HOME", &self.xdg_cache_dir);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CliOutput {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_okfq<I, S>(args: I, cwd: Option<&Path>, cache: &IsolatedCache) -> CliOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(OKFQ_BIN);
    command.args(args);
    cache.apply(&mut command);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let output = output_under_lock(&mut command).expect("okfq binary must execute");
    CliOutput {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr must be UTF-8"),
    }
}

fn build_bundle_index(bundle_dir: &Path, cache: &IsolatedCache) {
    let out = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
        cache,
    );
    assert_eq!(
        out.code,
        Some(0),
        "setup `okfq index` failed: stdout={:?}, stderr={:?}",
        out.stdout,
        out.stderr
    );
    assert!(
        out.stderr.starts_with("okfq index: ")
            && [" concept", " concepts"].iter().any(|noun| {
                ["built", "rebuilt", "up to date"]
                    .iter()
                    .any(|state| out.stderr.ends_with(&format!("{noun} ({state})\n")))
            }),
        "expected index stderr summary, got {:?}",
        out.stderr
    );
}

/// Recursively copies the directory tree under `from` to `to`, creating `to` and any missing
/// parent directories. Regular files keep their bytes and permission bits.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("destination directory must be creatable");
    let mut children: Vec<_> = fs::read_dir(from)
        .expect("source directory must be listable")
        .map(|entry| entry.expect("directory entry must be readable"))
        .collect();
    children.sort_by_key(fs::DirEntry::file_name);
    for child in children {
        let source = child.path();
        let destination = to.join(child.file_name());
        let file_type = child.file_type().expect("entry type must be readable");
        if file_type.is_dir() {
            copy_tree(&source, &destination);
        } else if file_type.is_file() {
            fs::copy(&source, &destination).expect("file must be copyable");
        } else {
            panic!("cannot copy {}", source.display());
        }
    }
}

const MISSING_OR_STALE_MSG: &str = "index is missing or stale; run 'okfq index' or drop --no-index";

fn snapshot_files_and_mtimes(dir: &Path) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
    let mut entries = BTreeMap::new();
    for entry in fs::read_dir(dir).expect("directory must be readable") {
        let entry = entry.expect("dir entry readable");
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().expect("metadata readable");
        if meta.is_file() {
            let bytes = fs::read(entry.path()).expect("file readable");
            let mtime = meta.modified().expect("mtime readable");
            entries.insert(name, (bytes, mtime));
        }
    }
    entries
}

fn assert_operational_error(output: &CliOutput, expected_needles: &[&str]) {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "operational error must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(
        output.stderr.ends_with('\n'),
        "stderr diagnostic must end with LF: {:?}",
        output.stderr
    );
    assert!(
        !output.stderr.contains('\r'),
        "stderr diagnostic must use LF only: {:?}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("panicked"),
        "operational error must never panic: {:?}",
        output.stderr
    );
    for needle in expected_needles {
        assert!(
            output.stderr.contains(needle),
            "expected stderr {:?} to contain {:?}",
            output.stderr,
            needle
        );
    }
}

fn assert_missing_or_stale_no_index_error(output: &CliOutput) {
    assert_operational_error(output, &[MISSING_OR_STALE_MSG]);
    assert_eq!(output.stderr, format!("error: {MISSING_OR_STALE_MSG}\n"));
}

/// Asserts that every `[[` in `marked` is balanced by exactly one `]]` (never nested or unclosed)
/// while decoding `[\[` (3 bytes) and `[\]]` (4 bytes) escapes without slicing mid-UTF-8 char.
fn assert_markers_balanced(marked: &str) {
    let mut in_match = false;
    let mut rest = marked;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[\\[") {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("[\\]]") {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("[[") {
            assert!(!in_match, "nested `[[` marker in {marked:?}");
            in_match = true;
            rest = after;
        } else if let Some(after) = rest.strip_prefix("]]") {
            assert!(in_match, "unmatched `]]` marker in {marked:?}");
            in_match = false;
            rest = after;
        } else {
            let mut chars = rest.chars();
            let _ = chars.next();
            rest = chars.as_str();
        }
    }
    assert!(!in_match, "unclosed `[[` marker in {marked:?}");
}

fn parse_result_lines(stdout: &str) -> Vec<(&str, &str)> {
    assert!(
        stdout.ends_with('\n'),
        "non-empty ranked results must end with LF: {stdout:?}"
    );
    assert!(
        !stdout.contains('\r'),
        "ranked results must use LF only: {stdout:?}"
    );
    assert!(
        !stdout.contains("\x1b["),
        "ranked results must not contain ANSI highlight escapes: {stdout:?}"
    );
    stdout
        .lines()
        .map(|line| {
            let (path, snippet) = line
                .split_once(": ")
                .unwrap_or_else(|| panic!("result line missing `: ` separator: {line:?}"));
            assert!(
                path.ends_with(".md")
                    && !path.starts_with('/')
                    && !path.starts_with("./")
                    && !path.contains('\\'),
                "invalid bundle-relative concept path in result line: {path:?}"
            );
            assert!(
                !snippet.is_empty() && !snippet.contains('\t'),
                "snippet must be normalized non-empty single line: {snippet:?}"
            );
            // Verify every `:` in the text-mode snippet is escaped as `\:`, markers are balanced,
            // and the unmarked, unescaped snippet stays within 120 UAX #11 display columns.
            let bytes = snippet.as_bytes();
            for (idx, &b) in bytes.iter().enumerate() {
                if b == b':' {
                    assert!(
                        idx > 0 && bytes[idx - 1] == b'\\',
                        "unescaped ':' found inside text-mode snippet: {snippet:?}"
                    );
                }
            }
            assert_markers_balanced(snippet);
            let unescaped_snippet = snippet.replace("\\:", ":");
            let plain_snippet = strip_snippet_markers(&unescaped_snippet);
            assert!(
                display_width(&plain_snippet) <= DEFAULT_SNIPPET_MAX_COLUMNS,
                "unmarked snippet exceeded 120 UAX #11 columns (got {}): {snippet:?} -> {plain_snippet:?}",
                display_width(&plain_snippet)
            );
            (path, snippet)
        })
        .collect()
}

/// Returns the bundle-relative paths of every `ranked results` line on `stdout`, in order.
fn result_paths(stdout: &str) -> Vec<&str> {
    parse_result_lines(stdout)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

/// Returns the exact one-line `search` summary on `standard error` for `count` results and the
/// given index state (`built`, `rebuilt` or `up to date`).
fn summary_line(count: usize, state: &str) -> String {
    format!(
        "okfq search: {} (index: {state})\n",
        counted(count, "result", "results")
    )
}

/// Asserts a completed run with one or more matches: `exit status` `0`, exactly `expected_paths`
/// in `ranked results` order, and the exact `summary line` for `state` on `standard error`.
fn assert_ranked_results(output: &CliOutput, expected_paths: &[&str], state: &str) {
    assert_eq!(
        output.code,
        Some(0),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(result_paths(&output.stdout), expected_paths);
    assert_eq!(
        output.stderr,
        summary_line(expected_paths.len(), state),
        "stdout={:?}",
        output.stdout
    );
}

/// Asserts a completed zero-match run: `exit status` `0`, `empty` `standard output`, and the exact
/// `summary line` for `state` on `standard error`.
fn assert_no_match(output: &CliOutput, state: &str) {
    assert_eq!(
        output.code,
        Some(0),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "expected empty stdout, got {:?}",
        output.stdout
    );
    assert_eq!(output.stderr, summary_line(0, state));
}

/// Parses the `JSON report` on `standard output`, asserting its fixed envelope (`"schema"`,
/// `"command"`, the canonical `"bundle"`, `"status"` and `"index"."bundle_key"`) against
/// `bundle_dir`, and returns the parsed object.
fn parse_json_report(stdout: &str, bundle_dir: &Path) -> serde_json::Value {
    assert!(
        stdout.ends_with('\n') && !stdout.contains('\r'),
        "JSON report must be one LF-terminated line: {stdout:?}"
    );
    assert_eq!(stdout.lines().count(), 1);
    let val: serde_json::Value = serde_json::from_str(stdout).expect("valid search JSON");
    assert_eq!(val.as_object().expect("object").len(), 6);
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "search");
    assert_eq!(val["status"], "ok");
    let canonical = fs::canonicalize(bundle_dir).expect("bundle canonicalizes");
    assert_eq!(val["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(
        val["index"]["bundle_key"],
        derive_bundle_key(&BundleRoot::new(bundle_dir).expect("bundle root"))
    );
    val
}

/// Returns the `"path"` of every result of a parsed `JSON report`, in order.
fn json_result_paths(report: &serde_json::Value) -> Vec<&str> {
    report["results"]
        .as_array()
        .expect("results array")
        .iter()
        .map(|result| result["path"].as_str().expect("path string"))
        .collect()
}

/// Asserts one `JSON error object` on `standard error` of an exit-`2` run with `empty` `standard
/// output`: the fixed envelope, `kind`, and a `message` containing every needle. Returns the
/// parsed object.
fn assert_json_error(output: &CliOutput, kind: &str, needles: &[&str]) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(2),
        "stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "JSON error must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(
        output.stderr.ends_with('\n') && !output.stderr.contains('\r'),
        "JSON error must be one LF-terminated line: {:?}",
        output.stderr
    );
    assert!(
        !output.stderr.contains("panicked"),
        "JSON error must never panic: {:?}",
        output.stderr
    );
    assert_eq!(output.stderr.lines().count(), 1);
    let val: serde_json::Value = serde_json::from_str(&output.stderr).expect("valid JSON error");
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "search");
    assert_eq!(val["status"], "error");
    assert_eq!(val["error"]["kind"], kind, "stderr={:?}", output.stderr);
    let message = val["error"]["message"].as_str().expect("message");
    for needle in needles {
        assert!(
            message.contains(needle),
            "expected JSON error message {message:?} to contain {needle:?}"
        );
    }
    val
}

/// Writes the multilingual fixture shared by the rows moved from `## Uncovered` of
/// `docs/quality-assurance/search.md`: `ja.md` (Japanese `title`, ATX heading and body), `en.md`
/// (English `title`, ATX heading and body), `mix-a.md` and `mix-b.md` (mixed-language body passages
/// under unrelated titles) and `title-only.md` (`Onyx` solely in `title`, with a `description`).
fn write_multilingual_fixture(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("ja.md"),
        "---\ntype: Concept\ntitle: 日本語の概念\ndescription: 形態素解析\n---\n\n# 全文検索エンジン\n\n日本語の全文検索エンジンで概念を検索する。\n",
    );
    write_file(
        &bundle_dir.join("en.md"),
        "---\ntype: Concept\ntitle: Table Layout\ndescription: Column alignment\n---\n\n# Formatting\n\nEach table aligns every column using Unicode width.\n",
    );
    write_file(
        &bundle_dir.join("mix-a.md"),
        "---\ntype: Concept\ntitle: Flags\n---\n\nThe --limit option and -flag token work alongside 日本語 検索 engine queries.\n",
    );
    write_file(
        &bundle_dir.join("mix-b.md"),
        "---\ntype: Concept\ntitle: Notes\n---\n\n日本語 検索 engine のメモ。\n",
    );
    write_file(
        &bundle_dir.join("title-only.md"),
        "---\ntype: Concept\ntitle: Onyx Guide\ndescription: Fallback for title-only.\n---\n\nUnrelated body text.\n",
    );
}

/// Writes `count` identical concepts (`c01.md` to `cNN.md`, the same `title` and `body`) whose
/// scores tie, so they rank by ascending path.
fn write_tied_concepts(bundle_dir: &Path, count: usize, body: &str) {
    for i in 1..=count {
        write_file(
            &bundle_dir.join(format!("c{i:02}.md")),
            format!("---\ntype: Concept\ntitle: Shared Concept\n---\n\n{body}\n"),
        );
    }
}

/// Writes `a.md` and `b.md` (both matching `jasper`), builds the index, then rewrites `a.md` and
/// adds `c.md` (both matching `malachite`), so the index is `index stale` with two current
/// matches for `malachite` and none for `nomatchtoken`. Returns the bundle path.
fn write_stale_malachite_bundle(temp: &TempDir, cache: &IsolatedCache, name: &str) -> PathBuf {
    let bundle_dir = temp.child(name);
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\ntitle: Original Concept\n---\n\nOriginal indexed token jasper.\n",
    );
    write_file(
        &bundle_dir.join("b.md"),
        "---\ntype: Concept\ntitle: Second Concept\n---\n\nSecond indexed token jasper.\n",
    );
    build_bundle_index(&bundle_dir, cache);
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\ntitle: Revised Concept\n---\n\nBrand new token malachite.\n",
    );
    write_file(
        &bundle_dir.join("c.md"),
        "---\ntype: Concept\ntitle: Added Concept\n---\n\nAnother new token malachite.\n",
    );
    bundle_dir
}

// -----------------------------------------------------------------------------
// Invalid `--bundle path` and unresolvable cwd (`REQ-SRCH-01`, `REQ-SRCH-06`)
// -----------------------------------------------------------------------------

#[test]
fn missing_and_non_directory_paths_exit_2_naming_bundle_path() {
    let temp = TempDir::new("search-cli-bad-bundle");
    let cache = IsolatedCache::new(&temp);
    let missing = temp.child("no-such-bundle");
    let regular_file = temp.child("README.md");
    write_file(&regular_file, "# Not a directory\n");

    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                missing.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        ),
        &["--bundle path", &missing.display().to_string()],
    );
    assert_operational_error(
        &run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                regular_file.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        ),
        &["--bundle path", &regular_file.display().to_string()],
    );
    assert_operational_error(
        &run_okfq(["search", "--bundle=", "validation"], None, &cache),
        &["--bundle path", "''"],
    );
    assert!(!cache.app_cache_dir().exists());
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_unresolvable_cwd_exits_2() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("search-cli-unresolvable-cwd");
    let cache = IsolatedCache::new(&temp);

    let doomed = temp.child("doomed");
    create_dir(&doomed);
    let mut cmd = Command::new("sh");
    cache.apply(&mut cmd);
    cmd.arg("-c")
        .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && rmdir "$dir" && exec "$bin" "$@""#)
        .arg("sh")
        .arg(&doomed)
        .arg(OKFQ_BIN)
        .args(["search", "validation"]);
    let raw = output_under_lock(&mut cmd).expect("shell helper must execute okfq");
    let out = CliOutput {
        code: raw.status.code(),
        stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
    };
    assert_operational_error(&out, &["current working directory", "--bundle path"]);

    if permission_bits_are_enforced() {
        let locked = temp.child("locked");
        create_dir(&locked);
        let _restore = UnreadableGuard::new(locked.clone(), 0o700);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700))
            .expect("permissions must be settable");

        let mut cmd2 = Command::new("sh");
        cache.apply(&mut cmd2);
        cmd2.arg("-c")
            .arg(
                r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && chmod 000 "$dir" && exec "$bin" "$@""#,
            )
            .arg("sh")
            .arg(&locked)
            .arg(OKFQ_BIN)
            .args(["search", "validation"]);
        let raw2 = output_under_lock(&mut cmd2).expect("shell helper must execute okfq");
        let out2 = CliOutput {
            code: raw2.status.code(),
            stdout: String::from_utf8(raw2.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw2.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&out2, &["current working directory", "--bundle path"]);
    }
}

// -----------------------------------------------------------------------------
// Invalid `--limit`, invalid usage, missing & whitespace-only query (`REQ-SRCH-01`, `REQ-SRCH-06`)
// -----------------------------------------------------------------------------

#[test]
fn invalid_limit_invalid_usage_missing_and_whitespace_queries_exit_2_without_panicking() {
    let temp = TempDir::new("search-cli-invalid-args");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    create_dir(&bundle_dir);
    let bundle_str = bundle_dir.display().to_string();

    // 1. Invalid `--limit` (explicit and omitted `--bundle`).
    for bad_limit in [
        "0",
        "00",
        "-1",
        "-0",
        "",
        "abc",
        "1.5",
        "+5",
        " 5",
        "99999999999999999999999999999999999",
    ] {
        let quoted = format!("'{bad_limit}'");
        assert_operational_error(
            &run_okfq(
                [
                    "search",
                    "--bundle",
                    &bundle_str,
                    "term",
                    "--limit",
                    bad_limit,
                ],
                None,
                &cache,
            ),
            &["--limit", &quoted, "okfq help"],
        );
        assert_operational_error(
            &run_okfq(
                ["search", "term", &format!("--limit={bad_limit}")],
                Some(&bundle_dir),
                &cache,
            ),
            &["--limit", &quoted, "okfq help"],
        );
    }

    // 2. Invalid usage: unsupported flags, missing flag values, duplicate flags.
    let usage_cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["search", "--bundle", &bundle_str, "term", "--force"],
            "--force",
        ),
        (
            vec!["search", "--bundle", &bundle_str, "term", "--json"],
            "--json",
        ),
        (
            vec!["search", "--bundle", &bundle_str, "term", "--regex"],
            "--regex",
        ),
        (
            vec!["search", "--bundle", &bundle_str, "term", "--check"],
            "--check",
        ),
        (vec!["search", "term", "--unknown"], "--unknown"),
        (vec!["search", "-n", "5", "term"], "-n"),
        (vec!["search", "--bundle"], "--bundle"),
        (vec!["search", "term", "--limit"], "--limit"),
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "--bundle",
                &bundle_str,
                "term",
            ],
            "--bundle",
        ),
        (
            vec!["search", "term", "--limit", "5", "--limit=10"],
            "--limit",
        ),
        (
            vec!["search", "--no-index", "term", "--no-index"],
            "duplicate --no-index",
        ),
        (vec!["search", "--no-index=true", "term"], "--no-index=true"),
        (vec!["search", "--no-index=", "term"], "--no-index="),
    ];
    for (args, expected_needle) in usage_cases {
        assert_operational_error(
            &run_okfq(&args, Some(&bundle_dir), &cache),
            &[expected_needle, "okfq help"],
        );
    }

    // 3. Missing query (explicit & omitted `--bundle`, including `--` with nothing after).
    for args in [
        vec!["search"],
        vec!["search", "--bundle", &bundle_str],
        vec!["search", "--limit", "5"],
        vec!["search", "--bundle", &bundle_str, "--"],
    ] {
        assert_operational_error(
            &run_okfq(&args, Some(&bundle_dir), &cache),
            &["<query>", "okfq help"],
        );
    }

    // 4. Whitespace-only query (ASCII and Unicode whitespace, with `--bundle` or positional `<bundle>`).
    for args in [
        vec!["search", "--bundle", &bundle_str, ""],
        vec!["search", "--bundle", &bundle_str, "   "],
        vec!["search", "--bundle", &bundle_str, "\t\n"],
        vec!["search", "--bundle", &bundle_str, "\u{3000}"],
        vec!["search", &bundle_str, "   "],
        vec!["search", "--bundle", &bundle_str, "--", "   "],
    ] {
        assert_operational_error(
            &run_okfq(&args, Some(&bundle_dir), &cache),
            &["<query>", "okfq help"],
        );
    }

    // 4b. Conflict between `--bundle` and positional `<bundle>` (2 positionals + `--bundle`) and
    //     3+ positionals produce exact two-line usage diagnostics.
    let conflict = run_okfq(
        ["search", "--bundle", &bundle_str, &bundle_str, "validation"],
        None,
        &cache,
    );
    assert_operational_error(
        &conflict,
        &[
            "cannot specify both --bundle",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_eq!(conflict.stderr.lines().count(), 2);

    let extra_pos = run_okfq(["search", &bundle_str, "foo", "bar"], None, &cache);
    assert_operational_error(
        &extra_pos,
        &[
            "bar",
            "[<bundle>] <query>",
            "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
        ],
    );
    assert_eq!(extra_pos.stderr.lines().count(), 2);

    // 5. Non-UTF-8 arguments handled without panicking.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let raw_bad = OsStr::from_bytes(b"bad-\xff");
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");

        assert_operational_error(
            &run_okfq(
                [
                    OsStr::new("search"),
                    OsStr::new("--limit"),
                    raw_bad,
                    OsStr::new("term"),
                ],
                Some(&bundle_dir),
                &cache,
            ),
            &["--limit", "okfq help"],
        );
        assert_operational_error(
            &run_okfq([OsStr::new("search"), raw_bad], Some(&bundle_dir), &cache),
            &["<query>", "okfq help"],
        );
        assert_operational_error(
            &run_okfq(
                [OsStr::new("search"), OsStr::new("--"), raw_bad],
                Some(&bundle_dir),
                &cache,
            ),
            &["<query>", "okfq help"],
        );
        assert_operational_error(
            &run_okfq([OsStr::new("search"), raw_flag], Some(&bundle_dir), &cache),
            &["--bad-", "okfq help"],
        );
    }

    assert!(!cache.app_cache_dir().exists());
}

// -----------------------------------------------------------------------------
// Auto-build on empty cache, `--no-index` opt-out, corrupt/inaccessible/unwritable
// index, and unreadable bundle (`REQ-SRCH-05`, `REQ-SRCH-06`, `REQ-SRCH-07`)
// -----------------------------------------------------------------------------

#[test]
fn first_search_builds_index_automatically_while_no_index_rejects_missing_index() {
    let temp = TempDir::new("search-cli-auto-build-and-no-index");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Concept\ntitle: Note\n---\n\nValidation content.\n",
    );
    let bundle_before = fingerprint_tree(&bundle_dir);

    // 1. `--no-index` against an empty cache exits 2 with exact diagnostic and creates no files
    //    (explicit `--bundle`, omitted `--bundle`, and `--no-index --quiet`).
    let no_idx_explicit = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&no_idx_explicit);

    let no_idx_omitted = run_okfq(
        ["search", "--no-index", "validation"],
        Some(&bundle_dir),
        &cache,
    );
    assert_missing_or_stale_no_index_error(&no_idx_omitted);

    let no_idx_quiet = run_okfq(
        ["search", "--no-index", "--quiet", "validation"],
        Some(&bundle_dir),
        &cache,
    );
    assert_missing_or_stale_no_index_error(&no_idx_quiet);

    assert!(
        !cache.app_cache_dir().exists(),
        "`search --no-index` on missing index must create zero cache directories"
    );

    // An existing empty per-bundle index directory is also rejected by `--no-index` without writing.
    let empty_idx = cache.expected_index_dir(&bundle_dir);
    create_dir(&empty_idx);
    let empty_idx_before = fingerprint_tree(&empty_idx);
    let empty_no_idx = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&empty_no_idx);
    assert_eq!(fingerprint_tree(&empty_idx), empty_idx_before);

    // 2. Default `okfq search` on an empty cache builds the index automatically (`index: built`),
    //    returns results, exits 0, and leaves the bundle completely untouched.
    let fresh_temp = TempDir::new("search-cli-empty-cache-auto");
    let fresh_cache = IsolatedCache::new(&fresh_temp);
    let auto_first = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &fresh_cache,
    );
    assert_eq!(auto_first.code, Some(0));
    assert_eq!(auto_first.stderr, "okfq search: 1 result (index: built)\n");
    let first_hits = parse_result_lines(&auto_first.stdout);
    assert_eq!(first_hits.len(), 1);
    assert_eq!(first_hits[0].0, "note.md");
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    let built_idx_dir = fresh_cache.expected_index_dir(&bundle_dir);
    assert!(built_idx_dir.join(INDEX_METADATA_FILENAME).is_file());
    let files_and_mtimes_before = snapshot_files_and_mtimes(&built_idx_dir);

    // 3. Repeat `okfq search` on unchanged bundle reports `index: up to date` with NO rewrite
    //    (both contents and exact mtimes of all index files remain untouched).
    let auto_repeat = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &fresh_cache,
    );
    assert_eq!(auto_repeat.code, Some(0));
    assert_eq!(
        auto_repeat.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );
    assert_eq!(auto_repeat.stdout, auto_first.stdout);
    assert_eq!(
        snapshot_files_and_mtimes(&built_idx_dir),
        files_and_mtimes_before
    );

    // 4. `--no-index` against the now up-to-date index succeeds (`exit 0`, `up to date`, no rewrite).
    let no_idx_ok = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &fresh_cache,
    );
    assert_eq!(no_idx_ok.code, Some(0));
    assert_eq!(no_idx_ok.stdout, auto_first.stdout);
    assert_eq!(
        no_idx_ok.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );
    assert_eq!(
        snapshot_files_and_mtimes(&built_idx_dir),
        files_and_mtimes_before
    );
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    // 5. Default `okfq search` on an empty existing index dir with zero matches builds fresh (`index: built`).
    let zero_built = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("nomatchtoken"),
        ],
        None,
        &cache,
    );
    assert_eq!(zero_built.code, Some(0));
    assert!(zero_built.stdout.is_empty());
    assert_eq!(zero_built.stderr, "okfq search: 0 results (index: built)\n");
}

#[test]
fn unreadable_unwritable_and_corrupt_index_behavior_in_default_and_no_index_modes() {
    let temp = TempDir::new("search-cli-corrupt-index");
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Concept\ntitle: Validation\n---\n\nValidation details.\n",
    );

    // Scenarios 1-5 each start from the same freshly built index of `bundle_dir`. Build it once
    // with the CLI and copy the index directory into each scenario's cache, instead of running
    // `okfq index` again for every scenario.
    let seed = TempDir::new("search-pristine-index");
    let seed_cache = IsolatedCache::new(&seed);
    build_bundle_index(&bundle_dir, &seed_cache);
    let pristine_index = seed.child("pristine-index");
    copy_tree(&seed_cache.expected_index_dir(&bundle_dir), &pristine_index);

    // 1. Corrupt `okfq-index-meta.json`: `--no-index` exits 2 naming index dir; default auto-rebuilds.
    {
        let sub = TempDir::new("search-corrupt-meta-json");
        let cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &cache.expected_index_dir(&bundle_dir));
        let idx = cache.expected_index_dir(&bundle_dir);
        fs::write(idx.join(INDEX_METADATA_FILENAME), b"{broken").expect("corrupt writable");

        let no_idx_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--no-index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&no_idx_out, &[&idx.display().to_string()]);

        let repaired = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_eq!(repaired.code, Some(0));
        assert_eq!(repaired.stderr, "okfq search: 1 result (index: rebuilt)\n");
        assert_eq!(parse_result_lines(&repaired.stdout).len(), 1);
    }

    // 2. Missing `okfq-index-meta.json` alongside Tantivy `meta.json`: `--no-index` exits 2; default auto-rebuilds.
    {
        let sub = TempDir::new("search-missing-okfq-meta");
        let cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &cache.expected_index_dir(&bundle_dir));
        let idx = cache.expected_index_dir(&bundle_dir);
        fs::remove_file(idx.join(INDEX_METADATA_FILENAME)).expect("meta removable");

        let no_idx_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--no-index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&no_idx_out, &[&idx.display().to_string()]);

        let repaired = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_eq!(repaired.code, Some(0));
        assert_eq!(repaired.stderr, "okfq search: 1 result (index: rebuilt)\n");
    }

    // 3. Orphan `okfq-index-meta.json` without Tantivy `meta.json`: `--no-index` exits 2; default auto-rebuilds.
    {
        let sub = TempDir::new("search-orphan-okfq-meta");
        let cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &cache.expected_index_dir(&bundle_dir));
        let idx = cache.expected_index_dir(&bundle_dir);
        fs::remove_file(idx.join("meta.json")).expect("tantivy meta removable");

        let no_idx_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--no-index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&no_idx_out, &[&idx.display().to_string()]);

        let repaired = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_eq!(repaired.code, Some(0));
        assert_eq!(repaired.stderr, "okfq search: 1 result (index: rebuilt)\n");
    }

    // 4. Corrupt Tantivy `meta.json`: `--no-index` exits 2; default auto-rebuilds.
    {
        let sub = TempDir::new("search-corrupt-tantivy-meta");
        let cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &cache.expected_index_dir(&bundle_dir));
        let idx = cache.expected_index_dir(&bundle_dir);
        fs::write(idx.join("meta.json"), b"not tantivy json").expect("corrupt meta.json writable");

        let no_idx_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--no-index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&no_idx_out, &[&idx.display().to_string()]);

        let repaired = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_eq!(repaired.code, Some(0));
        assert_eq!(repaired.stderr, "okfq search: 1 result (index: rebuilt)\n");
    }

    // 5. Incompatible `schema_version` and `tokenizer_signature`: `--no-index` exits 2; default auto-rebuilds.
    for bad_meta in [
        "{\"schema_version\":999,\"tokenizer_signature\":\"vaporetto:bccwj-suw_c1.0+en_stem:v1\",\"documents\":[]}\n",
        "{\"schema_version\":1,\"tokenizer_signature\":\"other-tokenizer\",\"documents\":[]}\n",
    ] {
        let sub = TempDir::new("search-incompatible-meta");
        let cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &cache.expected_index_dir(&bundle_dir));
        let idx = cache.expected_index_dir(&bundle_dir);
        fs::write(idx.join(INDEX_METADATA_FILENAME), bad_meta).expect("bad meta writable");

        let no_idx_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--no-index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&no_idx_out, &[&idx.display().to_string(), "incompatible"]);

        let repaired = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_eq!(repaired.code, Some(0));
        assert_eq!(repaired.stderr, "okfq search: 1 result (index: rebuilt)\n");
    }

    // 6. Regular file at index directory path (operational error in both modes).
    {
        let sub = TempDir::new("search-file-at-index");
        let cache = IsolatedCache::new(&sub);
        let idx = cache.expected_index_dir(&bundle_dir);
        write_file(&idx, b"not a directory");

        for extra in [None, Some("--no-index")] {
            let mut args = vec![
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ];
            if let Some(flag) = extra {
                args.push(OsStr::new(flag));
            }
            let out = run_okfq(&args, None, &cache);
            assert_operational_error(&out, &[&idx.display().to_string(), "not a directory"]);
        }
    }

    // 7. Regular file at application cache root and cache root overlapping `--bundle`.
    {
        let sub = TempDir::new("search-file-at-cache-root");
        let cache = IsolatedCache::new(&sub);
        let app_cache = cache.app_cache_dir();
        write_file(&app_cache, b"not a directory");

        let out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&out, &[&app_cache.display().to_string(), "not a directory"]);

        let mut overlap_cmd = Command::new(OKFQ_BIN);
        overlap_cmd
            .args([
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ])
            .env("HOME", &bundle_dir)
            .env("XDG_CACHE_HOME", bundle_dir.join("nested-cache"));
        let raw = output_under_lock(&mut overlap_cmd).expect("okfq executes on overlapping cache");
        let overlap_out = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&overlap_out, &["overlaps the canonical bundle root"]);
    }

    // 8. Symlink escaping cache root at index directory path (Unix).
    #[cfg(unix)]
    {
        let sub = TempDir::new("search-symlink-escape-index");
        let cache = IsolatedCache::new(&sub);
        let outside = sub.child("outside");
        write_file(&outside.join("keep.txt"), b"untouched");
        let outside_before = fingerprint_tree(&outside);

        let idx = cache.expected_index_dir(&bundle_dir);
        create_dir(idx.parent().expect("index parent exists"));
        symlink(&outside, &idx);

        let out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&out, &[&idx.display().to_string()]);
        assert_eq!(fingerprint_tree(&outside), outside_before);
    }

    // 9. Unreadable (`0o000`) index directory and unwritable (`0o555`) cache/index directory on Unix.
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let sub = TempDir::new("search-unreadable-index");
        let cache = IsolatedCache::new(&sub);
        build_bundle_index(&bundle_dir, &cache);
        let idx = cache.expected_index_dir(&bundle_dir);
        let _guard = UnreadableGuard::new(idx.clone(), 0o755);

        let out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&out, &[&idx.display().to_string()]);
        drop(_guard);

        // Unwritable (`0o555`) cache root when index is absent -> operational error (exit 2).
        let sub_ro_cache = TempDir::new("search-unwritable-cache");
        let cache_ro = IsolatedCache::new(&sub_ro_cache);
        let app_cache = cache_ro.app_cache_dir();
        create_dir(&app_cache);
        let _ro_cache_guard = ReadOnlyDirGuard::new(app_cache.clone());
        let ro_absent = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache_ro,
        );
        assert_operational_error(&ro_absent, &[&app_cache.display().to_string()]);
        drop(_ro_cache_guard);

        // Unwritable (`0o555`) index directory when index is stale -> operational error (exit 2),
        // preserving existing index files untouched.
        let sub_ro_stale = TempDir::new("search-unwritable-stale-index");
        let cache_ro_stale = IsolatedCache::new(&sub_ro_stale);
        let stale_bundle = sub_ro_stale.child("bundle");
        write_file(
            &stale_bundle.join("note.md"),
            "---\ntype: Concept\ntitle: Original\n---\n\nOriginal details.\n",
        );
        build_bundle_index(&stale_bundle, &cache_ro_stale);
        let stale_idx = cache_ro_stale.expected_index_dir(&stale_bundle);
        let stale_idx_before = fingerprint_tree(&stale_idx);
        write_file(
            &stale_bundle.join("note.md"),
            "---\ntype: Concept\ntitle: Updated\n---\n\nUpdated details.\n",
        );
        let _ro_idx_guard = ReadOnlyDirGuard::new(stale_idx.clone());
        let ro_stale = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                stale_bundle.as_os_str(),
                OsStr::new("Updated"),
            ],
            None,
            &cache_ro_stale,
        );
        assert_operational_error(&ro_stale, &[&stale_idx.display().to_string()]);
        drop(_ro_idx_guard);
        assert_eq!(fingerprint_tree(&stale_idx), stale_idx_before);
    }
}

#[test]
fn unreadable_bundle_or_file_exits_2_for_explicit_and_omitted_bundle() {
    let temp = TempDir::new("search-cli-unreadable-bundle");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Concept\ntitle: Note\n---\n\nValidation text.\n",
    );
    build_bundle_index(&bundle_dir, &cache);
    let idx = cache.expected_index_dir(&bundle_dir);
    assert!(idx.starts_with(temp.path()));
    let idx_before = fingerprint_tree(&idx);

    // Add a non-UTF-8 `.md` file so freshness inspection fails cleanly on all platforms.
    let bad_md = bundle_dir.join("sub/invalid.md");
    write_file(&bad_md, [0xff_u8, 0xfe_u8]);

    let explicit = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("validation"),
        ],
        None,
        &cache,
    );
    assert_operational_error(
        &explicit,
        &[&bundle_dir.display().to_string(), "sub/invalid.md"],
    );

    let omitted = run_okfq(["search", "validation"], Some(&bundle_dir), &cache);
    assert_operational_error(&omitted, &["sub/invalid.md"]);
    assert_eq!(fingerprint_tree(&idx), idx_before);
    fs::remove_file(&bad_md).expect("remove non-utf8 fixture");

    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_md = bundle_dir.join("locked/doc.md");
        write_file(
            &locked_md,
            "---\ntype: Concept\ntitle: Locked\n---\n\nLocked.\n",
        );
        let _guard = UnreadableGuard::new(locked_md, 0o600);
        let out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("validation"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&out, &[&bundle_dir.display().to_string(), "locked/doc.md"]);
        assert_eq!(fingerprint_tree(&idx), idx_before);

        // The `JSON error object` of the same situation.
        let out = run_okfq(
            [
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_dir.display().to_string(),
                "validation",
            ],
            None,
            &cache,
        );
        assert_json_error(
            &out,
            "file_unreadable",
            &[&bundle_dir.display().to_string(), "locked/doc.md"],
        );
        assert_eq!(fingerprint_tree(&idx), idx_before);

        // Row 23 (`omitted`): the permission-denied `.md` file with `--bundle` omitted, from
        // `index absent`, in `text` and as a `JSON error object`. The diagnostic names the bundle
        // root as reported by the current working directory, which is canonical.
        let absent = temp.child("absent-bundle");
        write_file(
            &absent.join("note.md"),
            "---\ntype: Concept\ntitle: Note\n---\n\nValidation text.\n",
        );
        let absent_locked = absent.join("locked/doc.md");
        write_file(
            &absent_locked,
            "---\ntype: Concept\ntitle: Locked\n---\n\nLocked.\n",
        );
        let _absent_guard = UnreadableGuard::new(absent_locked, 0o600);
        let absent_canonical = fs::canonicalize(&absent).expect("bundle canonicalizes");
        let absent_needles = [&absent_canonical.display().to_string(), "locked/doc.md"];
        assert_operational_error(
            &run_okfq(["search", "validation"], Some(&absent), &cache),
            &absent_needles,
        );
        assert_json_error(
            &run_okfq(
                ["search", "--format", "json", "validation"],
                Some(&absent),
                &cache,
            ),
            "file_unreadable",
            &absent_needles,
        );
        assert!(!cache.expected_index_dir(&absent).exists());
    }

    // Row 22 and row 23 without permission bits (Linux): an in-bundle `.md` file reached through an
    // in-bundle symbolic link whose canonical path is longer than `PATH_MAX`. Inspecting it with
    // `symlink_metadata` fails with an I/O error for every user, including a privileged runner.
    #[cfg(target_os = "linux")]
    {
        let long = temp.child("long-path");
        write_file(
            &long.join("note.md"),
            "---\ntype: Concept\ntitle: Note\n---\n\nValidation text.\n",
        );
        let segment = "d".repeat(200);
        let long_canonical = fs::canonicalize(&long).expect("bundle canonicalizes");
        let mut deep = long_canonical.clone();
        let mut depth = 0;
        while depth < 64 && fs::create_dir(deep.join(&segment)).is_ok() {
            deep = deep.join(&segment);
            depth += 1;
        }
        assert!(depth < 64, "no directory creation limit reached");
        symlink(deep.as_path(), &long.join("a"));
        let long_name = format!("{}.md", "f".repeat(250));
        write_file(
            &long.join("a").join(&long_name),
            "---\ntype: Concept\ntitle: Long\n---\n\nLong.\n",
        );
        let relative = format!("a/{long_name}");
        let long_str = long.display().to_string();
        let canonical_str = long_canonical.display().to_string();
        let explicit_needles: [&str; 2] = [&long_str, &relative];
        let canonical_needles: [&str; 2] = [&canonical_str, &relative];
        assert_operational_error(
            &run_okfq(
                [
                    "search",
                    "--bundle",
                    &long.display().to_string(),
                    "validation",
                ],
                None,
                &cache,
            ),
            &explicit_needles,
        );
        assert_json_error(
            &run_okfq(
                [
                    "search",
                    "--format",
                    "json",
                    "--bundle",
                    &long.display().to_string(),
                    "validation",
                ],
                None,
                &cache,
            ),
            "entry_unreadable",
            &explicit_needles,
        );
        assert_operational_error(
            &run_okfq(["search", "validation"], Some(&long), &cache),
            &canonical_needles,
        );
        assert_json_error(
            &run_okfq(
                ["search", "--format", "json", "validation"],
                Some(&long),
                &cache,
            ),
            "entry_unreadable",
            &canonical_needles,
        );
        assert!(!cache.expected_index_dir(&long).exists());
    }
}

// -----------------------------------------------------------------------------
// Multilingual queries, option ordering, `--`, zero-token & zero-match queries
// (`REQ-SRCH-01`, `REQ-SRCH-02`, `REQ-SRCH-03`, `REQ-SRCH-04`)
// -----------------------------------------------------------------------------

#[test]
fn japanese_english_stemming_mixed_language_option_ordering_and_double_dash_queries() {
    let temp = TempDir::new("search-cli-multilingual");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("ja/concept.md"),
        "---\ntype: Concept\ntitle: 日本語検索\ndescription: 形態素解析\n---\n\n# 検索エンジン\n\n日本語の全文検索エンジンで概念を検索する。\n",
    );
    write_file(
        &bundle_dir.join("en/table-layout.md"),
        "---\ntype: Concept\ntitle: Table Layout\ndescription: Column alignment\n---\n\n# Formatting\n\nEach table aligns every column using Unicode width.\n",
    );
    write_file(
        &bundle_dir.join("mixed/cli-flags.md"),
        "---\ntype: Concept\ntitle: 検索 Engine Options\n---\n\n# Flags\n\nThe --limit option and -flag token work alongside 日本語 検索 engine queries.\n",
    );
    build_bundle_index(&bundle_dir, &cache);

    // 1. Japanese query.
    let ja_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("日本語検索"),
        ],
        None,
        &cache,
    );
    assert_eq!(ja_out.code, Some(0));
    let ja_lines = parse_result_lines(&ja_out.stdout);
    assert!(!ja_lines.is_empty());
    assert_eq!(
        ja_out.stderr,
        format!(
            "okfq search: {} results (index: up to date)\n",
            ja_lines.len()
        )
    );
    assert_eq!(ja_lines[0].0, "ja/concept.md");

    // 2. English stemming query (`tables` matches `table`).
    let en_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("tables"),
        ],
        None,
        &cache,
    );
    assert_eq!(en_out.code, Some(0));
    assert_eq!(en_out.stderr, "okfq search: 1 result (index: up to date)\n");
    let en_lines = parse_result_lines(&en_out.stdout);
    assert_eq!(en_lines.len(), 1);
    assert_eq!(en_lines[0].0, "en/table-layout.md");
    assert!(en_lines[0].1.contains("table"));

    // 3. Mixed-language query with flags in any order, positional `<bundle> <query>`, and omitted `--bundle` parity.
    let mixed_explicit = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("検索 engine"),
            OsStr::new("--limit=2"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    let mixed_positional = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("--limit=2"),
            OsStr::new("検索 engine"),
        ],
        None,
        &cache,
    );
    let mixed_omitted = run_okfq(
        ["search", "検索 engine", "--limit", "2"],
        Some(&bundle_dir),
        &cache,
    );
    assert_eq!(mixed_explicit.code, Some(0));
    assert_eq!(
        mixed_explicit.stderr,
        "okfq search: 2 results (index: up to date)\n"
    );
    assert_eq!(mixed_explicit, mixed_positional);
    assert_eq!(mixed_explicit, mixed_omitted);
    let mixed_lines = parse_result_lines(&mixed_explicit.stdout);
    assert_eq!(mixed_lines.len(), 2);
    assert_eq!(mixed_lines[0].0, "mixed/cli-flags.md");

    // Reversed `<query> <bundle>` order treats the first positional as `<bundle>` and fails cleanly.
    let reversed = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("検索"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_operational_error(&reversed, &["--bundle path", "検索"]);

    // 4. `--` terminates option parsing so `-flag --limit` and `--no-index` are searched as plain
    //    text (with `--bundle`, positional `<bundle>`, or `--no-index` before `--`).
    let dd_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--"),
            OsStr::new("-flag --limit"),
        ],
        None,
        &cache,
    );
    let dd_positional = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("--"),
            OsStr::new("-flag --limit"),
        ],
        None,
        &cache,
    );
    assert_eq!(dd_out.code, Some(0));
    assert_eq!(dd_out.stderr, "okfq search: 1 result (index: up to date)\n");
    assert_eq!(dd_out, dd_positional);
    let dd_lines = parse_result_lines(&dd_out.stdout);
    assert_eq!(dd_lines.len(), 1);
    assert_eq!(dd_lines[0].0, "mixed/cli-flags.md");

    let dd_no_index_query = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--"),
            OsStr::new("--no-index"),
        ],
        None,
        &cache,
    );
    assert_eq!(dd_no_index_query.code, Some(0));
    assert_eq!(
        dd_no_index_query.stderr,
        "okfq search: 0 results (index: up to date)\n"
    );
    assert!(dd_no_index_query.stdout.is_empty());

    // 5. Special query syntax characters do not fail or act as field/regex operators;
    //    unmatched, punctuation-only, and stop-word-only queries exit 0 with empty stdout.
    for zero_query in [
        "zzz-no-match",
        "!!!",
        "... --- ???",
        "the and of",
        "title:nomatch (a OR b) +c -d * ? [x] \"y\"",
    ] {
        let zero_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new(zero_query),
            ],
            None,
            &cache,
        );
        assert_eq!(zero_out.code, Some(0), "query {zero_query:?} failed");
        assert!(
            zero_out.stdout.is_empty(),
            "expected empty stdout for {zero_query:?}, got {:?}",
            zero_out.stdout
        );
        assert_eq!(
            zero_out.stderr,
            "okfq search: 0 results (index: up to date)\n"
        );
    }

    // 6. Empty-bundle index always returns exit 0 with empty stdout.
    let empty_bundle = temp.child("empty-bundle");
    create_dir(&empty_bundle);
    build_bundle_index(&empty_bundle, &cache);
    let empty_search = run_okfq(["search", "anything"], Some(&empty_bundle), &cache);
    assert_eq!(empty_search.code, Some(0));
    assert!(empty_search.stdout.is_empty());
    assert_eq!(
        empty_search.stderr,
        "okfq search: 0 results (index: up to date)\n"
    );
}

// -----------------------------------------------------------------------------
// BM25 field-weight ranking (`title` 3.0 > `headings` 2.0 > `body` 1.0) & tie-breaking
// (`REQ-SRCH-03`)
// -----------------------------------------------------------------------------

#[test]
fn bm25_field_weight_ranking_title_above_headings_above_body_and_path_tie_breaking() {
    let temp = TempDir::new("search-cli-ranking");
    let cache = IsolatedCache::new(&temp);

    // 1. English ranking: `title` (3.0) > ATX heading (2.0) > body (1.0), plus equal-score ties
    //    ordered lexicographically by bundle-relative path (including `z_title.md` beating
    //    `a_body.md` despite later filename!).
    let en_bundle = temp.child("en-rank");
    write_file(
        &en_bundle.join("a_body.md"),
        "---\ntype: Concept\ntitle: General Notes\ndescription: Body only\n---\n\n# Overview\n\nDetailed quartz notes.\n",
    );
    write_file(
        &en_bundle.join("m_heading.md"),
        "---\ntype: Concept\ntitle: General Notes\ndescription: Heading match\n---\n\n## quartz\n\nUnrelated paragraph words.\n",
    );
    write_file(
        &en_bundle.join("z_title.md"),
        "---\ntype: Concept\ntitle: quartz\ndescription: Title match summary\n---\n\n# Overview\n\nUnrelated paragraph words.\n",
    );
    build_bundle_index(&en_bundle, &cache);

    let en_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            en_bundle.as_os_str(),
            OsStr::new("quartz"),
        ],
        None,
        &cache,
    );
    assert_eq!(en_out.code, Some(0));
    assert_eq!(
        en_out.stderr,
        "okfq search: 3 results (index: up to date)\n"
    );
    let en_paths: Vec<&str> = parse_result_lines(&en_out.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(en_paths, vec!["z_title.md", "m_heading.md", "a_body.md"]);

    // 2. Japanese ranking: `title` (3.0) > ATX heading (2.0) > body (1.0).
    let ja_bundle = temp.child("ja-rank");
    write_file(
        &ja_bundle.join("a_body.md"),
        "---\ntype: Concept\ntitle: 一般資料\ndescription: 本文一致\n---\n\n# 概要\n\n制約について説明する。\n",
    );
    write_file(
        &ja_bundle.join("m_heading.md"),
        "---\ntype: Concept\ntitle: 一般資料\ndescription: 見出し一致\n---\n\n### 制約\n\n関係のない段落文章。\n",
    );
    write_file(
        &ja_bundle.join("z_title.md"),
        "---\ntype: Concept\ntitle: 制約\ndescription: タイトル一致\n---\n\n# 概要\n\n関係のない段落文章。\n",
    );
    build_bundle_index(&ja_bundle, &cache);

    let ja_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            ja_bundle.as_os_str(),
            OsStr::new("制約"),
        ],
        None,
        &cache,
    );
    assert_eq!(ja_out.code, Some(0));
    assert_eq!(
        ja_out.stderr,
        "okfq search: 3 results (index: up to date)\n"
    );
    let ja_paths: Vec<&str> = parse_result_lines(&ja_out.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(ja_paths, vec!["z_title.md", "m_heading.md", "a_body.md"]);

    // 3. Mixed-language ranking: `title` > `headings` > `body`.
    let mix_bundle = temp.child("mix-rank");
    write_file(
        &mix_bundle.join("a_body.md"),
        "---\ntype: Concept\ntitle: Memo\ndescription: Body\n---\n\n# Notes\n\n検索 bm25 memo.\n",
    );
    write_file(
        &mix_bundle.join("m_heading.md"),
        "---\ntype: Concept\ntitle: Memo\ndescription: Heading\n---\n\n## 検索 bm25\n\nOther words here.\n",
    );
    write_file(
        &mix_bundle.join("z_title.md"),
        "---\ntype: Concept\ntitle: 検索 bm25\ndescription: Title\n---\n\n# Notes\n\nOther words here.\n",
    );
    build_bundle_index(&mix_bundle, &cache);

    let mix_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            mix_bundle.as_os_str(),
            OsStr::new("検索 bm25"),
        ],
        None,
        &cache,
    );
    assert_eq!(mix_out.code, Some(0));
    assert_eq!(
        mix_out.stderr,
        "okfq search: 3 results (index: up to date)\n"
    );
    let mix_paths: Vec<&str> = parse_result_lines(&mix_out.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(mix_paths, vec!["z_title.md", "m_heading.md", "a_body.md"]);

    // 4. Deterministic ascending Unicode code point tie-breaking for identical scores.
    let tie_bundle = temp.child("tie-rank");
    let identical_doc = "---\ntype: Concept\ntitle: Identical\n---\n\nExact tie token cobalt.\n";
    for rel in ["b.md", "Z.md", "a.md", "dir/c.md", "日本語.md"] {
        write_file(&tie_bundle.join(rel), identical_doc);
    }
    build_bundle_index(&tie_bundle, &cache);

    let tie_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            tie_bundle.as_os_str(),
            OsStr::new("cobalt"),
        ],
        None,
        &cache,
    );
    assert_eq!(tie_out.code, Some(0));
    assert_eq!(
        tie_out.stderr,
        "okfq search: 5 results (index: up to date)\n"
    );
    let tie_paths: Vec<&str> = parse_result_lines(&tie_out.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(
        tie_paths,
        vec!["Z.md", "a.md", "b.md", "dir/c.md", "日本語.md"]
    );
}

// -----------------------------------------------------------------------------
// Snippet formatting, 120-column UAX #11 elisions, and `title-only` fallbacks (`REQ-SRCH-04`)
// -----------------------------------------------------------------------------

#[test]
fn snippets_enforce_120_uax11_columns_elisions_and_title_only_description_title_fallbacks() {
    let temp = TempDir::new("search-cli-snippets");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    // 1. Long multi-line English body passage (> 160 ASCII cols) -> single line, <= 120 cols, `...`.
    write_file(
        &bundle_dir.join("long-en.md"),
        "---\ntype: Concept\ntitle: Long English\n---\n\nThis is a very long opening sentence with many ordinary words before the middle keyword\nsapphire appears deep inside the paragraph and continues with plenty of trailing words so that both leading and trailing elision can be exercised cleanly.\n",
    );

    // 2. Long Japanese passage (> 75 full-width chars = > 150 UAX #11 display cols) -> <= 120 cols, `...`.
    write_file(
        &bundle_dir.join("long-ja.md"),
        "---\ntype: Concept\ntitle: 長文概念\n---\n\nこれは非常に長い日本語の説明文であり、前半部分にも多数の全角文字が連続して配置されており、中央付近に検索対象である瑠璃色という語句が登場し、後半部分にも多数の全角文字が連続して続くことで表示幅百二十列の制限と省略記号を確認するための段落である。\n",
    );

    // 3. Title-only matches exercising `description` fallback and all absent/non-string
    //    `description` fallbacks to `title`.
    write_file(
        &bundle_dir.join("title-with-desc.md"),
        "---\ntype: Concept\ntitle: Onyxtitle\ndescription: Concise fallback description for title-only match.\n---\n\nUnrelated body text.\n",
    );
    write_file(
        &bundle_dir.join("title-long-desc.md"),
        "---\ntype: Concept\ntitle: Peridottitle\ndescription: A very long frontmatter description exceeding one hundred and twenty monospace display columns so that trailing ellipsis truncation must be applied cleanly at output time.\n---\n\nUnrelated body text.\n",
    );
    write_file(
        &bundle_dir.join("title-no-desc.md"),
        "---\ntype: Concept\ntitle: Opaltitle\n---\n\nUnrelated body text.\n",
    );
    write_file(
        &bundle_dir.join("title-null-desc.md"),
        "---\ntype: Concept\ntitle: Topaztitle\ndescription: null\n---\n\nUnrelated body text.\n",
    );
    write_file(
        &bundle_dir.join("title-empty-desc.md"),
        "---\ntype: Concept\ntitle: Garnettitle\ndescription: \"   \"\n---\n\nUnrelated body text.\n",
    );
    write_file(
        &bundle_dir.join("title-list-desc.md"),
        "---\ntype: Concept\ntitle: Beryltitle\ndescription: []\n---\n\nUnrelated body text.\n",
    );
    build_bundle_index(&bundle_dir, &cache);

    // Long English passage.
    let en_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("sapphire"),
        ],
        None,
        &cache,
    );
    assert_eq!(en_out.code, Some(0));
    let en_hits = parse_result_lines(&en_out.stdout);
    assert_eq!(en_hits.len(), 1);
    assert_eq!(en_hits[0].0, "long-en.md");
    assert!(en_hits[0].1.contains("[[sapphire]]"));
    assert!(en_hits[0].1.contains("..."));
    assert!(display_width(&strip_snippet_markers(en_hits[0].1)) <= DEFAULT_SNIPPET_MAX_COLUMNS);

    // Long Japanese passage (UAX #11 Wide characters = 2 columns each).
    let ja_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("瑠璃色"),
        ],
        None,
        &cache,
    );
    assert_eq!(ja_out.code, Some(0));
    let ja_hits = parse_result_lines(&ja_out.stdout);
    assert_eq!(ja_hits.len(), 1);
    assert_eq!(ja_hits[0].0, "long-ja.md");
    assert!(ja_hits[0].1.contains("[[瑠璃色]]"));
    assert!(ja_hits[0].1.contains("..."));
    assert!(display_width(&strip_snippet_markers(ja_hits[0].1)) <= DEFAULT_SNIPPET_MAX_COLUMNS);

    // Title-only with concise description.
    let desc_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("Onyxtitle"),
        ],
        None,
        &cache,
    );
    assert_eq!(desc_out.code, Some(0));
    let desc_hits = parse_result_lines(&desc_out.stdout);
    assert_eq!(
        desc_hits,
        vec![(
            "title-with-desc.md",
            "Concise fallback description for title-only match."
        )]
    );

    // Title-only with long description (> 120 cols) truncated with trailing `...`.
    let long_desc_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("Peridottitle"),
        ],
        None,
        &cache,
    );
    assert_eq!(long_desc_out.code, Some(0));
    let long_desc_hits = parse_result_lines(&long_desc_out.stdout);
    assert_eq!(long_desc_hits.len(), 1);
    assert_eq!(long_desc_hits[0].0, "title-long-desc.md");
    assert!(long_desc_hits[0].1.ends_with("..."));
    assert!(display_width(long_desc_hits[0].1) <= DEFAULT_SNIPPET_MAX_COLUMNS);

    // Title-only without usable description falls back to frontmatter `title` (marked).
    for (query, expected_path, expected_title) in [
        ("Opaltitle", "title-no-desc.md", "[[Opaltitle]]"),
        ("Topaztitle", "title-null-desc.md", "[[Topaztitle]]"),
        ("Garnettitle", "title-empty-desc.md", "[[Garnettitle]]"),
        ("Beryltitle", "title-list-desc.md", "[[Beryltitle]]"),
    ] {
        let out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new(query),
            ],
            None,
            &cache,
        );
        assert_eq!(out.code, Some(0));
        let hits = parse_result_lines(&out.stdout);
        assert_eq!(hits, vec![(expected_path, expected_title)]);
    }
}

// -----------------------------------------------------------------------------
// Default limit (20) and `--limit <n>` truncation (`REQ-SRCH-01`, `REQ-SRCH-04`)
// -----------------------------------------------------------------------------

#[test]
fn default_limit_20_and_explicit_limit_truncation_with_deterministic_tie_breaking() {
    let temp = TempDir::new("search-cli-limits");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    for i in 1..=25 {
        write_file(
            &bundle_dir.join(format!("c{i:02}.md")),
            "---\ntype: Concept\ntitle: Shared Concept\n---\n\nIdentical body with emerald.\n",
        );
    }
    build_bundle_index(&bundle_dir, &cache);

    let default_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("emerald"),
        ],
        None,
        &cache,
    );
    let explicit_20 = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("emerald"),
            OsStr::new("--limit"),
            OsStr::new("20"),
        ],
        None,
        &cache,
    );
    assert_eq!(default_out.code, Some(0));
    assert_eq!(
        default_out.stderr,
        "okfq search: 20 results (index: up to date)\n"
    );
    assert_eq!(default_out, explicit_20);

    let default_paths: Vec<&str> = parse_result_lines(&default_out.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(default_paths.len(), 20);
    assert_eq!(default_paths[0], "c01.md");
    assert_eq!(default_paths[19], "c20.md");

    let limit_3 = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("emerald"),
            OsStr::new("--limit"),
            OsStr::new("3"),
        ],
        None,
        &cache,
    );
    assert_eq!(limit_3.code, Some(0));
    assert_eq!(
        limit_3.stderr,
        "okfq search: 3 results (index: up to date)\n"
    );
    let limit_3_paths: Vec<&str> = parse_result_lines(&limit_3.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(limit_3_paths, vec!["c01.md", "c02.md", "c03.md"]);

    // Omitted `--bundle` with `--limit 5`.
    let omitted_5 = run_okfq(
        ["search", "emerald", "--limit", "5"],
        Some(&bundle_dir),
        &cache,
    );
    assert_eq!(omitted_5.code, Some(0));
    assert_eq!(
        omitted_5.stderr,
        "okfq search: 5 results (index: up to date)\n"
    );
    let omitted_5_paths: Vec<&str> = parse_result_lines(&omitted_5.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(
        omitted_5_paths,
        vec!["c01.md", "c02.md", "c03.md", "c04.md", "c05.md"]
    );
}

// -----------------------------------------------------------------------------
// Automatic rebuild on concept changes, `--no-index` stale rejection, and
// excluded-file non-staleness (`REQ-SRCH-05`, `REQ-SRCH-07`)
// -----------------------------------------------------------------------------

#[test]
fn modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites()
 {
    let temp = TempDir::new("search-cli-auto-rebuild");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\ntitle: Original Concept\n---\n\nOriginal indexed token jasper.\n",
    );
    write_file(
        &bundle_dir.join("b.md"),
        "---\ntype: Concept\ntitle: Second Concept\n---\n\nSecond indexed token jasper.\n",
    );
    build_bundle_index(&bundle_dir, &cache);
    let idx_dir = cache.expected_index_dir(&bundle_dir);
    let idx_mtimes_v1 = snapshot_files_and_mtimes(&idx_dir);

    // Modifying/adding excluded non-concept files must NOT trigger a rebuild (files & mtimes untouched).
    write_file(&bundle_dir.join("README.md"), "# Updated readme\n");
    write_file(&bundle_dir.join("index.md"), "# Index\n");
    write_file(&bundle_dir.join("assets/data.json"), "{\"k\":2}\n");
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        "---\ntype: Concept\ntitle: Hidden\n---\nHidden\n",
    );
    let still_fresh = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("jasper"),
        ],
        None,
        &cache,
    );
    assert_eq!(still_fresh.code, Some(0));
    assert_eq!(
        still_fresh.stderr, "okfq search: 2 results (index: up to date)\n",
        "excluded non-concept changes must not trigger rebuild: {:?}",
        still_fresh.stderr
    );
    assert_eq!(parse_result_lines(&still_fresh.stdout).len(), 2);
    assert_eq!(snapshot_files_and_mtimes(&idx_dir), idx_mtimes_v1);

    // Now modify `a.md` and add `c.md` -> existing index becomes stale.
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\ntitle: Revised Concept\n---\n\nBrand new token malachite.\n",
    );
    write_file(
        &bundle_dir.join("c.md"),
        "---\ntype: Concept\ntitle: Added Concept\n---\n\nAnother new token malachite.\n",
    );
    let bundle_before = fingerprint_tree(&bundle_dir);

    // 1. `--no-index` against the stale index exits 2 with exact diagnostic and performs zero writes
    //    (both explicit `--bundle` and `--no-index --quiet`).
    let stale_no_idx = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("malachite"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&stale_no_idx);

    let stale_no_idx_quiet = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
            OsStr::new("malachite"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&stale_no_idx_quiet);
    assert_eq!(snapshot_files_and_mtimes(&idx_dir), idx_mtimes_v1);

    // 2. Default `okfq search` automatically rebuilds (`index: rebuilt`), emits NO stale notice,
    //    and immediately returns the newly added/modified concepts.
    let rebuilt_hit = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("malachite"),
        ],
        None,
        &cache,
    );
    assert_eq!(rebuilt_hit.code, Some(0));
    assert_eq!(
        rebuilt_hit.stderr,
        "okfq search: 2 results (index: rebuilt)\n"
    );
    assert!(!rebuilt_hit.stderr.contains("notice:"));
    let rebuilt_paths: Vec<&str> = parse_result_lines(&rebuilt_hit.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(rebuilt_paths, vec!["a.md", "c.md"]);
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    // 3. Subsequent search on unchanged bundle reports `index: up to date` with NO rewrite
    //    (verify exact file contents and mtimes are unchanged), and `--no-index` now succeeds!
    let idx_mtimes_v2 = snapshot_files_and_mtimes(&idx_dir);
    let repeat_hit = run_okfq(["search", "malachite"], Some(&bundle_dir), &cache);
    assert_eq!(repeat_hit.code, Some(0));
    assert_eq!(repeat_hit.stdout, rebuilt_hit.stdout);
    assert_eq!(
        repeat_hit.stderr,
        "okfq search: 2 results (index: up to date)\n"
    );
    assert_eq!(snapshot_files_and_mtimes(&idx_dir), idx_mtimes_v2);

    let no_idx_after_rebuild = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--limit"),
            OsStr::new("1"),
            bundle_dir.as_os_str(),
            OsStr::new("malachite"),
        ],
        None,
        &cache,
    );
    assert_eq!(no_idx_after_rebuild.code, Some(0));
    assert_eq!(
        no_idx_after_rebuild.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );
    assert_eq!(parse_result_lines(&no_idx_after_rebuild.stdout).len(), 1);
    assert_eq!(snapshot_files_and_mtimes(&idx_dir), idx_mtimes_v2);

    // 4. Modify again and run with `--quiet`: rebuilds silently (empty stderr) and finds new token.
    write_file(
        &bundle_dir.join("c.md"),
        "---\ntype: Concept\ntitle: Quiet Refresh\n---\n\nQuietly refreshed token azurite.\n",
    );
    let rebuilt_quiet = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
            OsStr::new("azurite"),
        ],
        None,
        &cache,
    );
    assert_eq!(rebuilt_quiet.code, Some(0));
    assert!(rebuilt_quiet.stderr.is_empty());
    let quiet_paths: Vec<&str> = parse_result_lines(&rebuilt_quiet.stdout)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(quiet_paths, vec!["c.md"]);

    // 5. Remove `c.md` -> omitted `--bundle` search for `azurite` rebuilds and emits 0 results (`index: rebuilt`).
    fs::remove_file(bundle_dir.join("c.md")).expect("c.md removable");
    let rebuilt_zero = run_okfq(["search", "azurite"], Some(&bundle_dir), &cache);
    assert_eq!(rebuilt_zero.code, Some(0));
    assert!(rebuilt_zero.stdout.is_empty());
    assert_eq!(
        rebuilt_zero.stderr,
        "okfq search: 0 results (index: rebuilt)\n"
    );
}

// -----------------------------------------------------------------------------
// Strictly read-only, byte-repeatable, broken stdout, and `docs/` dogfood (`REQ-SRCH-07`)
// -----------------------------------------------------------------------------

#[test]
fn strictly_read_only_on_readonly_index_dir_byte_repeatable_broken_stdout_and_docs_dogfood() {
    let temp = TempDir::new("search-cli-readonly-and-docs");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("guide.md"),
        "---\ntype: Concept\ntitle: Read Only Verification\n---\n\nSearch never creates lock files or writes to disk.\n",
    );
    build_bundle_index(&bundle_dir, &cache);

    let idx_dir = cache.expected_index_dir(&bundle_dir);
    for lock_name in [".tantivy-meta.lock", ".tantivy-writer.lock"] {
        let lock_path = idx_dir.join(lock_name);
        if lock_path.exists() {
            fs::remove_file(&lock_path).expect("writer lock file removable");
        }
    }

    let bundle_before = fingerprint_tree(&bundle_dir);
    let cache_before = fingerprint_tree(&cache.app_cache_dir());

    #[cfg(unix)]
    let _ro_guard = if permission_bits_are_enforced() {
        Some(ReadOnlyDirGuard::new(idx_dir.clone()))
    } else {
        None
    };

    let run_1 = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("lock files"),
        ],
        None,
        &cache,
    );
    let run_2 = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("lock files"),
        ],
        None,
        &cache,
    );
    assert_eq!(run_1.code, Some(0));
    assert_eq!(run_1.stderr, "okfq search: 1 result (index: up to date)\n");
    assert_eq!(run_1, run_2);
    assert_eq!(parse_result_lines(&run_1.stdout).len(), 1);

    // Zero writes (not even `.tantivy-meta.lock`) anywhere in cache or bundle.
    #[cfg(unix)]
    drop(_ro_guard);
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    assert_eq!(fingerprint_tree(&cache.app_cache_dir()), cache_before);

    // Broken stdout: exit 2 without panicking on non-empty hits; exit 0 on zero matches.
    {
        // Create the pipe, drop its read end and fork the child while holding `SPAWN_LOCK` so that
        // no other test's child can inherit the read end while it briefly lacks `FD_CLOEXEC` (#175).
        let raw = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe creatable");
            drop(reader);
            let mut cmd = Command::new(OKFQ_BIN);
            cache.apply(&mut cmd);
            cmd.args([
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("lock"),
            ])
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .output()
            .expect("okfq executes with broken stdout")
        });
        let out = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&out, &["error: failed to write search results"]);
    }
    {
        let raw = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe creatable");
            drop(reader);
            let mut cmd = Command::new(OKFQ_BIN);
            cache.apply(&mut cmd);
            cmd.args([
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("nomatchtoken"),
            ])
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .output()
            .expect("okfq executes with broken stdout on zero matches")
        });
        assert_eq!(raw.status.code(), Some(0));
        assert!(raw.stdout.is_empty());
        assert_eq!(
            String::from_utf8(raw.stderr).expect("stderr UTF-8"),
            "okfq search: 0 results (index: up to date)\n"
        );
    }

    // Dogfood end-to-end against repository `docs/` bundle (strictly read-only on `docs/`).
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    let docs_before = fingerprint_tree(&docs_dir);
    build_bundle_index(&docs_dir, &cache);

    let docs_search = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            docs_dir.as_os_str(),
            OsStr::new("BM25"),
            OsStr::new("--limit"),
            OsStr::new("5"),
        ],
        None,
        &cache,
    );
    assert_eq!(docs_search.code, Some(0));
    let docs_hits = parse_result_lines(&docs_search.stdout);
    assert!(!docs_hits.is_empty() && docs_hits.len() <= 5);
    assert_eq!(
        docs_search.stderr,
        format!(
            "okfq search: {} results (index: up to date)\n",
            docs_hits.len()
        )
    );
    assert!(
        docs_hits
            .iter()
            .any(|(path, _)| *path == "behaviors/search.md" || *path == "behaviors/build-index.md")
    );

    // `--quiet` suppresses the summary on up-to-date search while preserving stdout results,
    // and never suppresses exit-2 errors; invalid `--quiet` / `--strict` usage exits 2.
    let docs_search_quiet = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--quiet"),
            OsStr::new("--bundle"),
            docs_dir.as_os_str(),
            OsStr::new("BM25"),
            OsStr::new("--limit"),
            OsStr::new("5"),
        ],
        None,
        &cache,
    );
    assert_eq!(docs_search_quiet.code, Some(0));
    assert_eq!(docs_search_quiet.stdout, docs_search.stdout);
    assert!(docs_search_quiet.stderr.is_empty());

    let absent_dir = temp.child("unindexed-bundle");
    write_file(
        &absent_dir.join("a.md"),
        "---\ntype: Concept\n---\nHello.\n",
    );
    let absent_quiet = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--quiet"),
            absent_dir.as_os_str(),
            OsStr::new("Hello"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&absent_quiet);
    assert!(!absent_quiet.stderr.contains("okfq search:"));

    for (args, needle) in [
        (
            vec!["search", "--quiet", "BM25", "--quiet"],
            "duplicate --quiet",
        ),
        (vec!["search", "--quiet=true", "BM25"], "--quiet=true"),
        (vec!["search", "-q", "BM25"], "-q"),
        (vec!["search", "--strict", "BM25"], "--strict"),
    ] {
        let out = run_okfq(args, None, &cache);
        assert_operational_error(
            &out,
            &[
                needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }

    assert_eq!(fingerprint_tree(&docs_dir), docs_before);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_search_honors_xdg_cache_home_and_home_cache_fallback() {
    let temp = TempDir::new("search-cli-linux-xdg");
    let fake_home = temp.child("fake-home");
    let custom_xdg = temp.child("custom-xdg");
    create_dir(&fake_home);

    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Concept\ntitle: Linux XDG Search\n---\n\nUnique token peridotite.\n",
    );

    // 1. Build and search under explicit absolute `XDG_CACHE_HOME`.
    let mut build_xdg = Command::new(OKFQ_BIN);
    build_xdg
        .args([
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ])
        .env("HOME", &fake_home)
        .env("XDG_CACHE_HOME", &custom_xdg);
    let build_xdg =
        output_under_lock(&mut build_xdg).expect("okfq index runs under XDG_CACHE_HOME");
    assert_eq!(build_xdg.status.code(), Some(0));

    let mut search_xdg = Command::new(OKFQ_BIN);
    search_xdg
        .args([
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("peridotite"),
        ])
        .env("HOME", &fake_home)
        .env("XDG_CACHE_HOME", &custom_xdg);
    let search_xdg =
        output_under_lock(&mut search_xdg).expect("okfq search runs under XDG_CACHE_HOME");
    assert_eq!(search_xdg.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(search_xdg.stderr).expect("stderr UTF-8"),
        "okfq search: 1 result (index: up to date)\n"
    );
    let xdg_stdout = String::from_utf8(search_xdg.stdout).expect("stdout UTF-8");
    let xdg_hits = parse_result_lines(&xdg_stdout);
    assert_eq!(xdg_hits.len(), 1);
    assert_eq!(xdg_hits[0].0, "note.md");

    // 2. Without `XDG_CACHE_HOME`, `--no-index` reports missing under `$HOME/.cache/okfq`,
    //    while default `search` auto-builds there (`index: built`).
    let mut absent_home = Command::new(OKFQ_BIN);
    absent_home
        .args([
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("peridotite"),
        ])
        .env("HOME", &fake_home)
        .env_remove("XDG_CACHE_HOME");
    let absent_home = output_under_lock(&mut absent_home)
        .expect("okfq search --no-index runs without XDG_CACHE_HOME");
    let absent_out = CliOutput {
        code: absent_home.status.code(),
        stdout: String::from_utf8(absent_home.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(absent_home.stderr).expect("stderr UTF-8"),
    };
    assert_missing_or_stale_no_index_error(&absent_out);

    let mut auto_home = Command::new(OKFQ_BIN);
    auto_home
        .args([
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("peridotite"),
        ])
        .env("HOME", &fake_home)
        .env_remove("XDG_CACHE_HOME");
    let auto_home =
        output_under_lock(&mut auto_home).expect("okfq search auto-builds under default ~/.cache");
    assert_eq!(auto_home.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(auto_home.stderr).expect("stderr UTF-8"),
        "okfq search: 1 result (index: built)\n"
    );

    // 3. Relative `XDG_CACHE_HOME` falls back to `$HOME/.cache/okfq` (`index: up to date`).
    let mut search_rel = Command::new(OKFQ_BIN);
    search_rel
        .args([
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("peridotite"),
        ])
        .env("HOME", &fake_home)
        .env("XDG_CACHE_HOME", "relative/cache");
    let search_rel =
        output_under_lock(&mut search_rel).expect("okfq search runs with relative XDG_CACHE_HOME");
    assert_eq!(search_rel.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(search_rel.stderr).expect("stderr UTF-8"),
        "okfq search: 1 result (index: up to date)\n"
    );
    let rel_stdout = String::from_utf8(search_rel.stdout).expect("stdout UTF-8");
    assert_eq!(rel_stdout, xdg_stdout);
}

#[test]
fn format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors() {
    let temp = TempDir::new("search-json-fixture");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("colon.md"),
        "---\ntype: Concept\ntitle: Colon Escaping\n---\n\nVerify pair x:y and label: detail in text vs json.\n",
    );
    write_file(
        &bundle_dir.join("ja.md"),
        "---\ntype: Concept\ntitle: 検索ガイド\n---\n\n日本語の検索エンジンの仕様を確認します。\n",
    );
    let canonical = fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");
    let expected_key = derive_bundle_key(&BundleRoot::new(&bundle_dir).expect("bundle root"));

    // 1. `--no-index` on absent index in JSON mode (even with `--quiet`) -> exit 2, empty stdout,
    //    structured JSON error with `index_missing_or_stale` and exact message.
    let absent_json = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--quiet"),
            OsStr::new("--format"),
            OsStr::new("json"),
            bundle_dir.as_os_str(),
            OsStr::new("detail"),
        ],
        None,
        &cache,
    );
    assert_eq!(absent_json.code, Some(2));
    assert!(absent_json.stdout.is_empty());
    assert_eq!(absent_json.stderr.lines().count(), 1);
    let absent_val: serde_json::Value =
        serde_json::from_str(&absent_json.stderr).expect("valid absent index JSON error");
    assert_eq!(absent_val["schema"], 1);
    assert_eq!(absent_val["command"], "search");
    assert_eq!(absent_val["status"], "error");
    assert_eq!(absent_val["error"]["kind"], "index_missing_or_stale");
    assert_eq!(absent_val["error"]["message"], MISSING_OR_STALE_MSG);
    assert!(absent_val["error"]["path"].is_string());

    // 2. First search in JSON mode auto-builds -> `"index": {"state": "built"}` + `index: built`
    //    stderr summary + raw unescaped `:` in JSON snippet.
    let built_json = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("detail"),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(built_json.code, Some(0));
    assert_eq!(built_json.stderr, "okfq search: 1 result (index: built)\n");
    assert!(built_json.stdout.ends_with('\n') && !built_json.stdout.contains('\r'));
    assert_eq!(built_json.stdout.lines().count(), 1);
    let built_val: serde_json::Value =
        serde_json::from_str(&built_json.stdout).expect("valid built search JSON");
    assert_eq!(built_val.as_object().expect("object").len(), 6);
    assert_eq!(built_val["schema"], 1);
    assert_eq!(built_val["command"], "search");
    assert_eq!(built_val["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(built_val["status"], "ok");
    assert_eq!(built_val["index"]["state"], "built");
    assert_eq!(built_val["index"]["bundle_key"], expected_key);

    // 3. Repeat search in text vs json -> `"state": "up to date"`; colon escaped as `\:` in text,
    //    raw `:` in json.
    let text_out = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("detail"),
            OsStr::new("--format"),
            OsStr::new("text"),
        ],
        None,
        &cache,
    );
    let json_out = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("detail"),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(text_out.code, Some(0));
    assert_eq!(json_out.code, Some(0));
    assert_eq!(
        text_out.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );
    assert_eq!(json_out.stderr, text_out.stderr);
    let text_hits = parse_result_lines(&text_out.stdout);
    assert_eq!(text_hits.len(), 1);
    assert_eq!(text_hits[0].0, "colon.md");
    assert!(
        text_hits[0].1.contains("x\\:y") && text_hits[0].1.contains("label\\: [[detail]]"),
        "text snippet must mark matched term and escape ':' as '\\:': {:?}",
        text_hits[0].1
    );

    let val: serde_json::Value = serde_json::from_str(&json_out.stdout).expect("valid search JSON");
    assert_eq!(val["index"]["state"], "up to date");
    assert_eq!(val["index"]["bundle_key"], expected_key);
    let results = val["results"].as_array().expect("results array");
    assert_eq!(results.len(), text_hits.len());
    let first = results[0].as_object().expect("result object");
    assert_eq!(first.len(), 4);
    assert_eq!(first["path"], "colon.md");
    assert!(first["score"].as_f64().expect("numeric score") > 0.0);
    let json_snippet = first["snippet"].as_str().expect("snippet string");
    assert!(
        json_snippet.contains("x:y")
            && json_snippet.contains("label: detail")
            && !json_snippet.contains("\\:")
            && !json_snippet.contains("[[")
            && !json_snippet.contains("]]"),
        "JSON snippet must stay raw unmarked and unescaped: {json_snippet:?}"
    );
    assert_eq!(
        strip_snippet_markers(&text_hits[0].1.replace("\\:", ":")),
        json_snippet
    );
    let matches = first["matches"].as_array().expect("matches array");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0]["field"], "body");
    assert_eq!(matches[0]["term"], "detail");
    let start = usize::try_from(matches[0]["start"].as_u64().expect("start")).expect("usize");
    let end = usize::try_from(matches[0]["end"].as_u64().expect("end")).expect("usize");
    let body = "Verify pair x:y and label: detail in text vs json.";
    assert_eq!(body.get(start..end), Some("detail"));

    // 4. Modify bundle -> `--no-index --format json` returns structured `index_missing_or_stale`
    //    error; default `--format=json` auto-rebuilds with `"state": "rebuilt"` and finds new doc.
    write_file(
        &bundle_dir.join("added.md"),
        "---\ntype: Concept\ntitle: Added\n---\n\nTriggers rebuild for 検索.\n",
    );
    let stale_no_idx_json = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            OsStr::new("--format=json"),
            bundle_dir.as_os_str(),
            OsStr::new("検索"),
        ],
        None,
        &cache,
    );
    assert_eq!(stale_no_idx_json.code, Some(2));
    assert!(stale_no_idx_json.stdout.is_empty());
    let stale_err: serde_json::Value =
        serde_json::from_str(&stale_no_idx_json.stderr).expect("valid stale JSON error");
    assert_eq!(stale_err["error"]["kind"], "index_missing_or_stale");
    assert_eq!(stale_err["error"]["message"], MISSING_OR_STALE_MSG);

    let rebuilt_json = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("検索"),
            OsStr::new("--format=json"),
        ],
        None,
        &cache,
    );
    assert_eq!(rebuilt_json.code, Some(0));
    assert_eq!(
        rebuilt_json.stderr,
        "okfq search: 2 results (index: rebuilt)\n"
    );
    let rebuilt_val: serde_json::Value =
        serde_json::from_str(&rebuilt_json.stdout).expect("valid rebuilt search JSON");
    assert_eq!(rebuilt_val["index"]["state"], "rebuilt");
    assert_eq!(rebuilt_val["index"]["bundle_key"], expected_key);
    assert_eq!(rebuilt_val["results"].as_array().expect("results").len(), 2);

    let up_to_date_quiet = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("検索"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--quiet"),
        ],
        None,
        &cache,
    );
    assert_eq!(up_to_date_quiet.code, Some(0));
    assert!(up_to_date_quiet.stderr.is_empty());
    let quiet_val: serde_json::Value =
        serde_json::from_str(&up_to_date_quiet.stdout).expect("valid quiet search JSON");
    assert_eq!(quiet_val["index"]["state"], "up to date");

    // 5. Usage error & missing path in JSON mode, plus invalid `--format yaml`.
    let missing_query = run_okfq(["search", "--format", "json"], None, &cache);
    assert_eq!(missing_query.code, Some(2));
    assert!(missing_query.stdout.is_empty());
    let usage_val: serde_json::Value =
        serde_json::from_str(&missing_query.stderr).expect("valid search usage JSON error");
    assert_eq!(usage_val["schema"], 1);
    assert_eq!(usage_val["command"], "search");
    assert_eq!(usage_val["status"], "error");
    assert_eq!(usage_val["error"]["kind"], "usage");

    let missing_dir = temp.child("missing");
    let missing_bundle = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--format"),
            OsStr::new("json"),
            missing_dir.as_os_str(),
            OsStr::new("query"),
        ],
        None,
        &cache,
    );
    assert_eq!(missing_bundle.code, Some(2));
    assert!(missing_bundle.stdout.is_empty());
    let bundle_err: serde_json::Value =
        serde_json::from_str(&missing_bundle.stderr).expect("valid missing bundle JSON error");
    assert_eq!(bundle_err["error"]["kind"], "bundle_not_found");
    assert_eq!(
        bundle_err["error"]["path"],
        missing_dir.to_string_lossy().as_ref()
    );

    let bad_fmt = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("detail"),
            OsStr::new("--format"),
            OsStr::new("yaml"),
        ],
        None,
        &cache,
    );
    assert_operational_error(&bad_fmt, &["invalid --format value 'yaml'", "okfq help"]);
    assert_eq!(bad_fmt.stderr.lines().count(), 2);
}

// -----------------------------------------------------------------------------
// Plain-text `[[ ]]` match markers, bracket escaping, zero-width 120-col truncation,
// and JSON `matches` byte offsets (`REQ-SRCH-09`, `REQ-SRCH-10`)
// -----------------------------------------------------------------------------

#[test]
fn text_markers_bracket_escaping_zero_width_120_col_truncation_and_json_matches_offsets() {
    let temp = TempDir::new("search-cli-markers");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    let en_md = "---\ntype: Concept\ntitle: Table Layout [v1]\n---\n\n# Table Formatting\n\nEach table aligns [cells] and [[raw]] syntax: key:value.\n";
    let ja_md = "---\ntype: Concept\ntitle: 全文検索ガイド\ndescription: 概要説明\n---\n\n# 検索エンジン\n\n日本語の全文検索エンジンで概念を検索する。\n";
    let exact_120 = format!("{}alpha!", "alpha ".repeat(19));
    assert_eq!(display_width(&exact_120), DEFAULT_SNIPPET_MAX_COLUMNS);
    let exact_md = format!("---\ntype: Concept\ntitle: Exact Width\n---\n\n{exact_120}\n");
    let exact_ja_120 = format!("{}検索{}", "あ".repeat(29), "い".repeat(29));
    assert_eq!(display_width(&exact_ja_120), DEFAULT_SNIPPET_MAX_COLUMNS);
    let exact_ja_md = format!("---\ntype: Concept\ntitle: 全角幅\n---\n\n{exact_ja_120}\n");
    let title_only_md = "---\ntype: Concept\ntitle: Onyx [Guide]\n---\n\nUnrelated body text.\n";
    let title_desc_md = "---\ntype: Concept\ntitle: Amethyst\ndescription: Fallback [note] for title-only match.\n---\n\nUnrelated body text.\n";

    write_file(&bundle_dir.join("en.md"), en_md);
    write_file(&bundle_dir.join("ja.md"), ja_md);
    write_file(&bundle_dir.join("exact.md"), &exact_md);
    write_file(&bundle_dir.join("exact-ja.md"), &exact_ja_md);
    write_file(&bundle_dir.join("title-only.md"), title_only_md);
    write_file(&bundle_dir.join("title-desc.md"), title_desc_md);
    build_bundle_index(&bundle_dir, &cache);

    let docs: BTreeMap<&str, SearchDocument> = [
        ("en.md", en_md),
        ("ja.md", ja_md),
        ("exact.md", exact_md.as_str()),
        ("exact-ja.md", exact_ja_md.as_str()),
        ("title-only.md", title_only_md),
        ("title-desc.md", title_desc_md),
    ]
    .into_iter()
    .map(|(path, content)| {
        (
            path,
            extract_search_document(path, content, None).expect("valid doc"),
        )
    })
    .collect();

    let bundle_str = bundle_dir.display().to_string();

    // 1. English passage with literal `[cells]` and `[[raw]]` + colon escaping + `[[ ]]` markers.
    let en = run_okfq(
        ["search", "--bundle", &bundle_str, "aligns tables"],
        None,
        &cache,
    );
    assert_eq!(en.code, Some(0));
    assert_eq!(en.stderr, "okfq search: 1 result (index: up to date)\n");
    let en_hits = parse_result_lines(&en.stdout);
    assert_eq!(
        en_hits,
        vec![(
            "en.md",
            "Each [[table]] [[aligns]] [\\[cells[\\]] and [\\[[\\[raw[\\]][\\]] syntax\\: key\\:value."
        )]
    );

    // 2. Japanese snippet wraps matched terms cleanly (`[[全文検索]]` and `[[検索]]`) with no ANSI.
    let ja = run_okfq(
        ["search", "--bundle", &bundle_str, "全文 検索"],
        None,
        &cache,
    );
    assert_eq!(ja.code, Some(0));
    let ja_hits = parse_result_lines(&ja.stdout);
    assert_eq!(ja_hits[0].0, "ja.md");
    assert_eq!(
        ja_hits[0].1,
        "日本語の[[全文検索]]エンジンで概念を[[検索]]する。"
    );

    // 3. Zero-width marker counting at exact 120 ASCII columns (20 matches = +80 marker chars,
    //    zero `...` truncation) and exact 120 Japanese UAX #11 columns (zero `...` truncation).
    let exact = run_okfq(["search", "--bundle", &bundle_str, "alpha"], None, &cache);
    assert_eq!(exact.code, Some(0));
    let exact_hits = parse_result_lines(&exact.stdout);
    assert_eq!(exact_hits.len(), 1);
    assert_eq!(exact_hits[0].0, "exact.md");
    assert!(!exact_hits[0].1.contains("..."));
    assert_eq!(exact_hits[0].1.matches("[[alpha]]").count(), 20);
    assert_eq!(
        display_width(exact_hits[0].1),
        DEFAULT_SNIPPET_MAX_COLUMNS + 20 * 4
    );
    assert_eq!(strip_snippet_markers(exact_hits[0].1), exact_120);

    let exact_ja = run_okfq(["search", "--bundle", &bundle_str, "検索"], None, &cache);
    assert_eq!(exact_ja.code, Some(0));
    let exact_ja_hits = parse_result_lines(&exact_ja.stdout);
    let exact_ja_hit = exact_ja_hits
        .iter()
        .find(|(path, _)| *path == "exact-ja.md")
        .expect("exact-ja.md hit");
    assert!(!exact_ja_hit.1.contains("..."));
    assert!(exact_ja_hit.1.contains("[[検索]]"));
    assert_eq!(
        display_width(exact_ja_hit.1),
        DEFAULT_SNIPPET_MAX_COLUMNS + 4
    );
    assert_eq!(strip_snippet_markers(exact_ja_hit.1), exact_ja_120);

    // 4. Title-only fallbacks: `title` marks match & escapes brackets; `description` escapes
    //    brackets with no match markers.
    let title_only = run_okfq(["search", "--bundle", &bundle_str, "Onyx"], None, &cache);
    assert_eq!(
        parse_result_lines(&title_only.stdout),
        vec![("title-only.md", "[[Onyx]] [\\[Guide[\\]]")]
    );
    let title_desc = run_okfq(
        ["search", "--bundle", &bundle_str, "Amethyst"],
        None,
        &cache,
    );
    assert_eq!(
        parse_result_lines(&title_desc.stdout),
        vec![(
            "title-desc.md",
            "Fallback [\\[note[\\]] for title-only match."
        )]
    );

    // 5. JSON mode: `snippet` stays unmarked & unescaped while `matches` offsets point at exact
    //    UTF-8 byte slices of stored `title`, `headings`, and `body` fields across English
    //    (stemmed), Japanese, and title-only hits.
    for query in ["aligns tables", "全文検索", "Onyx"] {
        let json_out = run_okfq(
            ["search", "--bundle", &bundle_str, query, "--format", "json"],
            None,
            &cache,
        );
        assert_eq!(json_out.code, Some(0));
        let val: serde_json::Value =
            serde_json::from_str(&json_out.stdout).expect("valid search JSON");
        let results = val["results"].as_array().expect("results");
        assert!(!results.is_empty(), "expected hits for {query:?}");

        for item in results {
            let obj = item.as_object().expect("result object");
            assert_eq!(obj.len(), 4);
            let path = obj["path"].as_str().expect("path");
            let snippet = obj["snippet"].as_str().expect("snippet");
            assert!(
                !snippet.contains("[[") || path == "en.md",
                "JSON snippet must not gain match markers for {path}: {snippet:?}"
            );
            assert!(
                !snippet.contains("[\\[") && !snippet.contains("[\\]]") && !snippet.contains("\\:"),
                "JSON snippet must stay unescaped for {path}: {snippet:?}"
            );

            let doc = &docs[path];
            let matches = obj["matches"].as_array().expect("matches array");
            assert!(
                !matches.is_empty(),
                "matched result {path} must report at least one match for {query:?}"
            );
            for m in matches {
                let m_obj = m.as_object().expect("match object");
                assert_eq!(m_obj.len(), 4);
                let field = match m_obj["field"].as_str().expect("field") {
                    "title" => SearchFieldKind::Title,
                    "headings" => SearchFieldKind::Headings,
                    "body" => SearchFieldKind::Body,
                    other => panic!("unexpected match field {other:?}"),
                };
                let start =
                    usize::try_from(m_obj["start"].as_u64().expect("start")).expect("usize");
                let end = usize::try_from(m_obj["end"].as_u64().expect("end")).expect("usize");
                let term = m_obj["term"].as_str().expect("term");
                assert_eq!(end.saturating_sub(start), term.len());
                assert_eq!(
                    doc.field_text(field).get(start..end),
                    Some(term),
                    "match offset must point at exact term bytes in {path} ({field:?})"
                );
            }
        }
    }

    // Verify exact `en.md` JSON snippet keeps literal `[[raw]]` and `:` unescaped while covering
    // title, headings, and body in `matches`.
    let en_json = run_okfq(
        [
            "search",
            "--bundle",
            &bundle_str,
            "aligns tables",
            "--format",
            "json",
        ],
        None,
        &cache,
    );
    let en_val: serde_json::Value = serde_json::from_str(&en_json.stdout).expect("valid en JSON");
    assert_eq!(
        en_val["results"][0]["snippet"],
        "Each table aligns [cells] and [[raw]] syntax: key:value."
    );
    let en_fields: Vec<&str> = en_val["results"][0]["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .map(|m| m["field"].as_str().expect("field"))
        .collect();
    assert!(en_fields.contains(&"title"));
    assert!(en_fields.contains(&"headings"));
    assert!(en_fields.contains(&"body"));
}

// -----------------------------------------------------------------------------
// `search --explain`: tokenization, per-token hit counts, `--quiet`, and rejection elsewhere
// (`REQ-SRCH-11`)
// -----------------------------------------------------------------------------

#[test]
fn search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere() {
    let temp = TempDir::new("search-cli-explain");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("ja-1.md"),
        "---\ntype: Concept\ntitle: 全文検索\n---\n\n# 検索エンジン\n\n日本語の全文検索エンジンで概念を検索する。\n",
    );
    write_file(
        &bundle_dir.join("ja-2.md"),
        "---\ntype: Concept\ntitle: 検索ガイド\n---\n\n検索の使い方。\n",
    );
    write_file(
        &bundle_dir.join("en-1.md"),
        "---\ntype: Concept\ntitle: Table Guide\n---\n\nEach table aligns columns.\n",
    );
    write_file(
        &bundle_dir.join("en-2.md"),
        "---\ntype: Concept\ntitle: Another Table\n---\n\nA second table example.\n",
    );
    let bundle_str = bundle_dir.display().to_string();

    // 1. First search with `--explain` auto-builds and writes explanation BEFORE `index: built`.
    let first_ja = run_okfq(
        ["search", "--explain", "--bundle", &bundle_str, "全文 検索"],
        None,
        &cache,
    );
    assert_eq!(first_ja.code, Some(0));
    assert_eq!(
        first_ja.stderr,
        "tokens(ja): 全文|検索\ntokens(en): 全文|検索\nhits(ja): 全文=1|検索=2\nhits(en): 全文=0|検索=0\nokfq search: 2 results (index: built)\n"
    );

    // Compound Japanese query uses context-independent CJK bigrams (`全文|文検|検索`) so every
    // Japanese query token matches concepts containing `全文検索` (`ja-1.md`), while `検索` also
    // matches `ja-2.md`.
    let compound_ja = run_okfq(
        ["search", "--explain", "--bundle", &bundle_str, "全文検索"],
        None,
        &cache,
    );
    assert_eq!(compound_ja.code, Some(0));
    assert_eq!(
        compound_ja.stderr,
        "tokens(ja): 全文|文検|検索\ntokens(en): 全文検索\nhits(ja): 全文=1|文検=1|検索=2\nhits(en): 全文検索=1\nokfq search: 2 results (index: up to date)\n"
    );

    // Stdout and ranking without `--explain` are byte-for-byte identical.
    let plain_ja = run_okfq(
        ["search", "--bundle", &bundle_str, "全文 検索"],
        None,
        &cache,
    );
    assert_eq!(plain_ja.code, Some(0));
    assert_eq!(plain_ja.stdout, first_ja.stdout);
    assert_eq!(
        plain_ja.stderr,
        "okfq search: 2 results (index: up to date)\n"
    );

    // 2. English query with `--limit 1` and `--explain`: `hits(en)` reports total distinct
    //    matching concepts (2) independent of `--limit 1`, while stdout has 1 result.
    let en_explain = run_okfq(
        [
            "search",
            "--bundle",
            &bundle_str,
            "tables",
            "--limit",
            "1",
            "--explain",
        ],
        None,
        &cache,
    );
    assert_eq!(en_explain.code, Some(0));
    assert_eq!(parse_result_lines(&en_explain.stdout).len(), 1);
    assert_eq!(
        en_explain.stderr,
        "tokens(ja): tables\ntokens(en): tabl\nhits(ja): tables=0\nhits(en): tabl=2\nokfq search: 1 result (index: up to date)\n"
    );

    // 3. `--format json` with `--explain`: JSON stdout is unchanged vs without `--explain`, and
    //    stderr emits the 4 explanation lines before the summary.
    let json_plain = run_okfq(
        [
            "search",
            "--bundle",
            &bundle_str,
            "tables",
            "--format",
            "json",
        ],
        None,
        &cache,
    );
    let json_explain = run_okfq(
        [
            "search",
            "--bundle",
            &bundle_str,
            "tables",
            "--format",
            "json",
            "--explain",
        ],
        None,
        &cache,
    );
    assert_eq!(json_explain.code, Some(0));
    assert_eq!(json_explain.stdout, json_plain.stdout);
    assert_eq!(
        json_explain.stderr,
        "tokens(ja): tables\ntokens(en): tabl\nhits(ja): tables=0\nhits(en): tabl=2\nokfq search: 2 results (index: up to date)\n"
    );

    // 4. Zero-hit query, punctuation-only query, and stop-word-only query with `--explain`.
    let zero_hit = run_okfq(
        [
            "search",
            "--explain",
            "--bundle",
            &bundle_str,
            "nomatchterm",
        ],
        None,
        &cache,
    );
    assert_eq!(zero_hit.code, Some(0));
    assert!(zero_hit.stdout.is_empty());
    assert_eq!(
        zero_hit.stderr,
        "tokens(ja): nomatchterm\ntokens(en): nomatchterm\nhits(ja): nomatchterm=0\nhits(en): nomatchterm=0\nokfq search: 0 results (index: up to date)\n"
    );

    for empty_tok_query in ["!!!", "... --- ???", "the and of"] {
        let out = run_okfq(
            [
                "search",
                "--explain",
                "--bundle",
                &bundle_str,
                empty_tok_query,
            ],
            None,
            &cache,
        );
        assert_eq!(out.code, Some(0), "query {empty_tok_query:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(
            out.stderr,
            "tokens(ja): (none)\ntokens(en): (none)\nhits(ja): (none)\nhits(en): (none)\nokfq search: 0 results (index: up to date)\n",
            "query {empty_tok_query:?}"
        );
    }

    // 5. `--quiet` suppresses BOTH `--explain` output AND the summary while keeping stdout.
    let quiet_explain = run_okfq(
        [
            "search",
            "--explain",
            "--quiet",
            "--bundle",
            &bundle_str,
            "全文 検索",
        ],
        None,
        &cache,
    );
    assert_eq!(quiet_explain.code, Some(0));
    assert_eq!(quiet_explain.stdout, plain_ja.stdout);
    assert!(quiet_explain.stderr.is_empty());

    // 6. Auto-rebuild with `--explain` emits explanation before `index: rebuilt`.
    write_file(
        &bundle_dir.join("en-3.md"),
        "---\ntype: Concept\ntitle: Third Table\n---\n\nThird table body.\n",
    );
    let rebuilt_explain = run_okfq(
        ["search", "--explain", "--bundle", &bundle_str, "tables"],
        None,
        &cache,
    );
    assert_eq!(rebuilt_explain.code, Some(0));
    assert_eq!(
        rebuilt_explain.stderr,
        "tokens(ja): tables\ntokens(en): tabl\nhits(ja): tables=0\nhits(en): tabl=3\nokfq search: 3 results (index: rebuilt)\n"
    );

    // 7. `--explain` with `--no-index` against a missing index exits 2 with no explanation lines.
    let absent_dir = temp.child("absent-bundle");
    write_file(
        &absent_dir.join("a.md"),
        "---\ntype: Concept\n---\nHello.\n",
    );
    let no_idx = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--explain"),
            OsStr::new("--no-index"),
            absent_dir.as_os_str(),
            OsStr::new("Hello"),
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&no_idx);

    // 8. Invalid `--explain` usage and `--explain` rejected on all other subcommands (two-line
    //    diagnostic in text mode, structured JSON error object in `--format json` mode).
    for (args, needle) in [
        (
            vec!["search", "--explain", "tables", "--explain"],
            "duplicate --explain",
        ),
        (vec!["search", "--explain=true", "tables"], "--explain=true"),
        (vec!["search", "--explain=", "tables"], "--explain="),
        (vec!["deadlinks", "--explain"], "--explain"),
        (vec!["validate", "--explain"], "--explain"),
        (vec!["format", "--explain"], "--explain"),
        (vec!["find", "--explain"], "--explain"),
        (vec!["links", "--explain", "en-1"], "--explain"),
        (vec!["toc", "--explain"], "--explain"),
        (vec!["index", "--explain"], "--explain"),
        (vec!["help", "--explain"], "--explain"),
        (vec!["version", "--explain"], "--explain"),
    ] {
        let out = run_okfq(&args, Some(&bundle_dir), &cache);
        assert_operational_error(
            &out,
            &[
                needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2, "args={args:?}");
    }

    for subcommand in [
        "deadlinks",
        "validate",
        "format",
        "find",
        "links",
        "toc",
        "index",
    ] {
        let mut args = vec![subcommand, "--format", "json", "--explain"];
        if subcommand == "links" {
            args.push("en-1");
        }
        let out = run_okfq(&args, Some(&bundle_dir), &cache);
        assert_eq!(out.code, Some(2), "{subcommand} --format json --explain");
        assert!(out.stdout.is_empty());
        let err_val: serde_json::Value =
            serde_json::from_str(&out.stderr).expect("valid JSON usage error");
        assert_eq!(err_val["schema"], 1);
        assert_eq!(err_val["command"], subcommand);
        assert_eq!(err_val["status"], "error");
        assert_eq!(err_val["error"]["kind"], "usage");
        assert!(
            err_val["error"]["message"]
                .as_str()
                .expect("message")
                .contains("--explain")
        );
    }

    // 9. After `--`, `--explain` is searched as plain query text rather than treated as a flag.
    let dd_explain = run_okfq(
        ["search", "--bundle", &bundle_str, "--", "--explain"],
        None,
        &cache,
    );
    assert_eq!(dd_explain.code, Some(0));
    assert!(dd_explain.stdout.is_empty());
    assert_eq!(
        dd_explain.stderr,
        "okfq search: 0 results (index: up to date)\n"
    );
}

#[test]
fn bm25_scores_remain_unchanged_against_base_for_fixed_multilingual_bundle() {
    let temp = TempDir::new("search-cli-score-invariance");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");

    write_file(
        &bundle_dir.join("a_body.md"),
        "---\ntype: Concept\ntitle: General Notes\ndescription: Body match\n---\n\n# Overview\n\nDetailed quartz and 検索 engine notes.\n",
    );
    write_file(
        &bundle_dir.join("m_heading.md"),
        "---\ntype: Concept\ntitle: General Notes\ndescription: Heading match\n---\n\n## quartz 検索\n\nUnrelated paragraph words.\n",
    );
    write_file(
        &bundle_dir.join("z_title.md"),
        "---\ntype: Concept\ntitle: quartz 検索\ndescription: Title match summary\n---\n\n# Overview\n\nUnrelated paragraph words.\n",
    );
    let bundle_str = bundle_dir.display().to_string();

    // Exact BM25 scores for the fixed multilingual bundle under context-independent Japanese CJK
    // bigram/unigram tokenization (`ja_cjk_bigram:v1+en_stem:v1`), verifying score invariance
    // between `--explain` and non-`--explain` runs and `title` > `headings` > `body` ordering.
    let expected_by_query: [(&str, [(&str, f64); 3]); 3] = [
        (
            "quartz",
            [
                ("z_title.md", 5.385_307_3),
                ("m_heading.md", 3.941_294_7),
                ("a_body.md", 0.858_780_1),
            ],
        ),
        (
            "検索",
            [
                ("z_title.md", 5.385_307_3),
                ("m_heading.md", 3.941_294_7),
                ("a_body.md", 0.858_780_1),
            ],
        ),
        (
            "quartz 検索",
            [
                ("z_title.md", 10.770_615),
                ("m_heading.md", 7.882_589_3),
                ("a_body.md", 1.717_560_2),
            ],
        ),
    ];

    for (query, expected) in expected_by_query {
        for explain in [false, true] {
            let mut args = vec!["search", "--bundle", &bundle_str, query, "--format", "json"];
            if explain {
                args.push("--explain");
            }
            let out = run_okfq(&args, None, &cache);
            assert_eq!(out.code, Some(0));
            let val: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid JSON");
            let results = val["results"].as_array().expect("results array");
            assert_eq!(results.len(), expected.len());
            for (result, (exp_path, exp_score)) in results.iter().zip(expected.iter()) {
                assert_eq!(result["path"], *exp_path);
                let got_score = result["score"].as_f64().expect("numeric score");
                assert!(
                    (got_score - exp_score).abs() < 1e-5,
                    "score drift for query {query:?} ({exp_path}): got {got_score}, expected {exp_score}"
                );
            }
        }
    }
}

#[test]
fn japanese_compound_query_matches_all_tokens_highlights_full_term_and_rebuilds_legacy_signature() {
    let temp = TempDir::new("search-cli-issue-268-ja-compound");
    let cache = IsolatedCache::new(&temp);
    let handbook = temp.child("handbook");

    // Reproduces the exact `全文検索では…` example from #268 (together with `第12章`, `2026年`,
    // and vertical kana repeat marks `〳〵`) alongside a fragment-only concept (`全文` only) and a
    // single-character-sharing concept (`検証` and `索引`).
    write_file(
        &handbook.join("concepts/search-index.md"),
        "---\ntype: Concept\ntitle: 検索インデックス\n---\n\n検索インデックスは概念を索引化する。全文検索では第12章と2026年と〳〵を扱う。\n",
    );
    write_file(
        &handbook.join("concepts/full-text-only.md"),
        "---\ntype: Concept\ntitle: 全文の記録\n---\n\n全文だけを含む別の概念で、ほかの語は含まない。\n",
    );
    write_file(
        &handbook.join("concepts/verify-only.md"),
        "---\ntype: Concept\ntitle: 検証と索引\n---\n\n検証と索引だけを扱う概念。\n",
    );
    let handbook_str = handbook.display().to_string();

    // 1. Sub-term query `検索` matches `concepts/search-index.md` and marks both occurrences.
    let single = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "検索"],
        None,
        &cache,
    );
    assert_eq!(single.code, Some(0));
    let single_hits = parse_result_lines(&single.stdout);
    assert_eq!(single_hits.len(), 1);
    assert_eq!(single_hits[0].0, "concepts/search-index.md");
    assert_eq!(
        single_hits[0].1,
        "[[検索]]インデックスは概念を索引化する。全文[[検索]]では第12章と2026年と〳〵を扱う。"
    );
    assert_eq!(
        single.stderr,
        "tokens(ja): 検索\ntokens(en): 検索\nhits(ja): 検索=1\nhits(en): 検索=0\nokfq search: 1 result (index: built)\n"
    );

    // 2. Compound query `全文検索` matches every Japanese query token with nonzero hits, highlights
    //    the full `[[全文検索]]` term in the snippet, ranks `concepts/search-index.md` strictly
    //    above the fragment-only `concepts/full-text-only.md`, and does not match `verify-only.md`.
    let compound = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "全文検索"],
        None,
        &cache,
    );
    assert_eq!(compound.code, Some(0));
    let compound_hits = parse_result_lines(&compound.stdout);
    assert_eq!(compound_hits.len(), 2);
    assert_eq!(compound_hits[0].0, "concepts/search-index.md");
    assert_eq!(
        compound_hits[0].1,
        "[[検索]]インデックスは概念を索引化する。[[全文検索]]では第12章と2026年と〳〵を扱う。"
    );
    assert_eq!(compound_hits[1].0, "concepts/full-text-only.md");
    assert_eq!(
        compound.stderr,
        "tokens(ja): 全文|文検|検索\ntokens(en): 全文検索\nhits(ja): 全文=2|文検=1|検索=1\nhits(en): 全文検索=0\nokfq search: 2 results (index: up to date)\n"
    );

    // 3. Single-character verbatim Japanese CJK queries (`検`, vertical kana repeat mark `〳`)
    //    and complete mixed CJK+number queries (`第12章`, `2026年`) match every emitted token;
    //    queries splitting a multi-character number mid-run (`第1`, `26年`) reflect the
    //    documented non-CJK whole-word boundary.
    let unigram = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "検"],
        None,
        &cache,
    );
    assert_eq!(unigram.code, Some(0));
    let unigram_hits = parse_result_lines(&unigram.stdout);
    assert_eq!(unigram_hits.len(), 2);
    assert_eq!(
        unigram.stderr,
        "tokens(ja): 検\ntokens(en): 検\nhits(ja): 検=2\nhits(en): 検=0\nokfq search: 2 results (index: up to date)\n"
    );

    let repeat_mark = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "〳"],
        None,
        &cache,
    );
    assert_eq!(repeat_mark.code, Some(0));
    let repeat_hits = parse_result_lines(&repeat_mark.stdout);
    assert_eq!(repeat_hits.len(), 1);
    assert_eq!(repeat_hits[0].0, "concepts/search-index.md");
    assert!(repeat_hits[0].1.contains("[[〳]]〵"));
    assert_eq!(
        repeat_mark.stderr,
        "tokens(ja): 〳\ntokens(en): 〳\nhits(ja): 〳=1\nhits(en): 〳=0\nokfq search: 1 result (index: up to date)\n"
    );

    let full_chapter = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "第12章"],
        None,
        &cache,
    );
    assert_eq!(full_chapter.code, Some(0));
    assert_eq!(
        full_chapter.stderr,
        "tokens(ja): 第|12|章\ntokens(en): 第12章\nhits(ja): 第=1|12=1|章=1\nhits(en): 第12章=0\nokfq search: 1 result (index: up to date)\n"
    );

    let full_year = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "2026年"],
        None,
        &cache,
    );
    assert_eq!(full_year.code, Some(0));
    assert_eq!(
        full_year.stderr,
        "tokens(ja): 2026|年\ntokens(en): 2026年\nhits(ja): 2026=1|年=1\nhits(en): 2026年=0\nokfq search: 1 result (index: up to date)\n"
    );

    let partial_chapter = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "第1"],
        None,
        &cache,
    );
    assert_eq!(partial_chapter.code, Some(0));
    assert_eq!(
        partial_chapter.stderr,
        "tokens(ja): 第|1\ntokens(en): 第1\nhits(ja): 第=1|1=0\nhits(en): 第1=0\nokfq search: 1 result (index: up to date)\n"
    );

    let partial_year = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "26年"],
        None,
        &cache,
    );
    assert_eq!(partial_year.code, Some(0));
    assert_eq!(
        partial_year.stderr,
        "tokens(ja): 26|年\ntokens(en): 26年\nhits(ja): 26=0|年=1\nhits(en): 26年=0\nokfq search: 1 result (index: up to date)\n"
    );

    // 3b. Supplementary Japanese CJK ranges via CLI: Kana Extended-B (`𚿰𚿱`, U+1AFF0), CJK
    //     Unified Ideographs Extension J (`𲎰𲎱`, U+323B0), Kanbun (`㆒㆓`, U+3192), and CJK
    //     Compatibility Ideographs Supplement (`丽丸`, U+2F800).
    let ext_bundle = temp.child("cjk-extensions");
    write_file(
        &ext_bundle.join("concepts/cjk-ext.md"),
        "---\ntype: Concept\ntitle: CJK Extensions\n---\n\n\u{1AFF0}\u{1AFF1} \u{323B0}\u{323B1} \u{3192}\u{3193} \u{2F800}\u{2F801}\n",
    );
    let ext_bundle_str = ext_bundle.display().to_string();
    for (idx, (probe, expected_index_state)) in [
        ("\u{1AFF0}", "built"),
        ("\u{323B0}", "up to date"),
        ("\u{3192}", "up to date"),
        ("\u{2F800}", "up to date"),
    ]
    .into_iter()
    .enumerate()
    {
        let out = run_okfq(
            ["search", "--explain", "--bundle", &ext_bundle_str, probe],
            None,
            &cache,
        );
        assert_eq!(out.code, Some(0), "probe #{idx} {probe:?}");
        let hits = parse_result_lines(&out.stdout);
        assert_eq!(hits.len(), 1, "probe #{idx} {probe:?}");
        assert_eq!(hits[0].0, "concepts/cjk-ext.md");
        assert!(
            hits[0].1.contains(&format!("[[{probe}]]")),
            "expected marked snippet to highlight {probe:?}, got {:?}",
            hits[0].1
        );
        assert_eq!(
            out.stderr,
            format!(
                "tokens(ja): {probe}\ntokens(en): {probe}\nhits(ja): {probe}=1\nhits(en): {probe}=0\nokfq search: 1 result (index: {expected_index_state})\n"
            ),
            "probe #{idx} {probe:?}"
        );
    }

    // 4. An existing schema-version-2 cache carrying the legacy Vaporetto tokenizer signature is
    //    rejected under `--no-index` (exit 2) and automatically rebuilt in default mode with the
    //    updated `ja_cjk_bigram:v1+en_stem:v1` signature.
    let idx_dir = cache.expected_index_dir(&handbook);
    let meta_path = idx_dir.join(INDEX_METADATA_FILENAME);
    let mut meta_val: serde_json::Value =
        serde_json::from_slice(&fs::read(&meta_path).expect("read meta")).expect("parse meta");
    assert_eq!(meta_val["schema_version"], 2);
    assert_eq!(
        meta_val["tokenizer_signature"],
        "ja_cjk_bigram:v1+en_stem:v1"
    );
    meta_val["tokenizer_signature"] =
        serde_json::Value::String("vaporetto:bccwj-suw_c1.0+en_stem:v1".to_owned());
    let mut legacy_bytes = serde_json::to_vec(&meta_val).expect("serialize legacy meta");
    legacy_bytes.push(b'\n');
    fs::write(&meta_path, legacy_bytes).expect("write legacy meta");

    let no_idx_legacy = run_okfq(
        [
            "search",
            "--no-index",
            "--bundle",
            &handbook_str,
            "全文検索",
        ],
        None,
        &cache,
    );
    assert_operational_error(
        &no_idx_legacy,
        &[&idx_dir.display().to_string(), "incompatible"],
    );

    let rebuilt = run_okfq(
        ["search", "--explain", "--bundle", &handbook_str, "全文検索"],
        None,
        &cache,
    );
    assert_eq!(rebuilt.code, Some(0));
    assert_eq!(rebuilt.stdout, compound.stdout);
    assert_eq!(
        rebuilt.stderr,
        "tokens(ja): 全文|文検|検索\ntokens(en): 全文検索\nhits(ja): 全文=2|文検=1|検索=1\nhits(en): 全文検索=0\nokfq search: 2 results (index: rebuilt)\n"
    );
    let rebuilt_meta: serde_json::Value =
        serde_json::from_slice(&fs::read(&meta_path).expect("read rebuilt meta"))
            .expect("parse rebuilt meta");
    assert_eq!(rebuilt_meta["schema_version"], 2);
    assert_eq!(
        rebuilt_meta["tokenizer_signature"],
        "ja_cjk_bigram:v1+en_stem:v1"
    );
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("search-ancestor-note");
    let cache = IsolatedCache::new(&temp);
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    let output = run_okfq(
        ["search", "--bundle", fixture.guides_str(), "validate"],
        None,
        &cache,
    );
    assert_eq!(output.code, Some(0));
    assert!(
        output.stderr.starts_with(&note),
        "stdout={:?} stderr={:?}",
        output.stdout,
        output.stderr
    );

    let quiet = run_okfq(
        [
            "search",
            "--bundle",
            fixture.guides_str(),
            "validate",
            "--quiet",
        ],
        None,
        &cache,
    );
    assert_eq!(quiet.code, Some(0));
    assert!(
        quiet.stderr.is_empty(),
        "stdout={:?} stderr={:?}",
        quiet.stdout,
        quiet.stderr
    );

    let root = run_okfq(
        ["search", "--bundle", fixture.bundle_root_str(), "validate"],
        None,
        &cache,
    );
    assert_eq!(root.code, Some(0));
    assert!(
        !root.stderr.contains("note:"),
        "stdout={:?} stderr={:?}",
        root.stdout,
        root.stderr
    );
}

// -----------------------------------------------------------------------------
// Rows moved from `## Uncovered` of `docs/quality-assurance/search.md` (#286): every situation
// below runs with `--bundle <path>` and asserts `exit status`, `standard output` and
// `standard error` exactly.
// -----------------------------------------------------------------------------

/// Rows 6, 8, 10, 12, 13, 15 and 16 (`invalid --format`, `invalid --limit`, `invalid usage`,
/// `invalid --explain` and `missing query` with `--bundle <path>`), and the `JSON error object` of
/// `non-directory path`, `conflicting --bundle and positional <bundle>` and `whitespace-only
/// query`. Nearest existing runs: `invalid_limit_invalid_usage_missing_and_whitespace_queries_exit_2_without_panicking`
/// (first to fourth blocks, `text` only), `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere`
/// (eighth block, `--bundle` omitted) and `format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors`
/// (fifth block, `--bundle` omitted).
#[test]
fn argument_and_query_errors_with_explicit_bundle_in_text_and_json() {
    let temp = TempDir::new("search-cli-usage-errors-json");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    create_dir(&bundle_dir);
    let bundle_str = bundle_dir.display().to_string();
    let regular_file = temp.child("README.md");
    write_file(&regular_file, "# Not a directory\n");

    // Row 6: `invalid --format` with `--bundle <path>` (the level leaves no `--format` for `json`).
    for (args, needle) in [
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "--format",
                "yaml",
                "tables",
            ],
            "invalid --format value 'yaml'",
        ),
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "--format",
                "JSON",
                "tables",
            ],
            "invalid --format value 'JSON'",
        ),
        (
            vec!["search", "--bundle", &bundle_str, "tables", "--format"],
            "missing value for --format",
        ),
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "tables",
                "--format",
                "text",
                "--format=json",
            ],
            "duplicate --format",
        ),
    ] {
        let out = run_okfq(&args, None, &cache);
        assert_operational_error(&out, &[needle, "okfq help"]);
        assert_eq!(out.stderr.lines().count(), 2, "args={args:?}");
    }

    // Rows 8 and 10: `invalid --limit` and `invalid usage` with `--format json`.
    for (args, needles) in [
        (
            vec![
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "tables",
                "--limit",
                "0",
            ],
            vec!["--limit", "'0'"],
        ),
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "tables",
                "--format=json",
                "--limit",
                "abc",
            ],
            vec!["--limit", "'abc'"],
        ),
        (
            vec![
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "tables",
                "--force",
            ],
            vec!["--force"],
        ),
        (
            vec![
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "--no-index=true",
                "tables",
            ],
            vec!["--no-index=true"],
        ),
        (
            vec![
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "tables",
                "--quiet",
                "--quiet",
            ],
            vec!["duplicate --quiet"],
        ),
        (
            vec![
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "tables",
                "a",
                "b",
            ],
            vec!["[<bundle>] <query>"],
        ),
    ] {
        let out = run_okfq(&args, None, &cache);
        let val = assert_json_error(&out, "usage", &needles);
        assert!(val["error"]["path"].is_null(), "args={args:?}");
    }

    // Rows 12 and 13: `invalid --explain` with `--bundle <path>`, in `text` and in `json`.
    for (args, needle) in [
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "--explain",
                "tables",
                "--explain",
            ],
            "duplicate --explain",
        ),
        (
            vec![
                "search",
                "--bundle",
                &bundle_str,
                "--explain=true",
                "tables",
            ],
            "--explain=true",
        ),
        (
            vec!["search", "--bundle", &bundle_str, "--explain=", "tables"],
            "--explain=",
        ),
    ] {
        let out = run_okfq(&args, None, &cache);
        assert_operational_error(&out, &[needle, "okfq help"]);
        assert_eq!(out.stderr.lines().count(), 2, "args={args:?}");
        let mut json_args = vec!["search", "--format", "json"];
        json_args.extend_from_slice(&args[1..]);
        let out = run_okfq(&json_args, None, &cache);
        assert_json_error(&out, "usage", &[needle]);
    }

    // Row 15 and row 16: `missing query` with `--bundle <path>`, in `json` and with `--explain`.
    let missing_json = run_okfq(
        ["search", "--format", "json", "--bundle", &bundle_str],
        None,
        &cache,
    );
    assert_json_error(&missing_json, "usage", &["<query>"]);
    let missing_explain = run_okfq(
        ["search", "--bundle", &bundle_str, "--explain"],
        None,
        &cache,
    );
    assert_operational_error(&missing_explain, &["<query>", "okfq help"]);
    assert_eq!(missing_explain.stderr.lines().count(), 2);

    // `JSON error object` of `whitespace-only query` with `--bundle <path>`.
    for whitespace in ["", "   ", "\t\n", "\u{3000}"] {
        let out = run_okfq(
            [
                "search",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                whitespace,
            ],
            None,
            &cache,
        );
        assert_json_error(&out, "usage", &["<query>"]);
    }

    // `JSON error object` of `conflicting --bundle and positional <bundle>` and `non-directory path`.
    let conflict = run_okfq(
        [
            "search",
            "--format",
            "json",
            "--bundle",
            &bundle_str,
            &bundle_str,
            "tables",
        ],
        None,
        &cache,
    );
    assert_json_error(&conflict, "usage", &["cannot specify both --bundle"]);
    let not_dir = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--format"),
            OsStr::new("json"),
            OsStr::new("--bundle"),
            regular_file.as_os_str(),
            OsStr::new("tables"),
        ],
        None,
        &cache,
    );
    let val = assert_json_error(
        &not_dir,
        "bundle_not_directory",
        &["--bundle path", "is not a directory"],
    );
    assert_eq!(
        val["error"]["path"],
        regular_file.to_string_lossy().as_ref()
    );

    assert!(!cache.app_cache_dir().exists());
}

/// `JSON error object` of the exit-`2` levels reached with `--bundle <path>` after parsing: row 20
/// (`index inaccessible`), row 30 (`index absent` with `--no-index`), row 41 (`index stale` with
/// `--no-index`), row 45 (`index corrupt or incompatible` with `--no-index`), and `omitted
/// (unresolvable current working directory)`; row 22 is closed in
/// `unreadable_bundle_or_file_exits_2_for_explicit_and_omitted_bundle`. Nearest existing runs:
/// `unreadable_unwritable_and_corrupt_index_behavior_in_default_and_no_index_modes` (sixth block),
/// `format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors` (first
/// and fourth blocks, bundle positional), `first_search_builds_index_automatically_while_no_index_rejects_missing_index`
/// (first block), `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites`
/// (first block) and `omitted_bundle_with_unresolvable_cwd_exits_2`.
#[test]
fn json_error_object_on_index_and_bundle_exit_2_levels_with_explicit_bundle() {
    let temp = TempDir::new("search-cli-json-errors");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("note.md"),
        "---\ntype: Concept\ntitle: Note\n---\n\nValidation details.\n",
    );
    let bundle_str = bundle_dir.display().to_string();

    // Row 30: `--no-index` against the absent index, with `--format json`.
    let absent_json = run_okfq(
        [
            "search",
            "--no-index",
            "--format",
            "json",
            "--bundle",
            &bundle_str,
            "validation",
        ],
        None,
        &cache,
    );
    let val = assert_json_error(
        &absent_json,
        "index_missing_or_stale",
        &[MISSING_OR_STALE_MSG],
    );
    assert_eq!(
        val["error"]["path"],
        cache
            .expected_index_dir(&bundle_dir)
            .to_string_lossy()
            .as_ref()
    );
    assert!(!cache.app_cache_dir().exists());

    // Row 20: `index inaccessible` with `--format json` (a regular file at the index directory
    // path, and a regular file at the application cache root).
    let idx = cache.expected_index_dir(&bundle_dir);
    write_file(&idx, b"not a directory");
    let not_dir = run_okfq(
        [
            "search",
            "--format",
            "json",
            "--bundle",
            &bundle_str,
            "validation",
        ],
        None,
        &cache,
    );
    let val = assert_json_error(
        &not_dir,
        "index_not_directory",
        &[&idx.display().to_string(), "not a directory"],
    );
    assert_eq!(val["error"]["path"], idx.to_string_lossy().as_ref());
    fs::remove_file(&idx).expect("blocking file removable");

    let cache_sub = TempDir::new("search-json-file-at-cache-root");
    let cache_sub_cache = IsolatedCache::new(&cache_sub);
    let app_cache = cache_sub_cache.app_cache_dir();
    write_file(&app_cache, b"not a directory");
    let cache_file = run_okfq(
        [
            "search",
            "--format",
            "json",
            "--bundle",
            &bundle_str,
            "validation",
        ],
        None,
        &cache_sub_cache,
    );
    let val = assert_json_error(
        &cache_file,
        "index_not_directory",
        &[&app_cache.display().to_string(), "not a directory"],
    );
    assert_eq!(val["error"]["path"], app_cache.to_string_lossy().as_ref());

    // Row 41: `--no-index` against a stale index, with `--format json`, leaving the index untouched.
    let stale = write_stale_malachite_bundle(&temp, &cache, "stale");
    let stale_idx = cache.expected_index_dir(&stale);
    let stale_before = snapshot_files_and_mtimes(&stale_idx);
    let stale_json = run_okfq(
        [
            "search",
            "--no-index",
            "--format",
            "json",
            "--bundle",
            &stale.display().to_string(),
            "malachite",
        ],
        None,
        &cache,
    );
    let val = assert_json_error(
        &stale_json,
        "index_missing_or_stale",
        &[MISSING_OR_STALE_MSG],
    );
    assert_eq!(val["error"]["path"], stale_idx.to_string_lossy().as_ref());
    assert_eq!(snapshot_files_and_mtimes(&stale_idx), stale_before);

    // Row 45: `--no-index` against a corrupt and an incompatible index, with `--format json`.
    let seed = TempDir::new("search-json-pristine-index");
    let seed_cache = IsolatedCache::new(&seed);
    build_bundle_index(&bundle_dir, &seed_cache);
    let pristine_index = seed.child("pristine-index");
    copy_tree(&seed_cache.expected_index_dir(&bundle_dir), &pristine_index);
    for (corruption, kind, needle) in [
        ("{broken", "index_corrupt", "corrupt search index metadata"),
        (
            "{\"schema_version\":999,\"tokenizer_signature\":\"other-tokenizer\",\"documents\":[]}\n",
            "index_incompatible",
            "incompatible",
        ),
    ] {
        let sub = TempDir::new("search-json-corrupt-index");
        let sub_cache = IsolatedCache::new(&sub);
        copy_tree(&pristine_index, &sub_cache.expected_index_dir(&bundle_dir));
        let sub_idx = sub_cache.expected_index_dir(&bundle_dir);
        fs::write(sub_idx.join(INDEX_METADATA_FILENAME), corruption).expect("corrupt writable");
        let out = run_okfq(
            [
                "search",
                "--no-index",
                "--format",
                "json",
                "--bundle",
                &bundle_str,
                "validation",
            ],
            None,
            &sub_cache,
        );
        // The diagnostic names the corrupt index directory (or its metadata file) by its key.
        let key = derive_bundle_key(&BundleRoot::new(&bundle_dir).expect("bundle root"));
        let val = assert_json_error(&out, kind, &[&key, needle]);
        let path = val["error"]["path"].as_str().expect("path string");
        assert!(path.contains(&key), "path={path:?}");
    }

    // `omitted (unresolvable current working directory)` with `--format json` (Unix).
    #[cfg(unix)]
    {
        let doomed = temp.child("doomed");
        create_dir(&doomed);
        let mut cmd = Command::new("sh");
        cache.apply(&mut cmd);
        cmd.arg("-c")
            .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && rmdir "$dir" && exec "$bin" "$@""#)
            .arg("sh")
            .arg(&doomed)
            .arg(OKFQ_BIN)
            .args(["search", "--format", "json", "validation"]);
        let raw = output_under_lock(&mut cmd).expect("shell helper must execute okfq");
        let out = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        let val = assert_json_error(
            &out,
            "current_dir_unresolvable",
            &["current working directory", "--bundle path"],
        );
        assert!(val["error"]["path"].is_null());
    }
}

/// Rows 25, 27, 28, 30 and 31 (`index absent, matching body or heading passage` with `--explain`
/// and an `English query`, `--format json` and a `Japanese query`, `--quiet`, `--no-index` with
/// `--format json`, and `--no-index --quiet`), each on a fresh copy of the fixture so the index is
/// absent under the shared isolated cache. Nearest existing runs:
/// `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere` (first
/// block, `Japanese query`), `format_json_fixture_colon_escaping_auto_index_states_no_index_and_structured_errors`
/// (first and second blocks, bundle positional) and `first_search_builds_index_automatically_while_no_index_rejects_missing_index`
/// (first and second blocks).
#[test]
fn index_absent_rows_at_explicit_bundle_for_explain_json_quiet_and_no_index() {
    let temp = TempDir::new("search-cli-absent-index-rows");
    let cache = IsolatedCache::new(&temp);
    let fixture = temp.child("fixture");
    write_multilingual_fixture(&fixture);
    let fresh = |name: &str| {
        let dir = temp.child(name);
        copy_tree(&fixture, &dir);
        dir
    };

    // Row 30: `--no-index --format json` against the absent index creates no cache directory.
    let b = fresh("absent-no-index-json");
    let out = run_okfq(
        [
            "search",
            "--no-index",
            "--format",
            "json",
            "--bundle",
            &b.display().to_string(),
            "table",
        ],
        None,
        &cache,
    );
    assert_json_error(&out, "index_missing_or_stale", &[MISSING_OR_STALE_MSG]);
    assert!(!cache.expected_index_dir(&b).exists());

    // Row 31: `--no-index --quiet` against the absent index keeps the diagnostic.
    let b = fresh("absent-no-index-quiet");
    let out = run_okfq(
        [
            "search",
            "--no-index",
            "--quiet",
            "--bundle",
            &b.display().to_string(),
            "table",
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&out);
    assert!(!cache.expected_index_dir(&b).exists());

    // Row 25: `--explain` with an `English query` builds the index and explains before the summary.
    let b = fresh("absent-explain-en");
    let out = run_okfq(
        [
            "search",
            "--explain",
            "--bundle",
            &b.display().to_string(),
            "table",
        ],
        None,
        &cache,
    );
    assert_eq!(out.code, Some(0));
    assert_eq!(result_paths(&out.stdout), ["en.md"]);
    assert_eq!(
        out.stderr,
        "tokens(ja): table\ntokens(en): tabl\nhits(ja): table=1\nhits(en): tabl=1\nokfq search: 1 result (index: built)\n"
    );
    assert!(
        cache
            .expected_index_dir(&b)
            .join(INDEX_METADATA_FILENAME)
            .is_file()
    );

    // Row 27: `--format json` with a `Japanese query` builds the index and keeps the summary line.
    let b = fresh("absent-json-ja");
    let out = run_okfq(
        [
            "search",
            "--format",
            "json",
            "--bundle",
            &b.display().to_string(),
            "日本語検索",
        ],
        None,
        &cache,
    );
    let val = parse_json_report(&out.stdout, &b);
    assert_eq!(val["index"]["state"], "built");
    let paths = json_result_paths(&val);
    assert_eq!(paths, ["ja.md", "mix-b.md", "mix-a.md"]);
    assert_eq!(out.stderr, summary_line(paths.len(), "built"));
    assert!(
        cache
            .expected_index_dir(&b)
            .join(INDEX_METADATA_FILENAME)
            .is_file()
    );

    // Row 28: `--quiet` with an `English query` builds the index silently.
    let b = fresh("absent-quiet-en");
    let out = run_okfq(
        [
            "search",
            "--quiet",
            "--bundle",
            &b.display().to_string(),
            "table",
        ],
        None,
        &cache,
    );
    assert_eq!(out.code, Some(0));
    assert_eq!(
        out.stdout,
        "en.md: Each [[table]] aligns every column using Unicode width.\n"
    );
    assert!(out.stderr.is_empty());
    assert!(
        cache
            .expected_index_dir(&b)
            .join(INDEX_METADATA_FILENAME)
            .is_file()
    );
}

/// Rows 35, 36, 37, 38, 39, 42 and 75 (`index stale` with zero matches, ranked across `title`,
/// `headings` and `body`, matches exceeding `--limit <n>`, `--quiet`, `--format json`,
/// `--no-index --quiet`, and the `omitted` spelling). Nearest existing run:
/// `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites`
/// (first, second, fourth and fifth blocks).
#[test]
fn stale_index_rows_at_explicit_and_omitted_bundle() {
    let temp = TempDir::new("search-cli-stale-index-rows");
    let cache = IsolatedCache::new(&temp);

    // Row 42: `--no-index --quiet` against the stale index leaves the index untouched.
    let b = write_stale_malachite_bundle(&temp, &cache, "stale-no-index-quiet");
    let idx = cache.expected_index_dir(&b);
    let before = snapshot_files_and_mtimes(&idx);
    let out = run_okfq(
        [
            "search",
            "--no-index",
            "--quiet",
            "--bundle",
            &b.display().to_string(),
            "malachite",
        ],
        None,
        &cache,
    );
    assert_missing_or_stale_no_index_error(&out);
    assert_eq!(snapshot_files_and_mtimes(&idx), before);

    // Row 38: `--quiet` rebuilds silently and returns the current matches.
    let b = write_stale_malachite_bundle(&temp, &cache, "stale-quiet");
    let out = run_okfq(
        [
            "search",
            "--quiet",
            "--bundle",
            &b.display().to_string(),
            "malachite",
        ],
        None,
        &cache,
    );
    assert_eq!(out.code, Some(0));
    assert_eq!(
        out.stdout,
        "a.md: Brand new token [[malachite]].\nc.md: Another new token [[malachite]].\n"
    );
    assert!(out.stderr.is_empty());
    assert!(idx.join(INDEX_METADATA_FILENAME).is_file());

    // Row 39: `--format json` rebuilds and keeps the summary line.
    let b = write_stale_malachite_bundle(&temp, &cache, "stale-json");
    let out = run_okfq(
        [
            "search",
            "--format",
            "json",
            "--bundle",
            &b.display().to_string(),
            "malachite",
        ],
        None,
        &cache,
    );
    let val = parse_json_report(&out.stdout, &b);
    assert_eq!(val["index"]["state"], "rebuilt");
    assert_eq!(json_result_paths(&val), ["a.md", "c.md"]);
    assert_eq!(val["results"][0]["snippet"], "Brand new token malachite.");
    assert_eq!(val["results"][1]["snippet"], "Another new token malachite.");
    assert_eq!(out.stderr, "okfq search: 2 results (index: rebuilt)\n");

    // Row 35: zero matching concepts after the rebuild.
    let b = write_stale_malachite_bundle(&temp, &cache, "stale-zero");
    let out = run_okfq(
        [
            "search",
            "--bundle",
            &b.display().to_string(),
            "nomatchtoken",
        ],
        None,
        &cache,
    );
    assert_no_match(&out, "rebuilt");

    // Row 75: `omitted` (`--bundle` omitted from inside the bundle directory).
    let b = write_stale_malachite_bundle(&temp, &cache, "stale-omitted");
    let out = run_okfq(["search", "malachite"], Some(&b), &cache);
    assert_ranked_results(&out, &["a.md", "c.md"], "rebuilt");

    // Row 36: ranked across `title`, `headings` and `body` with a `mixed-language query` after a rebuild.
    let rank = temp.child("stale-ranked");
    write_file(
        &rank.join("a_body.md"),
        "---\ntype: Concept\ntitle: Memo\ndescription: Body\n---\n\n# Notes\n\n検索 bm25 memo.\n",
    );
    write_file(
        &rank.join("m_heading.md"),
        "---\ntype: Concept\ntitle: Memo\ndescription: Heading\n---\n\n## 検索 bm25\n\nOther words here.\n",
    );
    write_file(
        &rank.join("z_title.md"),
        "---\ntype: Concept\ntitle: 検索 bm25\ndescription: Title\n---\n\n# Notes\n\nOther words here.\n",
    );
    build_bundle_index(&rank, &cache);
    write_file(
        &rank.join("extra.md"),
        "---\ntype: Concept\ntitle: Extra\n---\n\nUnrelated.\n",
    );
    let out = run_okfq(
        [
            "search",
            "--bundle",
            &rank.display().to_string(),
            "検索 bm25",
        ],
        None,
        &cache,
    );
    assert_ranked_results(
        &out,
        &["z_title.md", "m_heading.md", "a_body.md"],
        "rebuilt",
    );

    // Row 37: matches exceeding `--limit <n>` after a rebuild.
    let many = temp.child("stale-many");
    write_tied_concepts(&many, 25, "Identical body with emerald.");
    build_bundle_index(&many, &cache);
    write_file(
        &many.join("c01.md"),
        "---\ntype: Concept\ntitle: Shared Concept\n---\n\nUpdated body with emerald.\n",
    );
    let out = run_okfq(
        [
            "search",
            "--bundle",
            &many.display().to_string(),
            "emerald",
            "--limit",
            "5",
        ],
        None,
        &cache,
    );
    assert_ranked_results(
        &out,
        &["c01.md", "c02.md", "c03.md", "c04.md", "c05.md"],
        "rebuilt",
    );
}

/// Rows 49, 50, 52, 54, 58, 60, 62, 63, 65, 66, 67, 68, 69, 70, 71, 72 and 77 (`index up to date`
/// with `--explain`, `--limit <n>`, `--no-index --quiet`, `--quiet`, `--format json`, the `omitted`
/// and positional spellings, and the `Japanese query`, `mixed-language query` and `title-only`
/// situations). Nearest existing runs: `search_explain_outputs_tokenization_and_hit_counts_respects_quiet_and_rejected_elsewhere`
/// (second to fifth blocks), `default_limit_20_and_explicit_limit_truncation_with_deterministic_tie_breaking`,
/// `snippets_enforce_120_uax11_columns_elisions_and_title_only_description_title_fallbacks`,
/// `bm25_field_weight_ranking_title_above_headings_above_body_and_path_tie_breaking` (third block),
/// `modified_bundle_rebuilds_automatically_while_no_index_rejects_stale_and_unchanged_never_rewrites`
/// (third block), `strictly_read_only_on_readonly_index_dir_byte_repeatable_broken_stdout_and_docs_dogfood`
/// (`docs_search_quiet`, `absent_quiet`) and `text_markers_bracket_escaping_zero_width_120_col_truncation_and_json_matches_offsets`
/// (fifth block).
#[test]
fn up_to_date_rows_for_limit_quiet_no_index_explain_and_json_levels() {
    let temp = TempDir::new("search-cli-up-to-date-rows");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_multilingual_fixture(&bundle_dir);
    build_bundle_index(&bundle_dir, &cache);
    let s = bundle_dir.display().to_string();
    let idx = cache.expected_index_dir(&bundle_dir);
    for lock_name in [".tantivy-meta.lock", ".tantivy-writer.lock"] {
        let lock_path = idx.join(lock_name);
        if lock_path.exists() {
            fs::remove_file(&lock_path).expect("writer lock file removable");
        }
    }
    let idx_before = snapshot_files_and_mtimes(&idx);
    let bundle_before = fingerprint_tree(&bundle_dir);
    let table_line = "en.md: Each [[table]] aligns every column using Unicode width.\n";
    let table_explanation =
        "tokens(ja): table\ntokens(en): tabl\nhits(ja): table=1\nhits(en): tabl=1\n";

    // Row 58: `mixed-language query`.
    let mixed = run_okfq(["search", "--bundle", &s, "検索 engine"], None, &cache);
    assert_ranked_results(&mixed, &["mix-b.md", "mix-a.md", "ja.md"], "up to date");

    // Rows 60, 49 and 50: zero-match `mixed-language query`, and `Japanese query` with and without `--explain`.
    assert_no_match(
        &run_okfq(["search", "--bundle", &s, "東京都 zzz"], None, &cache),
        "up to date",
    );
    assert_no_match(
        &run_okfq(["search", "--bundle", &s, "東京都"], None, &cache),
        "up to date",
    );
    let ja_zero = run_okfq(
        ["search", "--explain", "--bundle", &s, "東京都"],
        None,
        &cache,
    );
    assert_eq!(ja_zero.code, Some(0));
    assert!(ja_zero.stdout.is_empty());
    assert_eq!(
        ja_zero.stderr,
        "tokens(ja): 東京|京都\ntokens(en): 東京都\nhits(ja): 東京=0|京都=0\nhits(en): 東京都=0\nokfq search: 0 results (index: up to date)\n"
    );

    // Row 52: `--explain` with an `English query`.
    let en_explain = run_okfq(
        ["search", "--explain", "--bundle", &s, "table"],
        None,
        &cache,
    );
    assert_eq!(en_explain.code, Some(0));
    assert_eq!(en_explain.stdout, table_line);
    assert_eq!(
        en_explain.stderr,
        format!("{table_explanation}{}", summary_line(1, "up to date"))
    );

    // Row 54: `title-only match`.
    let title_only = run_okfq(["search", "--bundle", &s, "Onyx"], None, &cache);
    assert_ranked_results(&title_only, &["title-only.md"], "up to date");
    assert_eq!(
        title_only.stdout,
        "title-only.md: Fallback for title-only.\n"
    );

    // Row 62: `--limit <n>` with a `Japanese query`; row 63: `--limit <n>` with a zero-match `English query`.
    assert_ranked_results(
        &run_okfq(
            ["search", "--bundle", &s, "--limit", "1", "日本語検索"],
            None,
            &cache,
        ),
        &["ja.md"],
        "up to date",
    );
    assert_no_match(
        &run_okfq(
            ["search", "--bundle", &s, "--limit", "3", "nomatchtoken"],
            None,
            &cache,
        ),
        "up to date",
    );

    // Rows 66, 67 and 68: `--no-index --quiet`, `--quiet`, and `--quiet --explain`.
    for flags in [
        &["--no-index", "--quiet"][..],
        &["--quiet"][..],
        &["--quiet", "--explain"][..],
    ] {
        let mut args = vec!["search"];
        args.extend_from_slice(flags);
        args.extend(["--bundle", &s, "table"]);
        let out = run_okfq(&args, None, &cache);
        assert_eq!(out.code, Some(0), "flags={flags:?}");
        assert_eq!(out.stdout, table_line, "flags={flags:?}");
        assert!(out.stderr.is_empty(), "flags={flags:?}: {:?}", out.stderr);
    }

    // Row 69: `--format json` with a `Japanese query`; row 70: with `--explain`.
    let ja_json = run_okfq(
        ["search", "--format", "json", "--bundle", &s, "日本語検索"],
        None,
        &cache,
    );
    let val = parse_json_report(&ja_json.stdout, &bundle_dir);
    assert_eq!(val["index"]["state"], "up to date");
    assert_eq!(json_result_paths(&val), ["ja.md", "mix-b.md", "mix-a.md"]);
    assert_eq!(ja_json.stderr, summary_line(3, "up to date"));
    let ja_json_explain = run_okfq(
        [
            "search",
            "--explain",
            "--format",
            "json",
            "--bundle",
            &s,
            "日本語検索",
        ],
        None,
        &cache,
    );
    assert_eq!(ja_json_explain.stdout, ja_json.stdout);
    assert_eq!(
        ja_json_explain.stderr,
        format!(
            "tokens(ja): 日本|本語|語検|検索\ntokens(en): 日本語検索\nhits(ja): 日本=3|本語=3|語検=0|検索=3\nhits(en): 日本語検索=0\n{}",
            summary_line(3, "up to date")
        )
    );

    // Row 71: `--format json` with a zero-match `English query`.
    let zero_json = run_okfq(
        ["search", "--format", "json", "--bundle", &s, "nomatchtoken"],
        None,
        &cache,
    );
    let val = parse_json_report(&zero_json.stdout, &bundle_dir);
    assert_eq!(val["index"]["state"], "up to date");
    assert!(val["results"].as_array().expect("results array").is_empty());
    assert_eq!(zero_json.stderr, summary_line(0, "up to date"));

    // Row 72: `omitted` with a `mixed-language query`.
    let omitted = run_okfq(["search", "検索 engine"], Some(&bundle_dir), &cache);
    assert_ranked_results(&omitted, &["mix-b.md", "mix-a.md", "ja.md"], "up to date");

    assert_eq!(snapshot_files_and_mtimes(&idx), idx_before);
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    // Row 65: `--limit <n> --no-index` on an up-to-date index whose matches exceed the limit.
    let many = temp.child("many");
    write_tied_concepts(&many, 25, "Identical body with emerald.");
    build_bundle_index(&many, &cache);
    let out = run_okfq(
        [
            "search",
            "--limit",
            "5",
            "--no-index",
            "--bundle",
            &many.display().to_string(),
            "emerald",
        ],
        None,
        &cache,
    );
    assert_ranked_results(
        &out,
        &["c01.md", "c02.md", "c03.md", "c04.md", "c05.md"],
        "up to date",
    );

    // Row 77: `positional existing directory` with `--limit <n>` and a `mixed-language query`.
    let mixed_many = temp.child("mixed-many");
    write_tied_concepts(&mixed_many, 25, "検索 engine memo.");
    build_bundle_index(&mixed_many, &cache);
    let out = run_okfq(
        [
            "search",
            mixed_many.display().to_string().as_ref(),
            "検索 engine",
            "--limit",
            "5",
        ],
        None,
        &cache,
    );
    assert_ranked_results(
        &out,
        &["c01.md", "c02.md", "c03.md", "c04.md", "c05.md"],
        "up to date",
    );
}

/// The notes' equivalence of `positional existing directory` and `omitted` to `existing directory`
/// for every `search options` and `--format` level on an `index up to date` bundle, and the explicit
/// `--format text` / `--format=text` spellings with `--bundle <path>`. Nearest existing run:
/// `japanese_english_stemming_mixed_language_option_ordering_and_double_dash_queries` (third and
/// fourth blocks).
#[test]
fn positional_and_omitted_spellings_match_explicit_bundle_for_every_option_level() {
    let temp = TempDir::new("search-cli-spelling-parity");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_multilingual_fixture(&bundle_dir);
    build_bundle_index(&bundle_dir, &cache);
    let s = bundle_dir.display().to_string();
    let table_explanation =
        "tokens(ja): table\ntokens(en): tabl\nhits(ja): table=1\nhits(en): tabl=1\n";

    for (query, flags) in [
        ("table", vec![]),
        ("検索 engine", vec!["--limit", "1"]),
        ("table", vec!["--no-index"]),
        ("検索 engine", vec!["--limit", "1", "--no-index"]),
        ("table", vec!["--quiet"]),
        ("検索 engine", vec!["--limit", "1", "--quiet"]),
        ("table", vec!["--no-index", "--quiet"]),
        ("検索 engine", vec!["--limit", "1", "--no-index", "--quiet"]),
        ("table", vec!["--explain"]),
        ("table", vec!["--quiet", "--explain"]),
        ("table", vec!["--format", "json"]),
        ("table", vec!["--explain", "--format", "json"]),
        ("table", vec!["--quiet", "--format", "json"]),
        ("検索 engine", vec!["--limit", "1", "--format", "json"]),
        ("table", vec!["--format", "text"]),
        ("table", vec!["--format=text"]),
        ("検索 engine", vec!["--limit=1", "--format=text"]),
    ] {
        let mut explicit = vec!["search", "--bundle", &s, query];
        explicit.extend(flags.iter().copied());
        let mut positional = vec!["search", &s, query];
        positional.extend(flags.iter().copied());
        let mut omitted = vec!["search", query];
        omitted.extend(flags.iter().copied());
        let explicit = run_okfq(explicit, None, &cache);
        let positional = run_okfq(positional, None, &cache);
        let omitted = run_okfq(omitted, Some(&bundle_dir), &cache);
        let case = format!("query={query:?} flags={flags:?}");

        assert_eq!(explicit.code, Some(0), "{case}: {:?}", explicit.stderr);
        let quiet = flags.contains(&"--quiet");
        let explain = flags.contains(&"--explain");
        let json = flags.contains(&"json");
        let expected_count = if flags.contains(&"--limit") || flags.contains(&"--limit=1") {
            1
        } else {
            usize::from(query != "table") + 1
        };
        if json {
            let val = parse_json_report(&explicit.stdout, &bundle_dir);
            assert_eq!(val["index"]["state"], "up to date", "{case}");
            assert_eq!(json_result_paths(&val).len(), expected_count, "{case}");
        } else {
            assert_eq!(
                result_paths(&explicit.stdout).len(),
                expected_count,
                "{case}"
            );
        }
        if quiet {
            assert!(explicit.stderr.is_empty(), "{case}: {:?}", explicit.stderr);
        } else {
            let expected = format!(
                "{}{}",
                if explain { table_explanation } else { "" },
                summary_line(expected_count, "up to date")
            );
            assert_eq!(explicit.stderr, expected, "{case}");
        }
        assert_eq!(explicit, positional, "{case}: positional spelling differs");
        assert_eq!(explicit, omitted, "{case}: omitted spelling differs");
    }
}
