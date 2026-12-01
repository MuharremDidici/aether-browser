use rust_embed::RustEmbed;
use wry::http::{header, Response, StatusCode};

#[derive(RustEmbed)]
#[folder = "../../out/renderer"]
pub struct RendererAssets;

const CHROME_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none';";

/// Serves embedded React Chrome UI assets over the custom `aether://localhost/...` protocol.
pub fn handle_aether_protocol(uri: &str) -> Response<std::borrow::Cow<'static, [u8]>> {
    let Ok(parsed) = url::Url::parse(uri) else {
        return forbidden_response();
    };

    // Strictly enforce `aether://localhost` host to block unauthorized custom-protocol probes
    let host_ok = parsed.scheme() == "aether"
        && parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("localhost"))
            .unwrap_or(false);
    if !host_ok {
        return forbidden_response();
    }

    let raw_path = parsed.path().trim_start_matches('/').to_string();
    if raw_path.split('/').any(|seg| seg == ".." || seg.contains('\\')) {
        return forbidden_response();
    }

    let lookup = if raw_path.is_empty() || raw_path == "/" {
        "index.html".to_string()
    } else {
        raw_path
    };

    let (asset, mime) = match RendererAssets::get(&lookup) {
        Some(file) => {
            let m = mime_guess::from_path(&lookup)
                .first_or_octet_stream()
                .essence_str()
                .to_string();
            (Some(file), m)
        }
        None => (
            RendererAssets::get("index.html"),
            "text/html; charset=utf-8".to_string(),
        ),
    };

    match asset {
        Some(file) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", CHROME_CSP)
            .body(file.data)
            .unwrap_or_else(|_| internal_error_response()),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain")
            .header("Content-Security-Policy", CHROME_CSP)
            .body(std::borrow::Cow::Borrowed(
                b"Aether renderer bundle not found. Run `pnpm build:renderer` first." as &[u8],
            ))
            .unwrap_or_else(|_| internal_error_response()),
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
