use super::apply::resolve_apply_update_data_dir;
use super::apply::validate_staged_update_for_spawn_with;
use super::*;
use base64::Engine as _;
use std::net::SocketAddr;

#[test]
fn semver_parsing_and_comparison_handle_prefixes_and_multidigit() {
    assert_eq!(parse_semver("v2.1.0"), Some((2, 1, 0)));
    assert_eq!(parse_semver("V2.10.3-rc.1"), Some((2, 10, 3)));
    assert_eq!(parse_semver("invalid"), None);
    assert!(is_newer_version("2.1.0", "v2.1.1"));
    assert!(is_newer_version("2.1.9", "v2.1.10"));
    assert!(is_newer_version("2.1.9", "2.2.0"));
    assert!(!is_newer_version("2.1.0", "v2.1.0"));
    assert!(!is_newer_version("2.2.0", "v2.1.9"));
}

#[test]
fn allowed_release_url_restricts_to_github_https() {
    assert!(is_allowed_release_url(
        "https://api.github.com/repos/MuharremDidici/aether-browser/releases/latest"
    ));
    assert!(is_allowed_release_url(
        "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe"
    ));
    assert!(!is_allowed_release_url(
        "https://objects.githubusercontent.com/github-production-release-asset-123/test.exe"
    ));
    assert!(!is_allowed_release_url(
        "https://release-assets.githubusercontent.com/github-production-release-asset-123/test.exe"
    ));
    assert!(is_allowed_release_redirect_url(
        "https://objects.githubusercontent.com/github-production-release-asset-123/test.exe"
    ));
    assert!(is_allowed_release_redirect_url(
        "https://release-assets.githubusercontent.com/github-production-release-asset-123/test.exe"
    ));
    assert!(!is_allowed_release_redirect_url(
        "https://evil.example.com/test.exe"
    ));
    assert!(!is_allowed_release_url("http://github.com/test.exe"));
    assert!(!is_allowed_release_url("https://evil.example.com/test.exe"));
    assert!(!is_allowed_release_url(
        "https://github.com/evil/repo/releases/download/v1/x.exe"
    ));
    assert!(!is_allowed_release_url(
        "https://raw.githubusercontent.com/evil/repo/main/x.exe"
    ));
    assert!(!is_allowed_release_url(
        "https://api.github.com/repos/evil/repo/releases/latest"
    ));
}

#[test]
fn parse_sha256_sums_matches_standard_and_star_formats() {
    let sample = "\
        ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789  aether-browser-v2.1.1-windows-x64.exe\n\
        1111111111111111111111111111111111111111111111111111111111111111 *other-file.zip\n";
    assert_eq!(
        parse_sha256_sums(sample, "aether-browser-v2.1.1-windows-x64.exe").as_deref(),
        Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
    );
    assert_eq!(
        parse_sha256_sums(sample, "other-file.zip").as_deref(),
        Some("1111111111111111111111111111111111111111111111111111111111111111")
    );
    assert_eq!(parse_sha256_sums(sample, "missing.exe"), None);
}

#[test]
fn sums_manifest_contains_hash_checks_filename_and_exe_suffix() {
    let hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
    let text = format!(
        "{hash}  *./aether-browser-v2.9.0-windows-x64.exe\n\
         {}  not-an-exe.zip\n",
        "2".repeat(64)
    );
    assert!(sums_manifest_contains_hash(&text, hash, None));
    assert!(sums_manifest_contains_hash(
        &text,
        hash,
        Some("aether-browser-v2.9.0-windows-x64.exe")
    ));
    #[cfg(target_os = "windows")]
    assert!(sums_manifest_contains_hash(
        &text,
        hash,
        Some("AETHER-BROWSER-V2.9.0-WINDOWS-X64.EXE")
    ));
    assert!(!sums_manifest_contains_hash(
        &text,
        hash,
        Some("other-binary.exe")
    ));
    assert!(!sums_manifest_contains_hash(
        &text,
        &"2".repeat(64),
        Some("not-an-exe.zip")
    ));
}

#[test]
fn read_bounded_file_rejects_oversized_sidecars() {
    let tmp = std::env::temp_dir().join(format!("aether-bounded-{}", uuid::Uuid::new_v4()));
    fs::write(&tmp, vec![b'a'; 128]).unwrap();
    assert_eq!(read_bounded_file(&tmp, 128).unwrap().len(), 128);
    let err = read_bounded_file(&tmp, 127).unwrap_err();
    assert!(err.contains("exceeds maximum allowed size"));
    let _ = fs::remove_file(&tmp);
}

