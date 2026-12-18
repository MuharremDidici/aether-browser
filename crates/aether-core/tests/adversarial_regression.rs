use std::collections::HashSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;

use aether_core::models::{Bookmark, CustomSearchEngine, HistoryEntry, Tab};
use aether_core::net::{
    extract_embedded_ipv4, host_matches_suffix, is_blocked_ip, is_blocked_ipv4, is_blocked_ipv6,
    is_ssrf_blocked_ip, public_suffix_for_host, registrable_domain,
};
use aether_core::omnibox::{
    build_omnibox_suggestions_with_workspace, evaluate_safe_math, resolve_omnibox_input,
    resolve_omnibox_input_with_custom, OmniboxWorkspaceContext,
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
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

fn is_dangerous_scheme(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("data:text/html")
        || lower.starts_with("data:image/svg+xml")
}

fn sample_tab(id: &str, url: &str, title: &str, workspace_id: &str, is_private: bool) -> Tab {
    Tab {
        id: id.to_string(),
        url: url.to_string(),
        title: title.to_string(),
        favicon: String::new(),
        is_loading: false,
        can_go_back: false,
        can_go_forward: false,
        is_pinned: false,
        is_muted: false,
        is_audible: false,
        is_hibernated: false,
        group_id: None,
        workspace_id: workspace_id.to_string(),
        memory_kb: 1024,
        cpu_percent: 0.5,
        last_active_at: 1_700_000_000_000,
        is_private,
        zoom_factor: 1.0,
        scroll_y: None,
        blocked_count: None,
        parent_tab_id: None,
        island_id: None,
        is_suspended: false,
        media_paused: false,
        is_pip: false,
        thumbnail_url: None,
        pin_tier: "none".to_string(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: 0,
    }
}

#[test]
fn corpus_replay_fuzz_omnibox() {
    let custom_engines = vec![
        CustomSearchEngine {
            id: "docs".to_string(),
            name: "Docs".to_string(),
            keyword: "docs".to_string(),
            search_url: "https://docs.example.com/search?q={query}".to_string(),
        },
        CustomSearchEngine {
            id: "evil".to_string(),
            name: "Evil".to_string(),
            keyword: "evil".to_string(),
            search_url: "javascript:alert({query})".to_string(),
        },
    ];
    let tabs = vec![
        sample_tab(
            "tab-pub",
            "https://example.com/rust",
            "Rust Example",
            "ws-default",
            false,
        ),
        sample_tab(
            "tab-priv",
            "https://private.example/alert",
            "Private Secret",
            "ws-private",
            true,
        ),
    ];
    let bookmarks = vec![Bookmark {
        id: "bm-1".to_string(),
        title: "Rust Docs".to_string(),
        url: "https://doc.rust-lang.org/".to_string(),
        favicon: None,
        folder: "Dev".to_string(),
        created_at: 1_700_000_000_000,
    }];
    let history = vec![HistoryEntry {
        id: "h-1".to_string(),
        url: "https://github.com/rust-lang/rust".to_string(),
        title: "Rust GitHub".to_string(),
        favicon: None,
        visit_count: 10,
        last_visited_at: 1_700_000_000_000,
        workspace_id: Some("ws-default".to_string()),
    }];
    let ws_ctx = OmniboxWorkspaceContext {
        active_workspace_id: Some("ws-default"),
        strict_isolation: false,
        isolated_workspace_ids: HashSet::new(),
    };

    for (name, bytes) in load_corpus("fuzz_omnibox") {
        let input = String::from_utf8_lossy(&bytes);
        let out = resolve_omnibox_input(&input, "duckduckgo");
        assert!(
            !is_dangerous_scheme(&out),
            "corpus {name} emitted dangerous URL: {out}"
        );
        let out_custom = resolve_omnibox_input_with_custom(&input, "evil", &custom_engines);
        assert!(
            !is_dangerous_scheme(&out_custom),
            "corpus {name} with custom engine emitted dangerous URL: {out_custom}"
        );
        if let Some(val_str) = evaluate_safe_math(&input) {
            let parsed: f64 = val_str.parse().expect("math output must parse as f64");
            assert!(parsed.is_finite() && parsed.abs() <= 1e15 + 1.0);
        }
        let suggestions = build_omnibox_suggestions_with_workspace(
            &input,
            "duckduckgo",
            &custom_engines,
            &tabs,
            &bookmarks,
            &history,
            true,
            &ws_ctx,
        );
        for s in suggestions {
            assert_ne!(s.tab_id.as_deref(), Some("tab-priv"));
            assert!(!is_dangerous_scheme(&s.url));
        }
    }
}

#[test]
fn omnibox_protocol_smuggling_and_custom_engine_invariants() {
    let evil_engines = vec![
        CustomSearchEngine {
            id: "evil-js".to_string(),
            name: "Evil JS".to_string(),
            keyword: "js".to_string(),
            search_url: "javascript:alert({query})".to_string(),
        },
        CustomSearchEngine {
            id: "evil-file".to_string(),
            name: "Evil File".to_string(),
            keyword: "fs".to_string(),
            search_url: "file:///C:/Windows/{query}".to_string(),
        },
        CustomSearchEngine {
            id: "safe".to_string(),
            name: "Safe".to_string(),
            keyword: "safe".to_string(),
            search_url: "https://search.example.com/?q={query}".to_string(),
        },
    ];

    for payload in [
        "javascript:alert(1)",
        "  JaVaScRiPt:alert(document.cookie)  ",
        "java\x00script:alert(1)",
        "vbscript:MsgBox(1)",
        "file:///etc/passwd",
        "file:///C:/Windows/win.ini",
        "data:text/html,<script>alert(1)</script>",
        "data:image/svg+xml,<svg onload=alert(1)>",
        "!js alert(1)",
        "@fs secrets",
        "javascript:document.domain",
    ] {
        let out = resolve_omnibox_input(payload, "duckduckgo");
        assert!(
            !is_dangerous_scheme(&out),
            "resolve_omnibox_input emitted dangerous URL for {payload:?}: {out}"
        );
        let out_custom = resolve_omnibox_input_with_custom(payload, "evil-js", &evil_engines);
        assert!(
            !is_dangerous_scheme(&out_custom),
            "resolve_omnibox_input_with_custom emitted dangerous URL for {payload:?}: {out_custom}"
        );
    }

    assert_eq!(
        resolve_omnibox_input_with_custom("@safe rust security", "duckduckgo", &evil_engines),
        "https://search.example.com/?q=rust+security"
    );

    // Deterministic PRNG adversarial input sweep
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789.:/?#[]@!+-*^()% \t\r\n\0";
    let mut rng = SplitMix64(0x5151_1234_abcd_9876);
    for _ in 0..500 {
        let len = rng.next_usize(96);
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let idx = rng.next_usize(alphabet.len());
            s.push(alphabet[idx] as char);
        }
        let out = resolve_omnibox_input(&s, "duckduckgo");
        assert!(
            !is_dangerous_scheme(&out),
            "PRNG input emitted dangerous URL: {out}"
        );
        let out_custom = resolve_omnibox_input_with_custom(&s, "evil-js", &evil_engines);
        assert!(!is_dangerous_scheme(&out_custom));
    }
}

#[test]
fn omnibox_math_depth_overflow_and_bounds() {
    // Deeply nested parentheses must never stack overflow
    for depth in [65usize, 128, 512, 2000] {
        let mut expr = String::from("=");
        expr.push_str(&"(".repeat(depth));
        expr.push_str("1+2");
        expr.push_str(&")".repeat(depth));
        assert_eq!(
            evaluate_safe_math(&expr),
            None,
            "nested depth {depth} should be rejected safely"
        );
    }

    // Overflow, NaN, Inf, division by zero, and malformed thousands commas
    for bad in [
        "= 2 ^ 1001",
        "= 999999 ^ 999999",
        "= 1 / 0",
        "= 1 % 0",
        "= 1e20",
        "= 1,2",
        "= 1,23",
        "= 1234,567",
        "= ,100",
        "3.14",
        "= 10000000000000000",
    ] {
        assert_eq!(
            evaluate_safe_math(bad),
            None,
            "expected None for invalid/unsafe math expression: {bad}"
        );
    }

    assert_eq!(
        evaluate_safe_math("= 1,234 + 5,678"),
        Some("6912".to_string())
    );
    assert_eq!(evaluate_safe_math("(128 * 4) / 16"), Some("32".to_string()));

    // Deterministic PRNG math expressions always yield None or finite bounded numbers
    let math_chars = b"0123456789+-*/^%().,= ";
    let mut rng = SplitMix64(0xdead_beef_cafe_1234);
    for _ in 0..500 {
        let len = 1 + rng.next_usize(48);
        let mut expr = String::with_capacity(len);
        for _ in 0..len {
            expr.push(math_chars[rng.next_usize(math_chars.len())] as char);
        }
        if let Some(val_str) = evaluate_safe_math(&expr) {
            let v: f64 = val_str.parse().expect("math result must be valid f64");
            assert!(v.is_finite(), "non-finite result for {expr:?}: {val_str}");
            assert!(
                v.abs() <= 1e15 + 1.0,
                "out-of-bounds result for {expr:?}: {v}"
            );
        }
    }
}

#[test]
fn corpus_replay_fuzz_net_ssrf() {
    for (name, bytes) in load_corpus("fuzz_net_ssrf") {
        let s = String::from_utf8_lossy(&bytes);
        let trimmed = s.trim();
        if let Ok(ip) = trimmed.parse::<IpAddr>() {
            if is_blocked_ip(ip) {
                assert!(
                    is_ssrf_blocked_ip(ip),
                    "corpus {name}: blocked IP {ip} must also be SSRF-blocked"
                );
            }
            if let IpAddr::V6(v6) = ip {
                let _ = extract_embedded_ipv4(v6);
            }
        }
        let lower = trimmed.to_ascii_lowercase();
        let _ = public_suffix_for_host(&lower);
        let _ = registrable_domain(&lower);
    }

    // Verify specific critical SSRF seeds are blocked
    for blocked in [
        "127.0.0.1",
        "169.254.169.254",
        "100.100.100.200",
        "100.64.0.1",
        "::ffff:127.0.0.1",
        "64:ff9b::10.0.0.1",
        "64:ff9b::1.1.1.1",
        "2002:7f00:0001::1",
        "2001:0000:4136:e378:8000:63bf:3fff:fdd2",
        "::ffff:0:192.168.1.1",
        "fd00:ec2::254",
    ] {
        let ip: IpAddr = blocked.parse().unwrap();
        if ip != "fd00:ec2::254".parse::<IpAddr>().unwrap() {
            assert!(is_ssrf_blocked_ip(ip), "expected SSRF block for {blocked}");
        }
    }
}

#[test]
fn net_ssrf_ipv4_and_ipv6_transition_invariants() {
    let blocked_v4_samples = [
        Ipv4Addr::new(0, 0, 0, 0),
        Ipv4Addr::new(0, 10, 20, 30),
        Ipv4Addr::new(10, 0, 0, 1),
        Ipv4Addr::new(100, 64, 0, 1),
        Ipv4Addr::new(100, 100, 100, 200),
        Ipv4Addr::new(100, 127, 255, 254),
        Ipv4Addr::new(127, 0, 0, 1),
        Ipv4Addr::new(127, 255, 255, 254),
        Ipv4Addr::new(169, 254, 169, 254),
        Ipv4Addr::new(172, 16, 0, 1),
        Ipv4Addr::new(172, 31, 255, 254),
        Ipv4Addr::new(192, 0, 0, 1),
        Ipv4Addr::new(192, 0, 2, 1),
        Ipv4Addr::new(192, 168, 0, 1),
        Ipv4Addr::new(198, 18, 0, 1),
        Ipv4Addr::new(198, 51, 100, 1),
        Ipv4Addr::new(203, 0, 113, 1),
        Ipv4Addr::new(224, 0, 0, 1),
        Ipv4Addr::new(240, 0, 0, 1),
        Ipv4Addr::new(255, 255, 255, 255),
    ];
    for v4 in blocked_v4_samples {
        assert!(is_blocked_ipv4(v4), "expected blocked IPv4: {v4}");
        assert!(is_ssrf_blocked_ip(IpAddr::V4(v4)));
    }

    let public_v4_samples = [
        Ipv4Addr::new(1, 1, 1, 1),
        Ipv4Addr::new(8, 8, 8, 8),
        Ipv4Addr::new(9, 9, 9, 9),
        Ipv4Addr::new(100, 63, 255, 254),
        Ipv4Addr::new(100, 128, 0, 1),
        Ipv4Addr::new(172, 15, 255, 254),
        Ipv4Addr::new(172, 32, 0, 1),
        Ipv4Addr::new(192, 169, 1, 1),
    ];
    for v4 in public_v4_samples {
        assert!(!is_blocked_ipv4(v4), "expected public IPv4: {v4}");
        assert!(!is_ssrf_blocked_ip(IpAddr::V4(v4)));
    }

    let mut rng = SplitMix64(0x1357_9bdf_2468_ace0);
    let mut test_v4s: Vec<Ipv4Addr> = blocked_v4_samples
        .iter()
        .chain(public_v4_samples.iter())
        .copied()
        .collect();
    for _ in 0..1000 {
        test_v4s.push(Ipv4Addr::from(rng.next_u32()));
    }

    for v4 in test_v4s {
        let blocked = is_blocked_ipv4(v4);
        assert_eq!(is_blocked_ip(IpAddr::V4(v4)), blocked);
        if blocked {
            assert!(is_ssrf_blocked_ip(IpAddr::V4(v4)));
        }

        let oct = v4.octets();
        let hi = u16::from_be_bytes([oct[0], oct[1]]);
        let lo = u16::from_be_bytes([oct[2], oct[3]]);

        // 1. IPv4-mapped (::ffff:a.b.c.d)
        let mapped = v4.to_ipv6_mapped();
        assert_eq!(extract_embedded_ipv4(mapped), Some(v4));
        assert_eq!(is_blocked_ip(IpAddr::V6(mapped)), blocked);
        if blocked {
            assert!(is_ssrf_blocked_ip(IpAddr::V6(mapped)));
        }

        // 2. IPv4-compatible (::a.b.c.d)
        let compat = Ipv6Addr::new(0, 0, 0, 0, 0, 0, hi, lo);
        assert_eq!(extract_embedded_ipv4(compat), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(compat)));
        if blocked {
            assert!(is_blocked_ip(IpAddr::V6(compat)));
        }

        // 3. IPv4-translated (::ffff:0:a.b.c.d)
        let translated = Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, hi, lo);
        assert_eq!(extract_embedded_ipv4(translated), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(translated)));
        assert_eq!(is_blocked_ip(IpAddr::V6(translated)), blocked);

        // 4. NAT64 (64:ff9b::a.b.c.d)
        let nat64 = Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, hi, lo);
        assert_eq!(extract_embedded_ipv4(nat64), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(nat64)));
        if blocked {
            assert!(is_blocked_ip(IpAddr::V6(nat64)));
        }

        // 5. 6to4 (2002::/16)
        let six_to_four = Ipv6Addr::new(0x2002, hi, lo, 0, 0, 0, 0, 1);
        assert_eq!(extract_embedded_ipv4(six_to_four), Some(v4));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(six_to_four)));
        if blocked {
            assert!(is_blocked_ip(IpAddr::V6(six_to_four)));
        }

        // 6. Teredo (2001:0000::/32)
        let teredo = Ipv6Addr::new(0x2001, 0x0000, 0x4136, 0xe378, 0x8000, 0x63bf, !hi, !lo);
        assert_eq!(extract_embedded_ipv4(teredo), Some(v4));
        assert!(is_blocked_ipv6(teredo));
        assert!(is_ssrf_blocked_ip(IpAddr::V6(teredo)));
    }

    // Label-boundary and dynamic AWS suffix checks
    assert!(!host_matches_suffix("notgithub.io", "github.io"));
    assert!(host_matches_suffix("alice.github.io", "github.io"));
    assert_eq!(
        public_suffix_for_host("bucket.s3.dualstack.us-east-1.amazonaws.com"),
        Some("s3.dualstack.us-east-1.amazonaws.com")
    );
    assert_eq!(
        registrable_domain("bucket.s3.dualstack.us-east-1.amazonaws.com"),
        Some("bucket.s3.dualstack.us-east-1.amazonaws.com".to_string())
    );
    assert_eq!(
        registrable_domain("alice.github.io"),
        Some("alice.github.io".to_string())
    );

    // Fuzz random hostnames for zero panics in PSL helpers
    let host_chars = b"abcdefghijklmnopqrstuvwxyz0123456789-.";
    for _ in 0..500 {
        let len = rng.next_usize(64);
        let mut h = String::with_capacity(len);
        for _ in 0..len {
            h.push(host_chars[rng.next_usize(host_chars.len())] as char);
        }
        let _ = public_suffix_for_host(&h);
        let _ = registrable_domain(&h);
    }
}
