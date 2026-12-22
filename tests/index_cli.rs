//! End-to-end CLI tests invoking the compiled `okfq` binary for
//! `okfq index [--bundle <path>] [--force]`.
//!
//! Verifies every expected-value row in `docs/behaviors/build-index.md`, every flow and
//! requirement (`REQ-IDX-01` through `REQ-IDX-07`) in `docs/use-cases/index-bundle.md`,
//! deterministic per-bundle cache placement (`etcetera`: `HOME` on macOS, `XDG_CACHE_HOME` and
//! `HOME` fallback on Linux), freshness detection with zero-write up-to-date checks, `--force`
//! rebuilds, strict bundle read-only guarantees, broken stdout handling without panicking, and
//! non-regression of all existing subcommands.

mod common;
#[path = "common/docs.rs"]
mod docs;

use docs::DOCS;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

use okfq::core::search::SearchLanguage;
use okfq::{
    BundleRoot, CURRENT_TOKENIZER_SIGNATURE, INDEX_CACHE_SUBDIR, INDEX_METADATA_FILENAME,
    INDEX_SCHEMA_VERSION, SearchTokenizers, derive_bundle_key, is_utc_rfc3339_seconds,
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

/// Isolated per-test child-process cache environment (`HOME` and `XDG_CACHE_HOME`) so E2E tests
/// never read or write the developer's real cache directory and run safely in parallel.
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

    /// Returns the platform application cache directory (`<cache_dir>`) that `etcetera`'s
    /// `choose_native_strategy` resolves for a child process configured with this cache.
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

    /// Returns the expected per-bundle index directory path `<cache_dir>/index/<bundle-key>`.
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

fn assert_index_written(
    output: &CliOutput,
    expected_count: usize,
    expected_index_dir: &Path,
    expected_state: &str,
) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr,
        format!(
            "okfq index: {} ({expected_state})\n",
            counted(expected_count, "concept", "concepts")
        ),
        "expected exact stderr summary on build success, got {:?}",
        output.stderr
    );
    let noun = if expected_count == 1 {
        "concept"
    } else {
        "concepts"
    };
    let expected = format!(
        "indexed {expected_count} {noun} in {}\n",
        expected_index_dir.display()
    );
    assert_eq!(output.stdout, expected);
    assert!(output.stdout.ends_with('\n'));
    assert!(!output.stdout.contains('\r'));
}

fn assert_index_built(output: &CliOutput, expected_count: usize, expected_index_dir: &Path) {
    assert_index_written(output, expected_count, expected_index_dir, "built");
}

fn assert_index_rebuilt(output: &CliOutput, expected_count: usize, expected_index_dir: &Path) {
    assert_index_written(output, expected_count, expected_index_dir, "rebuilt");
}

fn assert_already_up_to_date(output: &CliOutput, expected_count: usize, expected_index_dir: &Path) {
    assert_eq!(
        output.code,
        Some(0),
        "expected exit 0; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert_eq!(
        output.stderr,
        format!(
            "okfq index: {} (up to date)\n",
            counted(expected_count, "concept", "concepts")
        ),
        "expected exact stderr summary on up-to-date success, got {:?}",
        output.stderr
    );
    let noun = if expected_count == 1 {
        "concept"
    } else {
        "concepts"
    };
    let expected = format!(
        "index already up to date ({expected_count} {noun}) in {}\n",
        expected_index_dir.display()
    );
    assert_eq!(output.stdout, expected);
    assert!(output.stdout.ends_with('\n'));
    assert!(!output.stdout.contains('\r'));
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

fn populate_mixed_bundle(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("ja/search.md"),
        "---\ntype: Concept\ntitle: 全文検索\ndescription: 日本語BM25検索の設計\n---\n\n# 概要\n\n## トークナイザ\n\n日本語の全文検索エンジンで概念を検索する。\n",
    );
    write_file(
        &bundle_dir.join("en/tables.md"),
        "---\ntype: Concept\ntitle: Table Layout\ndescription: GFM table alignment rules\n---\n\n# Formatting\n\n### Width Rules\n\nEach table aligns columns with Unicode width.\n",
    );
    write_file(
        &bundle_dir.join("mixed/hybrid.md"),
        "---\ntype: Concept\ntitle:\n---\n\n###### Hybrid 検索 Engine\n\nMixed 日本語 and English BM25 ranking without frontmatter title.\n",
    );
}

// -----------------------------------------------------------------------------
// Invalid `--bundle path` and unresolvable cwd (`REQ-IDX-01`)
// -----------------------------------------------------------------------------

#[test]
fn missing_and_non_directory_paths_exit_2_with_and_without_force() {
    let temp = TempDir::new("index-cli-bad-bundle");
    let cache = IsolatedCache::new(&temp);
    let missing = temp.child("no-such-bundle");
    let regular_file = temp.child("README.md");
    write_file(&regular_file, "# Not a directory\n");

    let missing_str = missing.display().to_string();
    let file_str = regular_file.display().to_string();

    for extra_flag in [None, Some("--force")] {
        let mut missing_args = vec![
            OsStr::new("index"),
            OsStr::new("--bundle"),
            missing.as_os_str(),
        ];
        if let Some(flag) = extra_flag {
            missing_args.push(OsStr::new(flag));
        }
        assert_operational_error(
            &run_okfq(&missing_args, None, &cache),
            &["--bundle path", &missing_str],
        );

        let mut file_args = vec![
            OsStr::new("index"),
            OsStr::new("--bundle"),
            regular_file.as_os_str(),
        ];
        if let Some(flag) = extra_flag {
            file_args.push(OsStr::new(flag));
        }
        assert_operational_error(
            &run_okfq(&file_args, None, &cache),
            &["--bundle path", &file_str],
        );
    }

    assert_operational_error(
        &run_okfq(["index", "--bundle="], None, &cache),
        &["--bundle path", "''"],
    );
    assert!(
        !cache.app_cache_dir().exists(),
        "invalid --bundle path must never create cache directories"
    );
}

#[cfg(unix)]
#[test]
fn omitted_bundle_with_unresolvable_cwd_exits_2_with_and_without_force() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new("index-cli-unresolvable-cwd");
    let cache = IsolatedCache::new(&temp);

    for args in [&["index"][..], &["index", "--force"][..]] {
        let doomed = temp.child(if args.len() == 1 {
            "doomed-default"
        } else {
            "doomed-force"
        });
        create_dir(&doomed);

        let mut command = Command::new("sh");
        cache.apply(&mut command);
        command
            .arg("-c")
            .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && rmdir "$dir" && exec "$bin" "$@""#)
            .arg("sh")
            .arg(&doomed)
            .arg(OKFQ_BIN)
            .args(args);
        let raw = output_under_lock(&mut command).expect("shell helper must execute okfq");
        let output = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&output, &["current working directory", "--bundle path"]);
    }

    if permission_bits_are_enforced() {
        let locked = temp.child("locked-cwd");
        create_dir(&locked);
        let _restore = UnreadableGuard::new(locked.clone(), 0o700);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700))
            .expect("permissions must be settable");

        let mut command = Command::new("sh");
        cache.apply(&mut command);
        command
            .arg("-c")
            .arg(
                r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && chmod 000 "$dir" && exec "$bin" "$@""#,
            )
            .arg("sh")
            .arg(&locked)
            .arg(OKFQ_BIN)
            .arg("index");
        let raw = output_under_lock(&mut command).expect("shell helper must execute okfq");
        let output = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&output, &["current working directory", "--bundle path"]);
    }
}

// -----------------------------------------------------------------------------
// Invalid usage (`REQ-IDX-01`)
// -----------------------------------------------------------------------------

#[test]
fn invalid_usage_exits_2_for_explicit_and_omitted_bundle_without_panicking() {
    let temp = TempDir::new("index-cli-invalid-usage");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    let bundle_str = bundle_dir.display().to_string();
    let cases: Vec<(Vec<String>, &str)> = vec![
        (
            vec![
                "index".into(),
                "--bundle".into(),
                bundle_str.clone(),
                "--check".into(),
            ],
            "--check",
        ),
        (vec!["index".into(), "--check".into()], "--check"),
        (vec!["index".into(), "--unknown".into()], "--unknown"),
        (
            vec!["index".into(), "--limit".into(), "5".into()],
            "--limit",
        ),
        (vec!["index".into(), "--json".into()], "--json"),
        (vec!["index".into(), "--force=true".into()], "--force=true"),
        (vec!["index".into(), "-f".into()], "-f"),
        (vec!["index".into(), "--".into()], "--"),
        (vec!["index".into(), "-".into()], "-"),
        (
            vec![
                "index".into(),
                "--bundle".into(),
                bundle_str.clone(),
                "extra".into(),
            ],
            "extra",
        ),
        (
            vec![
                "index".into(),
                bundle_str.clone(),
                "--bundle".into(),
                bundle_str.clone(),
            ],
            "cannot specify both --bundle",
        ),
        (
            vec!["index".into(), bundle_str.clone(), "extra".into()],
            "extra",
        ),
        (vec!["index".into(), "--bundle".into()], "--bundle"),
        (
            vec!["index".into(), "--force".into(), "--bundle".into()],
            "--bundle",
        ),
        (
            vec![
                "index".into(),
                "--bundle".into(),
                bundle_str.clone(),
                "--bundle".into(),
                bundle_str.clone(),
            ],
            "--bundle",
        ),
        (
            vec![
                "index".into(),
                "--bundle".into(),
                bundle_str,
                "--force".into(),
                "--force".into(),
            ],
            "--force",
        ),
        (
            vec!["index".into(), "--force".into(), "--force".into()],
            "--force",
        ),
    ];

    for (args, expected_needle) in cases {
        let output = run_okfq(&args, Some(&bundle_dir), &cache);
        assert_operational_error(&output, &[expected_needle, "okfq help"]);
    }

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let raw_flag = OsStr::from_bytes(b"--bad-\xff");
        let raw_pos = OsStr::from_bytes(b"pos-\xff");
        let raw_bundle = OsStr::from_bytes(b"missing-\xff-bundle");

        assert_operational_error(
            &run_okfq([OsStr::new("index"), raw_flag], Some(&bundle_dir), &cache),
            &["--bad-", "okfq help"],
        );
        assert_operational_error(
            &run_okfq(
                [OsStr::new("index"), bundle_dir.as_os_str(), raw_pos],
                Some(&bundle_dir),
                &cache,
            ),
            &["pos-", "okfq help"],
        );
        assert_operational_error(
            &run_okfq([OsStr::new("index"), raw_bundle], Some(&bundle_dir), &cache),
            &["--bundle path"],
        );
        assert_operational_error(
            &run_okfq(
                [OsStr::new("index"), OsStr::new("--bundle"), raw_bundle],
                Some(&bundle_dir),
                &cache,
            ),
            &["--bundle path"],
        );
    }

    assert!(!cache.app_cache_dir().exists());
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

// -----------------------------------------------------------------------------
// Empty and concept-free bundles (`REQ-IDX-02`, `REQ-IDX-05`, `REQ-IDX-06`, `REQ-IDX-07`)
// -----------------------------------------------------------------------------

#[test]
fn empty_and_concept_free_bundles_build_0_concepts_skip_noop_and_force_rebuild() {
    let temp = TempDir::new("index-cli-empty");
    let cache = IsolatedCache::new(&temp);

    let truly_empty = temp.child("truly-empty");
    create_dir(&truly_empty);
    let concept_free = temp.child("concept-free");
    write_file(
        &concept_free.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n# Index\n",
    );
    write_file(&concept_free.join("log.md"), "# Log\n");
    write_file(&concept_free.join("README.md"), "# Plain Readme\n");
    write_file(&concept_free.join("assets/code.rs"), "fn main() {}\n");
    write_file(&concept_free.join("assets/data.json"), "{\"a\":1}\n");
    write_file(
        &concept_free.join(".hidden/secret.md"),
        "---\ntype: Concept\ntitle: Hidden\n---\nHidden\n",
    );
    write_file(
        &concept_free.join(".schema/concept.json"),
        "{\"type\":\"object\"}\n",
    );

    for bundle_dir in [&truly_empty, &concept_free] {
        let bundle_before = fingerprint_tree(bundle_dir);
        let expected_idx = cache.expected_index_dir(bundle_dir);

        // absent -> built (0 concepts)
        let first = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
            &cache,
        );
        assert_index_built(&first, 0, &expected_idx);
        let idx_after_first = fingerprint_tree(&expected_idx);

        // up to date -> already up to date (zero writes)
        let second = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
            &cache,
        );
        assert_already_up_to_date(&second, 0, &expected_idx);
        assert_eq!(fingerprint_tree(&expected_idx), idx_after_first);

        // --force -> rebuilds (0 concepts)
        let forced = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("--force"),
            ],
            None,
            &cache,
        );
        assert_index_rebuilt(&forced, 0, &expected_idx);
        assert_eq!(fingerprint_tree(bundle_dir), bundle_before);
    }
}

// -----------------------------------------------------------------------------
// Japanese, English, and mixed-language concepts + freshness & `--force` flows
// (`REQ-IDX-03`, `REQ-IDX-05`, `REQ-IDX-06`, `REQ-IDX-07`)
// -----------------------------------------------------------------------------