#[test]
fn elevated_update_fails_closed_without_crypto_verification() {
    let err = ensure_elevated_verification_satisfied(true, false, false).unwrap_err();
    assert!(err.contains("Elevated update refused"));
    ensure_elevated_verification_satisfied(true, true, false).unwrap();
    ensure_elevated_verification_satisfied(true, false, true).unwrap();
    ensure_elevated_verification_satisfied(true, true, true).unwrap();
    ensure_elevated_verification_satisfied(false, false, false).unwrap();
}

#[test]
fn known_install_paths_excludes_localappdata_when_elevated() {
    let local_exe = crate::installer::installed_exe_path();
    let elevated_paths = known_aether_install_paths(true);
    assert!(!elevated_paths.iter().any(|p| {
        p.to_string_lossy()
            .eq_ignore_ascii_case(&local_exe.to_string_lossy())
    }));
    let user_paths = known_aether_install_paths(false);
    assert!(user_paths.iter().any(|p| {
        p.to_string_lossy()
            .eq_ignore_ascii_case(&local_exe.to_string_lossy())
    }));
}

#[test]
fn parse_github_release_json_detects_available_and_ignores_drafts_or_equal() {
    let release_json = r#"{
        "tag_name": "v2.1.1",
        "name": "Aether Browser v2.1.1",
        "body": "- Auto updater support",
        "html_url": "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.1.1",
        "published_at": "2026-12-02T12:00:00Z",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "aether-browser-v2.1.1-windows-x64.exe",
                "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe",
                "size": 9956352
            },
            {
                "name": "SHA256SUMS.txt",
                "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/SHA256SUMS.txt",
                "size": 120
            }
        ]
    }"#;

    let available = parse_github_release_json("2.1.0", release_json, 1234).unwrap();
    assert_eq!(available.status, "available");
    assert_eq!(available.latest_version.as_deref(), Some("2.1.1"));
    assert_eq!(
        available.asset_name.as_deref(),
        Some("aether-browser-v2.1.1-windows-x64.exe")
    );
    assert!(available.sha256_url.is_some());
    assert_eq!(
        parse_github_release_json("2.1.1", release_json, 1234)
            .unwrap()
            .status,
        "up-to-date"
    );
    let draft_json = release_json.replace("\"draft\": false", "\"draft\": true");
    assert_eq!(
        parse_github_release_json("2.1.0", &draft_json, 1234)
            .unwrap()
            .status,
        "up-to-date"
    );
}

#[test]
fn parse_github_release_json_skips_setup_installer_exe_for_portable_update() {
    let release_json = r#"{
        "tag_name": "v2.2.0",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "aether-browser-v2.2.0-windows-x64-setup.exe",
                "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.0/aether-browser-v2.2.0-windows-x64-setup.exe",
                "size": 12000000
            },
            {
                "name": "aether-browser-v2.2.0-windows-x64.exe",
                "browser_download_url": "https://github.com/MuharremDidici/aether-browser/releases/download/v2.2.0/aether-browser-v2.2.0-windows-x64.exe",
                "size": 10000000
            }
        ]
    }"#;
    let parsed = parse_github_release_json("2.1.1", release_json, 999).unwrap();
    assert_eq!(parsed.status, "available");
    assert_eq!(
        parsed.asset_name.as_deref(),
        Some("aether-browser-v2.2.0-windows-x64.exe")
    );
}

#[test]
fn verify_staged_binary_validates_mz_header_and_sha256() {
    let tmp = std::env::temp_dir().join(format!("aether-upd-test-{}.exe", std::process::id()));
    let content = b"MZ\x90\x00test-binary-payload";
    fs::write(&tmp, content).unwrap();
    let expected = format!("{:x}", Sha256::digest(content));
    assert_eq!(verify_staged_binary(&tmp, Some(&expected)), Ok(true));
    assert_eq!(verify_staged_binary(&tmp, None), Ok(false));
    assert!(verify_staged_binary(&tmp, Some(&"0".repeat(64))).is_err());
    fs::write(&tmp, b"NOTMZ").unwrap();
    assert!(verify_staged_binary(&tmp, None).is_err());
    let _ = fs::remove_file(&tmp);
}

