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

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use okfq::{BundleRoot, INDEX_CACHE_SUBDIR, INDEX_METADATA_FILENAME, derive_bundle_key};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

const OKFQ_BIN: &str = env!("CARGO_BIN_EXE_okfq");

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
    let output = command.output().expect("okfq binary must execute");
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
        format!("okfq index: {expected_count} concepts ({expected_state})\n"),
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
        format!("okfq index: {expected_count} concepts (up to date)\n"),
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
        let raw = command.output().expect("shell helper must execute okfq");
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
        let raw = command.output().expect("shell helper must execute okfq");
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
        "okfq search: 1 results (index: up to date)\n"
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
        "okfq search: 1 results (index: up to date)\n"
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

    for excluded_token in [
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
    ] {
        let search_out = run_okfq(
            [
                OsStr::new("search"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
                OsStr::new(excluded_token),
            ],
            None,
            &cache,
        );
        assert_eq!(search_out.code, Some(0), "query {excluded_token} failed");
        assert!(
            search_out.stdout.is_empty(),
            "excluded target token {excluded_token:?} must not match, got {:?}",
            search_out.stdout
        );
        assert_eq!(
            search_out.stderr,
            "okfq search: 0 results (index: up to date)\n"
        );
    }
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
        let raw = overlap_cmd
            .output()
            .expect("okfq executes on overlapping cache");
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
    assert_eq!(docs_first.stderr, "okfq index: 29 concepts (built)\n");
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
    assert_eq!(docs_second.stderr, "okfq index: 29 concepts (up to date)\n");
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
    let raw_xdg = cmd_xdg.output().expect("okfq runs with XDG_CACHE_HOME");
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
    let raw_default = cmd_default
        .output()
        .expect("okfq runs without XDG_CACHE_HOME");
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
    let raw_rel = cmd_rel
        .output()
        .expect("okfq runs with relative XDG_CACHE_HOME");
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
        let (reader, writer) = io::pipe().expect("OS pipe creatable");
        drop(reader);

        let mut command = Command::new(OKFQ_BIN);
        cache.apply(&mut command);
        let raw = command
            .args([
                OsStr::new("index"),
                OsStr::new("--bundle"),
                bundle_dir.as_os_str(),
            ])
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .output()
            .expect("okfq binary must execute");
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
            "okfq deadlinks: 29 concepts, 0 dead links\n",
        ),
        (
            vec![OsStr::new("validate"), OsStr::new("--bundle"), docs_arg],
            "okfq validate: 29 concepts, 0 errors, 0 warnings\n",
        ),
        (
            vec![
                OsStr::new("format"),
                OsStr::new("--check"),
                OsStr::new("--bundle"),
                docs_arg,
            ],
            "okfq format: 36 formatted, 0 need formatting, 0 invalid\n",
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