#[test]
fn japanese_english_and_mixed_concepts_build_noop_stale_rebuild_and_force_flows() {
    let temp = TempDir::new("index-cli-languages-freshness");
    let cache = IsolatedCache::new(&temp);

    // 1. Japanese-only concepts: absent -> built -> up to date (zero writes).
    let ja_bundle = temp.child("ja-bundle");
    write_file(
        &ja_bundle.join("guide.md"),
        "---\ntype: Concept\ntitle: 検索仕様\n---\n\n# 概要\n\n日本語の概念を索引化する。\n",
    );
    let ja_before = fingerprint_tree(&ja_bundle);
    let ja_idx = cache.expected_index_dir(&ja_bundle);
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                ja_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &ja_idx,
    );
    let ja_idx_fp = fingerprint_tree(&ja_idx);
    assert_already_up_to_date(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                ja_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &ja_idx,
    );
    assert_eq!(fingerprint_tree(&ja_idx), ja_idx_fp);
    assert_eq!(fingerprint_tree(&ja_bundle), ja_before);

    // 2. English-only concepts: absent -> built -> up to date (zero writes).
    let en_bundle = temp.child("en-bundle");
    write_file(
        &en_bundle.join("spec.md"),
        "---\ntype: Concept\ntitle: Validation Rules\n---\n\n# Core\n\nValidates OKF bundles cleanly.\n",
    );
    let en_before = fingerprint_tree(&en_bundle);
    let en_idx = cache.expected_index_dir(&en_bundle);
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                en_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &en_idx,
    );
    let en_idx_fp = fingerprint_tree(&en_idx);
    assert_already_up_to_date(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                en_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &en_idx,
    );
    assert_eq!(fingerprint_tree(&en_idx), en_idx_fp);
    assert_eq!(fingerprint_tree(&en_bundle), en_before);

    // 3. Mixed-language concepts: full freshness lifecycle (absent -> built -> up to date ->
    //    modified -> stale rebuild -> added -> stale rebuild -> removed -> stale rebuild ->
    //    corrupt/missing/incompatible metadata -> stale rebuild -> --force from absent/up-to-date/stale).
    let mixed_bundle = temp.child("mixed-bundle");
    populate_mixed_bundle(&mixed_bundle);
    let mixed_idx = cache.expected_index_dir(&mixed_bundle);

    // --force from absent also works (and accepts `--force` before `--bundle`).
    let forced_absent = temp.child("forced-absent-bundle");
    populate_mixed_bundle(&forced_absent);
    let forced_absent_idx = cache.expected_index_dir(&forced_absent);
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--force"),
                OsStr::new("--bundle"),
                forced_absent.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &forced_absent_idx,
    );

    // Default build from absent.
    let mixed_before_v1 = fingerprint_tree(&mixed_bundle);
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );
    assert_eq!(fingerprint_tree(&mixed_bundle), mixed_before_v1);
    let idx_v1_fp = fingerprint_tree(&mixed_idx);

    // Up to date rerun performs zero writes (verified both by fingerprint and by 0o555 dir on Unix).
    assert_already_up_to_date(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );
    assert_eq!(fingerprint_tree(&mixed_idx), idx_v1_fp);

    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let _ro_guard = ReadOnlyDirGuard::new(mixed_idx.clone());
        assert_already_up_to_date(
            &run_okfq(
                [
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    mixed_bundle.as_os_str(),
                ],
                None,
                &cache,
            ),
            3,
            &mixed_idx,
        );
    }

    // --force from up to date rebuilds and rewrites from scratch.
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
                OsStr::new("--force"),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );

    // Modify concept -> stale -> default rebuilds -> rerun already up to date.
    write_file(
        &mixed_bundle.join("en/tables.md"),
        "---\ntype: Concept\ntitle: Updated Table Layout\n---\n\n# Alignment\n\nUpdated token zirconium.\n",
    );
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );
    assert_already_up_to_date(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );

    // Verify rebuilt index serves the new term and dropped the old term.
    let search_new = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            mixed_bundle.as_os_str(),
            OsStr::new("zirconium"),
        ],
        None,
        &cache,
    );
    assert_eq!(search_new.code, Some(0));
    assert!(search_new.stdout.contains("en/tables.md:"));
    assert_eq!(
        search_new.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );

    // Add concept -> stale -> --force rebuilds (4 concepts).
    write_file(
        &mixed_bundle.join("extra.md"),
        "---\ntype: Concept\ntitle: Extra Concept\n---\n\nAdditional content.\n",
    );
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
                OsStr::new("--force"),
            ],
            None,
            &cache,
        ),
        4,
        &mixed_idx,
    );

    // Remove concept -> stale -> default rebuilds (3 concepts).
    fs::remove_file(mixed_bundle.join("extra.md")).expect("extra.md removable");
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );

    // Missing metadata file alongside Tantivy meta.json -> treated as stale and rebuilt cleanly.
    fs::remove_file(mixed_idx.join(INDEX_METADATA_FILENAME)).expect("meta removable");
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );

    // Corrupt metadata JSON -> treated as stale and rebuilt cleanly.
    fs::write(mixed_idx.join(INDEX_METADATA_FILENAME), b"{broken json").expect("corrupt writable");
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );

    // Incompatible schema_version in metadata -> treated as stale and rebuilt cleanly.
    fs::write(
        mixed_idx.join(INDEX_METADATA_FILENAME),
        b"{\"schema_version\":999,\"tokenizer_signature\":\"old\",\"documents\":[]}\n",
    )
    .expect("incompatible meta writable");
    assert_index_rebuilt(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );
    assert_already_up_to_date(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                mixed_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        3,
        &mixed_idx,
    );
}

// -----------------------------------------------------------------------------
// Omitted `--bundle` parity with `--bundle .` (`REQ-IDX-01`, `REQ-IDX-04`)
// -----------------------------------------------------------------------------

#[test]
fn omitted_bundle_matches_explicit_bundle_and_shares_exact_same_index_directory() {
    let temp = TempDir::new("index-cli-omitted-bundle");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("docs");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);
    let expected_idx = cache.expected_index_dir(&bundle_dir);

    // Omitted `--bundle` from absent -> builds.
    let first = run_okfq(["index"], Some(&bundle_dir), &cache);
    assert_index_built(&first, 3, &expected_idx);
    let idx_fp = fingerprint_tree(&expected_idx);

    // Omitted `--bundle` from up to date -> already up to date (zero writes).
    let second = run_okfq(["index"], Some(&bundle_dir), &cache);
    assert_already_up_to_date(&second, 3, &expected_idx);
    assert_eq!(fingerprint_tree(&expected_idx), idx_fp);

    // Explicit `--bundle <bundle_dir>` resolves the exact same `<bundle-key>` -> already up to date!
    let explicit = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_already_up_to_date(&explicit, 3, &expected_idx);
    assert_eq!(fingerprint_tree(&expected_idx), idx_fp);

    // Omitted `--bundle` with `--force` from up to date -> rebuilds.
    let forced = run_okfq(["index", "--force"], Some(&bundle_dir), &cache);
    assert_index_rebuilt(&forced, 3, &expected_idx);

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    // Modify concept -> omitted `--bundle` detects stale and rebuilds.
    write_file(
        &bundle_dir.join("en/tables.md"),
        "---\ntype: Concept\ntitle: Table Layout v2\n---\n\nRevised body.\n",
    );
    let rebuilt = run_okfq(["index"], Some(&bundle_dir), &cache);
    assert_index_rebuilt(&rebuilt, 3, &expected_idx);
}

// -----------------------------------------------------------------------------
// Excluded files, dot-paths, `.schema/`, external symlinks, malformed YAML (`REQ-IDX-02`)
// -----------------------------------------------------------------------------

#[test]
fn excluded_targets_dot_paths_schema_external_symlinks_and_malformed_frontmatter_are_skipped() {
    let temp = TempDir::new("index-cli-exclusions");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    let outside_dir = temp.child("outside");

    // Only TWO valid concepts exist in this bundle.
    write_file(
        &bundle_dir.join("valid-one.md"),
        "---\ntype: Concept\ntitle: Visible Concept\ndescription: excludeddescriptiononlytoken\ntags:\n  - excludedtagtoken\nstatus: draft\nx-custom: excludedextensiontoken\n---\n\n# Visible Heading\n\nVisible body text with alpha.\n",
    );
    write_file(
        &bundle_dir.join("sub/valid-two.md"),
        "---\ntype: Design Rule\ntitle:\n  - not-a-string\n---\n\nConcept with non-string title still indexed with beta.\n",
    );

    // Excluded files: reserved files, non-concept .md files, source/JSON/YAML/PDF assets.
    write_file(
        &bundle_dir.join("index.md"),
        "---\nokf_version: \"0.3\"\n---\n\n# Root Index\n\nexcludedindextoken\n",
    );
    write_file(
        &bundle_dir.join("sub/index.md"),
        "# Sub Index\n\nexcludedsubindextoken\n",
    );
    write_file(
        &bundle_dir.join("log.md"),
        "# Root Log\n\nexcludedlogtoken\n",
    );
    write_file(
        &bundle_dir.join("sub/log.md"),
        "# Sub Log\n\nexcludedsublogtoken\n",
    );
    write_file(
        &bundle_dir.join("README.md"),
        "# Readme\n\nexcludedreadmetoken\n",
    );
    write_file(
        &bundle_dir.join("empty-type.md"),
        "---\ntype: \"\"\ntitle: Empty Type\n---\n\nexcludedemptytypetoken\n",
    );
    write_file(
        &bundle_dir.join("null-type.md"),
        "---\ntype: null\ntitle: Null Type\n---\n\nexcludednulltypetoken\n",
    );
    write_file(
        &bundle_dir.join("src/tool.rs"),
        "fn excludedrusttoken() {}\n",
    );
    write_file(
        &bundle_dir.join("src/tool.py"),
        "def excludedpythontoken(): pass\n",
    );
    write_file(
        &bundle_dir.join("data/sample.json"),
        "{\"k\":\"excludedjsontoken\"}\n",
    );
    write_file(
        &bundle_dir.join("data/sample.yaml"),
        "key: excludedyamltoken\n",
    );
    write_file(
        &bundle_dir.join("data/doc.pdf"),
        b"%PDF-1.7 excludedpdftoken\n",
    );

    // Excluded dot-paths and `.schema/`.
    write_file(
        &bundle_dir.join(".hidden/notes.md"),
        "---\ntype: Concept\ntitle: Hidden\n---\n\nexcludeddotpathtoken\n",
    );
    write_file(
        &bundle_dir.join(".dotfile.md"),
        "---\ntype: Concept\ntitle: Dotfile\n---\n\nexcludeddotfiletoken\n",
    );
    write_file(
        &bundle_dir.join(".schema/concept.json"),
        "{\"x-okf-type\":\"Concept\",\"description\":\"excludedschematoken\"}\n",
    );

    // Excluded malformed YAML frontmatter files (skipped cleanly without panicking).
    write_file(
        &bundle_dir.join("bad-unclosed.md"),
        "---\ntype: Concept\ntitle: Unclosed\n\nexcludedunclosedtoken\n",
    );
    write_file(
        &bundle_dir.join("bad-yaml.md"),
        "---\ntype: [unclosed\n---\n\nexcludedbadyamltoken\n",
    );
    write_file(
        &bundle_dir.join("bad-non-mapping.md"),
        "---\n- item1\n- item2\n---\n\nexcludednonmappingtoken\n",
    );
    write_file(
        &bundle_dir.join("bad-dup-key.md"),
        "---\ntype: Concept\ntype: Duplicate\n---\n\nexcludeddupkeytoken\n",
    );

    // External-target symbolic link (never followed or read).
    let outside_concept = outside_dir.join("secret.md");
    write_file(
        &outside_concept,
        "---\ntype: Concept\ntitle: External Secret\n---\n\nexcludedexternalsymlinktoken\n",
    );
    #[cfg(unix)]
    symlink(&outside_concept, &bundle_dir.join("external-link.md"));

    #[cfg(unix)]
    let _outside_unreadable = if permission_bits_are_enforced() {
        // Even if the external target is unreadable, `okfq index` never follows or reads it.
        Some(UnreadableGuard::new(outside_concept.clone(), 0o600))
    } else {
        None
    };

    let bundle_before = fingerprint_tree(&bundle_dir);
    let expected_idx = cache.expected_index_dir(&bundle_dir);

    let out = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_index_built(&out, 2, &expected_idx);
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);

    // Cross-check via `okfq search`: valid concepts match, every excluded target returns 0 hits!
    let valid_hit = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("alpha"),
        ],
        None,
        &cache,
    );
    assert_eq!(valid_hit.code, Some(0));
    assert!(valid_hit.stdout.starts_with("valid-one.md: "));
    assert_eq!(
        valid_hit.stderr,
        "okfq search: 1 result (index: up to date)\n"
    );

    let valid_beta = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("beta"),
        ],
        None,
        &cache,
    );
    assert_eq!(valid_beta.code, Some(0));
    assert!(valid_beta.stdout.starts_with("sub/valid-two.md: "));

    // Every excluded target must return 0 hits. One `--explain` run reports the distinct-concept
    // hit count of every query token, so all 23 tokens are cross-checked in a single run instead
    // of one run per token. The expected lines are derived from the public tokenizer API: the
    // combined query must tokenize to exactly the terms of the individual tokens (nothing is lost
    // or merged away by combining them), and every one of those terms must have 0 hits.
    let excluded_tokens = [
        "excludeddescriptiononlytoken",
        "excludedtagtoken",
        "excludedextensiontoken",
        "excludedindextoken",
        "excludedsubindextoken",
        "excludedlogtoken",
        "excludedsublogtoken",
        "excludedreadmetoken",
        "excludedemptytypetoken",
        "excludednulltypetoken",
        "excludedrusttoken",
        "excludedpythontoken",
        "excludedjsontoken",
        "excludedyamltoken",
        "excludedpdftoken",
        "excludeddotpathtoken",
        "excludeddotfiletoken",
        "excludedschematoken",
        "excludedunclosedtoken",
        "excludedbadyamltoken",
        "excludednonmappingtoken",
        "excludeddupkeytoken",
        "excludedexternalsymlinktoken",
    ];
    let tokenizers = SearchTokenizers::new().expect("tokenizers must initialize");
    let mut expected_japanese_terms = Vec::new();
    let mut expected_english_terms = Vec::new();
    for excluded_token in excluded_tokens {
        for (language, expected_terms) in [
            (SearchLanguage::Japanese, &mut expected_japanese_terms),
            (SearchLanguage::English, &mut expected_english_terms),
        ] {
            for term in tokenizers.tokenize_terms(language, excluded_token) {
                if !expected_terms.contains(&term) {
                    expected_terms.push(term);
                }
            }
        }
    }
    let joined = |terms: &[String], suffix: &str| -> String {
        if terms.is_empty() {
            "(none)".to_owned()
        } else {
            terms
                .iter()
                .map(|term| format!("{term}{suffix}"))
                .collect::<Vec<_>>()
                .join("|")
        }
    };
    let expected_explanation = format!(
        "tokens(ja): {}\ntokens(en): {}\nhits(ja): {}\nhits(en): {}\nokfq search: 0 results (index: up to date)\n",
        joined(&expected_japanese_terms, ""),
        joined(&expected_english_terms, ""),
        joined(&expected_japanese_terms, "=0"),
        joined(&expected_english_terms, "=0"),
    );

    let search_out = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--explain"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new(&excluded_tokens.join(" ")),
        ],
        None,
        &cache,
    );
    assert_eq!(
        search_out.code,
        Some(0),
        "combined excluded-token query failed"
    );
    assert!(
        search_out.stdout.is_empty(),
        "no excluded target token may match, got {:?}",
        search_out.stdout
    );
    assert_eq!(search_out.stderr, expected_explanation);
}

// -----------------------------------------------------------------------------
// Unreadable bundle or file preserves `absent` and `up to date` (`REQ-IDX-06`, `REQ-IDX-07`)
// -----------------------------------------------------------------------------

