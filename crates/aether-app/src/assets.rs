use rust_embed::RustEmbed;
use wry::http::{header, Response, StatusCode};

#[derive(RustEmbed)]
#[folder = "../../out/renderer"]
pub struct RendererAssets;

const CHROME_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';";

/// Validates that a URI belongs strictly to the embedded Aether Chrome UI origin.
/// On Windows WebView2, `wry` v0.50 rewrites `aether://localhost/...` to `http(s)://aether.localhost/...`.
pub fn is_allowed_chrome_uri(uri: &str) -> bool {
    let Ok(parsed) = url::Url::parse(uri) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return false;
    }
    match parsed.scheme() {
        "aether" | "aether-chrome" => parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("localhost"))
            .unwrap_or(false),
        "http" | "https" => parsed
            .host_str()
            .map(|h| {
                h.eq_ignore_ascii_case("aether.localhost")
                    || h.eq_ignore_ascii_case("aether-chrome.localhost")
            })
            .unwrap_or(false),
        _ => false,
    }
}

/// Returns true for Vite content-hashed `/assets/*` filenames such as
/// `assets/index-B6vSPn-W.js` or `assets/index-DGSTEyNb.css`.
fn is_vite_hashed_asset(lookup: &str) -> bool {
    let Some(file_name) = lookup.strip_prefix("assets/") else {
        return false;
    };
    if file_name.is_empty() || file_name.contains('/') {
        return false;
    }
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);

    // Vite/Rollup default base64url 8-char hash (`<name>-<8chars>`, where hash may include `-` or `_`)
    if stem.len() >= 10 && stem.as_bytes()[stem.len() - 9] == b'-' {
        let hash = &stem[stem.len() - 8..];
        let valid_chars = hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        let looks_like_hash = hash
            .bytes()
            .any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
            || hash.bytes().all(|b| b.is_ascii_hexdigit());
        if valid_chars && looks_like_hash {
            return true;
        }
    }

    // Fallback for longer alphanumeric/hex hashes without embedded `-`
    if let Some((prefix, suffix)) = stem.rsplit_once('-') {
        if !prefix.is_empty()
            && suffix.len() >= 8
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && (suffix
                .bytes()
                .any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
                || suffix.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return true;
        }
    }

    false
}

/// Computes a deterministic weak ETag (`W/"<hash>"`) for embedded static assets.
fn compute_weak_etag(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    let digest = Sha256::digest(data);
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        let _ = write!(hex, "{byte:02x}");
    }
    format!("W/\"{hex}\"")
}

/// Serves embedded React Chrome UI assets over the custom `aether://localhost/...` protocol.
pub fn handle_aether_protocol(uri: &str) -> Response<std::borrow::Cow<'static, [u8]>> {
    if !is_allowed_chrome_uri(uri) {
        return forbidden_response();
    }
    let Ok(parsed) = url::Url::parse(uri) else {
        return forbidden_response();
    };

    let raw_path = parsed.path().trim_start_matches('/').to_string();
    if raw_path
        .split('/')
        .any(|seg| seg == ".." || seg.contains('\\'))
    {
        return forbidden_response();
    }

    let lookup = if raw_path.is_empty() || raw_path == "/" {
        "index.html".to_string()
    } else {
        raw_path
    };

    let is_asset_request = lookup.starts_with("assets/");
    let (asset, mime, found_in_bundle) = match RendererAssets::get(&lookup) {
        Some(file) => {
            let m = mime_guess::from_path(&lookup)
                .first_or_octet_stream()
                .essence_str()
                .to_string();
            (Some(file), m, true)
        }
        None if is_asset_request => (None, "text/plain; charset=utf-8".to_string(), false),
        None => (
            RendererAssets::get("index.html"),
            "text/html; charset=utf-8".to_string(),
            false,
        ),
    };

    let is_index_html = lookup == "index.html" || (!is_asset_request && !found_in_bundle);
    let cache_control = if found_in_bundle && is_vite_hashed_asset(&lookup) {
        "public, max-age=31536000, immutable"
    } else if is_index_html {
        "private, max-age=0, must-revalidate"
    } else {
        "no-store"
    };

    match asset {
        Some(file) => {
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CACHE_CONTROL, cache_control)
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Security-Policy", CHROME_CSP);
            if is_index_html {
                builder = builder.header(header::ETAG, compute_weak_etag(file.data.as_ref()));
            }
            builder
                .body(file.data)
                .unwrap_or_else(|_| internal_error_response())
        }
        None => {
            let body: &'static [u8] = if is_asset_request {
                b"Asset not found"
            } else {
                b"Aether renderer bundle not found. Run `pnpm build:renderer` first."
            };
            Response::builder()
                .status(StatusCode::NOT_FOUND)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::CACHE_CONTROL, "no-store")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Security-Policy", CHROME_CSP)
                .body(std::borrow::Cow::Borrowed(body))
                .unwrap_or_else(|_| internal_error_response())
        }
    }
}

fn forbidden_response() -> Response<std::borrow::Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header(header::CONTENT_TYPE, "text/plain")
        .header("Content-Security-Policy", CHROME_CSP)
        .body(std::borrow::Cow::Borrowed(b"Forbidden" as &[u8]))
        .unwrap_or_else(|_| internal_error_response())
}

fn internal_error_response() -> Response<std::borrow::Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .body(std::borrow::Cow::Borrowed(b"Internal error" as &[u8]))
        .expect("static 500 response is valid")
}

