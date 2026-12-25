use adblock::lists::{FilterSet, ParseOptions};
use adblock::Engine;
use sha2::{Digest, Sha256};

use aether_core::models::ShieldConfig;

use super::compile::{compile_categorized_engines, custom_blocklist_fingerprint, ExceptionBuckets};
use super::format::{
    compute_snapshot_trailer, map_or_read_snapshot, SnapshotBacking, MAX_SNAPSHOT_BYTES,
    SNAPSHOT_MAGIC, SNAPSHOT_TRAILER_LEN,
};
use crate::scriptlets;
use crate::updater::{CategorizedRuleList, FilterCategory, FilterListStatus};
use crate::ShieldEngine;

#[test]
fn remote_community_and_custom_lists_cannot_activate_trusted_scriptlets() {
    // 1. Custom filter list (custom-*) and custom_blocklist must NOT inject trusted scriptlets
    let cfg = ShieldConfig {
        custom_blocklist: vec![
            "example.org##+js(trusted-replace-fetch-response, a, b)".to_string(),
            "example.org##+js(trusted-replace-xhr-response, a, b)".to_string(),
            "example.org##+js(trusted-set-cookie, consent, accepted)".to_string(),
        ],
        ..Default::default()
    };
    let untrusted_lists = vec![CategorizedRuleList {
        id: "custom-deadbeef01234567".to_string(),
        category: FilterCategory::Ad,
        content: concat!(
            "example.com##+js(trusted-replace-fetch-response, foo, bar)\n",
            "example.com##+js(trusted-replace-xhr-response, foo, bar)\n",
            "example.com##+js(trusted-set-cookie, evil, 1)\n",
            "example.com##+js(set-attr, div, data-x, 1)\n",
        )
        .to_string(),
        is_trusted: false,
    }];
    let untrusted_compiled = compile_categorized_engines(&cfg, &untrusted_lists);
    let res_custom = untrusted_compiled
        .content_engine
        .url_cosmetic_resources("https://example.com/page");
    assert!(
        !res_custom
            .injected_script
            .contains("aetherReplaceFetchResponse"),
        "custom list must NOT inject trusted-replace-fetch-response: {}",
        res_custom.injected_script
    );
    assert!(
        !res_custom
            .injected_script
            .contains("aetherReplaceXhrResponse"),
        "custom list must NOT inject trusted-replace-xhr-response: {}",
        res_custom.injected_script
    );
    assert!(
        !res_custom.injected_script.contains("aetherSetCookie"),
        "custom list must NOT inject trusted-set-cookie: {}",
        res_custom.injected_script
    );
    assert!(
        !res_custom.injected_script.contains("aetherSetAttr"),
        "custom list must NOT inject set-attr: {}",
        res_custom.injected_script
    );
    let res_blocklist = untrusted_compiled
        .content_engine
        .url_cosmetic_resources("https://example.org/page");
    assert!(
        !res_blocklist
            .injected_script
            .contains("aetherReplaceFetchResponse"),
        "custom_blocklist must NOT inject trusted-replace-fetch-response"
    );
    assert!(
        !res_blocklist
            .injected_script
            .contains("aetherReplaceXhrResponse"),
        "custom_blocklist must NOT inject trusted-replace-xhr-response"
    );
    assert!(
        !res_blocklist.injected_script.contains("aetherSetCookie"),
        "custom_blocklist must NOT inject trusted-set-cookie"
    );

    // 2. Unsigned remote community lists (even if `is_trusted: true` and matching
    // `COMMUNITY_FILTER_LISTS`) MUST also receive `PermissionMask::default()` and NEVER
    // execute trusted scriptlets.
    let remote_community_lists = vec![
        CategorizedRuleList {
            id: "ublock-filters".to_string(),
            category: FilterCategory::Ad,
            content: concat!(
                "example.com##+js(trusted-replace-fetch-response, foo, bar)\n",
                "example.com##+js(trusted-replace-xhr-response, baz, qux)\n",
                "example.com##+js(trusted-set-cookie, session, hijack)\n",
                "example.com##+js(set-local-storage-item, token, evil)\n",
                "example.com##+js(set-constant, harmless, true)\n",
            )
            .to_string(),
            is_trusted: true,
        },
        CategorizedRuleList {
            id: "ublock-annoyances-cookies".to_string(),
            category: FilterCategory::Annoyance,
            content: "example.com##+js(trusted-set-cookie, gdpr, 1)\n".to_string(),
            is_trusted: true,
        },
    ];
    let remote_compiled =
        compile_categorized_engines(&ShieldConfig::default(), &remote_community_lists);
    let res_remote = remote_compiled
        .content_engine
        .url_cosmetic_resources("https://example.com/page");
    assert!(!res_remote
        .injected_script
        .contains("aetherReplaceFetchResponse"));
    assert!(!res_remote
        .injected_script
        .contains("aetherReplaceXhrResponse"));
    assert!(!res_remote.injected_script.contains("aetherSetCookie"));
    assert!(!res_remote
        .injected_script
        .contains("aetherSetLocalStorageItem"));
    // Untrusted standard scriptlets (like set-constant) still work on community lists
    assert!(res_remote.injected_script.contains("aetherSetConstant"));

    // 3. Built-in embedded FilterSet compiled with `TRUSTED_SCRIPTLET_PERMISSION` CAN inject them
    let mut embedded_set = FilterSet::new(true);
    embedded_set.add_filter_list(
        "example.com##+js(trusted-replace-fetch-response, foo, bar)\nexample.com##+js(trusted-set-cookie, consent, accepted)\n".to_string(),
        ParseOptions {
            permissions: scriptlets::TRUSTED_SCRIPTLET_PERMISSION,
            ..ParseOptions::default()
        },
    );
    let mut embedded_engine = Engine::new_with_filter_set(embedded_set);
    embedded_engine.use_resources(scriptlets::standard_ubo_scriptlets());
    let res_embedded = embedded_engine.url_cosmetic_resources("https://example.com/page");
    assert!(res_embedded
        .injected_script
        .contains("aetherReplaceFetchResponse"));
    assert!(res_embedded.injected_script.contains("aetherSetCookie"));
}