#[test]
fn unreadable_bundle_or_file_exits_2_and_preserves_absent_and_up_to_date_index_state() {
    let temp = TempDir::new("index-cli-unreadable");
    let cache = IsolatedCache::new(&temp);

    // 1. Non-UTF-8 `.md` file from `absent` (explicit & omitted `--bundle`): exit 2, no partial
    //    index created.
    let bad_utf8_bundle = temp.child("bad-utf8-absent");
    write_file(
        &bad_utf8_bundle.join("good.md"),
        "---\ntype: Concept\ntitle: Good\n---\n\nGood body.\n",
    );
    write_file(&bad_utf8_bundle.join("nested/bad.md"), [0xff_u8, 0xfe_u8]);
    let bad_utf8_idx = cache.expected_index_dir(&bad_utf8_bundle);
    assert!(bad_utf8_idx.starts_with(temp.path()));

    let out_explicit = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bad_utf8_bundle.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_operational_error(
        &out_explicit,
        &[&bad_utf8_bundle.display().to_string(), "nested/bad.md"],
    );
    assert!(
        !bad_utf8_idx.exists(),
        "failed build from absent must not write a partial index"
    );

    let out_omitted = run_okfq(["index"], Some(&bad_utf8_bundle), &cache);
    assert_operational_error(&out_omitted, &["nested/bad.md"]);
    assert!(!bad_utf8_idx.exists());

    // 2. From `up to date` (with both default and `--force`): existing index is preserved intact!
    let existing_bundle = temp.child("existing-then-unreadable");
    write_file(
        &existing_bundle.join("ok.md"),
        "---\ntype: Concept\ntitle: Preserved Concept\n---\n\nPreserved token amber.\n",
    );
    let existing_idx = cache.expected_index_dir(&existing_bundle);
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                existing_bundle.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &existing_idx,
    );
    let preserved_idx_fp = fingerprint_tree(&existing_idx);

    // Introduce a non-UTF-8 `.md` file and verify both default and `--force` fail with exit 2
    // without touching the existing index.
    let invalid_md = existing_bundle.join("sub/broken-utf8.md");
    write_file(&invalid_md, [0x80_u8, 0xff_u8]);

    for args in [
        vec![
            OsStr::new("index"),
            OsStr::new("--bundle"),
            existing_bundle.as_os_str(),
        ],
        vec![
            OsStr::new("index"),
            OsStr::new("--bundle"),
            existing_bundle.as_os_str(),
            OsStr::new("--force"),
        ],
    ] {
        let err_out = run_okfq(&args, None, &cache);
        assert_operational_error(
            &err_out,
            &[&existing_bundle.display().to_string(), "sub/broken-utf8.md"],
        );
        assert_eq!(
            fingerprint_tree(&existing_idx),
            preserved_idx_fp,
            "existing index must be preserved intact on unreadable bundle error"
        );
    }
    fs::remove_file(&invalid_md).expect("remove non-utf8 file");

    // 3. Unix DAC permission-denied `.md` file and subdirectory.
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_file = existing_bundle.join("locked/secret.md");
        write_file(
            &locked_file,
            "---\ntype: Concept\ntitle: Locked\n---\n\nSecret.\n",
        );
        {
            let _file_guard = UnreadableGuard::new(locked_file.clone(), 0o600);
            for extra in [None, Some("--force")] {
                let mut args = vec![
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    existing_bundle.as_os_str(),
                ];
                if let Some(flag) = extra {
                    args.push(OsStr::new(flag));
                }
                let err_out = run_okfq(&args, None, &cache);
                assert_operational_error(
                    &err_out,
                    &[&existing_bundle.display().to_string(), "locked/secret.md"],
                );
                assert_eq!(fingerprint_tree(&existing_idx), preserved_idx_fp);
            }
        }

        let locked_subdir = existing_bundle.join("locked");
        {
            let _dir_guard = UnreadableGuard::new(locked_subdir, 0o700);
            let err_out = run_okfq(
                [
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    existing_bundle.as_os_str(),
                ],
                None,
                &cache,
            );
            assert_operational_error(
                &err_out,
                &[&existing_bundle.display().to_string(), "locked"],
            );
            assert_eq!(fingerprint_tree(&existing_idx), preserved_idx_fp);
        }
    }
}

// -----------------------------------------------------------------------------
// Inaccessible cache or index directory (`REQ-IDX-06`, `REQ-IDX-07`)
// -----------------------------------------------------------------------------

#[test]
fn inaccessible_cache_or_index_directory_exits_2_with_and_without_force() {
    let temp = TempDir::new("index-cli-inaccessible");
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    // 1. Regular file planted at the per-bundle index directory path (works even as root).
    {
        let sub = TempDir::new("index-cli-file-at-key");
        let cache = IsolatedCache::new(&sub);
        let blocking_file = cache.expected_index_dir(&bundle_dir);
        write_file(&blocking_file, b"not a directory");
        let blocking_str = blocking_file.display().to_string();

        for (args, cwd) in [
            (
                vec![
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                ],
                None,
            ),
            (
                vec![
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                    OsStr::new("--force"),
                ],
                None,
            ),
            (vec![OsStr::new("index")], Some(bundle_dir.as_path())),
        ] {
            let err_out = run_okfq(&args, cwd, &cache);
            assert_operational_error(&err_out, &[&blocking_str, "not a directory"]);
        }
    }

    // 2. Cache root pointing to a regular file (and cache root overlapping `--bundle`) fails
    //    cleanly without touching the bundle or real user home directory.
    {
        let sub = TempDir::new("index-cli-file-cache-root");
        let cache = IsolatedCache::new(&sub);
        let app_cache = cache.app_cache_dir();
        write_file(&app_cache, b"not a directory");
        let err_out = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
            &cache,
        );
        assert_operational_error(
            &err_out,
            &[&app_cache.display().to_string(), "not a directory"],
        );

        // Cache directory overlapping `--bundle` is rejected by bundle-root path isolation.
        let mut overlap_cmd = Command::new(OKFQ_BIN);
        overlap_cmd
            .args([
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ])
            .env("HOME", &bundle_dir)
            .env("XDG_CACHE_HOME", bundle_dir.join("nested-cache"));
        let raw = output_under_lock(&mut overlap_cmd).expect("okfq executes on overlapping cache");
        let out = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&out, &["overlaps the canonical bundle root"]);
    }

    // 3. Symlink escaping cache root at per-bundle index directory -> rejected without writing.
    #[cfg(unix)]
    {
        let sub = TempDir::new("index-cli-symlink-escape");
        let cache = IsolatedCache::new(&sub);
        let outside = sub.child("outside");
        write_file(&outside.join("keep.txt"), b"untouched");
        let outside_before = fingerprint_tree(&outside);

        let idx_path = cache.expected_index_dir(&bundle_dir);
        create_dir(idx_path.parent().expect("index parent exists"));
        symlink(&outside, &idx_path);

        let err_out = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("--force"),
            ],
            None,
            &cache,
        );
        assert_operational_error(&err_out, &[&idx_path.display().to_string()]);
        assert_eq!(fingerprint_tree(&outside), outside_before);
    }

    // 4. Unwritable (`0o555`) cache directory and unwritable existing index directory (`--force`).
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let sub = TempDir::new("index-cli-ro-cache");
        let cache = IsolatedCache::new(&sub);
        let app_cache = cache.app_cache_dir();
        create_dir(&app_cache);
        let _ro_guard = ReadOnlyDirGuard::new(app_cache.clone());

        for extra in [None, Some("--force")] {
            let mut args = vec![
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ];
            if let Some(flag) = extra {
                args.push(OsStr::new(flag));
            }
            let err_out = run_okfq(&args, None, &cache);
            assert_operational_error(&err_out, &[&app_cache.display().to_string()]);
        }

        // Unwritable existing index dir fails on `--force` while preserving existing index.
        let sub2 = TempDir::new("index-cli-ro-existing");
        let cache2 = IsolatedCache::new(&sub2);
        let idx2 = cache2.expected_index_dir(&bundle_dir);
        assert_index_built(
            &run_okfq(
                [
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                ],
                None,
                &cache2,
            ),
            3,
            &idx2,
        );
        let idx2_before = fingerprint_tree(&idx2);
        {
            let _ro_idx = ReadOnlyDirGuard::new(idx2.clone());
            let err_out = run_okfq(
                [
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                    OsStr::new("--force"),
                ],
                None,
                &cache2,
            );
            assert_operational_error(&err_out, &[&idx2.display().to_string()]);
        }
        assert_eq!(fingerprint_tree(&idx2), idx2_before);
    }

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

// -----------------------------------------------------------------------------
// Platform cache placement, distinct bundles, and `docs/` dogfooding (`REQ-IDX-04`)
// -----------------------------------------------------------------------------

#[test]
fn distinct_bundles_do_not_collide_and_repository_docs_indexes_cleanly_read_only() {
    let temp = TempDir::new("index-cli-distinct-and-docs");
    let cache = IsolatedCache::new(&temp);

    let bundle_a = temp.child("bundle-a");
    let bundle_b = temp.child("bundle-b");
    write_file(
        &bundle_a.join("a.md"),
        "---\ntype: Concept\ntitle: Alpha\n---\n\nUnique token amethyst.\n",
    );
    write_file(
        &bundle_b.join("b.md"),
        "---\ntype: Concept\ntitle: Beta\n---\n\nUnique token topaz.\n",
    );

    let idx_a = cache.expected_index_dir(&bundle_a);
    let idx_b = cache.expected_index_dir(&bundle_b);
    assert_ne!(idx_a, idx_b);

    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_a.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &idx_a,
    );
    assert_index_built(
        &run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_b.as_os_str(),
            ],
            None,
            &cache,
        ),
        1,
        &idx_b,
    );

    // Equivalent symlink path to `bundle_a` maps to the exact same canonical index directory.
    #[cfg(unix)]
    {
        let link_a = temp.child("bundle-a-symlink");
        symlink(&bundle_a, &link_a);
        assert_already_up_to_date(
            &run_okfq(
                [
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    link_a.as_os_str(),
                ],
                None,
                &cache,
            ),
            1,
            &idx_a,
        );
    }

    // Dogfood on repository `docs/` bundle without modifying `docs/`.
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    let docs_before = fingerprint_tree(&docs_dir);
    let docs_idx = cache.expected_index_dir(&docs_dir);

    let docs_first = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            docs_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(docs_first.code, Some(0));
    assert_eq!(
        docs_first.stderr,
        format!("okfq index: {} concepts (built)\n", DOCS.concepts)
    );
    assert!(docs_first.stdout.starts_with("indexed "));
    assert!(docs_first.stdout.contains(&docs_idx.display().to_string()));

    let docs_idx_fp = fingerprint_tree(&docs_idx);
    let docs_second = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            docs_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(docs_second.code, Some(0));
    assert_eq!(
        docs_second.stderr,
        format!("okfq index: {} concepts (up to date)\n", DOCS.concepts)
    );
    assert!(docs_second.stdout.starts_with("index already up to date ("));
    assert_eq!(fingerprint_tree(&docs_idx), docs_idx_fp);
    assert_eq!(fingerprint_tree(&docs_dir), docs_before);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_binary_places_index_under_home_library_caches_org_sonesuke_okfq() {
    let temp = TempDir::new("index-cli-macos-cache");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);

    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let expected = cache
        .home_dir
        .join("Library/Caches/org.sonesuke.okfq")
        .join(INDEX_CACHE_SUBDIR)
        .join(derive_bundle_key(&root));

    let out = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_index_built(&out, 3, &expected);
    assert!(expected.join(INDEX_METADATA_FILENAME).is_file());
    assert!(!cache.xdg_cache_dir.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_binary_honors_xdg_cache_home_and_home_cache_fallback() {
    let temp = TempDir::new("index-cli-linux-xdg");
    let fake_home = temp.child("fake-home");
    let custom_xdg = temp.child("custom-xdg");
    create_dir(&fake_home);

    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let key = derive_bundle_key(&root);

    // 1. Explicit absolute `XDG_CACHE_HOME` -> `$XDG_CACHE_HOME/okfq/index/<bundle-key>`.
    let expected_xdg = custom_xdg.join("okfq").join(INDEX_CACHE_SUBDIR).join(&key);
    let mut cmd_xdg = Command::new(OKFQ_BIN);
    cmd_xdg
        .args([
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ])
        .env("HOME", &fake_home)
        .env("XDG_CACHE_HOME", &custom_xdg);
    let raw_xdg = output_under_lock(&mut cmd_xdg).expect("okfq runs with XDG_CACHE_HOME");
    let out_xdg = CliOutput {
        code: raw_xdg.status.code(),
        stdout: String::from_utf8(raw_xdg.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(raw_xdg.stderr).expect("stderr UTF-8"),
    };
    assert_index_built(&out_xdg, 3, &expected_xdg);
    assert!(expected_xdg.join(INDEX_METADATA_FILENAME).is_file());

    // 2. Unset `XDG_CACHE_HOME` -> `$HOME/.cache/okfq/index/<bundle-key>`.
    let expected_default = fake_home
        .join(".cache/okfq")
        .join(INDEX_CACHE_SUBDIR)
        .join(&key);
    let mut cmd_default = Command::new(OKFQ_BIN);
    cmd_default
        .args([
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ])
        .env("HOME", &fake_home)
        .env_remove("XDG_CACHE_HOME");
    let raw_default =
        output_under_lock(&mut cmd_default).expect("okfq runs without XDG_CACHE_HOME");
    let out_default = CliOutput {
        code: raw_default.status.code(),
        stdout: String::from_utf8(raw_default.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(raw_default.stderr).expect("stderr UTF-8"),
    };
    assert_index_built(&out_default, 3, &expected_default);
    assert!(expected_default.join(INDEX_METADATA_FILENAME).is_file());

    // 3. Relative `XDG_CACHE_HOME` is ignored and reuses `$HOME/.cache/okfq/index/<bundle-key>`.
    let mut cmd_rel = Command::new(OKFQ_BIN);
    cmd_rel
        .args([
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ])
        .env("HOME", &fake_home)
        .env("XDG_CACHE_HOME", "relative/cache");
    let raw_rel = output_under_lock(&mut cmd_rel).expect("okfq runs with relative XDG_CACHE_HOME");
    let out_rel = CliOutput {
        code: raw_rel.status.code(),
        stdout: String::from_utf8(raw_rel.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(raw_rel.stderr).expect("stderr UTF-8"),
    };
    assert_already_up_to_date(&out_rel, 3, &expected_default);
}

// -----------------------------------------------------------------------------
// Broken stdout and existing subcommand non-regression
// -----------------------------------------------------------------------------

#[test]
fn broken_stdout_reports_operational_error_without_panicking_and_other_commands_do_not_regress() {
    let temp = TempDir::new("index-cli-broken-stdout");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);

    // Broken stdout on initial build AND on already-up-to-date rerun.
    for _ in 0..2 {
        // Create the pipe, drop its read end and fork the child while holding `SPAWN_LOCK` so that
        // no other test's child can inherit the read end while it briefly lacks `FD_CLOEXEC` (#175).
        let raw = spawn_under_lock(|| {
            let (reader, writer) = io::pipe().expect("OS pipe creatable");
            drop(reader);

            let mut command = Command::new(OKFQ_BIN);
            cache.apply(&mut command);
            command
                .args([
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                ])
                .stdout(Stdio::from(writer))
                .stderr(Stdio::piped())
                .output()
                .expect("okfq binary must execute")
        });
        let output = CliOutput {
            code: raw.status.code(),
            stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
        };
        assert_operational_error(&output, &["error: failed to write index summary"]);
    }

    // Existing commands remain unaffected.
    let docs_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs");
    let docs_arg = docs_dir.as_os_str();
    for (args, expected_stderr) in [
        (
            vec![OsStr::new("deadlinks"), OsStr::new("--bundle"), docs_arg],
            format!("okfq deadlinks: {} concepts, 0 dead links\n", DOCS.concepts),
        ),
        (
            vec![OsStr::new("validate"), OsStr::new("--bundle"), docs_arg],
            format!(
                "okfq validate: {} concepts, 0 errors, 0 warnings\n",
                DOCS.concepts
            ),
        ),
        (
            vec![
                OsStr::new("format"),
                OsStr::new("--check"),
                OsStr::new("--bundle"),
                docs_arg,
            ],
            format!(
                "okfq format: {} already formatted, 0 need formatting, 0 invalid\n",
                DOCS.markdown
            ),
        ),
    ] {
        let out = run_okfq(&args, None, &cache);
        assert_eq!(out.code, Some(0), "command {args:?} failed: {out:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, expected_stderr);
    }
}

#[test]
fn positional_bundle_builds_skips_and_force_rebuilds_and_rejects_conflict() {
    let temp = TempDir::new("index-cli-positional-bundle");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let expected_idx = cache.expected_index_dir(&bundle_dir);

    // First build using positional `<bundle>`.
    let built = run_okfq([OsStr::new("index"), bundle_dir.as_os_str()], None, &cache);
    assert_index_built(&built, 3, &expected_idx);

    // Second run using positional `<bundle>` skips rebuilding.
    let noop = run_okfq([OsStr::new("index"), bundle_dir.as_os_str()], None, &cache);
    assert_already_up_to_date(&noop, 3, &expected_idx);

    // `--force` works both before and after positional `<bundle>`.
    let force_before = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--force"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_index_rebuilt(&force_before, 3, &expected_idx);

    let force_after = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--force"),
        ],
        None,
        &cache,
    );
    assert_index_rebuilt(&force_after, 3, &expected_idx);

    // Passing both `--bundle` and positional `<bundle>` exits 2 with a two-line diagnostic.
    let conflict = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            bundle_dir.as_os_str(),
        ],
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
}

#[test]
fn quiet_suppresses_stderr_summary_while_preserving_stdout_and_errors() {
    let temp = TempDir::new("index-cli-quiet");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let expected_idx = cache.expected_index_dir(&bundle_dir);

    let built_quiet = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--quiet"),
            bundle_dir.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(built_quiet.code, Some(0));
    assert_eq!(
        built_quiet.stdout,
        format!("indexed 3 concepts in {}\n", expected_idx.display())
    );
    assert!(built_quiet.stderr.is_empty());

    let noop_quiet = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--quiet"),
        ],
        None,
        &cache,
    );
    assert_eq!(noop_quiet.code, Some(0));
    assert_eq!(
        noop_quiet.stdout,
        format!(
            "index already up to date (3 concepts) in {}\n",
            expected_idx.display()
        )
    );
    assert!(noop_quiet.stderr.is_empty());

    // Operational and usage errors are never suppressed by `--quiet`.
    let missing = temp.child("no-such");
    let missing_quiet = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--quiet"),
            missing.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_operational_error(&missing_quiet, &["error:", "--bundle path"]);
    assert!(!missing_quiet.stderr.contains("okfq index:"));

    for (args, needle) in [
        (vec!["index", "--quiet", "--quiet"], "duplicate --quiet"),
        (vec!["index", "--quiet=true"], "--quiet=true"),
        (vec!["index", "-q"], "-q"),
        (vec!["index", "--strict"], "--strict"),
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
}

