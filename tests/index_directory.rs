//! Filesystem-boundary and platform-cache integration tests for `okfq::index` directory adapter
//! (`IndexDirectory`, `derive_bundle_key`, `BUNDLE_KEY_HEX_LEN`, `INDEX_CACHE_SUBDIR`,
//! `IndexPathRejection`, and `IndexError::CacheDirUnavailable` / `IndexError::BoundaryViolation`).

mod common;

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use okfq::{
    BUNDLE_KEY_HEX_LEN, BundleRoot, CURRENT_TOKENIZER_SIGNATURE, CachedIndexEntry,
    INDEX_CACHE_SUBDIR, INDEX_METADATA_FILENAME, INDEX_SCHEMA_VERSION, IndexCache, IndexDirectory,
    IndexError, IndexFreshness, IndexPathRejection, IndexState, SearchTokenizers, StaleReason,
    UtcTimestamp, compare_freshness, derive_bundle_key, extract_search_document,
    extract_search_documents, is_utc_rfc3339_seconds, load_bundle,
};

use crate::common::{TempDir, create_dir, fingerprint_tree, write_file};
#[cfg(unix)]
use crate::common::{UnreadableGuard, permission_bits_are_enforced, symlink};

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

/// Process-wide lock and RAII environment guard used solely on the test side for platform cache
/// resolution tests (`HOME` on macOS, `XDG_CACHE_HOME` on Linux).
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod env_test_support {
    use std::ffi::{OsStr, OsString};
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    pub fn lock_env() -> MutexGuard<'static, ()> {
        ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub struct EnvGuard {
        key: &'static str,
        previous: Option<OsString>,
    }

    impl EnvGuard {
        pub fn set(key: &'static str, value: Option<&OsStr>) -> Self {
            let previous = std::env::var_os(key);
            // SAFETY: callers hold `lock_env()` for the full lifetime of every `EnvGuard` in this
            // integration test binary, preventing concurrent environment mutation.
            unsafe {
                match value {
                    Some(val) => std::env::set_var(key, val),
                    None => std::env::remove_var(key),
                }
            }
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: callers hold `lock_env()` until after all `EnvGuard` instances drop.
            unsafe {
                match &self.previous {
                    Some(val) => std::env::set_var(self.key, val),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }
}

/// Independent FIPS 180-4 SHA-256 implementation kept strictly inside the test suite so
/// `derive_bundle_key` exactness is verified independently of `okfq::sha256_hex`.
fn independent_sha256_hex(input: &[u8]) -> String {
    const H0: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut padded = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut h = H0;
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (idx, word_bytes) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[idx] = u32::from_be_bytes(*word_bytes);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        write!(&mut hex, "{word:08x}").expect("writing hex into String cannot fail");
    }
    hex
}

fn populate_sample_bundle(bundle_dir: &Path) {
    write_file(
        &bundle_dir.join("concepts/search.md"),
        "---\ntype: Concept\ntitle: 全文検索\ndescription: 日本語検索の概要\ntags:\n  - secret-tag\n---\n\n# 概要\n\n日本語の全文検索エンジンで概念を検索する。\n",
    );
    write_file(
        &bundle_dir.join("concepts/tables.md"),
        "---\ntype: Concept\ntitle: Table Layout\ndescription: Alignment rules\n---\n\n# Formatting\n\nEach table aligns columns with Unicode width.\n",
    );
    write_file(&bundle_dir.join("index.md"), "# Bundle Index\n");
    write_file(&bundle_dir.join("log.md"), "# Bundle Log\n");
    write_file(&bundle_dir.join("README.md"), "# Readme\n");
    write_file(&bundle_dir.join("assets/data.json"), "{\"k\":1}\n");
    write_file(
        &bundle_dir.join(".hidden/secret.md"),
        "---\ntype: Concept\ntitle: Hidden\n---\nHidden body.\n",
    );
    write_file(
        &bundle_dir.join(".schema/concept.json"),
        "{\"type\":\"object\"}\n",
    );
}

#[test]
fn bundle_key_is_deterministic_matches_independent_sha256_and_never_reads_bundle_contents() {
    // Sanity-check independent reference SHA-256 against NIST FIPS 180-4 vector `"abc"`.
    assert_eq!(
        independent_sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let temp = TempDir::new("index-dir-bundle-key");
    let bundle_a = temp.child("bundle-a");
    let bundle_b = temp.child("bundle-b");
    let cache_root = temp.child("cache");
    create_dir(&bundle_a);
    create_dir(&bundle_b);

    let root_a = BundleRoot::new(&bundle_a).expect("bundle_a must validate");
    let root_b = BundleRoot::new(&bundle_b).expect("bundle_b must validate");

    let key_a_first = derive_bundle_key(&root_a);
    let key_a_second = derive_bundle_key(&root_a);
    let key_b = derive_bundle_key(&root_b);

    assert_eq!(key_a_first, key_a_second);
    assert_eq!(key_a_first.len(), BUNDLE_KEY_HEX_LEN);
    assert_eq!(key_a_first.len(), 16);
    assert!(
        key_a_first
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert_ne!(key_a_first, key_b);

    // Exact match against independent SHA-256 of canonical absolute path OS bytes.
    let expected_full =
        independent_sha256_hex(root_a.canonical_path().as_os_str().as_encoded_bytes());
    assert_eq!(key_a_first, &expected_full[..16]);

    // Equivalent paths referring to the same canonical bundle produce the exact same key and path.
    let root_a_dot = BundleRoot::new(bundle_a.join(".")).expect("bundle_a/. must validate");
    assert_eq!(derive_bundle_key(&root_a_dot), key_a_first);

    let dir_a = IndexDirectory::new_in(&cache_root, &root_a).expect("new_in bundle_a");
    let dir_a_dot = IndexDirectory::new_in(&cache_root, &root_a_dot).expect("new_in bundle_a/.");
    let dir_b = IndexDirectory::new_in(&cache_root, &root_b).expect("new_in bundle_b");
    assert_eq!(dir_a.bundle_key(), key_a_first);
    assert_eq!(
        dir_a.path(),
        cache_root.join(INDEX_CACHE_SUBDIR).join(&key_a_first)
    );
    assert_eq!(dir_a.index_root(), cache_root.join(INDEX_CACHE_SUBDIR));
    assert_eq!(dir_a.cache_dir(), cache_root.as_path());
    assert_eq!(dir_a.path(), dir_a_dot.path());
    assert_ne!(dir_a.path(), dir_b.path());

    #[cfg(unix)]
    {
        let bundle_a_link = temp.child("bundle-a-link");
        symlink(&bundle_a, &bundle_a_link);
        let root_a_link = BundleRoot::new(&bundle_a_link).expect("symlink bundle root validates");
        assert_eq!(derive_bundle_key(&root_a_link), key_a_first);
        let dir_a_link = IndexDirectory::new_in(&cache_root, &root_a_link).expect("new_in link");
        assert_eq!(dir_a_link.path(), dir_a.path());
    }

    // Mutating bundle contents never changes the derived `<bundle-key>`.
    populate_sample_bundle(&bundle_a);
    let root_a_after_edits = BundleRoot::new(&bundle_a).expect("bundle_a still validates");
    assert_eq!(derive_bundle_key(&root_a_after_edits), key_a_first);

    // Unreadable files inside the bundle do not affect key derivation or IndexDirectory resolution.
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        let locked_file = bundle_a.join("concepts/locked.md");
        write_file(
            &locked_file,
            "---\ntype: Concept\ntitle: Locked\n---\nBody\n",
        );
        let _guard = UnreadableGuard::new(locked_file, 0o600);
        assert_eq!(derive_bundle_key(&root_a_after_edits), key_a_first);
        let dir = IndexDirectory::new_in(&cache_root, &root_a_after_edits)
            .expect("new_in must never read bundle contents");
        assert_eq!(dir.bundle_key(), key_a_first);
    }
}

#[test]
fn build_open_replace_and_strict_bundle_read_only_guarantee_work_end_to_end() {
    let temp = TempDir::new("index-dir-lifecycle");
    let bundle_a = temp.child("bundle-a");
    let bundle_b = temp.child("bundle-b");
    // Multi-level non-existent cache root verifies nested directory creation on first build only.
    let cache_root = temp.child("nested/cache-root");

    populate_sample_bundle(&bundle_a);
    write_file(
        &bundle_b.join("only-b.md"),
        "---\ntype: Concept\ntitle: Distinct Bundle\n---\n\nUnique token obsidian.\n",
    );

    let root_a = BundleRoot::new(&bundle_a).expect("bundle_a validates");
    let root_b = BundleRoot::new(&bundle_b).expect("bundle_b validates");
    let bundle_a_before = fingerprint_tree(&bundle_a);
    let bundle_b_before = fingerprint_tree(&bundle_b);

    let index_dir_a = IndexDirectory::new_in(&cache_root, &root_a).expect("new_in a");
    let index_dir_b = IndexDirectory::new_in(&cache_root, &root_b).expect("new_in b");

    // Construction and read-only operations must not create the cache directory on disk.
    assert!(!cache_root.exists());
    assert!(
        index_dir_a
            .read_metadata()
            .expect("absent metadata")
            .is_none()
    );
    assert!(index_dir_a.open().expect("absent open").is_none());
    assert!(
        index_dir_a
            .search("検索", 10)
            .expect("absent search")
            .is_none()
    );
    assert!(
        !cache_root.exists(),
        "read-only operations must never create cache directories"
    );

    // Build index for bundle_a.
    let snapshot_a = load_bundle(&root_a).expect("load bundle_a");
    let docs_a_v1 = extract_search_documents(&snapshot_a);
    assert_eq!(docs_a_v1.len(), 2);

    let meta_v1 = index_dir_a.build(&docs_a_v1).expect("build bundle_a index");
    assert_eq!(meta_v1.documents.len(), 2);
    assert!(index_dir_a.path().is_dir());
    assert!(index_dir_a.path().join("meta.json").is_file());
    assert!(index_dir_a.path().join(INDEX_METADATA_FILENAME).is_file());

    // Bundle A must be byte-for-byte and mtime-identical.
    assert_eq!(
        fingerprint_tree(&bundle_a),
        bundle_a_before,
        "index build must never create, modify, or delete any file under bundle_a"
    );

    // Read metadata & search both Japanese and English queries.
    let read_meta = index_dir_a
        .read_metadata()
        .expect("read built metadata")
        .expect("metadata present");
    assert_eq!(read_meta, meta_v1);
    assert!(compare_freshness(&read_meta, &docs_a_v1).is_up_to_date());

    let opened_a = index_dir_a
        .open()
        .expect("open built index")
        .expect("index present");
    assert_eq!(opened_a.doc_count(), 2);

    let ja_hits = opened_a.search("全文検索", 10).expect("search Japanese");
    assert_eq!(ja_hits.len(), 1);
    assert_eq!(ja_hits[0].path, "concepts/search.md");

    let en_hits = index_dir_a
        .search("tables", 10)
        .expect("convenience search English")
        .expect("index exists");
    assert_eq!(en_hits.len(), 1);
    assert_eq!(en_hits[0].path, "concepts/tables.md");

    // Distinct bundle B builds into a distinct directory under the same cache_root without collision.
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");
    let snapshot_b = load_bundle(&root_b).expect("load bundle_b");
    let docs_b = extract_search_documents(&snapshot_b);
    let meta_b = index_dir_b
        .build_with_tokenizers(&docs_b, &tokenizers)
        .expect("build bundle_b");
    assert_eq!(meta_b.documents.len(), 1);
    assert_ne!(index_dir_a.path(), index_dir_b.path());
    assert!(
        index_dir_a
            .open_with_tokenizers(&tokenizers)
            .expect("open a")
            .expect("a exists")
            .search("obsidian", 10)
            .expect("search a for b term")
            .is_empty()
    );
    let b_hits = index_dir_b
        .open_with_tokenizers(&tokenizers)
        .expect("open b")
        .expect("b exists")
        .search("obsidian", 10)
        .expect("search b for b term");
    assert_eq!(b_hits.len(), 1);
    assert_eq!(b_hits[0].path, "only-b.md");

    // Rebuild / replace existing index in place with updated documents.
    let docs_a_v2 = vec![
        extract_search_document(
            "concepts/replaced.md",
            "---\ntype: Concept\ntitle: Replaced\n---\n\nFresh token alabaster.\n",
            None,
        )
        .expect("valid v2 doc"),
    ];
    let meta_v2 = index_dir_a
        .build_with_tokenizers(&docs_a_v2, &tokenizers)
        .expect("rebuild replaces existing index cleanly");
    assert_eq!(meta_v2.documents.len(), 1);
    assert_eq!(meta_v2.documents[0].path, "concepts/replaced.md");

    let opened_v2 = index_dir_a
        .open_with_tokenizers(&tokenizers)
        .expect("open replaced index")
        .expect("replaced index present");
    assert!(
        opened_v2
            .search("tables", 10)
            .expect("old v1 term gone")
            .is_empty()
    );
    let v2_hits = opened_v2
        .search("alabaster", 10)
        .expect("new v2 term found");
    assert_eq!(v2_hits.len(), 1);
    assert_eq!(v2_hits[0].path, "concepts/replaced.md");

    // Corrupt existing metadata is detected on read_metadata/open and cleanly replaced on rebuild.
    fs::write(
        index_dir_a.path().join(INDEX_METADATA_FILENAME),
        b"{not valid json",
    )
    .expect("corrupt metadata for test");
    let corrupt_err = index_dir_a
        .read_metadata()
        .expect_err("corrupt metadata rejected");
    assert!(matches!(corrupt_err, IndexError::CorruptMetadata { .. }));
    assert!(corrupt_err.is_rebuildable());

    // Rebuild into empty concept list (`empty bundle`) succeeds over corrupt existing index.
    let empty_meta = index_dir_a
        .build_with_tokenizers(&[], &tokenizers)
        .expect("rebuild empty index over corrupt dir");
    assert!(empty_meta.documents.is_empty());
    let opened_empty = index_dir_a
        .open_with_tokenizers(&tokenizers)
        .expect("open empty index")
        .expect("empty index present");
    assert_eq!(opened_empty.doc_count(), 0);

    // Strictly read-only search on `0o555` index directory creates zero files (even lock files).
    #[cfg(unix)]
    if permission_bits_are_enforced() {
        for lock_name in [".tantivy-meta.lock", ".tantivy-writer.lock"] {
            let lock_path = index_dir_b.path().join(lock_name);
            if lock_path.exists() {
                fs::remove_file(&lock_path).expect("remove writer lock file");
            }
        }
        let idx_b_before = fingerprint_tree(index_dir_b.path());
        let _ro_guard = ReadOnlyDirGuard::new(index_dir_b.path().to_path_buf());

        let ro_meta = index_dir_b
            .read_metadata()
            .expect("read_metadata on 0o555 dir")
            .expect("meta present");
        assert_eq!(ro_meta.documents.len(), 1);
        let ro_hits = index_dir_b
            .open_with_tokenizers(&tokenizers)
            .expect("open on 0o555 dir")
            .expect("index present")
            .search("obsidian", 5)
            .expect("search on 0o555 dir");
        assert_eq!(ro_hits.len(), 1);
        assert_eq!(fingerprint_tree(index_dir_b.path()), idx_b_before);
    }

    // Verify neither bundle was modified in any way across every build, open, search, and rebuild.
    assert_eq!(fingerprint_tree(&bundle_a), bundle_a_before);
    assert_eq!(fingerprint_tree(&bundle_b), bundle_b_before);
}

#[test]
fn empty_existing_index_directory_reports_no_index_without_error() {
    let temp = TempDir::new("index-dir-empty-existing");
    let bundle_dir = temp.child("bundle");
    let cache_root = temp.child("cache");
    create_dir(&bundle_dir);

    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let key = derive_bundle_key(&root);
    let empty_index_path = cache_root.join(INDEX_CACHE_SUBDIR).join(&key);
    create_dir(&empty_index_path);

    let index_dir = IndexDirectory::new_in(&cache_root, &root).expect("new_in succeeds");
    assert_eq!(index_dir.path(), empty_index_path.as_path());
    assert!(index_dir.read_metadata().expect("empty dir meta").is_none());
    assert!(index_dir.open().expect("empty dir open").is_none());
    assert!(
        index_dir
            .search("anything", 10)
            .expect("empty dir search")
            .is_none()
    );
}

#[test]
fn rejects_invalid_cache_roots_non_directories_and_bundle_root_overlaps() {
    let temp = TempDir::new("index-dir-overlaps-and-types");
    let bundle_dir = temp.child("bundle");
    populate_sample_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let bundle_before = fingerprint_tree(&bundle_dir);

    // 1. Empty, relative, and `..`-containing cache roots rejected lexically.
    for bad_cache in [
        PathBuf::from(""),
        PathBuf::from("relative/cache"),
        temp.path().join("a/../cache"),
    ] {
        let err =
            IndexDirectory::new_in(&bad_cache, &root).expect_err("invalid cache root rejected");
        assert_eq!(err.path(), Some(bad_cache.as_path()));
        assert!(!err.is_rebuildable());
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::InvalidCacheRoot,
                source: None,
                ..
            }
        ));
    }

    // 2. Cache root inside `&BundleRoot` (non-existent and existing) or equal to `&BundleRoot`
    //    rejected before creating any file or directory under `&BundleRoot`.
    let existing_inside = bundle_dir.join("assets");
    for overlapping_cache in [
        bundle_dir.clone(),
        bundle_dir.join(".cache/okfq"),
        bundle_dir.join("new-sub/cache"),
        existing_inside,
    ] {
        let err = IndexDirectory::new_in(&overlapping_cache, &root)
            .expect_err("bundle-overlapping cache root must be rejected");
        assert!(!err.is_rebuildable());
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::OverlapsBundleRoot,
                source: None,
                ..
            }
        ));
    }
    assert_eq!(
        fingerprint_tree(&bundle_dir),
        bundle_before,
        "rejected overlapping cache roots must never touch bundle_dir"
    );

    // 3. Regular file at cache_root, cache_root/index, cache_root/index/<key>, or cache ancestor
    //    returns IndexError::NotADirectory retaining the failing path.
    let file_cache = temp.child("cache-is-file");
    write_file(&file_cache, b"not a dir");
    let err = IndexDirectory::new_in(&file_cache, &root).expect_err("file cache_root rejected");
    assert!(matches!(err, IndexError::NotADirectory { .. }));
    assert_eq!(err.path(), Some(file_cache.as_path()));
    assert!(!err.is_rebuildable());

    let nested_under_file = file_cache.join("sub");
    let err = IndexDirectory::new_in(&nested_under_file, &root)
        .expect_err("cache under file ancestor rejected");
    assert!(matches!(err, IndexError::NotADirectory { .. }));
    assert!(!err.is_rebuildable());

    let cache_with_file_index = temp.child("cache-file-index");
    write_file(
        &cache_with_file_index.join(INDEX_CACHE_SUBDIR),
        b"not a dir",
    );
    let err = IndexDirectory::new_in(&cache_with_file_index, &root)
        .expect_err("file at index parent rejected");
    assert!(matches!(err, IndexError::NotADirectory { .. }));
    assert_eq!(
        err.path(),
        Some(cache_with_file_index.join(INDEX_CACHE_SUBDIR).as_path())
    );

    let cache_with_file_bundle_dir = temp.child("cache-file-bundle-key");
    let key = derive_bundle_key(&root);
    let file_at_key = cache_with_file_bundle_dir
        .join(INDEX_CACHE_SUBDIR)
        .join(&key);
    write_file(&file_at_key, b"not a dir");
    let err = IndexDirectory::new_in(&cache_with_file_bundle_dir, &root)
        .expect_err("file at per-bundle index dir rejected");
    assert!(matches!(err, IndexError::NotADirectory { .. }));
    assert_eq!(err.path(), Some(file_at_key.as_path()));

    // Verify file planted AFTER `IndexDirectory::new_in` is also caught by read_metadata/open/build.
    let cache_late_file = temp.child("cache-late-file");
    let late_dir = IndexDirectory::new_in(&cache_late_file, &root).expect("initial new_in");
    write_file(late_dir.path(), b"planted file");
    for err in [
        late_dir
            .read_metadata()
            .expect_err("read_metadata sees file"),
        late_dir.open().expect_err("open sees file"),
        late_dir.build(&[]).expect_err("build sees file"),
    ] {
        assert!(matches!(err, IndexError::NotADirectory { .. }));
        assert_eq!(err.path(), Some(late_dir.path()));
    }
}