#[test]
fn native_apply_update_cli_args_and_post_elevation_sha256_verify() {
    let tmp_dir = std::env::temp_dir().join(format!("aether-apply-upd-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).unwrap();
    let target = tmp_dir.join("aether-browser.exe");
    let staged = tmp_dir.join("aether-browser-2.3.2.exe");
    fs::write(&target, b"MZ\x90\x00old-exe").unwrap();
    let new_bytes = b"MZ\x90\x00new-exe-payload";
    fs::write(&staged, new_bytes).unwrap();
    let good_sha = compute_binary_sha256_hex(&staged).unwrap();

    let args = ApplyUpdateArgs {
        pid: 4242,
        target_exe: target.clone(),
        staged_exe: staged.clone(),
        sha256: good_sha.clone(),
        new_version: Some("v2.3.2".into()),
        elevated: true,
        data_dir: None,
    };
    let cli = build_apply_update_cli_args(&args);
    assert_eq!(cli[0], "--apply-update");
    assert!(cli.contains(&"--elevated".to_string()));
    assert!(cli.contains(&good_sha));

    let mut bad_args = args.clone();
    bad_args.sha256 = "0".repeat(64);
    assert!(apply_staged_update_to_target(&bad_args).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"MZ\x90\x00old-exe");

    apply_staged_update_to_target(&args).unwrap();
    assert_eq!(fs::read(&target).unwrap(), new_bytes);
    assert!(!staged.exists());
    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn strict_signature_rejects_missing_or_unparseable_sha256_while_nonstrict_falls_back() {
    let valid_hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
    assert!(resolve_expected_sha256_with(
        None,
        "aether-browser-v2.1.1-windows-x64.exe",
        true,
        |_, _| Ok(valid_hash.to_string()),
    )
    .is_err());
    assert_eq!(
        resolve_expected_sha256_with(
            Some("   "),
            "aether-browser-v2.1.1-windows-x64.exe",
            false,
            |_, _| Ok(valid_hash.to_string()),
        ),
        Ok(None)
    );
    let sha_url = Some(
        "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/SHA256SUMS.txt",
    );
    assert!(resolve_expected_sha256_with(
        sha_url,
        "aether-browser-v2.1.1-windows-x64.exe",
        true,
        |_, _| Err("404 Not Found".to_string()),
    )
    .is_err());
    assert!(resolve_expected_sha256_with(
        sha_url,
        "aether-browser-v2.1.1-windows-x64.exe",
        false,
        |_, _| Err("404 Not Found".to_string()),
    )
    .unwrap_err()
    .contains("Failed fetching/parsing SHA256SUMS.txt"));
    assert_eq!(
        resolve_expected_sha256_with(
            sha_url,
            "aether-browser-v2.1.1-windows-x64.exe",
            true,
            |_, _| Ok(valid_hash.to_string()),
        ),
        Ok(Some(valid_hash.to_string()))
    );
    let mut st = AppUpdateState::idle("2.1.0");
    st.latest_version = Some("2.1.1".into());
    st.download_url = Some(
        "https://github.com/MuharremDidici/aether-browser/releases/download/v2.1.1/aether-browser-v2.1.1-windows-x64.exe"
            .into(),
    );
    st.sha256_url = None;
    assert!(download_and_verify_update(&st, true, &std::env::temp_dir(), |_, _, _| {}).is_err());
}

#[test]
fn prefer_ipv4_sorts_v4_before_v6() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let v6_a = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443);
    let v4_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 443);
    let v6_b = SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
        443,
    );
    let v4_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(140, 82, 121, 4)), 443);
    assert_eq!(
        prefer_ipv4_addrs(vec![v6_a, v4_a, v6_b, v4_b]),
        vec![v4_a, v4_b, v6_a, v6_b]
    );
}

#[test]
fn parse_latest_tag_from_redirect_location_handles_full_and_relative_urls() {
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5"
        )
        .as_deref(),
        Some("v2.2.5")
    );
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5?ref=latest#top"
        )
        .as_deref(),
        Some("v2.2.5")
    );
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "/MuharremDidici/aether-browser/releases/tag/v2.2.4"
        )
        .as_deref(),
        Some("v2.2.4")
    );
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "/MuharremDidici/aether-browser/releases/tag/2.2.5/"
        )
        .as_deref(),
        Some("2.2.5")
    );
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "https://evil.example.com/MuharremDidici/aether-browser/releases/tag/v2.2.5"
        ),
        None
    );
    assert_eq!(
        parse_latest_tag_from_redirect_location(
            "https://github.com/MuharremDidici/aether-browser/releases/latest"
        ),
        None
    );
    assert_eq!(parse_latest_tag_from_redirect_location(""), None);
}