#[test]
fn format_json_fixture_covers_build_noop_force_quiet_and_structured_errors() {
    let temp = TempDir::new("index-json-fixture");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("a.md"),
        "---\ntype: Concept\ntitle: Alpha\n---\n\nAlpha body.\n",
    );
    write_file(
        &bundle_dir.join("b.md"),
        "---\ntype: Concept\ntitle: Beta\n---\n\nBeta body.\n",
    );
    let canonical = fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");
    let expected_idx = cache.expected_index_dir(&bundle_dir);

    // 1. Initial build -> rebuilt: true, indexed: 2, exact index_dir, stderr summary present.
    let build_json = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(build_json.code, Some(0));
    assert_eq!(build_json.stderr, "okfq index: 2 concepts (built)\n");
    assert!(build_json.stdout.ends_with('\n') && !build_json.stdout.contains('\r'));
    assert_eq!(build_json.stdout.lines().count(), 1);
    let build_val: serde_json::Value =
        serde_json::from_str(&build_json.stdout).expect("valid index JSON");
    assert_eq!(build_val.as_object().expect("object").len(), 7);
    assert_eq!(build_val["schema"], 1);
    assert_eq!(build_val["command"], "index");
    assert_eq!(build_val["bundle"], canonical.to_string_lossy().as_ref());
    assert_eq!(build_val["status"], "ok");
    assert_eq!(build_val["indexed"], 2);
    assert_eq!(
        build_val["index_dir"],
        expected_idx.to_string_lossy().as_ref()
    );
    assert_eq!(build_val["rebuilt"], true);

    // 2. Second run without changes -> rebuilt: false; text run reports same count and path.
    let noop_json = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--format=json"),
        ],
        None,
        &cache,
    );
    let noop_text = run_okfq([OsStr::new("index"), bundle_dir.as_os_str()], None, &cache);
    assert_eq!(noop_json.code, Some(0));
    assert_eq!(noop_json.stderr, noop_text.stderr);
    let noop_val: serde_json::Value =
        serde_json::from_str(&noop_json.stdout).expect("valid noop index JSON");
    assert_eq!(noop_val["indexed"], 2);
    assert_eq!(noop_val["rebuilt"], false);
    assert!(noop_text.stdout.contains("2 concepts"));
    assert!(
        noop_text
            .stdout
            .contains(&expected_idx.display().to_string())
    );

    // 3. `--force --quiet` -> rebuilt: true, empty stderr.
    let force_quiet = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--force"),
            OsStr::new("--quiet"),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(force_quiet.code, Some(0));
    assert!(force_quiet.stderr.is_empty());
    let force_val: serde_json::Value =
        serde_json::from_str(&force_quiet.stdout).expect("valid force index JSON");
    assert_eq!(force_val["rebuilt"], true);
    assert_eq!(force_val["indexed"], 2);

    // 4. Structured JSON errors for missing path & usage error, plus invalid `--format yaml`.
    let missing = temp.child("missing");
    let missing_json = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--format"),
            OsStr::new("json"),
            missing.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    let err_val: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid missing bundle JSON error");
    assert_eq!(err_val["schema"], 1);
    assert_eq!(err_val["command"], "index");
    assert_eq!(err_val["status"], "error");
    assert_eq!(err_val["error"]["kind"], "bundle_not_found");
    assert_eq!(err_val["error"]["path"], missing.to_string_lossy().as_ref());

    let usage_json = run_okfq(["index", "--format", "json", "--unknown"], None, &cache);
    assert_eq!(usage_json.code, Some(2));
    assert!(usage_json.stdout.is_empty());
    let usage_val: serde_json::Value =
        serde_json::from_str(&usage_json.stderr).expect("valid usage JSON error");
    assert_eq!(usage_val["error"]["kind"], "usage");

    let bad_fmt = run_okfq(
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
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
// `okfq index --list` and `okfq index --prune` (`REQ-IDX-10`, `REQ-IDX-11`,
// `REQ-IDX-12`)
// -----------------------------------------------------------------------------

#[test]
fn index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries() {
    let temp = TempDir::new("index-cli-list");
    let cache = IsolatedCache::new(&temp);

    // 1. Empty cache: exit 0, empty stdout, stderr summary, zero cache dirs created.
    let empty_text = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(empty_text.code, Some(0));
    assert!(empty_text.stdout.is_empty());
    assert_eq!(empty_text.stderr, "okfq index: 0 indexes\n");
    assert!(!cache.app_cache_dir().exists());

    let empty_quiet = run_okfq(["index", "--list", "--quiet"], None, &cache);
    assert_eq!(empty_quiet.code, Some(0));
    assert!(empty_quiet.stdout.is_empty());
    assert!(empty_quiet.stderr.is_empty());

    let empty_json = run_okfq(["index", "--list", "--format", "json"], None, &cache);
    assert_eq!(empty_json.code, Some(0));
    assert_eq!(empty_json.stderr, "okfq index: 0 indexes\n");
    assert!(empty_json.stdout.ends_with('\n') && !empty_json.stdout.contains('\r'));
    assert_eq!(empty_json.stdout.lines().count(), 1);
    let empty_val: serde_json::Value =
        serde_json::from_str(&empty_json.stdout).expect("valid empty list JSON");
    assert_eq!(empty_val["schema"], 1);
    assert_eq!(empty_val["command"], "index");
    assert_eq!(empty_val["status"], "ok");
    assert_eq!(empty_val["indexes"], serde_json::json!([]));

    // 2. Index two bundles in reverse path order (`z-bundle`, then `a-bundle`) and verify
    //    `--list` sorts ascending by canonical bundle path.
    let bundle_z = temp.child("z-bundle");
    let bundle_a = temp.child("a-bundle");
    write_file(
        &bundle_z.join("only.md"),
        "---\ntype: Concept\ntitle: Zeta\n---\n\nZeta concept.\n",
    );
    populate_mixed_bundle(&bundle_a);
    let fp_a_before = fingerprint_tree(&bundle_a);
    let fp_z_before = fingerprint_tree(&bundle_z);

    let out_z = run_okfq([OsStr::new("index"), bundle_z.as_os_str()], None, &cache);
    assert_index_built(&out_z, 1, &cache.expected_index_dir(&bundle_z));
    let out_a = run_okfq([OsStr::new("index"), bundle_a.as_os_str()], None, &cache);
    assert_index_built(&out_a, 3, &cache.expected_index_dir(&bundle_a));

    let root_a = BundleRoot::new(&bundle_a).expect("root_a");
    let root_z = BundleRoot::new(&bundle_z).expect("root_z");
    let canon_a = root_a.canonical_path().to_string_lossy().into_owned();
    let canon_z = root_z.canonical_path().to_string_lossy().into_owned();
    let key_a = derive_bundle_key(&root_a);
    let key_z = derive_bundle_key(&root_z);

    let list_two = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(list_two.code, Some(0));
    assert_eq!(list_two.stderr, "okfq index: 2 indexes\n");
    assert!(list_two.stdout.ends_with('\n') && !list_two.stdout.contains('\r'));
    let lines: Vec<&str> = list_two.stdout.lines().collect();
    assert_eq!(lines.len(), 2);

    let fields_a: Vec<&str> = lines[0].split('\t').collect();
    let fields_z: Vec<&str> = lines[1].split('\t').collect();
    assert_eq!(fields_a.len(), 4);
    assert_eq!(fields_z.len(), 4);
    assert_eq!(fields_a[0], canon_a);
    assert_eq!(fields_a[1], key_a);
    assert!(
        is_utc_rfc3339_seconds(fields_a[2]),
        "expected YYYY-MM-DDTHH:MM:SSZ, got {:?}",
        fields_a[2]
    );
    assert_eq!(fields_a[3], "3 concepts");

    assert_eq!(fields_z[0], canon_z);
    assert_eq!(fields_z[1], key_z);
    assert!(
        is_utc_rfc3339_seconds(fields_z[2]),
        "expected YYYY-MM-DDTHH:MM:SSZ, got {:?}",
        fields_z[2]
    );
    assert_eq!(fields_z[3], "1 concepts");

    // 3. JSON output matches text entries 1:1.
    let list_json = run_okfq(
        ["index", "--list", "--format=json", "--quiet"],
        None,
        &cache,
    );
    assert_eq!(list_json.code, Some(0));
    assert!(list_json.stderr.is_empty());
    let list_val: serde_json::Value =
        serde_json::from_str(&list_json.stdout).expect("valid list JSON");
    assert_eq!(list_val["schema"], 1);
    assert_eq!(list_val["command"], "index");
    assert_eq!(list_val["status"], "ok");
    let indexes = list_val["indexes"].as_array().expect("indexes array");
    assert_eq!(indexes.len(), 2);
    assert_eq!(indexes[0]["bundle"], canon_a);
    assert_eq!(indexes[0]["bundle_key"], key_a);
    assert_eq!(indexes[0]["built_at"], fields_a[2]);
    assert_eq!(indexes[0]["concepts"], 3);
    assert_eq!(indexes[1]["bundle"], canon_z);
    assert_eq!(indexes[1]["bundle_key"], key_z);
    assert_eq!(indexes[1]["built_at"], fields_z[2]);
    assert_eq!(indexes[1]["concepts"], 1);

    // 4. Corrupt and legacy v1 index directories are listed deterministically after valid entries.
    let index_root = cache.app_cache_dir().join(INDEX_CACHE_SUBDIR);
    let corrupt_dir = index_root.join("0000corrupt00000");
    write_file(&corrupt_dir.join(INDEX_METADATA_FILENAME), "{corrupt json");

    let legacy_dir = index_root.join("1111legacy111111");
    create_dir(&legacy_dir);
    fs::copy(
        cache.expected_index_dir(&bundle_z).join("meta.json"),
        legacy_dir.join("meta.json"),
    )
    .expect("copy tantivy meta.json");
    write_file(
        &legacy_dir.join(INDEX_METADATA_FILENAME),
        format!(
            "{{\"schema_version\":1,\"tokenizer_signature\":\"{CURRENT_TOKENIZER_SIGNATURE}\",\"documents\":[{{\"path\":\"only.md\",\"modified_time\":null,\"content_hash\":\"{}\"}}]}}\n",
            "0".repeat(64)
        ),
    );

    let list_mixed = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(list_mixed.code, Some(0));
    assert_eq!(list_mixed.stderr, "okfq index: 4 indexes\n");
    let mixed_lines: Vec<&str> = list_mixed.stdout.lines().collect();
    assert_eq!(mixed_lines.len(), 4);
    assert_eq!(
        mixed_lines[2],
        "unknown\t0000corrupt00000\tunknown\tunknown"
    );
    assert_eq!(
        mixed_lines[3],
        "unknown\t1111legacy111111\tunknown\t1 concepts"
    );

    let list_mixed_json = run_okfq(["index", "--list", "--format", "json"], None, &cache);
    assert_eq!(list_mixed_json.code, Some(0));
    let mixed_val: serde_json::Value =
        serde_json::from_str(&list_mixed_json.stdout).expect("valid mixed JSON");
    assert_eq!(mixed_val["indexes"][2]["bundle"], serde_json::Value::Null);
    assert_eq!(mixed_val["indexes"][2]["bundle_key"], "0000corrupt00000");
    assert_eq!(mixed_val["indexes"][2]["built_at"], serde_json::Value::Null);
    assert_eq!(mixed_val["indexes"][2]["concepts"], serde_json::Value::Null);
    assert_eq!(mixed_val["indexes"][3]["bundle"], serde_json::Value::Null);
    assert_eq!(mixed_val["indexes"][3]["bundle_key"], "1111legacy111111");
    assert_eq!(mixed_val["indexes"][3]["built_at"], serde_json::Value::Null);
    assert_eq!(mixed_val["indexes"][3]["concepts"], 1);

    // 5. Unresolvable CWD does not affect `--list` (Unix).
    #[cfg(unix)]
    {
        let doomed = temp.child("doomed-list-cwd");
        create_dir(&doomed);
        let mut command = Command::new("sh");
        cache.apply(&mut command);
        command
            .arg("-c")
            .arg(r#"dir="$1"; bin="$2"; cd "$dir" && rmdir "$dir" && exec "$bin" index --list"#)
            .arg("sh")
            .arg(&doomed)
            .arg(OKFQ_BIN);
        let raw = output_under_lock(&mut command).expect("shell executes okfq index --list");
        assert_eq!(raw.status.code(), Some(0));
        assert_eq!(
            String::from_utf8(raw.stderr).expect("UTF-8"),
            "okfq index: 4 indexes\n"
        );
    }

    // Bundles remain completely untouched.
    assert_eq!(fingerprint_tree(&bundle_a), fp_a_before);
    assert_eq!(fingerprint_tree(&bundle_z), fp_z_before);
}

#[test]
fn index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks()
 {
    let temp = TempDir::new("index-cli-prune");
    let cache = IsolatedCache::new(&temp);

    // 1. Empty cache: exit 0, empty stdout, `0 pruned, 0 kept`, creates no cache dirs.
    let empty_prune = run_okfq(["index", "--prune"], None, &cache);
    assert_eq!(empty_prune.code, Some(0));
    assert!(empty_prune.stdout.is_empty());
    assert_eq!(empty_prune.stderr, "okfq index: 0 pruned, 0 kept\n");
    assert!(!cache.app_cache_dir().exists());

    // 2. Index two bundles; pruning while both exist removes nothing and keeps all files intact.
    let keep_bundle = temp.child("keep-bundle");
    let gone_bundle = temp.child("gone-bundle");
    populate_mixed_bundle(&keep_bundle);
    write_file(
        &gone_bundle.join("temp.md"),
        "---\ntype: Concept\ntitle: Temporary\n---\n\nTemporary body.\n",
    );
    let keep_idx = cache.expected_index_dir(&keep_bundle);
    let gone_idx = cache.expected_index_dir(&gone_bundle);
    let root_keep = BundleRoot::new(&keep_bundle).expect("root_keep");
    let root_gone = BundleRoot::new(&gone_bundle).expect("root_gone");
    let canon_keep = root_keep.canonical_path().to_string_lossy().into_owned();
    let canon_gone = root_gone.canonical_path().to_string_lossy().into_owned();
    let key_keep = derive_bundle_key(&root_keep);
    let key_gone = derive_bundle_key(&root_gone);

    assert_index_built(
        &run_okfq([OsStr::new("index"), keep_bundle.as_os_str()], None, &cache),
        3,
        &keep_idx,
    );
    assert_index_built(
        &run_okfq([OsStr::new("index"), gone_bundle.as_os_str()], None, &cache),
        1,
        &gone_idx,
    );

    let keep_bundle_fp = fingerprint_tree(&keep_bundle);
    let keep_idx_fp = fingerprint_tree(&keep_idx);
    let gone_bundle_fp = fingerprint_tree(&gone_bundle);

    let noop_prune = run_okfq(["index", "--prune"], None, &cache);
    assert_eq!(noop_prune.code, Some(0));
    assert!(noop_prune.stdout.is_empty());
    assert_eq!(noop_prune.stderr, "okfq index: 0 pruned, 2 kept\n");
    assert_eq!(fingerprint_tree(&keep_bundle), keep_bundle_fp);
    assert_eq!(fingerprint_tree(&keep_idx), keep_idx_fp);
    assert_eq!(fingerprint_tree(&gone_bundle), gone_bundle_fp);

    // 3. Delete `gone_bundle`, add a corrupt index dir and (on Unix) a symlinked `index/<key>`
    //    pointing outside the cache, then run text `--prune`.
    fs::remove_dir_all(&gone_bundle).expect("delete gone_bundle");
    let index_root = cache.app_cache_dir().join(INDEX_CACHE_SUBDIR);
    let corrupt_dir = index_root.join("cccccorrupt00000");
    write_file(&corrupt_dir.join(INDEX_METADATA_FILENAME), "{corrupt");

    let external_dir = temp.child("external-do-not-touch");
    write_file(&external_dir.join("guard.txt"), "intact\n");
    let external_fp = fingerprint_tree(&external_dir);
    #[cfg(unix)]
    let symlink_path = {
        let link = index_root.join("eeeeesymlink0000");
        symlink(&external_dir, &link);
        link
    };

    let prune_text = run_okfq(["index", "--prune"], None, &cache);
    assert_eq!(prune_text.code, Some(0));
    assert_eq!(
        prune_text.stdout,
        format!("pruned: {canon_gone} ({key_gone})\npruned: unknown (cccccorrupt00000)\n")
    );
    assert_eq!(prune_text.stderr, "okfq index: 2 pruned, 1 kept\n");
    assert!(!gone_idx.exists());
    assert!(!corrupt_dir.exists());
    assert!(keep_idx.is_dir());
    assert_eq!(fingerprint_tree(&keep_bundle), keep_bundle_fp);
    assert_eq!(fingerprint_tree(&keep_idx), keep_idx_fp);
    assert_eq!(fingerprint_tree(&external_dir), external_fp);
    #[cfg(unix)]
    assert!(
        fs::symlink_metadata(&symlink_path)
            .expect("skipped symlink remains")
            .file_type()
            .is_symlink()
    );

    // 4. Verify `--prune --format json --quiet` on a second deleted bundle.
    let gone2_bundle = temp.child("gone2-bundle");
    write_file(
        &gone2_bundle.join("g2.md"),
        "---\ntype: Concept\ntitle: Gone Two\n---\n\nGone two.\n",
    );
    let gone2_idx = cache.expected_index_dir(&gone2_bundle);
    let root_gone2 = BundleRoot::new(&gone2_bundle).expect("root_gone2");
    let canon_gone2 = root_gone2.canonical_path().to_string_lossy().into_owned();
    let key_gone2 = derive_bundle_key(&root_gone2);
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), gone2_bundle.as_os_str()],
            None,
            &cache,
        ),
        1,
        &gone2_idx,
    );
    fs::remove_dir_all(&gone2_bundle).expect("delete gone2_bundle");

    let prune_json = run_okfq(
        ["index", "--prune", "--format", "json", "--quiet"],
        None,
        &cache,
    );
    assert_eq!(prune_json.code, Some(0));
    assert!(prune_json.stderr.is_empty());
    assert!(prune_json.stdout.ends_with('\n') && !prune_json.stdout.contains('\r'));
    assert_eq!(prune_json.stdout.lines().count(), 1);
    let val: serde_json::Value =
        serde_json::from_str(&prune_json.stdout).expect("valid prune JSON");
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "index");
    assert_eq!(val["status"], "ok");
    let pruned_arr = val["pruned"].as_array().expect("pruned array");
    let kept_arr = val["kept"].as_array().expect("kept array");
    assert_eq!(pruned_arr.len(), 1);
    assert_eq!(pruned_arr[0]["bundle"], canon_gone2);
    assert_eq!(pruned_arr[0]["bundle_key"], key_gone2);
    assert_eq!(pruned_arr[0]["concepts"], 1);
    assert!(
        pruned_arr[0]["built_at"]
            .as_str()
            .is_some_and(is_utc_rfc3339_seconds)
    );
    assert_eq!(kept_arr.len(), 1);
    assert_eq!(kept_arr[0]["bundle"], canon_keep);
    assert_eq!(kept_arr[0]["bundle_key"], key_keep);
    assert_eq!(kept_arr[0]["concepts"], 3);
    assert_eq!(fingerprint_tree(&keep_bundle), keep_bundle_fp);
    assert_eq!(fingerprint_tree(&keep_idx), keep_idx_fp);
}

