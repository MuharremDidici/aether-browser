use rust_embed::RustEmbed;
use wry::http::{header, Response, StatusCode};

#[derive(RustEmbed)]
#[folder = "../../out/renderer"]
pub struct RendererAssets;

/// Serves embedded React Chrome UI assets over the custom `aether://` protocol.
pub fn handle_aether_protocol(uri: &str) -> Response<std::borrow::Cow<'static, [u8]>> {
    let raw_path = url::Url::parse(uri)
        .ok()
        .map(|u| u.path().trim_start_matches('/').to_string())
        .unwrap_or_default();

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
            .header(
                "Content-Security-Policy",
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https: http:; font-src 'self' data:; connect-src 'none';",
            )
            .body(file.data)
            .unwrap_or_else(|_| {
                Response::builder()
                    .status(StatusCode::INTERNAL_SERVER_ERROR)
                    .body(std::borrow::Cow::Borrowed(b"Internal error" as &[u8]))
                    .unwrap()
            }),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(std::borrow::Cow::Borrowed(
                b"Aether renderer bundle not found. Run `pnpm build` first." as &[u8],
            ))
            .unwrap(),
    }
}