#[test]
fn build_web_fallback_state_detects_newer_and_up_to_date() {
    let newer = build_web_fallback_state("2.2.4", "v2.2.5", 12345).unwrap();
    assert_eq!(newer.status, "available");
    assert_eq!(newer.latest_version.as_deref(), Some("2.2.5"));
    assert_eq!(
        newer.release_url.as_deref(),
        Some("https://github.com/MuharremDidici/aether-browser/releases/tag/v2.2.5")
    );
    assert_eq!(
        newer.asset_name.as_deref(),
        Some("aether-browser-v2.2.5-windows-x64.exe")
    );
    assert!(is_allowed_release_url(
        newer.release_url.as_deref().unwrap()
    ));
    assert!(is_allowed_release_url(
        newer.download_url.as_deref().unwrap()
    ));
    assert!(is_allowed_release_url(newer.sha256_url.as_deref().unwrap()));
    assert_eq!(
        build_web_fallback_state("2.2.5", "v2.2.5", 12345)
            .unwrap()
            .status,
        "up-to-date"
    );
    assert_eq!(
        build_web_fallback_state("2.2.6", "v2.2.5", 12345)
            .unwrap()
            .status,
        "up-to-date"
    );
}

#[test]
fn apply_staged_update_requires_valid_64_hex_sha256() {
    let bad = ApplyUpdateArgs {
        pid: 0,
        target_exe: PathBuf::from("aether.exe"),
        staged_exe: PathBuf::from("staged.exe"),
        sha256: "not-a-valid-sha256".to_string(),
        elevated: false,
        new_version: None,
        data_dir: None,
    };
    assert!(apply_staged_update_to_target(&bad)
        .unwrap_err()
        .contains("64-char SHA-256"));
}

#[test]
fn resolve_netloc_ipv4_first_handles_literals_localhost_and_bad_inputs() {
    assert_eq!(
        resolve_netloc_ipv4_first("140.82.121.5:443").unwrap(),
        vec!["140.82.121.5:443".parse::<SocketAddr>().unwrap()]
    );
    assert_eq!(
        resolve_netloc_ipv4_first("[::1]:8443").unwrap(),
        vec!["[::1]:8443".parse::<SocketAddr>().unwrap()]
    );
    let local = resolve_netloc_ipv4_first("localhost:8080").unwrap();
    assert!(!local.is_empty() && local[0].is_ipv4() && local[0].port() == 8080);
    assert!(resolve_netloc_ipv4_first("").is_err());
    assert!(resolve_netloc_ipv4_first("example.com").is_err());
    assert!(resolve_netloc_ipv4_first("[::1").is_err());
    assert!(resolve_host_port_ipv4_first("", 443).is_err());
}

#[test]
fn validate_native_apply_update_paths_enforces_updates_dir_and_returns_canonical_paths() {
    let tmp_dir =
        std::env::temp_dir().join(format!("aether-allowlist-test-{}", uuid::Uuid::new_v4()));
    let updates = tmp_dir.join("updates");
    let outside = tmp_dir.join("outside");
    fs::create_dir_all(&updates).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let good_staged = updates.join("aether-browser-v2.6.5.exe");
    let evil_staged = outside.join("evil.exe");
    let arbitrary_target = outside.join("aether-browser.exe");
    let bad_target = outside.join("readme.txt");
    let cur_exe = std::env::current_exe().unwrap();
    fs::write(&good_staged, b"MZ\x90\x00").unwrap();
    fs::write(&evil_staged, b"MZ\x90\x00").unwrap();
    fs::write(&arbitrary_target, b"MZ\x90\x00").unwrap();
    fs::write(&bad_target, b"not-exe").unwrap();

    let (canon_staged, canon_target) =
        validate_native_apply_update_paths(&good_staged, &cur_exe, &updates, false).unwrap();
    assert_eq!(canon_staged, good_staged.canonicalize().unwrap());
    assert_eq!(canon_target, cur_exe.canonicalize().unwrap());

    assert!(validate_native_apply_update_paths(&good_staged, &cur_exe, &updates, true).is_err());
    assert!(
        validate_native_apply_update_paths(&good_staged, &arbitrary_target, &updates, false)
            .is_err()
    );
    assert!(
        validate_native_apply_update_paths(&good_staged, &arbitrary_target, &updates, true)
            .is_err()
    );

    let known_target = outside
        .join("Program Files")
        .join("Aether Browser")
        .join("aether-browser.exe");
    fs::create_dir_all(known_target.parent().unwrap()).unwrap();
    fs::write(&known_target, b"MZ\x90\x00").unwrap();
    assert!(is_allowed_apply_target_exe(
        &known_target.canonicalize().unwrap(),
        true,
        std::slice::from_ref(&known_target),
        Some(&cur_exe),
    ));

    assert!(validate_native_apply_update_paths(&evil_staged, &cur_exe, &updates, false).is_err());
    let traversal = updates.join("..").join("outside").join("evil.exe");
    assert!(validate_native_apply_update_paths(&traversal, &cur_exe, &updates, false).is_err());
    assert!(
        validate_native_apply_update_paths(&good_staged, &bad_target, &updates, false).is_err()
    );
    assert!(validate_native_apply_update_paths(
        &good_staged,
        &outside.join("missing.exe"),
        &updates,
        false
    )
    .is_err());
    let _ = fs::remove_dir_all(&tmp_dir);
}