#[test]
fn index_list_and_prune_reject_invalid_flag_combinations_and_internal_symlinks() {
    let temp = TempDir::new("index-cli-list-prune-errors");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_str = bundle_dir.display().to_string();

    for (argv, needle) in [
        (
            vec!["index", "--list", "--bundle", &bundle_str],
            "cannot combine --list and --bundle",
        ),
        (
            vec!["index", "--list", &bundle_str],
            "cannot combine --list and positional <bundle>",
        ),
        (
            vec!["index", "--list", "--force"],
            "cannot combine --list and --force",
        ),
        (
            vec!["index", "--list", "--prune"],
            "cannot combine --list and --prune",
        ),
        (
            vec!["index", "--prune", "--bundle", &bundle_str],
            "cannot combine --prune and --bundle",
        ),
        (
            vec!["index", "--prune", &bundle_str],
            "cannot combine --prune and positional <bundle>",
        ),
        (
            vec!["index", "--prune", "--force"],
            "cannot combine --prune and --force",
        ),
        (vec!["index", "--list", "--list"], "duplicate --list"),
        (vec!["index", "--prune", "--prune"], "duplicate --prune"),
        (vec!["index", "--list=true"], "--list=true"),
        (vec!["index", "--prune=true"], "--prune=true"),
    ] {
        let out = run_okfq(argv, None, &cache);
        assert_operational_error(
            &out,
            &[
                needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }

    // Usage errors in JSON mode emit structured JSON error objects on stderr.
    for argv in [
        vec![
            "index",
            "--list",
            "--bundle",
            &bundle_str,
            "--format",
            "json",
        ],
        vec![
            "index",
            "--prune",
            "--bundle",
            &bundle_str,
            "--format",
            "json",
        ],
    ] {
        let out = run_okfq(argv, None, &cache);
        assert_eq!(out.code, Some(2));
        assert!(out.stdout.is_empty());
        let err_val: serde_json::Value =
            serde_json::from_str(&out.stderr).expect("valid JSON usage error");
        assert_eq!(err_val["schema"], 1);
        assert_eq!(err_val["command"], "index");
        assert_eq!(err_val["status"], "error");
        assert_eq!(err_val["error"]["kind"], "usage");
    }

    // Internal symlink inside a cached index directory is rejected with exit 2 without touching
    // the external target.
    #[cfg(unix)]
    {
        let external = temp.child("external-protected");
        write_file(&external.join("keep.txt"), "safe\n");
        let external_fp = fingerprint_tree(&external);

        let evil_entry = cache
            .app_cache_dir()
            .join(INDEX_CACHE_SUBDIR)
            .join("evil000000000000");
        create_dir(&evil_entry);
        symlink(&external, &evil_entry.join("escape"));

        assert_operational_error(&run_okfq(["index", "--list"], None, &cache), &["refused"]);
        assert_operational_error(&run_okfq(["index", "--prune"], None, &cache), &["refused"]);
        assert_eq!(fingerprint_tree(&external), external_fp);
    }
}

#[test]
fn older_schema_version_1_index_is_automatically_rebuilt_by_index_and_search() {
    let temp = TempDir::new("index-cli-v1-upgrade");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let idx_dir = cache.expected_index_dir(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("root");
    let canon = root.canonical_path().to_string_lossy().into_owned();
    let key = derive_bundle_key(&root);

    // 1. Build current schema v2 index and verify `schema_version`, `bundle_path`, and `built_at`.
    let build_out = run_okfq([OsStr::new("index"), bundle_dir.as_os_str()], None, &cache);
    assert_index_built(&build_out, 3, &idx_dir);
    let v2_raw = fs::read_to_string(idx_dir.join(INDEX_METADATA_FILENAME)).expect("read v2 meta");
    let v2_val: serde_json::Value = serde_json::from_str(&v2_raw).expect("valid v2 JSON");
    assert_eq!(v2_val["schema_version"], INDEX_SCHEMA_VERSION);
    assert_eq!(v2_val["bundle_path"], canon);
    assert!(
        v2_val["built_at"]
            .as_str()
            .is_some_and(is_utc_rfc3339_seconds)
    );

    // Construct an authentic legacy v1 metadata document using the same `documents` array.
    let v1_json = serde_json::json!({
        "schema_version": 1,
        "tokenizer_signature": CURRENT_TOKENIZER_SIGNATURE,
        "documents": v2_val["documents"],
    })
    .to_string();

    // 2. Downgrade to v1 -> `okfq index` automatically rebuilds (`rebuilt`) and upgrades to v2.
    write_file(
        &idx_dir.join(INDEX_METADATA_FILENAME),
        format!("{v1_json}\n"),
    );
    let index_upgrade = run_okfq([OsStr::new("index"), bundle_dir.as_os_str()], None, &cache);
    assert_index_rebuilt(&index_upgrade, 3, &idx_dir);

    let list_after = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(list_after.code, Some(0));
    assert!(list_after.stdout.starts_with(&format!("{canon}\t{key}\t")));
    assert!(list_after.stdout.ends_with("\t3 concepts\n"));

    // 3. Downgrade to v1 again -> `okfq search --no-index` rejects as incompatible, while default
    //    `okfq search` automatically rebuilds (`index: rebuilt`) and restores v2 metadata.
    write_file(
        &idx_dir.join(INDEX_METADATA_FILENAME),
        format!("{v1_json}\n"),
    );
    let no_index_v1 = run_okfq(
        [
            OsStr::new("search"),
            OsStr::new("--no-index"),
            bundle_dir.as_os_str(),
            OsStr::new("全文検索"),
        ],
        None,
        &cache,
    );
    assert_operational_error(&no_index_v1, &["incompatible"]);

    let search_upgrade = run_okfq(
        [
            OsStr::new("search"),
            bundle_dir.as_os_str(),
            OsStr::new("全文検索"),
        ],
        None,
        &cache,
    );
    assert_eq!(search_upgrade.code, Some(0));
    assert!(search_upgrade.stdout.contains("ja/search.md:"));
    assert!(search_upgrade.stderr.ends_with("(index: rebuilt)\n"));

    let restored_raw =
        fs::read_to_string(idx_dir.join(INDEX_METADATA_FILENAME)).expect("read restored meta");
    let restored_val: serde_json::Value =
        serde_json::from_str(&restored_raw).expect("valid restored JSON");
    assert_eq!(restored_val["schema_version"], INDEX_SCHEMA_VERSION);
    assert_eq!(restored_val["bundle_path"], canon);
    assert!(
        restored_val["built_at"]
            .as_str()
            .is_some_and(is_utc_rfc3339_seconds)
    );
}

#[test]
fn index_remove_deletes_named_bundle_index_leaves_bundle_and_siblings_untouched_and_handles_absent_json_and_quiet()
 {
    let temp = TempDir::new("index-cli-remove");
    let cache = IsolatedCache::new(&temp);
    let target_bundle = temp.child("target-bundle");
    let sibling_bundle = temp.child("sibling-bundle");
    populate_mixed_bundle(&target_bundle);
    write_file(
        &sibling_bundle.join("sib.md"),
        "---\ntype: Concept\ntitle: Sibling\n---\n\nSibling body.\n",
    );

    let root_target = BundleRoot::new(&target_bundle).expect("root_target");
    let root_sibling = BundleRoot::new(&sibling_bundle).expect("root_sibling");
    let canon_target = root_target.canonical_path().to_string_lossy().into_owned();
    let canon_sibling = root_sibling.canonical_path().to_string_lossy().into_owned();
    let key_target = derive_bundle_key(&root_target);
    let key_sibling = derive_bundle_key(&root_sibling);
    let target_idx = cache.expected_index_dir(&target_bundle);
    let sibling_idx = cache.expected_index_dir(&sibling_bundle);

    let target_bundle_fp = fingerprint_tree(&target_bundle);
    let sibling_bundle_fp = fingerprint_tree(&sibling_bundle);

    // 1. Removing when no cached index exists (empty cache): exit 0, empty stdout, `0 removed`,
    //    creates no cache directories.
    let absent_text = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(absent_text.code, Some(0));
    assert!(absent_text.stdout.is_empty());
    assert_eq!(absent_text.stderr, "okfq index: 0 removed\n");
    assert!(!cache.app_cache_dir().exists());

    let absent_json = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(absent_json.code, Some(0));
    assert_eq!(absent_json.stderr, "okfq index: 0 removed\n");
    let absent_val: serde_json::Value =
        serde_json::from_str(&absent_json.stdout).expect("valid absent remove JSON");
    assert_eq!(absent_val["schema"], 1);
    assert_eq!(absent_val["command"], "index");
    assert_eq!(absent_val["bundle"], canon_target);
    assert_eq!(absent_val["status"], "ok");
    assert_eq!(absent_val["bundle_key"], key_target);
    assert_eq!(absent_val["index_dir"], target_idx.display().to_string());
    assert_eq!(absent_val["removed"], false);
    assert!(!cache.app_cache_dir().exists());

    // 2. Build both bundles, then remove only `target_bundle` in text mode.
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), target_bundle.as_os_str()],
            None,
            &cache,
        ),
        3,
        &target_idx,
    );
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), sibling_bundle.as_os_str()],
            None,
            &cache,
        ),
        1,
        &sibling_idx,
    );
    let sibling_idx_fp = fingerprint_tree(&sibling_idx);

    let remove_text = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
        ],
        None,
        &cache,
    );
    assert_eq!(remove_text.code, Some(0));
    assert_eq!(
        remove_text.stdout,
        format!("removed: {canon_target} ({key_target})\n")
    );
    assert_eq!(remove_text.stderr, "okfq index: 1 removed\n");
    assert!(!target_idx.exists());
    assert!(sibling_idx.is_dir());
    assert_eq!(fingerprint_tree(&target_bundle), target_bundle_fp);
    assert_eq!(fingerprint_tree(&sibling_bundle), sibling_bundle_fp);
    assert_eq!(fingerprint_tree(&sibling_idx), sibling_idx_fp);

    // Listing now shows only `sibling_bundle`.
    let list_after = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(list_after.code, Some(0));
    assert_eq!(list_after.stderr, "okfq index: 1 index\n");
    assert!(list_after.stdout.contains(&canon_sibling));
    assert!(list_after.stdout.contains(&key_sibling));
    assert!(!list_after.stdout.contains(&key_target));

    // 3. Rebuild `target_bundle` and remove with `--quiet` in text mode.
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), target_bundle.as_os_str()],
            None,
            &cache,
        ),
        3,
        &target_idx,
    );
    let remove_quiet = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
            OsStr::new("--quiet"),
        ],
        None,
        &cache,
    );
    assert_eq!(remove_quiet.code, Some(0));
    assert_eq!(
        remove_quiet.stdout,
        format!("removed: {canon_target} ({key_target})\n")
    );
    assert!(remove_quiet.stderr.is_empty());
    assert!(!target_idx.exists());

    // 4. Rebuild `target_bundle` and remove with `--remove=<bundle> --quiet --format json`.
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), target_bundle.as_os_str()],
            None,
            &cache,
        ),
        3,
        &target_idx,
    );
    let remove_eq = format!("--remove={}", target_bundle.display());
    let remove_json = run_okfq(
        ["index", &remove_eq, "--quiet", "--format", "json"],
        None,
        &cache,
    );
    assert_eq!(remove_json.code, Some(0));
    assert!(remove_json.stderr.is_empty());
    assert!(remove_json.stdout.ends_with('\n') && !remove_json.stdout.contains('\r'));
    assert_eq!(remove_json.stdout.lines().count(), 1);
    let val: serde_json::Value =
        serde_json::from_str(&remove_json.stdout).expect("valid remove JSON");
    assert_eq!(val["schema"], 1);
    assert_eq!(val["command"], "index");
    assert_eq!(val["bundle"], canon_target);
    assert_eq!(val["status"], "ok");
    assert_eq!(val["bundle_key"], key_target);
    assert_eq!(val["index_dir"], target_idx.display().to_string());
    assert_eq!(val["removed"], true);
    assert!(!target_idx.exists());
    assert!(sibling_idx.is_dir());
    assert_eq!(fingerprint_tree(&target_bundle), target_bundle_fp);
    assert_eq!(fingerprint_tree(&sibling_bundle), sibling_bundle_fp);
    assert_eq!(fingerprint_tree(&sibling_idx), sibling_idx_fp);

    // 4b. Rebuild `target_bundle` and remove with `--remove <bundle> --format json` (non-quiet).
    assert_index_built(
        &run_okfq(
            [OsStr::new("index"), target_bundle.as_os_str()],
            None,
            &cache,
        ),
        3,
        &target_idx,
    );
    let remove_json_summary = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(remove_json_summary.code, Some(0));
    assert_eq!(remove_json_summary.stderr, "okfq index: 1 removed\n");
    let json_summary_val: serde_json::Value =
        serde_json::from_str(&remove_json_summary.stdout).expect("valid remove JSON");
    assert_eq!(json_summary_val["removed"], true);
    assert!(!target_idx.exists());

    // 5. Corrupt cached index for `target_bundle` is also removed cleanly.
    write_file(&target_idx.join(INDEX_METADATA_FILENAME), "{corrupt");
    let remove_corrupt = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--remove"),
            target_bundle.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache,
    );
    assert_eq!(remove_corrupt.code, Some(0));
    assert_eq!(remove_corrupt.stderr, "okfq index: 1 removed\n");
    let corrupt_val: serde_json::Value =
        serde_json::from_str(&remove_corrupt.stdout).expect("valid corrupt remove JSON");
    assert_eq!(corrupt_val["removed"], true);
    assert!(!target_idx.exists());
}