#[cfg(test)]
mod tests {
    use super::{
        handle_aether_protocol, is_allowed_chrome_uri, is_vite_hashed_asset, RendererAssets,
    };
    use wry::http::{header, StatusCode};

    #[test]
    fn allows_aether_and_wry_rewritten_chrome_origins() {
        assert!(is_allowed_chrome_uri("aether://localhost/index.html"));
        assert!(is_allowed_chrome_uri("http://aether.localhost/index.html"));
        assert!(is_allowed_chrome_uri(
            "https://aether.localhost/assets/index.js"
        ));
    }

    #[test]
    fn rejects_untrusted_chrome_origins_and_spoofs() {
        assert!(!is_allowed_chrome_uri("https://evil.com/index.html"));
        assert!(!is_allowed_chrome_uri(
            "http://aether.localhost.evil.com/index.html"
        ));
        assert!(!is_allowed_chrome_uri(
            "http://aether.localhost:8080/index.html"
        ));
        assert!(!is_allowed_chrome_uri(
            "http://user@aether.localhost/index.html"
        ));
        assert!(!is_allowed_chrome_uri("http://localhost/index.html"));
        assert!(!is_allowed_chrome_uri("file:///C:/Windows/win.ini"));
        assert!(!is_allowed_chrome_uri("javascript:alert(1)"));
        assert!(!super::CHROME_CSP.contains("https:"));
    }

    #[test]
    fn detects_vite_hashed_assets_and_sets_immutable_cache_control() {
        assert!(is_vite_hashed_asset("assets/index-B6vSPn-W.js"));
        assert!(is_vite_hashed_asset("assets/index-DGSTEyNb.css"));
        assert!(is_vite_hashed_asset("assets/react-vendor-DxjxL5Y6.js"));
        assert!(is_vite_hashed_asset("assets/chunk-deadbeef.js"));
        assert!(!is_vite_hashed_asset("index.html"));
        assert!(!is_vite_hashed_asset("assets/plain.js"));
        assert!(!is_vite_hashed_asset("assets/react-vendor.js"));

        let index_resp = handle_aether_protocol("aether://localhost/index.html");
        assert_eq!(index_resp.status(), StatusCode::OK);
        assert_eq!(
            index_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=0, must-revalidate")
        );
        let index_etag = index_resp
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .expect("index.html must include deterministic ETag");
        assert!(index_etag.starts_with("W/\""));
        assert!(index_etag.ends_with('"'));

        let spa_resp = handle_aether_protocol("aether://localhost/settings");
        assert_eq!(spa_resp.status(), StatusCode::OK);
        assert_eq!(
            spa_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=0, must-revalidate")
        );
        assert_eq!(
            spa_resp
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok()),
            Some(index_etag)
        );

        let missing_asset = handle_aether_protocol("aether://localhost/assets/missing-Abc12345.js");
        assert_eq!(missing_asset.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            missing_asset
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        let hashed_assets: Vec<String> = RendererAssets::iter()
            .filter(|p| p.starts_with("assets/"))
            .map(|p| p.into_owned())
            .collect();
        // When running cargo test before `pnpm build:renderer`, `build.rs` creates only a
        // placeholder `out/renderer/index.html` without `assets/*` bundles; verify embedded
        // hashed bundles whenever present.
        for asset in hashed_assets {
            let resp = handle_aether_protocol(&format!("https://aether.localhost/{asset}"));
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("public, max-age=31536000, immutable"),
                "Expected immutable Cache-Control for {asset}"
            );
        }
    }

    #[test]
    fn allows_aether_and_aether_chrome_uris_and_rejects_spoofs() {
        assert!(is_allowed_chrome_uri("aether://localhost/index.html"));
        assert!(is_allowed_chrome_uri(
            "aether-chrome://localhost/index.html"
        ));
        assert!(is_allowed_chrome_uri("https://aether.localhost/index.html"));
        assert!(is_allowed_chrome_uri(
            "https://aether-chrome.localhost/index.html"
        ));
        assert!(is_allowed_chrome_uri(
            "http://aether-chrome.localhost/settings"
        ));

        assert!(!is_allowed_chrome_uri(
            "https://aether-chrome.localhost.evil.com/index.html"
        ));
        assert!(!is_allowed_chrome_uri("https://aether.localhost.evil.com/"));
        assert!(!is_allowed_chrome_uri(
            "https://user@aether-chrome.localhost/"
        ));
        assert!(!is_allowed_chrome_uri(
            "https://aether-chrome.localhost:8443/"
        ));
        assert!(!is_allowed_chrome_uri("file:///C:/Windows/win.ini"));
    }

    #[test]
    fn index_html_uses_revalidating_cache_and_deterministic_weak_etag() {
        let first = handle_aether_protocol("aether://localhost/index.html");
        let second = handle_aether_protocol("aether://localhost/");
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(
            first
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=0, must-revalidate")
        );
        let etag1 = first
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .expect("first index.html response has ETag");
        let etag2 = second
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .expect("second index.html response has ETag");
        assert_eq!(etag1, etag2);
        assert_eq!(
            super::compute_weak_etag(b"abc"),
            super::compute_weak_etag(b"abc")
        );
        assert_ne!(
            super::compute_weak_etag(b"abc"),
            super::compute_weak_etag(b"abd")
        );
    }
}