#[cfg(target_os = "windows")]
#[test]
fn verify_authenticode_signature_rejects_unsigned_binary_and_respects_host_signing_policy() {
    let tmp_dir = std::env::temp_dir().join(format!("aether-auth-test-{}", uuid::Uuid::new_v4()));
    let updates = updates_dir(&tmp_dir);
    fs::create_dir_all(&updates).unwrap();
    let unsigned = updates.join("aether-browser-2.6.8.exe");
    let payload = b"MZ\x90\x00unsigned-payload";
    fs::write(&unsigned, payload).unwrap();
    let sha = format!("{:x}", Sha256::digest(payload));
    let canon_staged = validate_staged_path_in_dir(&unsigned, &updates).unwrap();

    assert!(verify_authenticode_signature(&unsigned).is_err());
    assert!(should_require_authenticode(true, true));
    let signed_host_err =
        validate_staged_update_for_spawn_with(&canon_staged, Some(&sha), true, true).unwrap_err();
    assert!(signed_host_err.contains("Authenticode"));

    assert!(!should_require_authenticode(true, false));
    assert!(!should_require_authenticode(false, true));
    assert!(!should_require_authenticode(false, false));
    assert_eq!(
        validate_staged_update_for_spawn_with(&canon_staged, Some(&sha), true, false).unwrap(),
        sha
    );
    assert!(validate_staged_update_for_spawn_with(
        &canon_staged,
        Some(&"0".repeat(64)),
        true,
        false
    )
    .unwrap_err()
    .contains("SHA-256"));
    assert!(
        spawn_windows_self_updater(&unsigned, None, true, Some("2.6.8"), &tmp_dir)
            .unwrap_err()
            .contains("SHA-256")
    );

    let fp = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
    let fp_hex = "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899";
    assert!(compare_signer_thumbprints(fp_hex, fp));
    assert!(!compare_signer_thumbprints(&"0".repeat(64), fp));

    let sk = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
    let pk = sk.verifying_key().to_bytes();
    let sums = format!("{sha}  aether-browser-2.6.8.exe\n");
    let sig = ed25519_dalek::Signer::sign(&sk, sums.as_bytes()).to_bytes();
    verify_signed_sums_sidecar(
        sums.as_bytes(),
        &sig,
        &sha,
        Some("aether-browser-2.6.8.exe"),
        &pk,
        true,
    )
    .unwrap();
    assert!(verify_signed_sums_sidecar(
        sums.as_bytes(),
        &sig,
        &sha,
        Some("wrong-name.exe"),
        &pk,
        true,
    )
    .is_err());
    assert!(verify_signed_sums_sidecar(
        sums.as_bytes(),
        &sig,
        &"1".repeat(64),
        Some("aether-browser-2.6.8.exe"),
        &pk,
        true,
    )
    .is_err());
    assert!(verify_signed_sums_sidecar(
        b"tampered",
        &sig,
        &sha,
        Some("aether-browser-2.6.8.exe"),
        &pk,
        true,
    )
    .is_err());
    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn ed25519_detached_signature_hook_verifies_rfc8032_and_skips_unconfigured_key() {
    let msg = b"abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789  aether.exe\n";
    let sha_url =
        "https://github.com/MuharremDidici/aether-browser/releases/download/v2.9.0/SHA256SUMS.txt";
    assert!(!has_configured_release_signing_key(
        &RELEASE_SIGNING_ED25519_PUBLIC_KEY
    ));
    let mut fetched = false;
    verify_optional_sha256_sums_signature_with(
        sha_url,
        msg,
        &RELEASE_SIGNING_ED25519_PUBLIC_KEY,
        &Ed25519ReleaseVerifier,
        |_| {
            fetched = true;
            Err("should not fetch".into())
        },
    )
    .unwrap();
    assert!(!fetched);

    let pk1: [u8; 32] = [
        0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07,
        0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07,
        0x51, 0x1a,
    ];
    let sig1: [u8; 64] = [
        0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e, 0x82,
        0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65, 0x22, 0x49,
        0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e, 0x39, 0x70, 0x1c,
        0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24, 0x65, 0x51, 0x41, 0x43,
        0x8e, 0x7a, 0x10, 0x0b,
    ];
    verify_optional_sha256_sums_signature_with(
        sha_url,
        b"",
        &pk1,
        &Ed25519ReleaseVerifier,
        |url| {
            assert!(url.ends_with("SHA256SUMS.txt.sig"));
            Ok(sig1.to_vec())
        },
    )
    .unwrap();

    let mut minisign_bin = Vec::with_capacity(74);
    minisign_bin.extend_from_slice(b"Ed");
    minisign_bin.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    minisign_bin.extend_from_slice(&sig1);
    let minisign_txt = format!(
        "untrusted comment: aether release key\n{}\n",
        base64::engine::general_purpose::STANDARD.encode(&minisign_bin)
    );
    verify_sha256_sums_detached_sig(b"", minisign_txt.as_bytes(), &pk1).unwrap();
    assert!(verify_sha256_sums_detached_sig(b"tampered", &sig1, &pk1).is_err());

    let pk3: [u8; 32] = [
        0xfc, 0x51, 0xcd, 0x8e, 0x62, 0x18, 0xa1, 0xa3, 0x8d, 0xa4, 0x7e, 0xd0, 0x02, 0x30, 0xf0,
        0x58, 0x08, 0x16, 0xed, 0x13, 0xba, 0x33, 0x03, 0xac, 0x5d, 0xeb, 0x91, 0x15, 0x48, 0x90,
        0x80, 0x25,
    ];
    let sig3: [u8; 64] = [
        0x62, 0x91, 0xd6, 0x57, 0xde, 0xec, 0x24, 0x02, 0x48, 0x27, 0xe6, 0x9c, 0x3a, 0xbe, 0x01,
        0xa3, 0x0c, 0xe5, 0x48, 0xa2, 0x84, 0x74, 0x3a, 0x44, 0x5e, 0x36, 0x80, 0xd7, 0xdb, 0x5a,
        0xc3, 0xac, 0x18, 0xff, 0x9b, 0x53, 0x8d, 0x16, 0xf2, 0x90, 0xae, 0x67, 0xf7, 0x60, 0x98,
        0x4d, 0xc6, 0x59, 0x4a, 0x7c, 0x15, 0xe9, 0x71, 0x6e, 0xd2, 0x8d, 0xc0, 0x27, 0xbe, 0xce,
        0xea, 0x1e, 0xc4, 0x0a,
    ];
    verify_sha256_sums_detached_sig(&[0xaf, 0x82], &sig3, &pk3).unwrap();
}

#[cfg(target_os = "windows")]
#[test]
fn resolve_system_explorer_exe_returns_absolute_explorer_path() {
    let explorer = resolve_system_explorer_exe();
    assert!(explorer.is_absolute());
    assert!(explorer
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("explorer.exe")));
}