#[test]
fn index_remove_rejects_invalid_paths_flag_combinations_and_inaccessible_cache() {
    let temp = TempDir::new("index-cli-remove-errors");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_fp = fingerprint_tree(&bundle_dir);
    let bundle_str = bundle_dir.display().to_string();

    // 1. Missing path and non-directory path exit 2 (text and JSON).
    let missing_path = temp.child("does-not-exist");
    let missing_str = missing_path.display().to_string();
    assert_operational_error(
        &run_okfq(["index", "--remove", &missing_str], None, &cache),
        &[&missing_str],
    );
    assert_operational_error(&run_okfq(["index", "--remove="], None, &cache), &["error:"]);

    let missing_json = run_okfq(
        ["index", "--remove", &missing_str, "--format", "json"],
        None,
        &cache,
    );
    assert_eq!(missing_json.code, Some(2));
    assert!(missing_json.stdout.is_empty());
    let missing_err: serde_json::Value =
        serde_json::from_str(&missing_json.stderr).expect("valid missing JSON error");
    assert_eq!(missing_err["schema"], 1);
    assert_eq!(missing_err["command"], "index");
    assert_eq!(missing_err["status"], "error");
    assert_eq!(missing_err["error"]["kind"], "bundle_not_found");

    let regular_file = temp.child("not-a-dir.txt");
    write_file(&regular_file, "hello\n");
    let file_str = regular_file.display().to_string();
    assert_operational_error(
        &run_okfq(["index", "--remove", &file_str], None, &cache),
        &[&file_str],
    );

    // 2. Invalid flag combinations exit 2 (text and JSON).
    for (argv, needle) in [
        (vec!["index", "--remove"], "missing value for --remove"),
        (
            vec!["index", "--remove", &bundle_str, "--remove", &bundle_str],
            "duplicate --remove",
        ),
        (
            vec!["index", "--remove", &bundle_str, "--bundle", &bundle_str],
            "cannot combine --remove and --bundle",
        ),
        (
            vec!["index", "--remove", &bundle_str, &bundle_str],
            "cannot combine --remove and positional <bundle>",
        ),
        (
            vec!["index", "--remove", &bundle_str, "--force"],
            "cannot combine --remove and --force",
        ),
        (
            vec!["index", "--list", "--remove", &bundle_str],
            "cannot combine --list and --remove",
        ),
        (
            vec!["index", "--prune", "--remove", &bundle_str],
            "cannot combine --prune and --remove",
        ),
    ] {
        let out = run_okfq(argv, None, &cache);
        assert_operational_error(
            &out,
            &[
                needle,
                "Run 'okfq help' for the full synopsis, or 'okfq help <subcommand>' for details.",
            ],
        );
        assert_eq!(out.stderr.lines().count(), 2);
    }

    let conflict_json = run_okfq(
        [
            "index",
            "--remove",
            &bundle_str,
            "--prune",
            "--format",
            "json",
        ],
        None,
        &cache,
    );
    assert_eq!(conflict_json.code, Some(2));
    assert!(conflict_json.stdout.is_empty());
    let conflict_err: serde_json::Value =
        serde_json::from_str(&conflict_json.stderr).expect("valid conflict JSON error");
    assert_eq!(conflict_err["schema"], 1);
    assert_eq!(conflict_err["command"], "index");
    assert_eq!(conflict_err["status"], "error");
    assert_eq!(conflict_err["error"]["kind"], "usage");

    // 3. Inaccessible cache (regular file at `<bundle-key>`, and internal symlink on Unix) exits 2
    //    without touching the bundle or external target.
    let target_idx = cache.expected_index_dir(&bundle_dir);
    write_file(&target_idx, "not a directory\n");
    assert_operational_error(
        &run_okfq(["index", "--remove", &bundle_str], None, &cache),
        &["not a directory"],
    );
    let not_dir_json = run_okfq(
        ["index", "--remove", &bundle_str, "--format", "json"],
        None,
        &cache,
    );
    assert_eq!(not_dir_json.code, Some(2));
    assert!(not_dir_json.stdout.is_empty());
    let not_dir_err: serde_json::Value =
        serde_json::from_str(&not_dir_json.stderr).expect("valid not_dir JSON error");
    assert_eq!(not_dir_err["error"]["kind"], "index_not_directory");
    fs::remove_file(&target_idx).expect("remove planted file");

    #[cfg(unix)]
    {
        let external = temp.child("external-protected");
        write_file(&external.join("keep.txt"), "safe\n");
        let external_fp = fingerprint_tree(&external);

        symlink(&external, &target_idx);
        assert_operational_error(
            &run_okfq(["index", "--remove", &bundle_str], None, &cache),
            &["refused"],
        );
        assert!(target_idx.is_symlink());
        assert_eq!(fingerprint_tree(&external), external_fp);
        fs::remove_file(&target_idx).expect("remove planted symlink");

        create_dir(&target_idx);
        symlink(&external, &target_idx.join("escape"));
        assert_operational_error(
            &run_okfq(["index", "--remove", &bundle_str], None, &cache),
            &["refused"],
        );
        assert_eq!(fingerprint_tree(&external), external_fp);
    }

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_fp);
}

#[test]
fn bundle_root_without_index_md_notes_nearest_ancestor_declaring_okf_version() {
    let temp = TempDir::new("index-ancestor-note");
    let cache = IsolatedCache::new(&temp);
    let fixture = write_ancestor_bundle_fixture(&temp);
    let note = expected_ancestor_note(&fixture.guides, &fixture.bundle_root);

    let output = run_okfq(["index", "--bundle", fixture.guides_str()], None, &cache);
    assert_eq!(output.code, Some(0));
    assert_eq!(
        output.stderr,
        format!("{note}okfq index: 1 concept (built)\n")
    );

    let quiet = run_okfq(
        ["index", "--bundle", fixture.guides_str(), "--quiet"],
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
        ["index", "--bundle", fixture.bundle_root_str()],
        None,
        &cache,
    );
    assert_eq!(root.code, Some(0));
    assert_eq!(root.stderr, "okfq index: 1 concept (built)\n");
}

// -----------------------------------------------------------------------------
// Closing the `e2e (CI)` gaps of `docs/quality-assurance/build-index.md` (`## Uncovered`):
// `--bundle <path>` runs of the `--quiet` and `--format json` rows, `invalid --format`, the
// explicit `text` spellings, the `JSON error object` on exit `2`, and the `--list` and
// `--prune` runs that were never observed with their own `standard error` or from a removed
// working directory
// -----------------------------------------------------------------------------

/// Asserts the `JSON error object` of `okfq index`: exit `2`, `empty` `standard output`, and one
/// LF-terminated JSON line on `standard error` with the given `error.kind`.
fn assert_json_error(output: &CliOutput, kind: &str) -> serde_json::Value {
    assert_eq!(
        output.code,
        Some(2),
        "expected exit 2; stdout={:?}, stderr={:?}",
        output.stdout,
        output.stderr
    );
    assert!(
        output.stdout.is_empty(),
        "JSON error must leave stdout empty, got {:?}",
        output.stdout
    );
    assert!(output.stderr.ends_with('\n') && !output.stderr.contains('\r'));
    assert_eq!(output.stderr.lines().count(), 1, "{:?}", output.stderr);
    let value: serde_json::Value =
        serde_json::from_str(&output.stderr).expect("stderr must be one JSON error object");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "index");
    assert_eq!(value["status"], "error");
    assert_eq!(value["error"]["kind"], kind, "{:?}", output.stderr);
    assert!(value["error"]["message"].is_string());
    value
}