#[test]
fn snapshot_trailer_binds_embedded_filter_digest_and_pkg_version() {
    let payload = b"AETHSH05sample";
    let trailer = compute_snapshot_trailer(payload, &[], &[]);
    // Without embedded_filters_fingerprint, a plain payload+config digest would differ
    let config_fp = custom_blocklist_fingerprint(&[], &[]);
    let mut legacy = Sha256::new();
    legacy.update(payload);
    legacy.update(config_fp);
    let legacy_digest: [u8; 32] = legacy.finalize().into();
    assert_ne!(trailer, legacy_digest);
}

#[test]
fn rsec21_sha256_matches_nist_test_vectors() {
    let to_hex = |bytes: [u8; 32]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    let mut empty = Sha256::new();
    empty.update(b"");
    assert_eq!(
        to_hex(empty.finalize().into()),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    let mut abc = Sha256::new();
    abc.update(b"abc");
    assert_eq!(
        to_hex(abc.finalize().into()),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn rsec21_snapshot_rejects_corrupted_truncated_trailing_stale_and_old_version() {
    assert_eq!(SNAPSHOT_MAGIC, b"AETHSH05");
    let source = ShieldEngine::new(ShieldConfig::default());
    let snapshot = source.serialize_engine_snapshot();

    // 1. Valid snapshot loads cleanly
    let mut ok_target = ShieldEngine::new_empty(ShieldConfig::default());
    assert!(ok_target.load_engine_snapshot(&snapshot).is_ok());

    // 2. Truncated snapshot rejected
    let mut target = ShieldEngine::new_empty(ShieldConfig::default());
    assert!(target
        .load_engine_snapshot(&snapshot[..snapshot.len() - 1])
        .is_err());
    assert!(target.load_engine_snapshot(&snapshot[..16]).is_err());

    // 3. Corrupted payload byte rejected
    let mut flipped_payload = snapshot.clone();
    flipped_payload[12] ^= 0xFF;
    assert!(target.load_engine_snapshot(&flipped_payload).is_err());

    // 4. Corrupted trailer byte rejected
    let mut flipped_trailer = snapshot.clone();
    let last = flipped_trailer.len() - 1;
    flipped_trailer[last] ^= 0x01;
    assert!(target.load_engine_snapshot(&flipped_trailer).is_err());

    // 5. Trailing bytes rejected (both raw append and forged trailer with trailing bytes)
    let mut raw_trailing = snapshot.clone();
    raw_trailing.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    assert!(target.load_engine_snapshot(&raw_trailing).is_err());

    let payload_len = snapshot.len() - SNAPSHOT_TRAILER_LEN;
    let mut forged_payload = snapshot[..payload_len].to_vec();
    forged_payload.extend_from_slice(&[1, 2, 3, 4]);
    let forged_trailer = compute_snapshot_trailer(&forged_payload, &[], &[]);
    forged_payload.extend_from_slice(&forged_trailer);
    assert!(target.load_engine_snapshot(&forged_payload).is_err());

    // 6. Old snapshot version rejected
    let mut old_magic = snapshot.clone();
    old_magic[..8].copy_from_slice(b"AETHSH04");
    assert!(target.load_engine_snapshot(&old_magic).is_err());

    // 7. Config-stale snapshot (different custom_blocklist) rejected
    let stale_cfg = ShieldConfig {
        custom_blocklist: vec!["||extra-custom-ad.example^".to_string()],
        ..Default::default()
    };
    let mut stale_target = ShieldEngine::new_empty(stale_cfg);
    assert!(stale_target.load_engine_snapshot(&snapshot).is_err());
}

#[test]
fn snapshot_restore_rehydrates_cached_lists_and_statuses_across_update_config() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-snap-rehydrate-{}",
        aether_core::models::now_millis()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("easylist.txt"), "||community-cached-ad.example^\n").unwrap();
    let snap_path = dir.join("shield_snapshot.bin");

    let mut source = ShieldEngine::new_empty(ShieldConfig::default());
    source.load_cached_lists(&dir);
    source.save_snapshot_to_disk(&snap_path).unwrap();

    let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
    restored.load_snapshot_from_disk(&snap_path).unwrap();
    let (_, statuses) = restored.filter_lists_status();
    let easylist_status = statuses.iter().find(|s| s.id == "easylist").unwrap();
    assert_eq!(easylist_status.rule_count, 1);

    // Updating custom_blocklist must NOT wipe the community list loaded via snapshot
    let mut next_cfg = restored.config().clone();
    next_cfg.custom_blocklist = vec!["||user-added-rule.example^".to_string()];
    restored.update_config(next_cfg);

    assert!(
        restored
            .check_request_with_frame(
                "https://community-cached-ad.example/banner.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
    assert!(
        restored
            .check_request_with_frame(
                "https://user-added-rule.example/pop.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn apply_downloaded_rules_skips_disabled_cached_lists_without_zip_misalignment() {
    let mut shield = ShieldEngine::new(ShieldConfig::default());
    let statuses = vec![
        FilterListStatus {
            id: "easylist".to_string(),
            name: "EasyList".to_string(),
            rule_count: 10,
            last_updated: 1,
            enabled: false, // disabled, but has cached rule_count > 0
            etag: None,
            last_modified: None,
        },
        FilterListStatus {
            id: "urlhaus-malware".to_string(),
            name: "URLHaus Malware Domains".to_string(),
            rule_count: 1,
            last_updated: 2,
            enabled: true,
            etag: None,
            last_modified: None,
        },
    ];
    // extra_rules contains ONLY the enabled list's rules (urlhaus-malware)
    shield.apply_downloaded_rules(vec!["||misalign-malware.example^".to_string()], statuses);

    // Must be mapped to Malware category (urlhaus-malware), NOT Ad (easylist)
    let res = shield.check_request_with_frame(
        "https://misalign-malware.example/payload.js",
        "script",
        "https://news.example/",
        None,
        false,
    );
    assert!(res.blocked);
    assert_eq!(res.category.as_deref(), Some("malware"));
}

#[test]
fn untrusted_exception_rules_do_not_bypass_tracker_or_annoyance_engines() {
    let cfg = ShieldConfig {
        custom_blocklist: vec!["@@||doubleclick.net^".to_string()],
        ..Default::default()
    };
    let untrusted_lists = vec![CategorizedRuleList {
        id: "custom-0123456789abcdef".to_string(),
        category: FilterCategory::Ad,
        content: "@@||google-analytics.com^\n".to_string(),
        is_trusted: false,
    }];
    let compiled = compile_categorized_engines(&cfg, &untrusted_lists);
    let req_trk = adblock::request::Request::new(
        "https://www.google-analytics.com/analytics.js",
        "https://news.example/",
        "script",
        "GET",
    )
    .unwrap();
    assert!(
        compiled
            .content_engine
            .check_network_request(&req_trk)
            .should_block(),
        "untrusted custom @@ exception must not disable tracker engine"
    );
}

#[test]
fn snapshot_trailer_detects_disk_list_and_metadata_changes_and_304_loads_cache() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-snap-disk-{}",
        aether_core::models::now_millis()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("easylist.txt"), "||disk-ad-v1.example^\n").unwrap();
    let snap_path = dir.join("shield_snapshot.bin");

    let mut source = ShieldEngine::new_empty(ShieldConfig::default());
    source.load_cached_lists(&dir);
    source.save_snapshot_to_disk(&snap_path).unwrap();

    // Mutating cached .txt file invalidates snapshot trailer
    std::fs::write(dir.join("easylist.txt"), "||disk-ad-v2.example^\n").unwrap();
    let mut target = ShieldEngine::new_empty(ShieldConfig::default());
    assert!(target.load_snapshot_from_disk(&snap_path).is_err());

    // Restore v1, re-save, then toggle metadata.json enabled=false -> invalidates snapshot
    std::fs::write(dir.join("easylist.txt"), "||disk-ad-v1.example^\n").unwrap();
    source.save_snapshot_to_disk(&snap_path).unwrap();
    crate::updater::set_filter_list_enabled(&dir, "easylist", false).unwrap();
    assert!(target.load_snapshot_from_disk(&snap_path).is_err());

    // Re-enable and verify 304 apply_downloaded_rules loads cached lists when cached_lists is empty
    crate::updater::set_filter_list_enabled(&dir, "easylist", true).unwrap();
    let mut fresh = ShieldEngine::new_empty(ShieldConfig::default());
    fresh.cache_dir = Some(dir.clone());
    let (_, statuses) = crate::updater::read_cached_categorized_lists(&dir);
    fresh.apply_downloaded_rules(Vec::new(), statuses);
    assert!(
        fresh
            .check_request_with_frame(
                "https://disk-ad-v1.example/ad.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn warm_boot_skips_raw_file_hashing_when_metadata_matches_and_falls_back_on_change() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-warm-boot-{}",
        aether_core::models::now_millis()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("easylist.txt"), "||warm-boot-ad.example^\n").unwrap();
    let snap_path = dir.join("shield_snapshot.bin");

    let mut source = ShieldEngine::new_empty(ShieldConfig::default());
    source.load_cached_lists(&dir);
    source.save_snapshot_to_disk(&snap_path).unwrap();

    // Warm load with matching (len, mtime) takes fast path without hashing raw .txt files
    let mut warm = ShieldEngine::new_empty(ShieldConfig::default());
    warm.load_snapshot_from_disk(&snap_path).unwrap();
    assert!(warm.last_snapshot_used_fast_boot());
    assert!(
        warm.check_request_with_frame(
            "https://warm-boot-ad.example/ad.js",
            "script",
            "https://news.example/",
            None,
            false,
        )
        .blocked
    );

    // Changing a .txt file triggers fallback full hash check and rejects the stale snapshot
    std::fs::write(
        dir.join("easylist.txt"),
        "||warm-boot-ad-changed-len.example^\n",
    )
    .unwrap();
    let mut stale = ShieldEngine::new_empty(ShieldConfig::default());
    assert!(stale.load_snapshot_from_disk(&snap_path).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shield_releases_raw_filter_lists_after_compile_and_deduplicates_exceptions() {
    // 1. Verify ExceptionBuckets deduplicates identical `@@` rules across categories
    let mut buckets = ExceptionBuckets::default();
    buckets.collect(
        FilterCategory::Ad,
        "@@||shared.example^\n@@||shared.example^\n@@||ad-only.example^\n||blocked.example^\n",
    );
    buckets.collect(
        FilterCategory::Tracker,
        "@@||shared.example^\n@@||tracker-only.example^\n",
    );
    buckets.collect(FilterCategory::Annoyance, "@@||tracker-only.example^\n");

    let for_ad = buckets.cross_category_exceptions_for(FilterCategory::Ad);
    // `shared.example` is already in Ad, and `tracker-only.example` appears in both Tracker
    // and Annoyance — it must be emitted strictly ONCE.
    assert!(!for_ad.contains("@@||shared.example^"));
    assert_eq!(for_ad.matches("@@||tracker-only.example^").count(), 1);

    // 2. Verify ShieldEngine compiles large raw list text, retains only a 32-byte fingerprint,
    // still serializes valid snapshots, and reloads from `cache_dir` cleanly when rules change.
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-mem-release-{}",
        aether_core::models::now_millis()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut big_list = String::from("||mem-release-ad.example^\n");
    for i in 0..2000 {
        big_list.push_str(&format!("||filler-ad-{i}.example^\n"));
    }
    std::fs::write(dir.join("easylist.txt"), &big_list).unwrap();
    let snap_path = dir.join("shield_snapshot.bin");

    let mut engine = ShieldEngine::new_empty(ShieldConfig::default());
    let total = engine.load_cached_lists(&dir);
    assert!(total > 2000);
    assert!(engine.has_compiled_community_lists);
    assert!(engine.compiled_lists_fp.is_some());
    assert!(
        engine
            .check_request_with_frame(
                "https://mem-release-ad.example/script.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    // Snapshot serialization succeeds using the stored 32-byte fingerprint without retained raw lists
    engine.save_snapshot_to_disk(&snap_path).unwrap();
    let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
    restored.load_snapshot_from_disk(&snap_path).unwrap();
    assert!(restored.has_compiled_community_lists);
    assert_eq!(restored.compiled_lists_fp, engine.compiled_lists_fp);

    // Editing custom_blocklist reloads cached lists transiently from disk, compiles, and releases again
    let mut next_cfg = restored.config().clone();
    next_cfg.custom_blocklist = vec!["||reloaded-custom.example^".to_string()];
    restored.update_config(next_cfg);
    assert!(restored.has_compiled_community_lists);
    assert!(
        restored
            .check_request_with_frame(
                "https://mem-release-ad.example/script.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );
    assert!(
        restored
            .check_request_with_frame(
                "https://reloaded-custom.example/pop.js",
                "script",
                "https://news.example/",
                None,
                false,
            )
            .blocked
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bounded_snapshot_load_and_small_file_rejection_work_cleanly() {
    let dir = std::env::temp_dir().join(format!(
        "aether-shield-bounded-{}",
        aether_core::models::now_millis()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let source = ShieldEngine::new(ShieldConfig::default());
    let snap_path = dir.join("full_snapshot.bin");
    source.save_snapshot_to_disk(&snap_path).unwrap();
    let file_len = std::fs::metadata(&snap_path).unwrap().len();
    assert!(file_len < MAX_SNAPSHOT_BYTES);
    let backing = map_or_read_snapshot(&snap_path).unwrap();
    assert!(
        matches!(backing, SnapshotBacking::Owned(_)),
        "expected snapshot loader to use bounded owned read (no unsafe mmap)"
    );
    drop(backing);

    let mut restored = ShieldEngine::new_empty(ShieldConfig::default());
    restored.load_snapshot_from_disk(&snap_path).unwrap();
    assert!(
        restored
            .check_request_with_frame(
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "script",
                "https://news.example.org/",
                None,
                false,
            )
            .blocked
    );

    let small_path = dir.join("small_corrupt.bin");
    std::fs::write(&small_path, b"AETHSH05tiny").unwrap();
    let small_backing = map_or_read_snapshot(&small_path).unwrap();
    assert!(matches!(small_backing, SnapshotBacking::Owned(_)));
    assert!(restored.load_snapshot_from_disk(&small_path).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn untrusted_custom_lists_strip_badfilter_and_cosmetic_exceptions() {
    let cfg = ShieldConfig {
        custom_blocklist: vec![
            "||pagead2.googlesyndication.com^$badfilter".to_string(),
            "news.example#@#.ad-banner".to_string(),
            "news.example#@$#body { display: none; }".to_string(),
            "news.example#@?#div:has(span)".to_string(),
            "@@||doubleclick.net^".to_string(),
            "||evil-custom-tracker.example^".to_string(),
        ],
        ..Default::default()
    };
    let custom_list = crate::updater::CategorizedRuleList {
        id: "custom-untrusted".to_string(),
        category: crate::updater::FilterCategory::Ad,
        content: [
            "||pagead2.googlesyndication.com/pagead/js/adsbygoogle.js$badfilter",
            "news.example#@#.ad-banner",
            "news.example#@$#.ad-banner { color: red }",
            "news.example#@?#.ad-banner:has(a)",
            "@@||pagead2.googlesyndication.com^",
            "||blocked-by-custom-list.example^",
        ]
        .join("\n"),
        is_trusted: false,
    };
    let compiled = super::compile_categorized_engines(&cfg, &[custom_list]);
    let req = adblock::request::Request::new(
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "https://news.example/",
        "script",
        "GET",
    )
    .unwrap();
    assert!(
        compiled
            .content_engine
            .check_network_request(&req)
            .should_block(),
        "untrusted $badfilter / @@ must not disable bundled EasyList rules"
    );
    let custom_req = adblock::request::Request::new(
        "https://blocked-by-custom-list.example/ad.js",
        "https://news.example/",
        "script",
        "GET",
    )
    .unwrap();
    assert!(
        compiled
            .content_engine
            .check_network_request(&custom_req)
            .should_block(),
        "legitimate blocking rules in custom lists must remain active"
    );
}