#[test]
fn elevated_apply_update_ignores_untrusted_data_dir() {
    let untrusted = PathBuf::from(r"C:\Temp\attacker-data-dir");
    let default_dir = aether_core::storage::StorageManager::default_data_dir();
    assert_eq!(
        resolve_apply_update_data_dir(true, Some(&untrusted)),
        default_dir
    );
    assert_eq!(
        resolve_apply_update_data_dir(false, Some(&untrusted)),
        untrusted
    );
    assert_eq!(resolve_apply_update_data_dir(false, None), default_dir);
}

#[test]
fn ed25519_pubkey_hex_parser_and_node_base64_sig_compat() {
    let valid_hex = " d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a \n";
    let pk = parse_ed25519_public_key_hex(valid_hex).expect("valid 64-hex key");
    assert_eq!(pk[0], 0xd7);
    assert_eq!(pk[31], 0x1a);
    assert!(parse_ed25519_public_key_hex("").is_none());
    assert!(parse_ed25519_public_key_hex("deadbeef").is_none());
    assert!(parse_ed25519_public_key_hex(&"zz".repeat(32)).is_none());
    assert_eq!(
        active_release_signing_public_key(),
        RELEASE_SIGNING_ED25519_PUBLIC_KEY
    );

    let sig1_bytes: [u8; 64] = [
        0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e, 0x82,
        0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65, 0x22, 0x49,
        0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e, 0x39, 0x70, 0x1c,
        0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24, 0x65, 0x51, 0x41, 0x43,
        0x8e, 0x7a, 0x10, 0x0b,
    ];
    let mut b64_sig = base64::engine::general_purpose::STANDARD.encode(sig1_bytes);
    b64_sig.push('\n');
    verify_sha256_sums_detached_sig(b"", b64_sig.as_bytes(), &pk).unwrap();
}

