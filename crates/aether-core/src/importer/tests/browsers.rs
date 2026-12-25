use super::build_minimal_sqlite_fixture;
use crate::importer::chromium::join_rel_segments;
use crate::importer::firefox::{decompress_mozlz4, MOZLZ4_MAGIC};
use crate::importer::sqlite_history::WEBKIT_TO_UNIX_EPOCH_MS;
use crate::importer::sqlite_reader::SqlValue;
use crate::importer::sqlite_temp::{sidecar_path, TempDbCopy};
use crate::importer::{
    detect_browsers_in_roots, import_bookmarks_from_browser_in_roots, import_from_browser_in_roots,
    import_history_from_browser_in_roots,
};
use crate::models::{DetectedBrowser, ImportOptions};
use std::fs;
use uuid::Uuid;

#[test]
fn detects_and_imports_chromium_and_firefox_bookmarks_and_history() {
    let root = std::env::temp_dir().join(format!("aether-import-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let roaming = root.join("Roaming");

    let chrome_dir = local.join("Google/Chrome/User Data/Default");
    fs::create_dir_all(&chrome_dir).unwrap();
    let chromium_json = r#"{
        "roots": {
            "bookmark_bar": {
                "name": "Bookmarks Bar",
                "type": "folder",
                "children": [
                    { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org" },
                    {
                        "type": "folder",
                        "name": "Engineering",
                        "children": [
                            { "type": "url", "name": "Docs.rs", "url": "https://docs.rs" },
                            { "type": "url", "name": "Ignored", "url": "javascript:alert(1)" }
                        ]
                    }
                ]
            }
        }
    }"#;
    fs::write(chrome_dir.join("Bookmarks"), chromium_json).unwrap();

    // Build minimal Chromium History SQLite DB (`urls` table)
    let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
    let chrome_history_bytes = build_minimal_sqlite_fixture(
        "urls",
        "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
        vec![
            (
                1,
                vec![
                    SqlValue::Int(1),
                    SqlValue::Text("https://www.rust-lang.org/learn".into()),
                    SqlValue::Text("Learn Rust".into()),
                    SqlValue::Int(7),
                    SqlValue::Int(webkit_ts),
                ],
            ),
            (
                2,
                vec![
                    SqlValue::Int(2),
                    SqlValue::Text("chrome://settings".into()),
                    SqlValue::Text("Settings".into()),
                    SqlValue::Int(3),
                    SqlValue::Int(webkit_ts + 5000),
                ],
            ),
        ],
    );
    fs::write(chrome_dir.join("History"), chrome_history_bytes).unwrap();
    fs::write(chrome_dir.join("Login Data"), b"placeholder").unwrap();

    // Firefox profile with JSON backup + places.sqlite
    let ff_profile = roaming.join("Mozilla/Firefox/Profiles/abc.default-release");
    let ff_backups = ff_profile.join("bookmarkbackups");
    fs::create_dir_all(&ff_backups).unwrap();
    let ff_json = r#"{
        "title": "",
        "children": [
            {
                "title": "Toolbar",
                "children": [
                    { "title": "MDN", "uri": "https://developer.mozilla.org" }
                ]
            }
        ]
    }"#;
    fs::write(ff_backups.join("bookmarks-2026-01-01.json"), ff_json).unwrap();

    let pr_ts = 1_710_000_000_000_000i64;
    let ff_places_bytes = build_minimal_sqlite_fixture(
        "moz_places",
        "CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_date INTEGER)",
        vec![(
            1,
            vec![
                SqlValue::Int(1),
                SqlValue::Text("https://developer.mozilla.org/en-US/".into()),
                SqlValue::Text("MDN Web Docs".into()),
                SqlValue::Int(4),
                SqlValue::Int(pr_ts),
            ],
        )],
    );
    fs::write(ff_profile.join("places.sqlite"), ff_places_bytes).unwrap();

    let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
    assert_eq!(detected.len(), 2);
    let chrome = detected.iter().find(|b| b.id == "chrome").unwrap();
    assert!(chrome.has_bookmarks);
    assert_eq!(chrome.bookmark_count_estimate, 2);
    assert!(chrome.has_history);
    assert_eq!(chrome.history_count_estimate, 2);
    assert!(chrome.has_passwords);

    let ff = detected.iter().find(|b| b.id == "firefox").unwrap();
    assert!(ff.has_bookmarks);
    assert_eq!(ff.bookmark_count_estimate, 1);
    assert!(ff.has_history);
    assert_eq!(ff.history_count_estimate, 1);
    assert!(!ff.has_passwords);

    let chrome_bms =
        import_bookmarks_from_browser_in_roots("chrome", Some(&local), Some(&roaming)).unwrap();
    assert_eq!(chrome_bms.len(), 2);
    assert_eq!(chrome_bms[0].folder, "Bookmarks Bar");
    assert_eq!(chrome_bms[1].folder, "Engineering");

    let chrome_hist =
        import_history_from_browser_in_roots("chrome", Some(&local), Some(&roaming)).unwrap();
    assert_eq!(chrome_hist.len(), 1);
    assert_eq!(chrome_hist[0].url, "https://www.rust-lang.org/learn");
    assert_eq!(chrome_hist[0].title, "Learn Rust");
    assert_eq!(chrome_hist[0].visit_count, 7);
    assert_eq!(chrome_hist[0].last_visited_at, 1_700_000_000_000);

    let ff_hist =
        import_history_from_browser_in_roots("firefox", Some(&local), Some(&roaming)).unwrap();
    assert_eq!(ff_hist.len(), 1);
    assert_eq!(ff_hist[0].url, "https://developer.mozilla.org/en-US/");
    assert_eq!(ff_hist[0].title, "MDN Web Docs");
    assert_eq!(ff_hist[0].visit_count, 4);
    assert_eq!(ff_hist[0].last_visited_at, 1_710_000_000_000);

    let opts = ImportOptions {
        bookmarks: true,
        history: true,
        passwords: true,
        passwords_csv: Some(
            "name,url,username,password,note\nGitHub,https://github.com,alice,s3cr3t,work".into(),
        ),
    };
    let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), Some(&roaming));
    assert_eq!(bundle.bookmarks.len(), 2);
    assert_eq!(bundle.history.len(), 1);
    assert_eq!(bundle.credentials.len(), 1);
    assert!(bundle.errors.is_empty());

    let _ = fs::remove_dir_all(&root);
}