#[cfg(unix)]
#[test]
fn unwritable_and_unreadable_cache_directories_return_typed_errors_without_panicking() {
    if !permission_bits_are_enforced() {
        return;
    }

    let temp = TempDir::new("index-dir-permissions");
    let bundle_dir = temp.child("bundle");
    populate_sample_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let bundle_before = fingerprint_tree(&bundle_dir);
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    // 1. Read-only (`0o555`) cache_root when index does not exist: read/open return Ok(None),
    //    build returns typed IndexError::Io retaining path and cause without panicking.
    {
        let ro_cache = temp.child("ro-cache");
        create_dir(&ro_cache);
        let _guard = ReadOnlyDirGuard::new(ro_cache.clone());

        let index_dir = IndexDirectory::new_in(&ro_cache, &root).expect("new_in on 0o555 succeeds");
        assert!(index_dir.read_metadata().expect("absent meta").is_none());
        assert!(
            index_dir
                .open_with_tokenizers(&tokenizers)
                .expect("absent open")
                .is_none()
        );

        let err = index_dir
            .build_with_tokenizers(&[], &tokenizers)
            .expect_err("build on unwritable cache_root must fail");
        assert!(matches!(err, IndexError::Io { .. }), "got {err:?}");
        assert_eq!(err.path(), Some(index_dir.index_root()));
        assert!(err.source().is_some());
        assert!(!err.is_rebuildable());
        assert!(
            err.to_string()
                .contains(&index_dir.index_root().display().to_string())
        );
    }

    // 2. Read-only (`0o555`) per-bundle index directory with existing index: rebuild fails with
    //    IndexError::Io without panicking and preserves the existing index.
    {
        let cache = temp.child("ro-existing-index");
        let index_dir = IndexDirectory::new_in(&cache, &root).expect("new_in");
        let docs = extract_search_documents(&load_bundle(&root).expect("load bundle"));
        index_dir
            .build_with_tokenizers(&docs, &tokenizers)
            .expect("initial build");

        let _guard = ReadOnlyDirGuard::new(index_dir.path().to_path_buf());
        let err = index_dir
            .build_with_tokenizers(&[], &tokenizers)
            .expect_err("rebuild on unwritable index dir fails");
        assert!(matches!(err, IndexError::Io { .. }), "got {err:?}");
        assert!(err.path().is_some());
        assert!(err.source().is_some());
        assert!(!err.is_rebuildable());

        // Existing index remains readable.
        let opened = index_dir
            .open_with_tokenizers(&tokenizers)
            .expect("existing index stays readable")
            .expect("index still exists");
        assert_eq!(opened.doc_count(), 2);
    }

    // 3. Unreadable/unsearchable (`0o000`) cache_root: fails with IndexError::Io rather than Ok(None).
    {
        let locked_cache = temp.child("locked-cache");
        create_dir(&locked_cache);
        let _guard = UnreadableGuard::new(locked_cache.clone(), 0o755);

        let err = IndexDirectory::new_in(&locked_cache, &root)
            .expect_err("0o000 cache_root must fail with Io");
        assert!(matches!(err, IndexError::Io { .. }), "got {err:?}");
        assert!(err.source().is_some());
        assert!(!err.is_rebuildable());
    }

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[cfg(unix)]
#[test]
fn rejects_symlink_escapes_dangling_loops_sibling_aliases_and_inner_entry_symlinks() {
    let temp = TempDir::new("index-dir-symlinks");
    let bundle_dir = temp.child("bundle");
    let outside_dir = temp.child("outside");
    populate_sample_bundle(&bundle_dir);
    write_file(&outside_dir.join("sentinel.txt"), b"must-not-be-touched");

    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let key = derive_bundle_key(&root);
    let tokenizers = SearchTokenizers::new().expect("init tokenizers");

    let bundle_before = fingerprint_tree(&bundle_dir);
    let outside_before = fingerprint_tree(&outside_dir);

    // Helper: plant a symlink AFTER `IndexDirectory::new_in` and assert read_metadata, open, and
    // build all reject it with the expected `IndexPathRejection`.
    let assert_late_symlink_rejected =
        |label: &str, target: &Path, expected_reason: IndexPathRejection, expect_source: bool| {
            let cache = temp.child(&format!("cache-late-{label}"));
            let dir = IndexDirectory::new_in(&cache, &root).expect("initial new_in before symlink");
            create_dir(dir.index_root());
            symlink(target, dir.path());

            // Pre-existing check on fresh `new_in` also rejects immediately.
            let err_new = IndexDirectory::new_in(&cache, &root)
                .expect_err("new_in must reject pre-existing symlink");
            assert!(
                matches!(
                    err_new,
                    IndexError::BoundaryViolation { reason, .. } if reason == expected_reason
                ),
                "{label} new_in: expected {expected_reason:?}, got {err_new:?}"
            );
            assert_eq!(err_new.path(), Some(dir.path()));
            assert_eq!(err_new.source().is_some(), expect_source);
            assert!(!err_new.is_rebuildable());

            for (op_name, err) in [
                (
                    "read_metadata",
                    dir.read_metadata()
                        .expect_err("read_metadata rejects symlink"),
                ),
                (
                    "open",
                    dir.open_with_tokenizers(&tokenizers)
                        .expect_err("open rejects symlink"),
                ),
                (
                    "build",
                    dir.build_with_tokenizers(&[], &tokenizers)
                        .expect_err("build rejects symlink"),
                ),
            ] {
                assert!(
                    matches!(
                        err,
                        IndexError::BoundaryViolation { reason, .. } if reason == expected_reason
                    ),
                    "{label} {op_name}: expected {expected_reason:?}, got {err:?}"
                );
                assert_eq!(err.path(), Some(dir.path()));
                assert_eq!(err.source().is_some(), expect_source);
                assert!(!err.is_rebuildable());
            }
        };

    // 1. Per-bundle index dir symlink pointing outside cache root -> EscapesCacheRoot.
    assert_late_symlink_rejected(
        "escape",
        &outside_dir,
        IndexPathRejection::EscapesCacheRoot,
        false,
    );

    // 2. Prefix-sibling escape (`cache/index-outside` shares string prefix `"index"`).
    let prefix_sibling = temp.child("cache-late-prefix/index-outside");
    create_dir(&prefix_sibling);
    assert_late_symlink_rejected(
        "prefix",
        &prefix_sibling,
        IndexPathRejection::EscapesCacheRoot,
        false,
    );

    // 3. Per-bundle index dir symlink pointing directly into `&BundleRoot` -> OverlapsBundleRoot.
    assert_late_symlink_rejected(
        "bundle",
        &bundle_dir,
        IndexPathRejection::OverlapsBundleRoot,
        false,
    );

    // 4. Per-bundle index dir symlink pointing to ancestor of `&BundleRoot` -> OverlapsBundleRoot.
    assert_late_symlink_rejected(
        "bundle-ancestor",
        temp.path(),
        IndexPathRejection::OverlapsBundleRoot,
        false,
    );

    // 5. Dangling symlink at per-bundle index dir -> UnresolvableSymlink (with source error).
    assert_late_symlink_rejected(
        "dangling",
        &temp.child("does-not-exist-target"),
        IndexPathRejection::UnresolvableSymlink,
        true,
    );

    // 6. Symlink loop at per-bundle index dir -> UnresolvableSymlink (with source error).
    {
        let cache = temp.child("cache-loop");
        let dir = IndexDirectory::new_in(&cache, &root).expect("new_in");
        create_dir(dir.index_root());
        let other = dir.index_root().join("loop-partner");
        symlink(&other, dir.path());
        symlink(dir.path(), &other);

        let err = dir
            .build_with_tokenizers(&[], &tokenizers)
            .expect_err("loop symlink rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::UnresolvableSymlink,
                source: Some(_),
                ..
            }
        ));
    }

    // 7. Symlink pointing to another bundle's sibling directory inside `cache/index` -> SymlinkNotAllowed.
    {
        let cache = temp.child("cache-sibling-alias");
        let sibling_dir = cache.join(INDEX_CACHE_SUBDIR).join("0123456789abcdef");
        write_file(&sibling_dir.join("keep.txt"), b"sibling-index-data");
        let sibling_before = fingerprint_tree(&sibling_dir);

        let dir = IndexDirectory::new_in(&cache, &root).expect("new_in");
        symlink(&sibling_dir, dir.path());

        let err = dir
            .build_with_tokenizers(&[], &tokenizers)
            .expect_err("sibling alias symlink rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::SymlinkNotAllowed,
                source: None,
                ..
            }
        ));
        assert_eq!(
            fingerprint_tree(&sibling_dir),
            sibling_before,
            "sibling index directory must not be modified"
        );
    }

    // 8. `cache/index` parent itself is a symlink escaping cache root -> EscapesCacheRoot.
    {
        let cache = temp.child("cache-index-parent-symlink");
        create_dir(&cache);
        symlink(&outside_dir, &cache.join(INDEX_CACHE_SUBDIR));

        let err = IndexDirectory::new_in(&cache, &root)
            .expect_err("symlink at cache/index parent rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                source: None,
                ..
            }
        ));
        assert_eq!(err.path(), Some(cache.join(INDEX_CACHE_SUBDIR).as_path()));
    }

    // 9. `cache_root` itself is a dangling symlink -> UnresolvableSymlink, and symlink pointing
    //    into `&BundleRoot` -> OverlapsBundleRoot.
    {
        let dangling_cache = temp.child("dangling-cache-root");
        symlink(temp.child("missing-cache-target"), &dangling_cache);
        let err = IndexDirectory::new_in(&dangling_cache, &root)
            .expect_err("dangling cache_root rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::UnresolvableSymlink,
                source: Some(_),
                ..
            }
        ));

        let bundle_link_cache = temp.child("cache-link-to-bundle");
        symlink(&bundle_dir, &bundle_link_cache);
        let err = IndexDirectory::new_in(&bundle_link_cache, &root)
            .expect_err("cache_root symlink to bundle rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::OverlapsBundleRoot,
                source: None,
                ..
            }
        ));

        // Non-existent nested cache under a symlink ancestor pointing into `&BundleRoot`.
        let nested_under_bundle_link = bundle_link_cache.join("subcache/okfq");
        let err = IndexDirectory::new_in(&nested_under_bundle_link, &root)
            .expect_err("nested cache under symlink to bundle rejected");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::OverlapsBundleRoot,
                source: None,
                ..
            }
        ));
    }

    // 10. Symlink planted INSIDE the per-bundle index directory (directly and inside a nested
    //     subdirectory) pointing outside -> rejected on read_metadata, open, and build without
    //     deleting or modifying the outside target!
    {
        let cache = temp.child("cache-inner-entry-symlink");
        let dir = IndexDirectory::new_in(&cache, &root).expect("new_in");
        dir.build_with_tokenizers(&[], &tokenizers)
            .expect("build initial index");

        let evil_entry = dir.path().join("evil-link");
        symlink(outside_dir.join("sentinel.txt"), &evil_entry);

        for err in [
            dir.read_metadata()
                .expect_err("read_metadata rejects inner symlink"),
            dir.open_with_tokenizers(&tokenizers)
                .expect_err("open rejects inner symlink"),
            dir.build_with_tokenizers(&[], &tokenizers)
                .expect_err("build rejects inner symlink"),
        ] {
            assert!(matches!(
                err,
                IndexError::BoundaryViolation {
                    reason: IndexPathRejection::EscapesCacheRoot,
                    source: None,
                    ..
                }
            ));
            assert_eq!(err.path(), Some(evil_entry.as_path()));
        }
        // Existing files inside `dir.path()` must not have been partially wiped before rejection.
        assert!(dir.path().join(INDEX_METADATA_FILENAME).is_file());
        fs::remove_file(&evil_entry).expect("remove direct inner symlink");

        // Nested subdirectory containing an escaping symlink is also rejected cleanly.
        let nested_sub = dir.path().join("nested-sub");
        create_dir(&nested_sub);
        let nested_evil = nested_sub.join("nested-escape");
        symlink(outside_dir.join("sentinel.txt"), &nested_evil);
        let err = dir
            .build_with_tokenizers(&[], &tokenizers)
            .expect_err("build rejects nested inner symlink");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                source: None,
                ..
            }
        ));
        assert_eq!(err.path(), Some(nested_evil.as_path()));

        // After removing the symlink, a harmless stray subdirectory is safely cleared on rebuild.
        fs::remove_file(&nested_evil).expect("remove nested symlink");
        write_file(&nested_sub.join("stray.txt"), b"leftover");
        dir.build_with_tokenizers(&[], &tokenizers)
            .expect("rebuild clears verified stray subdirectory");
        assert!(!nested_sub.exists());
        assert_eq!(key, dir.bundle_key());
    }

    // Neither the bundle nor the outside directory may have been touched by any rejected call.
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
    assert_eq!(fingerprint_tree(&outside_dir), outside_before);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_platform_strategy_resolves_library_caches_org_sonesuke_okfq() {
    let _lock = env_test_support::lock_env();
    let temp = TempDir::new("index-dir-macos-etcetera");
    let bundle_dir = temp.child("bundle");
    populate_sample_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let expected_key = derive_bundle_key(&root);
    let bundle_before = fingerprint_tree(&bundle_dir);

    // 1. Default macOS HOME resolution (strictly read-only: never writes to real ~/Library/Caches).
    let default_home = etcetera::home_dir().expect("macOS HOME must resolve");
    let default_dir = IndexDirectory::for_bundle(&root).expect("for_bundle resolves on macOS");
    let expected_default_cache = default_home.join("Library/Caches/org.sonesuke.okfq");
    assert_eq!(default_dir.cache_dir(), expected_default_cache.as_path());
    assert_eq!(
        default_dir.index_root(),
        expected_default_cache.join(INDEX_CACHE_SUBDIR).as_path()
    );
    assert_eq!(
        default_dir.path(),
        expected_default_cache
            .join(INDEX_CACHE_SUBDIR)
            .join(&expected_key)
            .as_path()
    );

    // 2. End-to-end build/open via `for_bundle` against an isolated temporary HOME on macOS.
    let fake_home = temp.child("fake-home");
    create_dir(&fake_home);
    let _home_guard = env_test_support::EnvGuard::set("HOME", Some(fake_home.as_os_str()));

    let isolated_dir = IndexDirectory::for_bundle(&root).expect("for_bundle with temp HOME");
    let expected_isolated_path = fake_home
        .join("Library/Caches/org.sonesuke.okfq")
        .join(INDEX_CACHE_SUBDIR)
        .join(&expected_key);
    assert_eq!(isolated_dir.path(), expected_isolated_path.as_path());
    assert!(!expected_isolated_path.exists());

    let docs = extract_search_documents(&load_bundle(&root).expect("load bundle"));
    let meta = isolated_dir
        .build(&docs)
        .expect("build under temp macOS cache");
    assert_eq!(meta.documents.len(), 2);
    assert!(
        expected_isolated_path
            .join(INDEX_METADATA_FILENAME)
            .is_file()
    );
    let hits = isolated_dir
        .search("全文検索", 5)
        .expect("search macOS cache index")
        .expect("index exists");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "concepts/search.md");
    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_platform_strategy_honors_xdg_cache_home_and_default_fallback() {
    use std::ffi::OsStr;

    let _lock = env_test_support::lock_env();
    let temp = TempDir::new("index-dir-linux-xdg");
    let bundle_dir = temp.child("bundle");
    populate_sample_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let expected_key = derive_bundle_key(&root);
    let bundle_before = fingerprint_tree(&bundle_dir);

    let fake_home = temp.child("fake-home");
    create_dir(&fake_home);
    let _home_guard = env_test_support::EnvGuard::set("HOME", Some(fake_home.as_os_str()));

    // 1. Explicit absolute `XDG_CACHE_HOME` -> `$XDG_CACHE_HOME/okfq/index/<bundle-key>`.
    let xdg_cache = temp.child("xdg-cache");
    {
        let _xdg_guard =
            env_test_support::EnvGuard::set("XDG_CACHE_HOME", Some(xdg_cache.as_os_str()));

        let dir = IndexDirectory::for_bundle(&root).expect("for_bundle honors XDG_CACHE_HOME");
        let expected_cache = xdg_cache.join("okfq");
        assert_eq!(dir.cache_dir(), expected_cache.as_path());
        assert_eq!(
            dir.index_root(),
            expected_cache.join(INDEX_CACHE_SUBDIR).as_path()
        );
        assert_eq!(
            dir.path(),
            expected_cache
                .join(INDEX_CACHE_SUBDIR)
                .join(&expected_key)
                .as_path()
        );
        assert!(!dir.path().exists());

        let docs = extract_search_documents(&load_bundle(&root).expect("load bundle"));
        let meta = dir.build(&docs).expect("build index under XDG_CACHE_HOME");
        assert_eq!(meta.documents.len(), 2);
        assert!(dir.path().join(INDEX_METADATA_FILENAME).is_file());
        let hits = dir
            .search("tables", 5)
            .expect("search XDG index")
            .expect("index exists");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "concepts/tables.md");
    }

    // 2. Unset `XDG_CACHE_HOME` -> `$HOME/.cache/okfq/index/<bundle-key>` (read-only check).
    let expected_default = fake_home
        .join(".cache/okfq")
        .join(INDEX_CACHE_SUBDIR)
        .join(&expected_key);
    {
        let _xdg_guard = env_test_support::EnvGuard::set("XDG_CACHE_HOME", None);
        let dir = IndexDirectory::for_bundle(&root).expect("for_bundle default ~/.cache");
        assert_eq!(dir.path(), expected_default.as_path());
    }

    // 3. Relative `XDG_CACHE_HOME` is ignored per XDG Base Directory Specification.
    {
        let _xdg_guard =
            env_test_support::EnvGuard::set("XDG_CACHE_HOME", Some(OsStr::new("relative/cache")));
        let dir = IndexDirectory::for_bundle(&root).expect("for_bundle ignores relative XDG");
        assert_eq!(dir.path(), expected_default.as_path());
    }

    assert_eq!(fingerprint_tree(&bundle_dir), bundle_before);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn etcetera_xdg_strategy_produces_expected_linux_cache_layout() {
    use std::ffi::OsStr;

    use etcetera::app_strategy::{AppStrategy, AppStrategyArgs, Xdg};

    let _lock = env_test_support::lock_env();
    let temp = TempDir::new("index-dir-xdg-layout");
    let bundle_dir = temp.child("bundle");
    create_dir(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("bundle validates");
    let key = derive_bundle_key(&root);

    let fake_home = temp.child("fake-home");
    create_dir(&fake_home);
    let _home_guard = env_test_support::EnvGuard::set("HOME", Some(fake_home.as_os_str()));

    let args = || AppStrategyArgs {
        top_level_domain: "org".to_owned(),
        author: "sonesuke".to_owned(),
        app_name: "okfq".to_owned(),
    };

    let custom_xdg = temp.child("custom-xdg");
    {
        let _xdg_guard =
            env_test_support::EnvGuard::set("XDG_CACHE_HOME", Some(custom_xdg.as_os_str()));
        let strategy = Xdg::new(args()).expect("Xdg strategy initializes");
        let dir = IndexDirectory::new_in(strategy.cache_dir(), &root).expect("new_in XDG cache");
        assert_eq!(
            dir.path(),
            custom_xdg
                .join("okfq")
                .join(INDEX_CACHE_SUBDIR)
                .join(&key)
                .as_path()
        );
    }

    {
        let _xdg_guard = env_test_support::EnvGuard::set("XDG_CACHE_HOME", None);
        let strategy = Xdg::new(args()).expect("Xdg default strategy initializes");
        let dir =
            IndexDirectory::new_in(strategy.cache_dir(), &root).expect("new_in default XDG cache");
        assert_eq!(
            dir.path(),
            fake_home
                .join(".cache/okfq")
                .join(INDEX_CACHE_SUBDIR)
                .join(&key)
                .as_path()
        );
    }

    {
        let _xdg_guard =
            env_test_support::EnvGuard::set("XDG_CACHE_HOME", Some(OsStr::new("relative/path")));
        let strategy = Xdg::new(args()).expect("Xdg strategy ignores relative XDG_CACHE_HOME");
        assert_eq!(strategy.cache_dir(), fake_home.join(".cache/okfq"));
    }
}

#[test]
fn cache_dir_unavailable_and_path_rejection_errors_expose_display_path_and_source() {
    let unavailable = IndexError::CacheDirUnavailable {
        source: etcetera::HomeDirError,
    };
    assert!(unavailable.path().is_none());
    assert!(!unavailable.is_rebuildable());
    assert!(unavailable.source().is_some());
    assert!(unavailable.to_string().contains("cache directory"));

    let rejections = [
        IndexPathRejection::InvalidCacheRoot,
        IndexPathRejection::EscapesCacheRoot,
        IndexPathRejection::SymlinkNotAllowed,
        IndexPathRejection::UnresolvableSymlink,
        IndexPathRejection::OverlapsBundleRoot,
    ];
    for reason in rejections {
        assert!(!reason.to_string().is_empty());
        let err = IndexError::BoundaryViolation {
            path: PathBuf::from("/tmp/example-index"),
            reason,
            source: None,
        };
        assert_eq!(err.path(), Some(Path::new("/tmp/example-index")));
        assert!(!err.is_rebuildable());
        assert!(err.source().is_none());
        let rendered = err.to_string();
        assert!(rendered.contains("/tmp/example-index"));
        assert!(rendered.contains(&reason.to_string()));
    }
}

#[test]
fn index_cache_list_and_prune_respect_symlink_boundaries_and_preserve_bundles_and_kept_indexes() {
    let temp = TempDir::new("index-cache-list-prune-boundary");
    let cache_root = temp.child("cache");
    let bundle_z = temp.child("z-bundle");
    let bundle_a = temp.child("a-bundle");
    let bundle_file = temp.child("becomes-file");
    populate_sample_bundle(&bundle_a);
    write_file(
        &bundle_z.join("only.md"),
        "---\ntype: Concept\ntitle: Zeta\n---\n\nZeta content.\n",
    );
    write_file(
        &bundle_file.join("one.md"),
        "---\ntype: Concept\ntitle: Transient\n---\n\nTransient content.\n",
    );

    // 1. Empty cache: read-only, creates no directories.
    let cache = IndexCache::new_in(&cache_root).expect("cache resolves");
    assert!(cache.list_indexes().expect("empty list").is_empty());
    let empty_prune = cache.prune_indexes().expect("empty prune");
    assert!(empty_prune.pruned.is_empty());
    assert!(empty_prune.kept.is_empty());
    assert!(!cache_root.exists());

    // 2. Build three indexes with deterministic timestamps and verify persisted v2 metadata.
    let root_a = BundleRoot::new(&bundle_a).expect("root_a");
    let root_z = BundleRoot::new(&bundle_z).expect("root_z");
    let root_f = BundleRoot::new(&bundle_file).expect("root_f");
    let dir_a = IndexDirectory::new_in(&cache_root, &root_a).expect("dir_a");
    let dir_z = IndexDirectory::new_in(&cache_root, &root_z).expect("dir_z");
    let dir_f = IndexDirectory::new_in(&cache_root, &root_f).expect("dir_f");

    let docs_a = extract_search_documents(&load_bundle(&root_a).expect("load a"));
    let docs_z = extract_search_documents(&load_bundle(&root_z).expect("load z"));
    let docs_f = extract_search_documents(&load_bundle(&root_f).expect("load f"));
    let ts_a = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 12, 0, 0).expect("ts_a");
    let ts_z = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 13, 0, 0).expect("ts_z");
    let ts_f = UtcTimestamp::from_utc_ymd_hms(2026, 12, 13, 14, 0, 0).expect("ts_f");

    let meta_z = dir_z.build_at(&docs_z, ts_z).expect("build z");
    let meta_a = dir_a.build_at(&docs_a, ts_a).expect("build a");
    let meta_f = dir_f.build_at(&docs_f, ts_f).expect("build f");
    assert_eq!(meta_a.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(
        meta_a.bundle_path.as_deref(),
        Some(root_a.canonical_path().to_string_lossy().as_ref())
    );
    assert_eq!(meta_a.built_at.as_deref(), Some("2026-12-13T12:00:00Z"));
    assert!(
        meta_z
            .built_at
            .as_deref()
            .is_some_and(is_utc_rfc3339_seconds)
    );
    assert!(
        meta_f
            .built_at
            .as_deref()
            .is_some_and(is_utc_rfc3339_seconds)
    );

    // 3. Add a stray file and (on Unix) a symlinked `index/<key>` pointing outside the cache.
    write_file(&cache.index_root().join(".DS_Store"), "finder noise\n");
    let external_target = temp.child("external-do-not-delete");
    write_file(&external_target.join("sentinel.txt"), "precious\n");
    let external_before = fingerprint_tree(&external_target);

    #[cfg(unix)]
    let symlink_entry = {
        let link = cache.index_root().join("deadbeefdeadbeef");
        symlink(&external_target, &link);
        link
    };

    // Listing sorts by canonical bundle path (`a-bundle`, `becomes-file`, `z-bundle`) and skips
    // `.DS_Store` and the symlinked `index/<key>` entry.
    let listed = cache.list_indexes().expect("list succeeds");
    assert_eq!(
        listed,
        vec![
            CachedIndexEntry {
                bundle: Some(root_a.canonical_path().to_string_lossy().into_owned()),
                bundle_key: dir_a.bundle_key().to_owned(),
                built_at: Some("2026-12-13T12:00:00Z".to_owned()),
                concepts: Some(2),
            },
            CachedIndexEntry {
                bundle: Some(root_f.canonical_path().to_string_lossy().into_owned()),
                bundle_key: dir_f.bundle_key().to_owned(),
                built_at: Some("2026-12-13T14:00:00Z".to_owned()),
                concepts: Some(1),
            },
            CachedIndexEntry {
                bundle: Some(root_z.canonical_path().to_string_lossy().into_owned()),
                bundle_key: dir_z.bundle_key().to_owned(),
                built_at: Some("2026-12-13T13:00:00Z".to_owned()),
                concepts: Some(1),
            },
        ]
    );

    // 4. Delete `bundle_z`, replace `bundle_file` with a regular file, snapshot `bundle_a` and
    //    its index directory, then prune.
    fs::remove_dir_all(&bundle_z).expect("remove bundle_z");
    fs::remove_dir_all(&bundle_file).expect("remove bundle_file");
    write_file(&bundle_file, "now a regular file\n");

    let bundle_a_before = fingerprint_tree(&bundle_a);
    let kept_index_before = fingerprint_tree(dir_a.path());

    let report = cache.prune_indexes().expect("prune succeeds");
    assert_eq!(report.kept.len(), 1);
    assert_eq!(report.kept[0].bundle_key, dir_a.bundle_key());
    assert_eq!(report.pruned.len(), 2);
    assert_eq!(report.pruned[0].bundle_key, dir_f.bundle_key());
    assert_eq!(report.pruned[1].bundle_key, dir_z.bundle_key());

    assert!(!dir_z.path().exists());
    assert!(!dir_f.path().exists());
    assert!(dir_a.path().is_dir());
    assert_eq!(fingerprint_tree(&bundle_a), bundle_a_before);
    assert_eq!(fingerprint_tree(dir_a.path()), kept_index_before);
    assert_eq!(fingerprint_tree(&external_target), external_before);
    #[cfg(unix)]
    assert!(
        fs::symlink_metadata(&symlink_entry)
            .expect("skipped symlink remains intact")
            .file_type()
            .is_symlink()
    );

    // 5. Internal symlink inside a real index directory is rejected before any deletions occur.
    #[cfg(unix)]
    {
        let evil_dir = cache.index_root().join("badinternal00000");
        create_dir(&evil_dir);
        symlink(&external_target, &evil_dir.join("escape"));

        let list_err = cache
            .list_indexes()
            .expect_err("internal symlink rejected on list");
        assert!(matches!(
            list_err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                ..
            }
        ));
        let prune_err = cache
            .prune_indexes()
            .expect_err("internal symlink rejected on prune");
        assert!(matches!(
            prune_err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                ..
            }
        ));
        assert_eq!(fingerprint_tree(&external_target), external_before);
        assert_eq!(fingerprint_tree(dir_a.path()), kept_index_before);

        // Clean up the evil entry and verify non-directory / symlinked `<cache>/index` rejection.
        fs::remove_file(evil_dir.join("escape")).expect("remove link");
        fs::remove_dir(&evil_dir).expect("remove evil_dir");

        let link_cache_root = temp.child("symlink-index-root-cache");
        create_dir(&link_cache_root);
        symlink(&external_target, &link_cache_root.join(INDEX_CACHE_SUBDIR));
        let link_err =
            IndexCache::new_in(&link_cache_root).expect_err("symlinked index root rejected");
        assert!(matches!(
            link_err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                ..
            }
        ));
    }

    let file_cache_root = temp.child("file-index-root-cache");
    write_file(&file_cache_root.join(INDEX_CACHE_SUBDIR), "not a dir\n");
    let file_err = IndexCache::new_in(&file_cache_root).expect_err("file index root rejected");
    assert!(matches!(file_err, IndexError::NotADirectory { .. }));
}