#[test]
fn ed25519_dalek_verify_strict_rejects_malleable_and_small_order_signatures() {
    let pk1: [u8; 32] = [
        0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07,
        0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07,
        0x51, 0x1a,
    ];
    let sig1: [u8; 64] = [
        0xe5, 0x56, 0x43, 0x00, 0xc3, 0x60, 0xac, 0x72, 0x90, 0x86, 0xe2, 0xcc, 0x80, 0x6e, 0x82,
        0x8a, 0x84, 0x87, 0x7f, 0x1e, 0xb8, 0xe5, 0xd9, 0x74, 0xd8, 0x73, 0xe0, 0x65, 0x22, 0x49,
        0x01, 0x55, 0x5f, 0xb8, 0x82, 0x15, 0x90, 0xa3, 0x3b, 0xac, 0xc6, 0x1e, 0x39, 0x70, 0x1c,
        0xf9, 0xb4, 0x6b, 0xd2, 0x5b, 0xf5, 0xf0, 0x59, 0x5b, 0xbe, 0x24, 0x65, 0x51, 0x41, 0x43,
        0x8e, 0x7a, 0x10, 0x0b,
    ];
    const L_BYTES_LE: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x10,
    ];
    let mut malleable_s_sig = sig1;
    let mut carry: u16 = 0;
    for i in 0..32 {
        let sum = malleable_s_sig[32 + i] as u16 + L_BYTES_LE[i] as u16 + carry;
        malleable_s_sig[32 + i] = sum as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0);
    assert!(verify_sha256_sums_detached_sig(b"", &malleable_s_sig, &pk1).is_err());

    let mut small_order_pk = [0u8; 32];
    small_order_pk[0] = 1;
    let mut small_order_sig = [0u8; 64];
    small_order_sig[0] = 1;
    assert!(verify_sha256_sums_detached_sig(b"test", &small_order_sig, &small_order_pk).is_err());

    let sha_url =
        "https://github.com/MuharremDidici/aether-browser/releases/download/v2.9.2/SHA256SUMS.txt";
    assert!(verify_sha256_sums_signature_with_policy(
        sha_url,
        b"",
        &RELEASE_SIGNING_ED25519_PUBLIC_KEY,
        true,
        &Ed25519ReleaseVerifier,
        |_| Ok(sig1.to_vec()),
    )
    .unwrap_err()
    .contains("Release signing is required"));
    assert!(verify_sha256_sums_signature_with_policy(
        sha_url,
        b"",
        &pk1,
        true,
        &Ed25519ReleaseVerifier,
        |_| Err("404 Not Found".into()),
    )
    .unwrap_err()
    .contains("404 Not Found"));
}

#[test]
fn sec16_proxy_parse_failure_fails_closed_and_redacts_userinfo() {
    assert_eq!(
        redact_url_userinfo("http://alice:supersecret@127.0.0.1:8080/path"),
        "http://***@127.0.0.1:8080/path"
    );
    assert_eq!(
        redact_url_userinfo("socks5://user:p@ss:word@proxy.local:1080"),
        "socks5://***@proxy.local:1080"
    );
    assert_eq!(
        redact_url_userinfo("https://noauth.example.com:443/x"),
        "https://noauth.example.com:443/x"
    );

    for bad_proxy in [
        "ftp://alice:supersecret@127.0.0.1:8080",
        "http://alice:supersecret@:badport",
        "socks5://alice:supersecret@127.0.0.1:99999",
        "not-a-valid-proxy-url",
    ] {
        let agent = apply_proxy_to_builder(ureq::AgentBuilder::new(), Some(bad_proxy)).build();
        let err = agent
            .get("https://api.github.com/repos/MuharremDidici/aether-browser/releases/latest")
            .call()
            .expect_err("invalid proxy MUST fail closed instead of falling back to clearnet");
        let msg = err.to_string();
        assert!(
            msg.contains("fail-closed"),
            "expected fail-closed error for '{bad_proxy}', got: {msg}"
        );
        assert!(
            !msg.contains("supersecret") && !msg.contains("alice"),
            "error leaked proxy credentials for '{bad_proxy}': {msg}"
        );
    }
}