fn encode_mozlz4_uncompressed_block(plain: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + 16 + plain.len());
    out.extend_from_slice(MOZLZ4_MAGIC);
    out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    // Single literals-only LZ4 block sequence
    if plain.len() < 15 {
        out.push((plain.len() as u8) << 4);
    } else {
        out.push(15u8 << 4);
        let mut rem = plain.len() - 15;
        while rem >= 255 {
            out.push(255);
            rem -= 255;
        }
        out.push(rem as u8);
    }
    out.extend_from_slice(plain);
    out
}

#[test]
fn decompresses_mozlz4_with_matches_and_imports_firefox_jsonlz4_backups() {
    // 1. Test LZ4 match + RLE overlapping match decompression
    // Plain: "ABCD" + repeat 10x ('A','B','C','D') -> "ABCDABCDABCDAB" (14 bytes)
    let expected = b"ABCDABCDABCDAB";
    let mut compressed = Vec::new();
    compressed.extend_from_slice(MOZLZ4_MAGIC);
    compressed.extend_from_slice(&(expected.len() as u32).to_le_bytes());
    // token: 4 literals, match_len = 6 + 4 = 10
    compressed.push((4u8 << 4) | 6u8);
    compressed.extend_from_slice(b"ABCD");
    compressed.extend_from_slice(&4u16.to_le_bytes()); // offset 4 (overlapping RLE copy)
    let decoded = decompress_mozlz4(&compressed).unwrap();
    assert_eq!(decoded, expected);

    // 2. Reject invalid header
    assert!(decompress_mozlz4(b"notmozlz4").is_err());

    // 3. End-to-end Firefox bookmarkbackups/*.jsonlz4 import
    let root = std::env::temp_dir().join(format!("aether-ff-lz4-{}", Uuid::new_v4()));
    let roaming = root.join("Roaming");
    let ff_backups = roaming.join("Mozilla/Firefox/Profiles/test.default/bookmarkbackups");
    fs::create_dir_all(&ff_backups).unwrap();
    let ff_json = r#"{"title":"","children":[{"title":"Menu","children":[{"title":"Mozilla","uri":"https://www.mozilla.org"}]}]}"#;
    let lz4_bytes = encode_mozlz4_uncompressed_block(ff_json.as_bytes());
    fs::write(
        ff_backups.join("bookmarks-2026-12-06_1_abc.jsonlz4"),
        lz4_bytes,
    )
    .unwrap();

    let bms = import_bookmarks_from_browser_in_roots("firefox", None, Some(&roaming)).unwrap();
    assert_eq!(bms.len(), 1);
    assert_eq!(bms[0].title, "Mozilla");
    assert_eq!(bms[0].url, "https://www.mozilla.org");
    assert_eq!(bms[0].folder, "Menu");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn copies_locked_chromium_history_and_reports_passwords_require_csv() {
    let root = std::env::temp_dir().join(format!("aether-open-db-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let chrome_dir = local.join("Google/Chrome/User Data/Default");
    fs::create_dir_all(&chrome_dir).unwrap();

    let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
    let db_bytes = build_minimal_sqlite_fixture(
        "urls",
        "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
        vec![(
            1,
            vec![
                SqlValue::Int(1),
                SqlValue::Text("https://example.org/open-db".into()),
                SqlValue::Text("Open DB".into()),
                SqlValue::Int(2),
                SqlValue::Int(webkit_ts),
            ],
        )],
    );
    let history_path = chrome_dir.join("History");
    fs::write(&history_path, &db_bytes).unwrap();
    fs::write(sidecar_path(&history_path, "-wal"), b"empty-or-partial").unwrap();
    fs::write(sidecar_path(&history_path, "-shm"), b"shm-placeholder").unwrap();

    // Simulate Chrome holding History open with read/write share mode
    #[cfg(windows)]
    let _open_handle = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0x0000_0001 | 0x0000_0002)
            .open(&history_path)
            .unwrap()
    };
    #[cfg(not(windows))]
    let _open_handle = fs::OpenOptions::new()
        .read(true)
        .open(&history_path)
        .unwrap();

    let hist = import_history_from_browser_in_roots("chrome", Some(&local), None).unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].url, "https://example.org/open-db");

    // Requesting passwords without passwordsCsv reports clear metadata & error
    let opts = ImportOptions {
        bookmarks: false,
        history: false,
        passwords: true,
        passwords_csv: None,
    };
    let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), None);
    assert!(bundle.passwords_require_csv);
    assert!(bundle.credentials.is_empty());
    assert!(!bundle.errors.is_empty());

    drop(_open_handle);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn detects_and_imports_multi_profile_chromium_and_vivaldi() {
    let root = std::env::temp_dir().join(format!("aether-multi-prof-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let chrome_ud = local.join("Google/Chrome/User Data");
    let chrome_default = chrome_ud.join("Default");
    let chrome_p1 = chrome_ud.join("Profile 1");
    let chrome_p2 = chrome_ud.join("Profile 2");
    fs::create_dir_all(&chrome_default).unwrap();
    fs::create_dir_all(&chrome_p1).unwrap();
    fs::create_dir_all(&chrome_p2).unwrap();

    fs::write(
        chrome_ud.join("Local State"),
        r#"{"profile":{"info_cache":{"Default":{"name":"Personal"},"Profile 1":{"name":"Work"},"Guest Profile":{"name":"Guest"}}}}"#,
    )
    .unwrap();

    let bm_default = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Home","url":"https://home.example"}]}}}"#;
    let bm_work = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Work","url":"https://work.example"}]}}}"#;
    let bm_p2 = r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[{"type":"url","name":"Side","url":"https://side.example"}]}}}"#;
    fs::write(chrome_default.join("Bookmarks"), bm_default).unwrap();
    fs::write(chrome_p1.join("Bookmarks"), bm_work).unwrap();
    fs::write(chrome_p2.join("Bookmarks"), bm_p2).unwrap();

    // Vivaldi with Profile 1 only (no Default directory)
    let viv_p1 = local.join("Vivaldi/User Data/Profile 1");
    fs::create_dir_all(&viv_p1).unwrap();
    fs::write(viv_p1.join("Bookmarks"), bm_work).unwrap();

    let detected = detect_browsers_in_roots(Some(&local), None);
    let chrome_entries: Vec<&DetectedBrowser> = detected
        .iter()
        .filter(|b| b.id == "chrome" || b.id.starts_with("chrome:"))
        .collect();
    assert_eq!(chrome_entries.len(), 3);
    assert_eq!(chrome_entries[0].id, "chrome");
    assert!(chrome_entries[0].name.contains("Personal"));
    assert_eq!(chrome_entries[1].id, "chrome:Profile 1");
    assert!(chrome_entries[1].name.contains("Work"));
    assert_eq!(chrome_entries[2].id, "chrome:Profile 2");

    // Import from specific Chrome Profile 1 and fallback Vivaldi Profile 1
    let work_bms =
        import_bookmarks_from_browser_in_roots("chrome:Profile 1", Some(&local), None).unwrap();
    assert_eq!(work_bms.len(), 1);
    assert_eq!(work_bms[0].url, "https://work.example");

    let viv = detected
        .iter()
        .find(|b| b.id == "vivaldi:Profile 1")
        .unwrap();
    assert_eq!(viv.bookmark_count_estimate, 1);
    let viv_bms = import_bookmarks_from_browser_in_roots("vivaldi", Some(&local), None).unwrap();
    assert_eq!(viv_bms[0].url, "https://work.example");

    // Path traversal in profile suffix is rejected
    assert!(
        import_bookmarks_from_browser_in_roots("chrome:../Profile 1", Some(&local), None).is_err()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn imports_account_bookmarks_only_and_bak_fallbacks() {
    let root = std::env::temp_dir().join(format!("aether-account-bm-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
    fs::create_dir_all(&chrome_dir).unwrap();

    let account_json = r#"{
        "roots": {
            "bookmark_bar": {
                "name": "Bookmarks Bar",
                "type": "folder",
                "children": [
                    { "type": "url", "name": "Google", "url": "https://www.google.com" },
                    {
                        "type": "folder",
                        "name": "Cloud",
                        "children": [
                            { "type": "url", "name": "Drive", "url": "https://drive.google.com" }
                        ]
                    }
                ]
            }
        }
    }"#;
    fs::write(chrome_dir.join("AccountBookmarks"), account_json).unwrap();

    let detected = detect_browsers_in_roots(Some(&local), None);
    assert_eq!(detected.len(), 1);
    assert!(detected[0].has_bookmarks);
    assert_eq!(detected[0].bookmark_count_estimate, 2);

    let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
    assert_eq!(bms.len(), 2);
    assert_eq!(bms[0].url, "https://www.google.com");
    assert_eq!(bms[0].folder, "Bookmarks Bar");
    assert_eq!(bms[1].url, "https://drive.google.com");
    assert_eq!(bms[1].folder, "Cloud");

    // .bak fallback when primary AccountBookmarks is absent
    fs::remove_file(chrome_dir.join("AccountBookmarks")).unwrap();
    fs::write(chrome_dir.join("AccountBookmarks.bak"), account_json).unwrap();
    let detected_bak = detect_browsers_in_roots(Some(&local), None);
    assert_eq!(detected_bak[0].bookmark_count_estimate, 2);
    let bms_bak = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
    assert_eq!(bms_bak.len(), 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn merges_and_deduplicates_bookmarks_and_account_bookmarks_preserving_folders() {
    let root = std::env::temp_dir().join(format!("aether-merge-bm-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
    fs::create_dir_all(&chrome_dir).unwrap();

    let local_json = r#"{
        "roots": {
            "bookmark_bar": {
                "name": "Bookmarks Bar",
                "type": "folder",
                "children": [
                    { "type": "url", "name": "Shared", "url": "https://shared.example" },
                    { "type": "url", "name": "Local Only", "url": "https://local.example" }
                ]
            }
        }
    }"#;
    let account_json = r#"{
        "roots": {
            "bookmark_bar": {
                "name": "Bookmarks Bar",
                "type": "folder",
                "children": [
                    { "type": "url", "name": "Shared Duplicate", "url": "https://shared.example" },
                    {
                        "type": "folder",
                        "name": "Synced Folder",
                        "children": [
                            { "type": "url", "name": "Account Only", "url": "https://account.example" }
                        ]
                    }
                ]
            }
        }
    }"#;
    fs::write(chrome_dir.join("Bookmarks"), local_json).unwrap();
    fs::write(chrome_dir.join("AccountBookmarks"), account_json).unwrap();

    let detected = detect_browsers_in_roots(Some(&local), None);
    assert_eq!(detected.len(), 1);
    assert!(detected[0].has_bookmarks);
    assert_eq!(detected[0].bookmark_count_estimate, 3);

    let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
    assert_eq!(bms.len(), 3);
    assert_eq!(bms[0].url, "https://shared.example");
    assert_eq!(bms[0].folder, "Bookmarks Bar");
    assert_eq!(bms[1].url, "https://local.example");
    assert_eq!(bms[1].folder, "Bookmarks Bar");
    assert_eq!(bms[2].url, "https://account.example");
    assert_eq!(bms[2].folder, "Synced Folder");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn profile_with_history_only_and_no_bookmark_files_succeeds_cleanly() {
    let root = std::env::temp_dir().join(format!("aether-hist-only-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
    fs::create_dir_all(&chrome_dir).unwrap();

    let webkit_ts = (1_700_000_000_000i64 + WEBKIT_TO_UNIX_EPOCH_MS) * 1_000;
    let history_bytes = build_minimal_sqlite_fixture(
        "urls",
        "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
        vec![(
            1,
            vec![
                SqlValue::Int(1),
                SqlValue::Text("https://example.org/history-only".into()),
                SqlValue::Text("History Only".into()),
                SqlValue::Int(3),
                SqlValue::Int(webkit_ts),
            ],
        )],
    );
    fs::write(chrome_dir.join("History"), history_bytes).unwrap();

    let bms = import_bookmarks_from_browser_in_roots("chrome", Some(&local), None).unwrap();
    assert!(bms.is_empty());

    let opts = ImportOptions {
        bookmarks: true,
        history: true,
        passwords: false,
        passwords_csv: None,
    };
    let bundle = import_from_browser_in_roots("chrome", &opts, Some(&local), None);
    assert!(
        bundle.errors.is_empty(),
        "unexpected errors: {:?}",
        bundle.errors
    );
    assert!(bundle.bookmarks.is_empty());
    assert_eq!(bundle.history.len(), 1);
    assert_eq!(bundle.history[0].url, "https://example.org/history-only");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn path_separators_are_native_and_sqlite_temp_dir_is_cleaned_up() {
    let root = std::env::temp_dir().join(format!("aether-sep-norm-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let roaming = root.join("Roaming");
    let chrome_dir = join_rel_segments(&local, "Google/Chrome/User Data/Default");
    let ff_profile = join_rel_segments(&roaming, "Mozilla/Firefox/Profiles/test.default");
    fs::create_dir_all(&chrome_dir).unwrap();
    fs::create_dir_all(&ff_profile).unwrap();

    let history_bytes = build_minimal_sqlite_fixture(
        "urls",
        "CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER DEFAULT 0, last_visit_time INTEGER NOT NULL)",
        vec![],
    );
    let history_path = chrome_dir.join("History");
    fs::write(&history_path, &history_bytes).unwrap();
    fs::write(sidecar_path(&history_path, "-wal"), b"wal-bytes").unwrap();
    fs::write(sidecar_path(&history_path, "-shm"), b"shm-bytes").unwrap();
    fs::write(ff_profile.join("places.sqlite"), &history_bytes).unwrap();

    let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
    assert_eq!(detected.len(), 2);

    #[cfg(windows)]
    for browser in &detected {
        assert!(
            !browser.profile_path.contains('/'),
            "Windows profile_path must not contain '/': {}",
            browser.profile_path
        );
        assert!(
            browser.profile_path.contains('\\'),
            "Windows profile_path must contain '\\': {}",
            browser.profile_path
        );
    }

    // TempDbCopy uses a dedicated temp directory, skips unused `-shm`, and cleans up on Drop
    let temp_copy = TempDbCopy::copy_from(&history_path).unwrap();
    let temp_dir = temp_copy.dir.clone();
    assert!(temp_dir.is_dir());
    assert!(temp_copy.path.is_file());
    assert!(temp_copy.wal_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(!sidecar_path(&temp_copy.path, "-shm").exists());
    drop(temp_copy);
    assert!(!temp_dir.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn detects_and_imports_zen_arc_and_bitwarden_json_via_unified_api() {
    let root = std::env::temp_dir().join(format!("aether-universal-wire-{}", Uuid::new_v4()));
    let local = root.join("Local");
    let roaming = root.join("Roaming");

    let zen_prof = roaming.join("zen/Profiles/default");
    fs::create_dir_all(&zen_prof).unwrap();
    fs::write(
        zen_prof.join("bookmarks.html"),
        r#"<DL><p><DT><A HREF="https://zen-browser.app/">Zen</A></DL>"#,
    )
    .unwrap();

    let arc_dir = local.join("Arc/User Data");
    fs::create_dir_all(&arc_dir).unwrap();
    fs::write(
        arc_dir.join("StorableSidebar.json"),
        r#"{"sidebar":{"containers":[{"spaces":[{"id":"s1","title":"Work"}],"items":[{"id":"t1","data":{"tab":{"savedTitle":"Arc Doc","savedURL":"https://arc.net/"}}}]}]}}"#,
    )
    .unwrap();

    let detected = detect_browsers_in_roots(Some(&local), Some(&roaming));
    assert!(detected.iter().any(|b| b.id == "zen"));
    assert!(detected.iter().any(|b| b.id == "arc"));

    let opts = ImportOptions {
        bookmarks: true,
        history: false,
        passwords: true,
        passwords_csv: Some(
            r#"{"encrypted":false,"items":[{"name":"GH","login":{"username":"u","password":"pw","uris":[{"uri":"https://github.com"}]}}]}"#.into(),
        ),
    };
    let zen_res = import_from_browser_in_roots("zen", &opts, Some(&local), Some(&roaming));
    assert_eq!(zen_res.bookmarks.len(), 1);
    assert_eq!(zen_res.credentials.len(), 1);
    assert!(zen_res.errors.is_empty());

    let arc_res = import_from_browser_in_roots("arc", &opts, Some(&local), Some(&roaming));
    assert_eq!(arc_res.bookmarks.len(), 1);
    assert_eq!(arc_res.bookmarks[0].url, "https://arc.net/");
    assert_eq!(arc_res.credentials.len(), 1);

    let _ = fs::remove_dir_all(&root);
}