#[test]
fn index_directory_rebuilds_legacy_v1_schema_metadata_and_persists_v2_fields() {
    let temp = TempDir::new("index-dir-legacy-v1");
    let bundle_dir = temp.child("bundle");
    let cache_root = temp.child("cache");
    populate_sample_bundle(&bundle_dir);
    let root = BundleRoot::new(&bundle_dir).expect("root validates");
    let docs = extract_search_documents(&load_bundle(&root).expect("load bundle"));
    let index_dir = IndexDirectory::new_in(&cache_root, &root).expect("index dir resolves");

    let initial = index_dir.build(&docs).expect("build v2");
    assert_eq!(initial.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(INDEX_SCHEMA_VERSION, 2);

    // Overwrite metadata with authentic schema_version 1 JSON (no `bundle_path` or `built_at`).
    let mut v1_docs_json = Vec::new();
    for doc in &docs {
        let mut entry = serde_json::Map::new();
        entry.insert(
            "path".to_owned(),
            serde_json::Value::String(doc.path.clone()),
        );
        entry.insert("modified_time".to_owned(), serde_json::Value::Null);
        entry.insert(
            "content_hash".to_owned(),
            serde_json::Value::String(doc.content_hash.clone()),
        );
        v1_docs_json.push(serde_json::Value::Object(entry));
    }
    let v1_json = serde_json::json!({
        "schema_version": 1,
        "tokenizer_signature": CURRENT_TOKENIZER_SIGNATURE,
        "documents": v1_docs_json,
    })
    .to_string();
    write_file(
        &index_dir.path().join(INDEX_METADATA_FILENAME),
        format!("{v1_json}\n"),
    );

    let parsed_v1 = index_dir
        .read_metadata()
        .expect("v1 metadata parses")
        .expect("v1 metadata present");
    assert_eq!(parsed_v1.schema_version, 1);
    assert_eq!(
        compare_freshness(&parsed_v1, &docs),
        IndexFreshness::Stale(StaleReason::SchemaVersionMismatch {
            expected: INDEX_SCHEMA_VERSION,
            found: 1,
        })
    );

    let (rebuilt_meta, sync_state) = index_dir.sync(&docs, false).expect("sync rebuilds v1");
    assert_eq!(sync_state, IndexState::Rebuilt);
    assert_eq!(rebuilt_meta.schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(
        rebuilt_meta.bundle_path.as_deref(),
        Some(root.canonical_path().to_string_lossy().as_ref())
    );
    assert!(
        rebuilt_meta
            .built_at
            .as_deref()
            .is_some_and(is_utc_rfc3339_seconds)
    );

    // Also verify `open_or_build` automatically upgrades a v1 index.
    write_file(
        &index_dir.path().join(INDEX_METADATA_FILENAME),
        format!("{v1_json}\n"),
    );
    let (opened, search_state) = index_dir
        .open_or_build(&docs)
        .expect("open_or_build rebuilds v1");
    assert_eq!(search_state, IndexState::Rebuilt);
    assert_eq!(opened.metadata().schema_version, INDEX_SCHEMA_VERSION);
    assert_eq!(
        opened.metadata().bundle_path.as_deref(),
        Some(root.canonical_path().to_string_lossy().as_ref())
    );
}

#[test]
fn index_directory_remove_deletes_only_target_index_and_respects_boundaries() {
    let temp = TempDir::new("index-dir-remove");
    let cache_root = temp.child("cache");
    let bundle_a = temp.child("bundle-a");
    let bundle_b = temp.child("bundle-b");
    populate_sample_bundle(&bundle_a);
    write_file(
        &bundle_b.join("only.md"),
        "---\ntype: Concept\ntitle: Sibling\n---\n\nSibling content.\n",
    );

    let root_a = BundleRoot::new(&bundle_a).expect("root_a");
    let root_b = BundleRoot::new(&bundle_b).expect("root_b");
    let dir_a = IndexDirectory::new_in(&cache_root, &root_a).expect("dir_a");
    let dir_b = IndexDirectory::new_in(&cache_root, &root_b).expect("dir_b");

    // 1. Removing when no cache or index exists returns Ok(false) and creates no directories.
    assert!(!dir_a.remove().expect("remove absent succeeds"));
    assert!(!cache_root.exists());

    // 2. Build both indexes, then remove only `dir_a`; `bundle_a`, `bundle_b`, and `dir_b` stay intact.
    let docs_a = extract_search_documents(&load_bundle(&root_a).expect("load a"));
    let docs_b = extract_search_documents(&load_bundle(&root_b).expect("load b"));
    dir_a.build(&docs_a).expect("build a");
    dir_b.build(&docs_b).expect("build b");

    let bundle_a_fp = fingerprint_tree(&bundle_a);
    let bundle_b_fp = fingerprint_tree(&bundle_b);
    let dir_b_fp = fingerprint_tree(dir_b.path());

    assert!(dir_a.remove().expect("remove existing returns true"));
    assert!(!dir_a.path().exists());
    assert!(dir_b.path().is_dir());
    assert_eq!(fingerprint_tree(&bundle_a), bundle_a_fp);
    assert_eq!(fingerprint_tree(&bundle_b), bundle_b_fp);
    assert_eq!(fingerprint_tree(dir_b.path()), dir_b_fp);

    // 3. Second remove is idempotent.
    assert!(!dir_a.remove().expect("second remove returns false"));

    // 4. Internal symlink inside the target index directory is rejected before any deletions.
    #[cfg(unix)]
    {
        dir_a.build(&docs_a).expect("rebuild a");
        let external = temp.child("external-do-not-delete");
        write_file(&external.join("keep.txt"), "intact\n");
        let external_fp = fingerprint_tree(&external);
        symlink(&external, &dir_a.path().join("escape"));

        let err = dir_a
            .remove()
            .expect_err("internal symlink rejected on remove");
        assert!(matches!(
            err,
            IndexError::BoundaryViolation {
                reason: IndexPathRejection::EscapesCacheRoot,
                ..
            }
        ));
        assert!(dir_a.path().join(INDEX_METADATA_FILENAME).is_file());
        assert_eq!(fingerprint_tree(&external), external_fp);
        assert_eq!(fingerprint_tree(&bundle_a), bundle_a_fp);
    }
}
