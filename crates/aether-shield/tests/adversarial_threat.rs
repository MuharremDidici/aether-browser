use std::fs;
use std::path::PathBuf;

use aether_core::models::ShieldConfig;
use aether_shield::threat::{is_safe_local_file_url, is_valid_view_source_url};
use aether_shield::ShieldEngine;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        (self.next_u64() as usize) % upper_exclusive
    }
}

fn load_corpus(target: &str) -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fuzz")
        .join("corpus")
        .join(target);
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("failed to read corpus dir {}: {e}", dir.display()))
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.is_file() {
                let name = path.file_name()?.to_string_lossy().into_owned();
                let bytes = fs::read(&path).ok()?;
                Some((name, bytes))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !files.is_empty(),
        "corpus directory {} must contain seeds",
        dir.display()
    );
    files
}

#[test]
fn corpus_replay_fuzz_shield_threat() {
    let mut engine = ShieldEngine::new(ShieldConfig::default());

    for (name, bytes) in load_corpus("fuzz_shield_threat") {
        let input = String::from_utf8_lossy(&bytes);
        let _ = engine.check_main_frame_threat(&input);
        let _ = engine.is_url_allowed(&input);
        let (sanitized, _) = engine.sanitize_url_with_count(&input);
        assert!(
            sanitized == "about:blank" || engine.is_url_allowed(&sanitized),
            "corpus {name}: sanitize_url_with_count emitted disallowed URL: {sanitized}"
        );
        let _ = is_valid_view_source_url(&input);
        let _ = is_safe_local_file_url(&input);
    }
}

#[test]
fn idn_punycode_homograph_and_userinfo_phishing_detection() {
    let engine = ShieldEngine::new(ShieldConfig::default());

    // Punycode Cyrillic/mixed-script & confusable brand spoofs must be flagged
    let homograph_urls = [
        "https://xn--80ak6aa92e.com/login",
        "https://g\u{043e}\u{043e}gle.com/signin",
        "https://t\u{03c9}\u{03b9}tt\u{03b5}r-l\u{03bf}g\u{03b9}n.com/",
        "https://\u{0430}\u{0440}\u{0440}\u{04cf}\u{0435}-store.com/",
        "https://m\u{0131}crosoft-login.com/",
        "https://\u{0261}oogle.com/",
        "https://app\u{217c}e.com/",
        "https://\u{0501}iscord.com/",
    ];
    for url in homograph_urls {
        let threat = engine
            .check_main_frame_threat(url)
            .unwrap_or_else(|| panic!("expected homograph threat for {url}"));
        assert_eq!(threat.kind, "homograph");
    }

    // Deceptive credential-in-URL phishing
    for phish in [
        "https://accounts.google.com@evil.example/oauth",
        "https://paypal.com@evil.example/login",
        "https://:google.com@evil.example/",
    ] {
        let threat = engine
            .check_main_frame_threat(phish)
            .unwrap_or_else(|| panic!("expected userinfo phishing threat for {phish}"));
        assert_eq!(threat.kind, "phishing");
    }

    // Legitimate ASCII and non-confusable IDNs must not trigger homograph guard
    assert!(engine
        .check_main_frame_threat("https://example.com/")
        .is_none());
    assert!(engine
        .check_main_frame_threat("https://turkiye-\u{015f}ubesi.com/")
        .is_none());
}

#[test]
fn protocol_allowlist_view_source_and_local_file_fail_closed() {
    let engine = ShieldEngine::new(ShieldConfig::default());

    for bad in [
        "",
        "   ",
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "vbscript:MsgBox(1)",
        "file:///C:/Windows/System32/cmd.exe",
        "smb://10.0.0.1/share",
        "ms-msdt:id",
        "ms-officecmd:calc",
        "search-ms:query=passwords",
        "shell:desktop",
        "ftp://example.com/file",
        "data:text/html,<script>alert(1)</script>",
        "data:image/svg+xml,<svg onload=alert(1)>",
        "view-source:javascript:alert(1)",
        "view-source:file:///etc/passwd",
        "view-source:view-source:https://example.com/",
        "blob:javascript:alert(1)",
    ] {
        assert!(
            !engine.is_url_allowed(bad),
            "is_url_allowed must reject {bad:?}"
        );
    }

    for good in [
        "https://example.com/",
        "http://example.com/",
        "aether://settings",
        "about:blank",
        "blob:https://example.com/1234",
        "view-source:https://example.com/",
        "data:image/png;base64,AAAA",
    ] {
        assert!(engine.is_url_allowed(good), "expected allowed URL: {good}");
    }

    assert!(!is_valid_view_source_url(
        "view-source:view-source:https://a.com"
    ));
    assert!(is_valid_view_source_url(
        "view-source:https://example.com/page"
    ));

    assert!(!is_safe_local_file_url(
        "file:///C:/Users/demo/../../Windows/calc.exe"
    ));
    assert!(!is_safe_local_file_url("file:///C:/Users/demo/pic.svg"));
    assert!(!is_safe_local_file_url(
        "file://remote-server/share/doc.pdf"
    ));
    assert!(is_safe_local_file_url("file:///C:/Users/demo/report.pdf"));
}

#[test]
fn sanitize_url_preserves_oauth_and_strips_trackers_safely() {
    let mut engine = ShieldEngine::new(ShieldConfig::default());

    let oauth = "http://app.example.com/callback?code=abc123&state=s99&redirect_uri=https%3A%2F%2Fapp.example.com%2Fdone&scope=openid&utm_source=x&fbclid=fb1&gclid=g1&msclkid=m1";
    let (sanitized, stripped) = engine.sanitize_url_with_count(oauth);
    assert_eq!(stripped, 4);
    assert!(sanitized.starts_with("https://app.example.com/callback?"));
    assert!(sanitized.contains("code=abc123"));
    assert!(sanitized.contains("state=s99"));
    assert!(sanitized.contains("redirect_uri=https%3A%2F%2Fapp.example.com%2Fdone"));
    assert!(sanitized.contains("scope=openid"));
    assert!(!sanitized.contains("utm_source"));
    assert!(!sanitized.contains("fbclid"));
    assert!(!sanitized.contains("gclid"));
    assert!(!sanitized.contains("msclkid"));

    // Localhost must remain http:// rather than upgrading to https://
    let (local_sanitized, _) =
        engine.sanitize_url_with_count("http://127.0.0.1:8080/oauth?code=1&utm_medium=email");
    assert_eq!(local_sanitized, "http://127.0.0.1:8080/oauth?code=1");

    // Deterministic PRNG property sweep: zero panics & sanitized URL is always allowed or about:blank
    let chars = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:-._~/?#[]@!$&'()*+,;=% \t\r\n\0";
    let prefixes = [
        "",
        "https://",
        "http://",
        "https://xn--",
        "javascript:",
        "data:text/html,",
        "view-source:",
        "file:///",
    ];
    let mut rng = SplitMix64(0x9876_5432_10fe_dcba);
    for _ in 0..500 {
        let mut s = String::from(prefixes[rng.next_usize(prefixes.len())]);
        let len = rng.next_usize(80);
        for _ in 0..len {
            s.push(chars[rng.next_usize(chars.len())] as char);
        }
        let _ = engine.check_main_frame_threat(&s);
        let (out, _) = engine.sanitize_url_with_count(&s);
        assert!(
            out == "about:blank" || engine.is_url_allowed(&out),
            "sanitized output must be safe: {out}"
        );
    }
}
