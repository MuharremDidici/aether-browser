#![no_main]

use std::sync::{Mutex, OnceLock};

use aether_core::models::ShieldConfig;
use aether_shield::threat::{is_safe_local_file_url, is_valid_view_source_url};
use aether_shield::ShieldEngine;
use libfuzzer_sys::fuzz_target;

static ENGINE: OnceLock<Mutex<ShieldEngine>> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let lock = ENGINE.get_or_init(|| Mutex::new(ShieldEngine::new(ShieldConfig::default())));
    let mut engine = lock.lock().unwrap_or_else(|p| p.into_inner());

    let input = String::from_utf8_lossy(data);
    let _ = engine.check_main_frame_threat(&input);
    let allowed = engine.is_url_allowed(&input);

    let lower = input.trim().to_ascii_lowercase();
    for bad in [
        "javascript:",
        "vbscript:",
        "file:",
        "smb:",
        "ms-msdt:",
        "ms-officecmd:",
        "search-ms:",
        "shell:",
        "ftp:",
        "data:text/html",
        "data:image/svg+xml",
    ] {
        if lower.starts_with(bad) {
            assert!(
                !allowed,
                "is_url_allowed must reject dangerous prefix {bad}: {input}"
            );
        }
    }

    let (sanitized, _stripped) = engine.sanitize_url_with_count(&input);
    assert!(
        sanitized == "about:blank" || engine.is_url_allowed(&sanitized),
        "sanitize_url_with_count produced disallowed URL: {sanitized}"
    );

    let vs_ok = is_valid_view_source_url(&input);
    if lower.starts_with("view-source:view-source:") {
        assert!(!vs_ok, "nested view-source must be rejected");
    }

    let local_ok = is_safe_local_file_url(&input);
    if local_ok {
        assert!(lower.starts_with("file:"));
        assert!(!lower.ends_with(".svg"));
        assert!(!lower.contains(".."));
    }
});