#[test]
fn sec17_monotonic_version_floor_blocks_rollback_replay_and_filename_spoof() {
    assert_eq!(
        extract_version_from_release_filename("aether-browser-v4.6.2-windows-x64.exe"),
        Some((4, 6, 2))
    );
    assert_eq!(
        extract_version_from_release_filename("AETHER-BROWSER-4.10.0-WINDOWS-X64.EXE"),
        Some((4, 10, 0))
    );
    assert_eq!(extract_version_from_release_filename("custom.exe"), None);

    // Strictly newer version succeeds.
    assert_eq!(
        enforce_monotonic_version_floor(
            "4.6.1",
            Some("v4.6.2"),
            None,
            Some("aether-browser-v4.6.2-windows-x64.exe")
        )
        .unwrap(),
        (4, 6, 2)
    );
    // Equal (replay) and older (rollback) versions are refused.
    assert!(
        enforce_monotonic_version_floor("4.6.1", Some("4.6.1"), None, None)
            .unwrap_err()
            .contains("rollback/replay")
    );
    assert!(
        enforce_monotonic_version_floor("4.6.1", Some("4.6.0"), None, None)
            .unwrap_err()
            .contains("rollback/replay")
    );
    // Persisted high-water floor blocks rollback even if higher than running version.
    assert!(
        enforce_monotonic_version_floor("4.6.1", Some("4.6.2"), Some("4.7.0"), None)
            .unwrap_err()
            .contains("rollback/replay")
    );
    // Missing/invalid candidate version fails closed.
    assert!(enforce_monotonic_version_floor("4.6.1", None, None, None).is_err());
    assert!(enforce_monotonic_version_floor("4.6.1", Some("bogus"), None, None).is_err());
    // Spoofed CLI version disagreeing with canonical signed filename is refused.
    assert!(enforce_monotonic_version_floor(
        "4.6.1",
        Some("9.9.9"),
        None,
        Some("aether-browser-v4.0.0-windows-x64.exe")
    )
    .unwrap_err()
    .contains("does not match declared version"));

    let floor_dir = std::env::temp_dir().join(format!("aether-floor-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&floor_dir).unwrap();
    assert_eq!(read_persisted_version_floor(&floor_dir), None);
    fs::write(floor_dir.join(".version_floor"), "4.8.0\n").unwrap();
    assert_eq!(
        read_persisted_version_floor(&floor_dir).as_deref(),
        Some("4.8.0")
    );
    fs::write(floor_dir.join(".version_floor"), "not-semver").unwrap();
    assert_eq!(read_persisted_version_floor(&floor_dir), None);
    let _ = fs::remove_dir_all(&floor_dir);
}

#[test]
fn sec17_non_elevated_sidecar_policy_verifies_ed25519_when_key_configured() {
    let tmp_dir =
        std::env::temp_dir().join(format!("aether-sec17-sidecar-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).unwrap();
    let staged = tmp_dir.join("aether-browser-v4.6.2-windows-x64.exe");
    let payload = b"MZ\x90\x00test-update";
    fs::write(&staged, payload).unwrap();
    let sha = format!("{:x}", Sha256::digest(payload));

    let sk = ed25519_dalek::SigningKey::from_bytes(&[0x55; 32]);
    let pk = sk.verifying_key().to_bytes();

    // Unconfigured key + not required skips cleanly; required fails closed.
    assert!(!verify_staged_sidecar_policy(&staged, &sha, &[0u8; 32], false).unwrap());
    assert!(verify_staged_sidecar_policy(&staged, &sha, &[0u8; 32], true).is_err());

    // Configured key MUST fail closed when sidecars are missing (even non-elevated!).
    assert!(verify_staged_sidecar_policy(&staged, &sha, &pk, false).is_err());

    let (sums_path, sig_path) = sums_sidecar_paths(&staged);
    let sums = format!("{sha}  aether-browser-v4.6.2-windows-x64.exe\n");
    let sig = ed25519_dalek::Signer::sign(&sk, sums.as_bytes()).to_bytes();
    fs::write(&sums_path, sums.as_bytes()).unwrap();
    fs::write(&sig_path, sig).unwrap();
    assert!(verify_staged_sidecar_policy(&staged, &sha, &pk, false).unwrap());

    // Tampered signature must fail.
    let mut bad_sig = sig;
    bad_sig[0] ^= 0xff;
    fs::write(&sig_path, bad_sig).unwrap();
    assert!(verify_staged_sidecar_policy(&staged, &sha, &pk, false).is_err());

    let _ = fs::remove_dir_all(&tmp_dir);
}