/// Runs `okfq index <args>` from a working directory that was removed after the shell entered it.
#[cfg(unix)]
fn run_okfq_from_removed_cwd(
    temp: &TempDir,
    name: &str,
    args: &[&str],
    cache: &IsolatedCache,
) -> CliOutput {
    let doomed = temp.child(name);
    create_dir(&doomed);
    let mut command = Command::new("sh");
    cache.apply(&mut command);
    command
        .arg("-c")
        .arg(r#"dir="$1"; bin="$2"; shift 2; cd "$dir" && rmdir "$dir" && exec "$bin" "$@""#)
        .arg("sh")
        .arg(&doomed)
        .arg(OKFQ_BIN)
        .arg("index")
        .args(args);
    let raw = output_under_lock(&mut command).expect("shell helper must execute okfq");
    CliOutput {
        code: raw.status.code(),
        stdout: String::from_utf8(raw.stdout).expect("stdout UTF-8"),
        stderr: String::from_utf8(raw.stderr).expect("stderr UTF-8"),
    }
}

/// Builds `a-bundle` (three concepts) and `z-bundle` (one concept) into `cache`.
fn build_two_bundles(temp: &TempDir, cache: &IsolatedCache) -> (PathBuf, PathBuf) {
    let bundle_a = temp.child("a-bundle");
    let bundle_z = temp.child("z-bundle");
    populate_mixed_bundle(&bundle_a);
    write_file(
        &bundle_z.join("only.md"),
        "---\ntype: Concept\ntitle: Zeta\n---\n\nZeta concept.\n",
    );
    assert_index_built(
        &run_okfq([OsStr::new("index"), bundle_a.as_os_str()], None, cache),
        3,
        &cache.expected_index_dir(&bundle_a),
    );
    assert_index_built(
        &run_okfq([OsStr::new("index"), bundle_z.as_os_str()], None, cache),
        1,
        &cache.expected_index_dir(&bundle_z),
    );
    (bundle_a, bundle_z)
}

/// A cache holding a present bundle (`keep-bundle`, three concepts) and an index whose bundle was
/// deleted afterwards (`gone-bundle`): `cached indexes (stale and present bundles)`.
struct StaleAndPresentCache {
    cache: IsolatedCache,
    keep_idx: PathBuf,
    keep_fingerprint: std::collections::BTreeMap<PathBuf, common::EntryFingerprint>,
    gone_idx: PathBuf,
    pruned_line: String,
}

fn stale_and_present_cache(temp: &TempDir) -> StaleAndPresentCache {
    let cache = IsolatedCache::new(temp);
    let keep_bundle = temp.child("keep-bundle");
    let gone_bundle = temp.child("gone-bundle");
    populate_mixed_bundle(&keep_bundle);
    write_file(
        &gone_bundle.join("temp.md"),
        "---\ntype: Concept\ntitle: Temporary\n---\n\nTemporary body.\n",
    );
    let keep_idx = cache.expected_index_dir(&keep_bundle);
    let gone_idx = cache.expected_index_dir(&gone_bundle);
    let root_gone = BundleRoot::new(&gone_bundle).expect("root_gone");
    let pruned_line = format!(
        "pruned: {} ({})\n",
        root_gone.canonical_path().display(),
        derive_bundle_key(&root_gone)
    );
    assert_index_built(
        &run_okfq([OsStr::new("index"), keep_bundle.as_os_str()], None, &cache),
        3,
        &keep_idx,
    );
    assert_index_built(
        &run_okfq([OsStr::new("index"), gone_bundle.as_os_str()], None, &cache),
        1,
        &gone_idx,
    );
    fs::remove_dir_all(&gone_bundle).expect("delete gone_bundle");
    StaleAndPresentCache {
        keep_fingerprint: fingerprint_tree(&keep_idx),
        cache,
        keep_idx,
        gone_idx,
        pruned_line,
    }
}

#[test]
fn explicit_bundle_with_invalid_format_value_exits_2_with_two_line_diagnostic() {
    // Nearest existing run: `format_json_fixture_covers_build_noop_force_quiet_and_structured_errors`
    // (`--format yaml` with the positional `<bundle>`).
    let temp = TempDir::new("index-cli-invalid-format");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    let cases: &[(&[&str], &str)] = &[
        (&["--format", "yaml"], "invalid --format value 'yaml'"),
        (&["--format=yaml"], "invalid --format value 'yaml'"),
        (&["--format", "JSON"], "invalid --format value 'JSON'"),
        (&["--format", "Text"], "invalid --format value 'Text'"),
        (&["--format", ""], "invalid --format value ''"),
        (&["--format="], "invalid --format value ''"),
        (&["--format"], "missing value for --format"),
        (
            &["--format", "text", "--format", "text"],
            "duplicate --format",
        ),
        (
            &["--format", "yaml", "--force"],
            "invalid --format value 'yaml'",
        ),
        (
            &["--format", "yaml", "--quiet"],
            "invalid --format value 'yaml'",
        ),
    ];
    for (format_args, needle) in cases {
        let mut explicit: Vec<&OsStr> = vec![
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
        ];
        explicit.extend(format_args.iter().map(OsStr::new));
        let mut positional: Vec<&OsStr> = vec![OsStr::new("index"), bundle_dir.as_os_str()];
        positional.extend(format_args.iter().map(OsStr::new));
        let mut omitted: Vec<&OsStr> = vec![OsStr::new("index")];
        omitted.extend(format_args.iter().map(OsStr::new));

        for (args, cwd) in [
            (explicit, None),
            (positional, None),
            (omitted, Some(bundle_dir.as_path())),
        ] {
            let out = run_okfq(&args, cwd, &cache);
            assert_operational_error(&out, &[needle, "okfq help"]);
            assert_eq!(out.stderr.lines().count(), 2, "{:?}", out.stderr);
        }
    }

    assert!(!cache.app_cache_dir().exists());
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[test]
fn explicit_text_format_flag_produces_the_default_summaries_for_every_bundle_spelling() {
    // Nearest existing runs: `positional_bundle_builds_skips_and_force_rebuilds_and_rejects_conflict`
    // and `omitted_bundle_matches_explicit_bundle_and_shares_exact_same_index_directory`
    // (`--format` never passed).
    for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
        for form in ["bundle-option", "positional", "omitted"] {
            let temp = TempDir::new("index-cli-explicit-text");
            let cache = IsolatedCache::new(&temp);
            let bundle_dir = temp.child("bundle");
            populate_mixed_bundle(&bundle_dir);
            let expected_idx = cache.expected_index_dir(&bundle_dir);

            let run = |extra: &[&str]| -> CliOutput {
                let mut args: Vec<&OsStr> = vec![OsStr::new("index")];
                match form {
                    "bundle-option" => {
                        args.push(OsStr::new("--bundle"));
                        args.push(bundle_dir.as_os_str());
                    }
                    "positional" => args.push(bundle_dir.as_os_str()),
                    _ => {}
                }
                args.extend(spelling.iter().map(OsStr::new));
                args.extend(extra.iter().map(OsStr::new));
                let cwd = (form == "omitted").then_some(bundle_dir.as_path());
                run_okfq(&args, cwd, &cache)
            };

            assert_index_built(&run(&[]), 3, &expected_idx);
            assert_already_up_to_date(&run(&[]), 3, &expected_idx);
            assert_index_rebuilt(&run(&["--force"]), 3, &expected_idx);

            let quiet = run(&["--quiet"]);
            assert_eq!(quiet.code, Some(0));
            assert_eq!(
                quiet.stdout,
                format!(
                    "index already up to date (3 concepts) in {}\n",
                    expected_idx.display()
                )
            );
            assert!(quiet.stderr.is_empty());
        }
    }
}

#[test]
fn quiet_runs_with_explicit_bundle_path_and_omitted_bundle_suppress_only_the_summary_line() {
    // Nearest existing run: `quiet_suppresses_stderr_summary_while_preserving_stdout_and_errors`
    // (`--quiet` with the positional `<bundle>` only).
    for form in ["bundle-option", "omitted"] {
        let temp = TempDir::new("index-cli-quiet-bundle-option");
        let cache = IsolatedCache::new(&temp);
        let bundle_dir = temp.child("bundle");
        populate_mixed_bundle(&bundle_dir);
        let bundle_before = fingerprint_tree(&bundle_dir);
        let expected_idx = cache.expected_index_dir(&bundle_dir);
        let built_stdout = format!("indexed 3 concepts in {}\n", expected_idx.display());
        let noop_stdout = format!(
            "index already up to date (3 concepts) in {}\n",
            expected_idx.display()
        );

        let run = |extra: &[&str]| -> CliOutput {
            let mut args: Vec<&OsStr> = vec![OsStr::new("index")];
            if form == "bundle-option" {
                args.push(OsStr::new("--bundle"));
                args.push(bundle_dir.as_os_str());
            }
            args.extend(extra.iter().map(OsStr::new));
            let cwd = (form == "omitted").then_some(bundle_dir.as_path());
            run_okfq(&args, cwd, &cache)
        };

        // `--quiet` from `index absent`: `index built summary`, `empty` `standard error`.
        let built = run(&["--quiet"]);
        assert_eq!(built.code, Some(0));
        assert_eq!(built.stdout, built_stdout);
        assert!(built.stderr.is_empty(), "{:?}", built.stderr);
        let idx_fingerprint = fingerprint_tree(&expected_idx);

        // `--quiet` from `index up to date`: `already up to date summary`, nothing rewritten.
        for extra in [&["--quiet"][..], &["--quiet", "--format", "text"][..]] {
            let noop = run(extra);
            assert_eq!(noop.code, Some(0));
            assert_eq!(noop.stdout, noop_stdout);
            assert!(noop.stderr.is_empty(), "{:?}", noop.stderr);
            assert_eq!(fingerprint_tree(&expected_idx), idx_fingerprint);
        }

        // `--force --quiet` from `index up to date`: `index built summary`, `empty` `standard error`.
        for extra in [
            &["--force", "--quiet"][..],
            &["--quiet", "--force", "--format=text"][..],
        ] {
            let forced = run(extra);
            assert_eq!(forced.code, Some(0));
            assert_eq!(forced.stdout, built_stdout);
            assert!(forced.stderr.is_empty(), "{:?}", forced.stderr);
        }
        assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    }
}

#[test]
fn format_json_with_explicit_bundle_path_on_mixed_language_bundle_builds_skips_and_forces() {
    // Nearest existing run: `format_json_fixture_covers_build_noop_force_quiet_and_structured_errors`
    // (positional `<bundle>` and a two-concept English bundle).
    for form in ["bundle-option", "omitted"] {
        let temp = TempDir::new("index-cli-json-bundle-option");
        let cache = IsolatedCache::new(&temp);
        let bundle_dir = temp.child("bundle");
        populate_mixed_bundle(&bundle_dir);
        let bundle_before = fingerprint_tree(&bundle_dir);
        let canonical = fs::canonicalize(&bundle_dir).expect("bundle canonicalizes");
        let expected_idx = cache.expected_index_dir(&bundle_dir);

        let run = |extra: &[&str]| -> CliOutput {
            let mut args: Vec<&OsStr> = vec![OsStr::new("index")];
            if form == "bundle-option" {
                args.push(OsStr::new("--bundle"));
                args.push(bundle_dir.as_os_str());
            }
            args.extend(extra.iter().map(OsStr::new));
            let cwd = (form == "omitted").then_some(bundle_dir.as_path());
            run_okfq(&args, cwd, &cache)
        };
        let report = |output: &CliOutput, rebuilt: bool| {
            assert_eq!(output.code, Some(0), "stderr={:?}", output.stderr);
            assert!(output.stdout.ends_with('\n') && !output.stdout.contains('\r'));
            assert_eq!(output.stdout.lines().count(), 1);
            let value: serde_json::Value =
                serde_json::from_str(&output.stdout).expect("valid index JSON");
            assert_eq!(value.as_object().expect("object").len(), 7);
            assert_eq!(value["schema"], 1);
            assert_eq!(value["command"], "index");
            assert_eq!(value["bundle"], canonical.to_string_lossy().as_ref());
            assert_eq!(value["status"], "ok");
            assert_eq!(value["indexed"], 3);
            assert_eq!(value["index_dir"], expected_idx.to_string_lossy().as_ref());
            assert_eq!(value["rebuilt"], rebuilt);
        };

        // `index absent`: `JSON report` with `"rebuilt": true`, `summary line` `(built)`.
        let built = run(&["--format", "json"]);
        report(&built, true);
        assert_eq!(built.stderr, "okfq index: 3 concepts (built)\n");

        // `index up to date`: `"rebuilt": false` and the exact `(up to date)` `summary line`.
        let noop = run(&["--format=json"]);
        report(&noop, false);
        assert_eq!(noop.stderr, "okfq index: 3 concepts (up to date)\n");
        let idx_fingerprint = fingerprint_tree(&expected_idx);

        // `--force --quiet`: `"rebuilt": true`, `empty` `standard error`.
        let forced = run(&["--force", "--quiet", "--format", "json"]);
        report(&forced, true);
        assert!(forced.stderr.is_empty(), "{:?}", forced.stderr);
        assert_ne!(fingerprint_tree(&expected_idx), idx_fingerprint);

        assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    }
}

#[test]
fn json_error_object_on_exit_2_for_build_levels_with_every_bundle_spelling() {
    // Nearest existing run: `format_json_fixture_covers_build_noop_force_quiet_and_structured_errors`
    // (`bundle_not_found` and `usage` for the positional `<bundle>`).
    let temp = TempDir::new("index-cli-json-errors");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let regular_file = temp.child("README.md");
    write_file(&regular_file, "# Not a directory\n");
    let missing = temp.child("no-such-bundle");
    let bundle_before = fingerprint_tree(&bundle_dir);

    // `missing path` and `non-directory path` with `--bundle <path>`, with and without `--force`.
    for extra in [None, Some("--force")] {
        for (path, kind) in [
            (&missing, "bundle_not_found"),
            (&regular_file, "bundle_not_directory"),
        ] {
            let mut args: Vec<&OsStr> = vec![
                OsStr::new("index"),
                OsStr::new("--bundle"),
                path.as_os_str(),
                OsStr::new("--format"),
                OsStr::new("json"),
            ];
            if let Some(flag) = extra {
                args.push(OsStr::new(flag));
            }
            let value = assert_json_error(&run_okfq(&args, None, &cache), kind);
            assert_eq!(value["error"]["path"], path.to_string_lossy().as_ref());
        }
    }
    // `non-directory path` with the positional `<bundle>`.
    let positional_file = run_okfq(
        [
            OsStr::new("index"),
            regular_file.as_os_str(),
            OsStr::new("--format=json"),
        ],
        None,
        &cache,
    );
    assert_json_error(&positional_file, "bundle_not_directory");

    // `conflicting --bundle and positional <bundle>`.
    for args in [
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            bundle_dir.as_os_str(),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        [
            OsStr::new("index"),
            bundle_dir.as_os_str(),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--format=json"),
            OsStr::new("--force"),
        ],
    ] {
        let value = assert_json_error(&run_okfq(args, None, &cache), "usage");
        assert!(
            value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("cannot specify both --bundle"))
        );
    }

    // `invalid usage` in build mode with `--bundle <path>`, the positional `<bundle>` and the
    // omitted `--bundle`.
    let bundle_str = bundle_dir.display().to_string();
    let usage_cases: &[&[&str]] = &[
        &["--check"],
        &["--unknown"],
        &["--limit", "5"],
        &["--json"],
        &["--force=true"],
        &["-f"],
        &["--"],
        &["extra", "positional"],
        &["--quiet", "--quiet"],
        &["--quiet=true"],
        &["-q"],
        &["--strict"],
        &["--force", "--force"],
    ];
    for extra_args in usage_cases {
        let mut with_bundle_option = vec!["index", "--bundle", &bundle_str, "--format", "json"];
        with_bundle_option.extend_from_slice(extra_args);
        assert_json_error(&run_okfq(&with_bundle_option, None, &cache), "usage");

        let mut positional = vec!["index", &bundle_str, "--format=json"];
        positional.extend_from_slice(extra_args);
        assert_json_error(&run_okfq(&positional, None, &cache), "usage");

        let mut omitted = vec!["index", "--format", "json"];
        omitted.extend_from_slice(extra_args);
        assert_json_error(&run_okfq(&omitted, Some(&bundle_dir), &cache), "usage");
    }

    // A `--bundle` without a value.
    assert_json_error(
        &run_okfq(["index", "--format", "json", "--bundle"], None, &cache),
        "usage",
    );

    // `omitted (unresolvable current working directory)`, with and without `--force`.
    #[cfg(unix)]
    for (name, extra) in [
        ("doomed-json-default", &["--format", "json"][..]),
        ("doomed-json-force", &["--force", "--format=json"][..]),
    ] {
        let output = run_okfq_from_removed_cwd(&temp, name, extra, &cache);
        assert_json_error(&output, "current_dir_unresolvable");
    }

    assert!(!cache.app_cache_dir().exists());
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[test]
fn json_error_object_for_inaccessible_index_directory_with_every_bundle_spelling() {
    // Nearest existing run: `inaccessible_cache_or_index_directory_exits_2_with_and_without_force`
    // (`text` only).
    let temp = TempDir::new("index-cli-json-inaccessible");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    // A regular file planted at the per-bundle index directory path (works even as root).
    let blocking_file = cache.expected_index_dir(&bundle_dir);
    write_file(&blocking_file, b"not a directory");
    let blocking_str = blocking_file.display().to_string();

    for (args, cwd) in [
        (
            vec![
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("--format"),
                OsStr::new("json"),
            ],
            None,
        ),
        (
            vec![
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("--force"),
                OsStr::new("--format=json"),
            ],
            None,
        ),
        (
            vec![
                OsStr::new("index"),
                bundle_dir.as_os_str(),
                OsStr::new("--format"),
                OsStr::new("json"),
            ],
            None,
        ),
        (
            vec![
                OsStr::new("index"),
                OsStr::new("--format"),
                OsStr::new("json"),
            ],
            Some(bundle_dir.as_path()),
        ),
    ] {
        let value = assert_json_error(&run_okfq(&args, cwd, &cache), "index_not_directory");
        assert!(
            value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains(&blocking_str)),
            "{value}"
        );
    }
    assert_eq!(
        fs::read(&blocking_file).expect("blocking file remains"),
        b"not a directory"
    );

    // A regular file at the cache root fails the same way under `--force`.
    let sub = TempDir::new("index-cli-json-file-cache-root");
    let cache_file_root = IsolatedCache::new(&sub);
    write_file(&cache_file_root.app_cache_dir(), b"not a directory");
    let out = run_okfq(
        [
            OsStr::new("index"),
            OsStr::new("--bundle"),
            bundle_dir.as_os_str(),
            OsStr::new("--force"),
            OsStr::new("--format"),
            OsStr::new("json"),
        ],
        None,
        &cache_file_root,
    );
    assert_json_error(&out, "index_not_directory");

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[cfg(unix)]
#[test]
fn permission_denied_md_file_exits_2_from_absent_index_with_explicit_and_omitted_bundle() {
    // Nearest existing run: `unreadable_bundle_or_file_exits_2_and_preserves_absent_and_up_to_date_index_state`
    // (its permission-denied block runs from `index up to date` only). Gated on permission bits
    // like that block: a privileged runner bypasses them.
    if !permission_bits_are_enforced() {
        return;
    }
    let temp = TempDir::new("index-cli-permission-denied-absent");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    write_file(
        &bundle_dir.join("good.md"),
        "---\ntype: Concept\ntitle: Good\n---\n\nGood body.\n",
    );
    let locked_file = bundle_dir.join("locked/secret.md");
    write_file(
        &locked_file,
        "---\ntype: Concept\ntitle: Locked\n---\n\nSecret.\n",
    );
    let bundle_str = bundle_dir.display().to_string();
    let expected_idx = cache.expected_index_dir(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    {
        let _guard = UnreadableGuard::new(locked_file.clone(), 0o600);

        // `--bundle <path>`, `index absent`.
        let explicit = run_okfq(
            [
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ],
            None,
            &cache,
        );
        assert_operational_error(&explicit, &[&bundle_str, "locked/secret.md"]);
        assert!(!expected_idx.exists(), "no partial index may be written");

        // `--bundle` omitted, `index absent`.
        let omitted = run_okfq(["index"], Some(&bundle_dir), &cache);
        assert_operational_error(&omitted, &["locked/secret.md"]);
        assert!(!expected_idx.exists(), "no partial index may be written");

        // `--format json`: the `JSON error object` names the file.
        for (args, cwd) in [
            (
                vec![
                    OsStr::new("index"),
                    OsStr::new("--bundle"),
                    bundle_dir.as_os_str(),
                    OsStr::new("--format"),
                    OsStr::new("json"),
                ],
                None,
            ),
            (
                vec![
                    OsStr::new("index"),
                    bundle_dir.as_os_str(),
                    OsStr::new("--format"),
                    OsStr::new("json"),
                ],
                None,
            ),
            (
                vec![
                    OsStr::new("index"),
                    OsStr::new("--format=json"),
                    OsStr::new("--force"),
                ],
                Some(bundle_dir.as_path()),
            ),
        ] {
            let value = assert_json_error(&run_okfq(&args, cwd, &cache), "file_unreadable");
            assert!(
                value["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("locked/secret.md")),
                "{value}"
            );
            assert!(!expected_idx.exists());
        }
    }
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[test]
fn index_list_covers_quiet_text_json_summary_corrupt_cache_and_removed_cwd_on_present_bundles() {
    // Nearest existing run:
    // `index_list_handles_empty_cache_two_bundles_ordering_json_quiet_and_corrupt_or_legacy_entries`
    // (`--list --quiet` in `text` on `empty cache` only, `--list --format json --quiet` on present
    // bundles, `--list --format json` on the mixed cache without `standard error`, and the
    // removed-directory run on the mixed cache with `standard error` only).
    let temp = TempDir::new("index-cli-list-gaps");
    let cache = IsolatedCache::new(&temp);
    let (bundle_a, bundle_z) = build_two_bundles(&temp, &cache);
    let bundles_before = (fingerprint_tree(&bundle_a), fingerprint_tree(&bundle_z));
    let cache_before = fingerprint_tree(cache.app_cache_dir().as_path());

    // `cached indexes (all bundles present)` / `--list`: the reference `standard output`.
    let list = run_okfq(["index", "--list"], None, &cache);
    assert_eq!(list.code, Some(0));
    assert_eq!(list.stderr, "okfq index: 2 indexes\n");
    assert_eq!(list.stdout.lines().count(), 2);

    // `--list --format text` and `--format=text` render the same output.
    for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
        let mut args = vec!["index", "--list"];
        args.extend_from_slice(spelling);
        let explicit = run_okfq(&args, None, &cache);
        assert_eq!(explicit, list);
    }

    // `--list --quiet` in `text`: the same `index list`, `empty` `standard error`.
    let quiet = run_okfq(["index", "--list", "--quiet"], None, &cache);
    assert_eq!(quiet.code, Some(0));
    assert_eq!(quiet.stdout, list.stdout);
    assert!(quiet.stderr.is_empty(), "{:?}", quiet.stderr);

    // `--list --format json` without `--quiet`: the `JSON index list` and the `summary line`.
    let json = run_okfq(["index", "--list", "--format", "json"], None, &cache);
    assert_eq!(json.code, Some(0));
    assert_eq!(json.stderr, "okfq index: 2 indexes\n");
    assert!(json.stdout.ends_with('\n') && !json.stdout.contains('\r'));
    assert_eq!(json.stdout.lines().count(), 1);
    let value: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid list JSON");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["command"], "index");
    assert_eq!(value["status"], "ok");
    let indexes = value["indexes"].as_array().expect("indexes array");
    assert_eq!(indexes.len(), 2);
    let root_a = BundleRoot::new(&bundle_a).expect("root_a");
    let root_z = BundleRoot::new(&bundle_z).expect("root_z");
    assert_eq!(
        indexes[0]["bundle"],
        root_a.canonical_path().to_string_lossy().as_ref()
    );
    assert_eq!(indexes[0]["bundle_key"], derive_bundle_key(&root_a));
    assert_eq!(indexes[0]["concepts"], 3);
    assert_eq!(
        indexes[1]["bundle"],
        root_z.canonical_path().to_string_lossy().as_ref()
    );
    assert_eq!(indexes[1]["bundle_key"], derive_bundle_key(&root_z));
    assert_eq!(indexes[1]["concepts"], 1);
    let json_eq = run_okfq(["index", "--list", "--format=json"], None, &cache);
    assert_eq!(json_eq, json);

    // `omitted (unresolvable current working directory)`: the same `index list` and `summary line`.
    #[cfg(unix)]
    {
        let removed = run_okfq_from_removed_cwd(&temp, "doomed-list-present", &["--list"], &cache);
        assert_eq!(removed, list);
        let removed_json = run_okfq_from_removed_cwd(
            &temp,
            "doomed-list-present-json",
            &["--list", "--format", "json"],
            &cache,
        );
        assert_eq!(removed_json, json);
    }

    // `--list` modified nothing under the cache directory.
    assert_eq!(
        fingerprint_tree(cache.app_cache_dir().as_path()),
        cache_before
    );

    // `cached indexes (with corrupt or legacy index)` / `--list --format json`: the `summary line`
    // names every listed index.
    let index_root = cache.app_cache_dir().join(INDEX_CACHE_SUBDIR);
    write_file(
        &index_root
            .join("0000corrupt00000")
            .join(INDEX_METADATA_FILENAME),
        "{corrupt json",
    );
    let mixed_json = run_okfq(["index", "--list", "--format", "json"], None, &cache);
    assert_eq!(mixed_json.code, Some(0));
    assert_eq!(mixed_json.stderr, "okfq index: 3 indexes\n");
    let mixed: serde_json::Value =
        serde_json::from_str(&mixed_json.stdout).expect("valid mixed list JSON");
    assert_eq!(mixed["indexes"].as_array().expect("indexes").len(), 3);
    assert_eq!(mixed["indexes"][2]["bundle"], serde_json::Value::Null);
    assert_eq!(mixed["indexes"][2]["bundle_key"], "0000corrupt00000");
    assert_eq!(mixed["indexes"][2]["built_at"], serde_json::Value::Null);
    assert_eq!(mixed["indexes"][2]["concepts"], serde_json::Value::Null);

    // `--list` modifies no bundle.
    assert_eq!(
        (fingerprint_tree(&bundle_a), fingerprint_tree(&bundle_z)),
        bundles_before
    );
}

#[cfg(unix)]
#[test]
fn list_and_prune_cache_inaccessible_under_json_exit_2_with_json_error_object() {
    // Nearest existing runs: `index_list_and_prune_reject_invalid_flag_combinations_and_internal_symlinks`
    // (the internal-symlink situation in `text` only) and the in-crate
    // `index_list_and_prune_ignore_cwd_and_clock_and_render_text_json_and_errors`.
    let temp = TempDir::new("index-cli-cache-inaccessible-json");
    let cache = IsolatedCache::new(&temp);
    let external = temp.child("external-protected");
    write_file(&external.join("keep.txt"), "safe\n");
    let external_before = fingerprint_tree(&external);

    let evil_entry = cache
        .app_cache_dir()
        .join(INDEX_CACHE_SUBDIR)
        .join("evil000000000000");
    create_dir(&evil_entry);
    symlink(&external, &evil_entry.join("escape"));

    let cache_before = fingerprint_tree(cache.app_cache_dir().as_path());
    for (args, mode) in [
        (&["--list", "--format", "json"][..], "list"),
        (&["--list", "--format=json"][..], "list"),
        (&["--prune", "--format", "json"][..], "prune"),
        (&["--prune", "--format=json", "--quiet"][..], "prune"),
    ] {
        let mut full = vec!["index"];
        full.extend_from_slice(args);
        let value = assert_json_error(&run_okfq(&full, None, &cache), "index_boundary_violation");
        assert!(
            value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("refused")),
            "{mode}: {value}"
        );
    }
    // `text` keeps its `operational error diagnostic` for the same situation.
    assert_operational_error(&run_okfq(["index", "--list"], None, &cache), &["refused"]);
    assert_eq!(fingerprint_tree(&external), external_before);
    assert_eq!(
        fingerprint_tree(cache.app_cache_dir().as_path()),
        cache_before
    );
}

#[test]
fn prune_json_on_empty_cache_and_quiet_text_and_json_summary_on_stale_and_present_cache() {
    // Nearest existing run:
    // `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks`
    // (`--prune` on `empty cache` in `text`; `--prune` on a stale cache in `text` without `--quiet`
    // and in `json` with `--quiet`).
    // 1. `empty cache` / `--prune --format json`.
    {
        let temp = TempDir::new("index-cli-prune-json-empty");
        let cache = IsolatedCache::new(&temp);
        for spelling in [&["--format", "json"][..], &["--format=json"][..]] {
            let mut args = vec!["index", "--prune"];
            args.extend_from_slice(spelling);
            let out = run_okfq(&args, None, &cache);
            assert_eq!(out.code, Some(0));
            assert_eq!(out.stderr, "okfq index: 0 pruned, 0 kept\n");
            assert!(out.stdout.ends_with('\n') && !out.stdout.contains('\r'));
            assert_eq!(out.stdout.lines().count(), 1);
            let value: serde_json::Value =
                serde_json::from_str(&out.stdout).expect("valid prune JSON");
            assert_eq!(value.as_object().expect("object").len(), 5);
            assert_eq!(value["schema"], 1);
            assert_eq!(value["command"], "index");
            assert_eq!(value["status"], "ok");
            assert_eq!(value["pruned"], serde_json::json!([]));
            assert_eq!(value["kept"], serde_json::json!([]));
            assert!(!cache.app_cache_dir().exists());
        }
        // `--prune --format text` and `--format=text` on the same cache.
        for spelling in [&["--format", "text"][..], &["--format=text"][..]] {
            let mut args = vec!["index", "--prune"];
            args.extend_from_slice(spelling);
            let out = run_okfq(&args, None, &cache);
            assert_eq!(out.code, Some(0));
            assert!(out.stdout.is_empty());
            assert_eq!(out.stderr, "okfq index: 0 pruned, 0 kept\n");
        }
    }

    // 2. `cached indexes (stale and present bundles)` / `--prune --quiet` in `text`.
    {
        let temp = TempDir::new("index-cli-prune-quiet-text");
        let fixture = stale_and_present_cache(&temp);
        let out = run_okfq(["index", "--prune", "--quiet"], None, &fixture.cache);
        assert_eq!(out.code, Some(0));
        assert_eq!(out.stdout, fixture.pruned_line);
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
        assert!(!fixture.gone_idx.exists());
        assert_eq!(
            fingerprint_tree(&fixture.keep_idx),
            fixture.keep_fingerprint
        );
        // A second `--prune --quiet` finds nothing left to remove.
        let again = run_okfq(["index", "--prune", "--quiet"], None, &fixture.cache);
        assert_eq!(again.code, Some(0));
        assert!(again.stdout.is_empty());
        assert!(again.stderr.is_empty());
    }

    // 3. `cached indexes (stale and present bundles)` / `--prune --format json` with the
    //    `summary line`.
    {
        let temp = TempDir::new("index-cli-prune-json-summary");
        let fixture = stale_and_present_cache(&temp);
        let out = run_okfq(
            ["index", "--prune", "--format", "json"],
            None,
            &fixture.cache,
        );
        assert_eq!(out.code, Some(0));
        assert_eq!(out.stderr, "okfq index: 1 pruned, 1 kept\n");
        assert_eq!(out.stdout.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid prune JSON");
        assert_eq!(value["status"], "ok");
        let pruned = value["pruned"].as_array().expect("pruned array");
        let kept = value["kept"].as_array().expect("kept array");
        assert_eq!(pruned.len(), 1);
        assert_eq!(kept.len(), 1);
        assert_eq!(pruned[0]["concepts"], 1);
        assert_eq!(kept[0]["concepts"], 3);
        assert!(
            fixture
                .pruned_line
                .contains(pruned[0]["bundle"].as_str().expect("bundle string"))
        );
        assert!(!fixture.gone_idx.exists());
        assert_eq!(
            fingerprint_tree(&fixture.keep_idx),
            fixture.keep_fingerprint
        );
    }

    // 4. `cached indexes (stale and present bundles)` / `--prune --quiet --format json`: the
    //    `JSON prune report`, `empty` `standard error`, the stale directory removed from disk and
    //    the kept directory intact.
    {
        let temp = TempDir::new("index-cli-prune-quiet-json");
        let fixture = stale_and_present_cache(&temp);
        assert!(fixture.gone_idx.is_dir());
        let out = run_okfq(
            ["index", "--prune", "--quiet", "--format", "json"],
            None,
            &fixture.cache,
        );
        assert_eq!(out.code, Some(0));
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
        assert_eq!(out.stdout.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid prune JSON");
        assert_eq!(value["status"], "ok");
        assert_eq!(value["pruned"].as_array().expect("pruned array").len(), 1);
        assert_eq!(value["kept"].as_array().expect("kept array").len(), 1);
        assert!(!fixture.gone_idx.exists());
        assert!(fixture.keep_idx.is_dir());
        assert_eq!(
            fingerprint_tree(&fixture.keep_idx),
            fixture.keep_fingerprint
        );
    }
}

#[cfg(unix)]
#[test]
fn prune_from_removed_cwd_removes_stale_index_and_keeps_present_one() {
    // Nearest existing run:
    // `index_prune_removes_missing_and_unreadable_indexes_preserves_bundles_kept_indexes_and_skips_symlinks`
    // (`--prune` from a working directory that still exists).
    let temp = TempDir::new("index-cli-prune-removed-cwd");
    let fixture = stale_and_present_cache(&temp);
    let out = run_okfq_from_removed_cwd(&temp, "doomed-prune", &["--prune"], &fixture.cache);
    assert_eq!(out.code, Some(0));
    assert_eq!(out.stdout, fixture.pruned_line);
    assert_eq!(out.stderr, "okfq index: 1 pruned, 1 kept\n");
    assert!(!fixture.gone_idx.exists());
    assert_eq!(
        fingerprint_tree(&fixture.keep_idx),
        fixture.keep_fingerprint
    );
}

#[test]
fn repeated_format_flag_with_json_then_text_exits_2_with_json_usage_error_for_every_bundle_spelling()
 {
    // Nearest existing run: `explicit_bundle_with_invalid_format_value_exits_2_with_two_line_diagnostic`
    // (the repeated `--format text --format text`, whose diagnostic is plain text because no
    // `json` value was parsed before the failure). `--format json --format text` is the exact
    // invocation of the `unit (CI)` check `parses_format_flag_on_all_eight_domain_commands_and_rejects_invalid_and_help_version`.
    let temp = TempDir::new("index-cli-repeated-format-json");
    let cache = IsolatedCache::new(&temp);
    let bundle_dir = temp.child("bundle");
    populate_mixed_bundle(&bundle_dir);
    let bundle_before = fingerprint_tree(&bundle_dir);

    for (args, cwd) in [
        (
            vec![
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new("--format"),
                OsStr::new("json"),
                OsStr::new("--format"),
                OsStr::new("text"),
            ],
            None,
        ),
        (
            vec![
                OsStr::new("index"),
                bundle_dir.as_os_str(),
                OsStr::new("--format"),
                OsStr::new("json"),
                OsStr::new("--format"),
                OsStr::new("text"),
            ],
            None,
        ),
        (
            vec![
                OsStr::new("index"),
                OsStr::new("--format"),
                OsStr::new("json"),
                OsStr::new("--format"),
                OsStr::new("text"),
            ],
            Some(bundle_dir.as_path()),
        ),
    ] {
        let value = assert_json_error(&run_okfq(&args, cwd, &cache), "usage");
        assert!(
            value["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("duplicate --format")),
            "{value}"
        );
    }
    assert!(!cache.app_cache_dir().exists());
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}
