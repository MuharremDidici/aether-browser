use http::{header, Response, StatusCode};
use rust_embed::RustEmbed;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(RustEmbed)]
#[folder = "../../out/renderer"]
#[exclude = "*.map"]
#[exclude = "**/*.map"]
pub struct RendererAssets;

const CHROME_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; frame-src 'none'; form-action 'none';";
const ASSET_SANDBOX_CSP: &str = "sandbox; default-src 'none'; img-src 'self'";
const MAX_FAVICON_CACHE_ENTRIES: usize = 256;
const MAX_FAVICON_BYTES: usize = 2 * 1024 * 1024;
const MAX_FAVICON_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_THUMBNAIL_CACHE_ENTRIES: usize = 24;
const MAX_THUMBNAIL_CACHE_BYTES: usize = 6 * 1024 * 1024;

struct LruSlot<M> {
    meta: M,
    bytes: Arc<[u8]>,
    gen: u64,
}

/// Generic bounded byte+entry LRU cache storing shared `Arc<[u8]>` payloads so cache hits
/// never clone raw image buffers under the mutex, with O(log N) eviction and touch operations.
struct ByteLruCache<M> {
    capacity: usize,
    max_bytes: usize,
    total_bytes: usize,
    next_gen: u64,
    entries: HashMap<String, LruSlot<M>>,
    lru: BTreeMap<u64, String>,
}

impl<M> ByteLruCache<M> {
    fn with_limits(capacity: usize, max_bytes: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            next_gen: 1,
            entries: HashMap::new(),
            lru: BTreeMap::new(),
        }
    }

    fn alloc_gen(&mut self) -> u64 {
        let g = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1);
        g
    }

    fn insert(&mut self, key: String, meta: M, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() || bytes.len() > self.max_bytes {
            return false;
        }
        let byte_len = bytes.len();
        let shared: Arc<[u8]> = Arc::from(bytes);
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.bytes.len());
            self.lru.remove(&prev.gen);
        }
        while self.entries.len() >= self.capacity
            || self.total_bytes.saturating_add(byte_len) > self.max_bytes
        {
            if let Some((_, oldest_key)) = self.lru.pop_first() {
                if let Some(evicted) = self.entries.remove(&oldest_key) {
                    self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes.len());
                }
            } else {
                break;
            }
        }
        let gen = self.alloc_gen();
        self.total_bytes += byte_len;
        self.lru.insert(gen, key.clone());
        self.entries.insert(
            key,
            LruSlot {
                meta,
                bytes: shared,
                gen,
            },
        );
        true
    }

    fn get(&mut self, key: &str) -> Option<(M, Arc<[u8]>)>
    where
        M: Clone,
    {
        let next_gen = self.alloc_gen();
        let (old_gen, meta, bytes) = {
            let slot = self.entries.get_mut(key)?;
            let old = slot.gen;
            slot.gen = next_gen;
            (old, slot.meta.clone(), Arc::clone(&slot.bytes))
        };
        self.lru.remove(&old_gen);
        self.lru.insert(next_gen, key.to_string());
        Some((meta, bytes))
    }

    fn remove(&mut self, key: &str) -> bool {
        if let Some(removed) = self.entries.remove(key) {
            self.lru.remove(&removed.gen);
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            true
        } else {
            false
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.lru.clear();
        self.total_bytes = 0;
    }
}

static FAVICON_CACHE: OnceLock<Mutex<ByteLruCache<String>>> = OnceLock::new();

fn favicon_cache() -> &'static Mutex<ByteLruCache<String>> {
    FAVICON_CACHE.get_or_init(|| {
        Mutex::new(ByteLruCache::with_limits(
            MAX_FAVICON_CACHE_ENTRIES,
            MAX_FAVICON_CACHE_BYTES,
        ))
    })
}

static THUMBNAIL_CACHE: OnceLock<Mutex<ByteLruCache<()>>> = OnceLock::new();

fn thumbnail_cache() -> &'static Mutex<ByteLruCache<()>> {
    THUMBNAIL_CACHE.get_or_init(|| {
        Mutex::new(ByteLruCache::with_limits(
            MAX_THUMBNAIL_CACHE_ENTRIES,
            MAX_THUMBNAIL_CACHE_BYTES,
        ))
    })
}

/// Validates that `tab_id` contains only safe thumbnail path characters (`[a-zA-Z0-9_-]`).
pub fn is_valid_thumbnail_tab_id(tab_id: &str) -> bool {
    !tab_id.is_empty()
        && tab_id.len() <= 128
        && tab_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Registers a captured tab PNG thumbnail in the bounded LRU cache (max 24 entries / ~6 MB)
/// and returns `"aether-chrome://localhost/thumb/<tab_id>"`.
pub fn register_tab_thumbnail_png(tab_id: &str, png_bytes: Vec<u8>) -> Option<String> {
    if !is_valid_thumbnail_tab_id(tab_id)
        || png_bytes.is_empty()
        || png_bytes.len() > MAX_THUMBNAIL_CACHE_BYTES
    {
        return None;
    }
    let inserted = thumbnail_cache()
        .lock()
        .map(|mut cache| cache.insert(tab_id.to_string(), (), png_bytes))
        .unwrap_or(false);
    inserted.then(|| format!("aether-chrome://localhost/thumb/{tab_id}"))
}

/// Removes a tab thumbnail entry from the bounded LRU cache when the tab closes.
pub fn remove_tab_thumbnail(tab_id: &str) {
    if !is_valid_thumbnail_tab_id(tab_id) {
        return;
    }
    if let Ok(mut cache) = thumbnail_cache().lock() {
        cache.remove(tab_id);
    }
}

/// Clears all cached tab thumbnails (e.g. on Panic Burn or profile reset).
pub fn clear_tab_thumbnails() {
    if let Ok(mut cache) = thumbnail_cache().lock() {
        cache.clear();
    }
}

/// Clears all cached site favicons (e.g. on Panic Burn or profile reset).
pub fn clear_favicon_cache() {
    if let Ok(mut cache) = favicon_cache().lock() {
        cache.clear();
    }
}

const MAX_EXTENSION_ICON_BYTES: usize = 512 * 1024;
const MAX_EXTENSION_ICON_ENTRIES: usize = 256;
const MAX_EXTENSION_ICON_CACHE_BYTES: usize = 16 * 1024 * 1024;

static EXTENSION_ICON_CACHE: OnceLock<Mutex<ByteLruCache<&'static str>>> = OnceLock::new();

fn extension_icon_cache() -> &'static Mutex<ByteLruCache<&'static str>> {
    EXTENSION_ICON_CACHE.get_or_init(|| {
        Mutex::new(ByteLruCache::with_limits(
            MAX_EXTENSION_ICON_ENTRIES,
            MAX_EXTENSION_ICON_CACHE_BYTES,
        ))
    })
}

fn is_valid_extension_asset_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

fn extension_icon_mime_type(path: &std::path::Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "png" => Some("image/png"),
        "svg" => Some("image/svg+xml"),
        "webp" => Some("image/webp"),
        "ico" => Some("image/x-icon"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Validates strict canonical containment of `rel_icon_path` inside `install_root`, caches its bytes,
/// and returns `"aether-chrome://localhost/ext-icon/<ext_id>"`.
pub fn register_extension_icon_from_install_dir(
    ext_id: &str,
    install_root: &std::path::Path,
    rel_icon_path: &str,
) -> Option<String> {
    if !is_valid_extension_asset_id(ext_id) {
        return None;
    }
    let clean_rel = rel_icon_path.trim().trim_start_matches(['/', '\\']);
    if clean_rel.is_empty() {
        return None;
    }
    let candidate = install_root.join(clean_rel);
    let canon_root = std::fs::canonicalize(install_root).ok()?;
    let canon_cand = std::fs::canonicalize(&candidate).ok()?;
    if canon_cand == canon_root || !canon_cand.starts_with(&canon_root) || !canon_cand.is_file() {
        return None;
    }
    let mime = extension_icon_mime_type(&canon_cand)?;
    let meta = std::fs::metadata(&canon_cand).ok()?;
    if meta.len() == 0 || meta.len() as usize > MAX_EXTENSION_ICON_BYTES {
        return None;
    }
    let bytes = std::fs::read(&canon_cand).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_EXTENSION_ICON_BYTES {
        return None;
    }
    if let Ok(mut cache) = extension_icon_cache().lock() {
        cache.insert(ext_id.to_string(), mime, bytes);
    }
    Some(format!("aether-chrome://localhost/ext-icon/{ext_id}"))
}

pub fn remove_extension_icon(ext_id: &str) {
    if !is_valid_extension_asset_id(ext_id) {
        return;
    }
    if let Ok(mut cache) = extension_icon_cache().lock() {
        cache.remove(ext_id);
    }
}

fn get_cached_extension_icon(ext_id: &str) -> Option<(&'static str, Arc<[u8]>)> {
    extension_icon_cache()
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(ext_id))
}

fn get_cached_tab_thumbnail(tab_id: &str) -> Option<Arc<[u8]>> {
    thumbnail_cache()
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(tab_id).map(|(_, bytes)| bytes))
}

fn is_valid_image_mime(mime: &str) -> bool {
    matches!(
        mime,
        "image/png"
            | "image/x-icon"
            | "image/vnd.microsoft.icon"
            | "image/webp"
            | "image/jpeg"
            | "image/gif"
            | "image/bmp"
            | "image/avif"
    )
}

fn sha256_hex_for_favicon(mime: &str, bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hasher = Sha256::new();
    hasher.update(mime.as_bytes());
    hasher.update(b"\0");
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Registers raw favicon image bytes only for non-private tabs so private browsing
/// favicons never enter the shared global `FAVICON_CACHE`.
pub fn register_favicon_bytes_if_not_private(
    mime: &str,
    bytes: Vec<u8>,
    is_private: bool,
) -> Option<String> {
    if is_private {
        return None;
    }
    register_favicon_bytes(mime, bytes)
}

/// Registers raw favicon image bytes directly into the bounded LRU cache (max 256 entries /
/// 8 MiB total) without any base64 encode/decode round-trip, returning
/// `"aether-chrome://localhost/favicon/<sha256>"`.
pub fn register_favicon_bytes(mime: &str, bytes: Vec<u8>) -> Option<String> {
    let norm_mime = mime.trim().to_ascii_lowercase();
    if !is_valid_image_mime(&norm_mime)
        || bytes.is_empty()
        || bytes.len() > MAX_FAVICON_BYTES
        || bytes.len() > MAX_FAVICON_CACHE_BYTES
    {
        return None;
    }
    let hash = sha256_hex_for_favicon(&norm_mime, &bytes);
    let inserted = favicon_cache()
        .lock()
        .map(|mut cache| cache.insert(hash.clone(), norm_mime, bytes))
        .unwrap_or(false);
    inserted.then(|| format!("aether-chrome://localhost/favicon/{hash}"))
}

fn get_cached_favicon(hash: &str) -> Option<(String, Arc<[u8]>)> {
    favicon_cache()
        .lock()
        .ok()
        .and_then(|mut cache| cache.get(hash))
}

/// Validates that a URI belongs strictly to the embedded Aether Chrome UI origin.
/// Accepts only `aether-chrome://localhost/...` and the exact HTTPS custom-scheme origin
/// `https://aether-chrome.localhost/...` (never `http://` or legacy `aether://` / `aether.localhost`).
pub fn is_allowed_chrome_uri(uri: &str) -> bool {
    let Ok(parsed) = url::Url::parse(uri) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return false;
    }
    match parsed.scheme() {
        "aether-chrome" => parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("localhost"))
            .unwrap_or(false),
        "https" => parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("aether-chrome.localhost"))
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

    // Vite/Rollup default base64url 8-char hash (`<name>-<8chars>`, where hash may include `-` or `_`
    // and can occasionally consist solely of lowercase base64url letters + `-`/`_`, e.g. `albrrb-x`).
    if stem.len() >= 10 && stem.as_bytes()[stem.len() - 9] == b'-' {
        let hash = &stem[stem.len() - 8..];
        let valid_chars = hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if valid_chars {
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

/// Serves embedded React Chrome UI assets over the custom `aether-chrome://localhost/...` protocol.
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

    if let Some(hash) = lookup.strip_prefix("favicon/") {
        if !hash.is_empty() && !hash.contains('/') && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            if let Some((mime, bytes)) = get_cached_favicon(hash) {
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::CACHE_CONTROL, "public, max-age=86400, immutable")
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
                    .body(std::borrow::Cow::Owned(bytes.to_vec()))
                    .unwrap_or_else(|_| internal_error_response());
            }
        }
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
            .body(std::borrow::Cow::Borrowed(b"Favicon not found" as &[u8]))
            .unwrap_or_else(|_| internal_error_response());
    }

    if let Some(tab_id) = lookup.strip_prefix("thumb/") {
        if is_valid_thumbnail_tab_id(tab_id) {
            if let Some(bytes) = get_cached_tab_thumbnail(tab_id) {
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .header(header::CACHE_CONTROL, "no-store")
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
                    .body(std::borrow::Cow::Owned(bytes.to_vec()))
                    .unwrap_or_else(|_| internal_error_response());
            }
        }
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
            .body(std::borrow::Cow::Borrowed(b"Thumbnail not found" as &[u8]))
            .unwrap_or_else(|_| internal_error_response());
    }

    if let Some(ext_id) = lookup.strip_prefix("ext-icon/") {
        if is_valid_extension_asset_id(ext_id) {
            if let Some((mime, bytes)) = get_cached_extension_icon(ext_id) {
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, mime)
                    .header(header::CACHE_CONTROL, "no-store")
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
                    .body(std::borrow::Cow::Owned(bytes.to_vec()))
                    .unwrap_or_else(|_| internal_error_response());
            }
        }
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", ASSET_SANDBOX_CSP)
            .body(std::borrow::Cow::Borrowed(
                b"Extension icon not found" as &[u8],
            ))
            .unwrap_or_else(|_| internal_error_response());
    }

    let is_asset_request = lookup.starts_with("assets/");
    if lookup.to_ascii_lowercase().ends_with(".map") {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", CHROME_CSP)
            .body(std::borrow::Cow::Borrowed(b"Asset not found" as &[u8]))
            .unwrap_or_else(|_| internal_error_response());
    }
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
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", CHROME_CSP)
        .body(std::borrow::Cow::Borrowed(b"Forbidden" as &[u8]))
        .unwrap_or_else(|_| internal_error_response())
}

fn internal_error_response() -> Response<std::borrow::Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", CHROME_CSP)
        .body(std::borrow::Cow::Borrowed(b"Internal error" as &[u8]))
        .expect("static 500 response is valid")
}

#[cfg(test)]
mod tests {
    use super::{
        handle_aether_protocol, is_allowed_chrome_uri, is_vite_hashed_asset, RendererAssets,
    };
    use http::{header, StatusCode};

    #[test]
    fn allows_strict_aether_chrome_origins_only() {
        assert!(is_allowed_chrome_uri(
            "aether-chrome://localhost/index.html"
        ));
        assert!(is_allowed_chrome_uri(
            "https://aether-chrome.localhost/assets/index.js"
        ));
        assert!(!is_allowed_chrome_uri("aether://localhost/index.html"));
        assert!(!is_allowed_chrome_uri("http://aether.localhost/index.html"));
        assert!(!is_allowed_chrome_uri(
            "https://aether.localhost/assets/index.js"
        ));
        assert!(!is_allowed_chrome_uri(
            "http://aether-chrome.localhost/index.html"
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
        assert!(super::CHROME_CSP.contains("frame-src 'none'"));
    }

    #[test]
    fn error_responses_include_nosniff_no_store_and_csp_headers() {
        for resp in [
            super::forbidden_response(),
            super::internal_error_response(),
        ] {
            assert_eq!(
                resp.headers()
                    .get("X-Content-Type-Options")
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-store")
            );
            assert_eq!(
                resp.headers()
                    .get("Content-Security-Policy")
                    .and_then(|v| v.to_str().ok()),
                Some(super::CHROME_CSP)
            );
        }
    }

    #[test]
    fn detects_vite_hashed_assets_and_sets_immutable_cache_control() {
        assert!(is_vite_hashed_asset("assets/index-B6vSPn-W.js"));
        assert!(is_vite_hashed_asset("assets/index-DGSTEyNb.css"));
        assert!(is_vite_hashed_asset("assets/react-vendor-DxjxL5Y6.js"));
        assert!(is_vite_hashed_asset("assets/WorkspacePopover-albrrb-x.js"));
        assert!(is_vite_hashed_asset("assets/chunk-deadbeef.js"));
        assert!(!is_vite_hashed_asset("index.html"));
        assert!(!is_vite_hashed_asset("assets/plain.js"));
        assert!(!is_vite_hashed_asset("assets/react-vendor.js"));

        let index_resp = handle_aether_protocol("aether-chrome://localhost/index.html");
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

        let spa_resp = handle_aether_protocol("aether-chrome://localhost/settings");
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

        let missing_asset =
            handle_aether_protocol("aether-chrome://localhost/assets/missing-Abc12345.js");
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
        // SEC-REG-01: source maps must never be embedded or served via `aether-chrome://`.
        assert!(
            !hashed_assets.iter().any(|p| p.ends_with(".map")),
            "Source map files must be excluded from RendererAssets: {:?}",
            hashed_assets
                .iter()
                .filter(|p| p.ends_with(".map"))
                .collect::<Vec<_>>()
        );
        assert!(RendererAssets::get("assets/index-fake1234.js.map").is_none());
        let map_resp =
            handle_aether_protocol("aether-chrome://localhost/assets/index-fake1234.js.map");
        assert_eq!(map_resp.status(), StatusCode::NOT_FOUND);
        // When running cargo test before `pnpm build:renderer`, `build.rs` creates only a
        // placeholder `out/renderer/index.html` without `assets/*` bundles; verify embedded
        // hashed bundles whenever present.
        for asset in hashed_assets {
            let resp = handle_aether_protocol(&format!("https://aether-chrome.localhost/{asset}"));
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
    fn allows_aether_chrome_uris_and_rejects_legacy_and_spoofs() {
        assert!(is_allowed_chrome_uri(
            "aether-chrome://localhost/index.html"
        ));
        assert!(is_allowed_chrome_uri(
            "https://aether-chrome.localhost/index.html"
        ));
        assert!(!is_allowed_chrome_uri("aether://localhost/index.html"));
        assert!(!is_allowed_chrome_uri(
            "https://aether.localhost/index.html"
        ));
        assert!(!is_allowed_chrome_uri("http://aether.localhost/index.html"));
        assert!(!is_allowed_chrome_uri(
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
    fn extension_asset_id_rejects_dot_and_dotdot() {
        assert!(!super::is_valid_extension_asset_id(""));
        assert!(!super::is_valid_extension_asset_id("."));
        assert!(!super::is_valid_extension_asset_id(".."));
        assert!(super::is_valid_extension_asset_id("ext-abc_1.2"));
    }

    #[test]
    fn index_html_uses_revalidating_cache_and_deterministic_weak_etag() {
        let first = handle_aether_protocol("aether-chrome://localhost/index.html");
        let second = handle_aether_protocol("aether-chrome://localhost/");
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

    #[test]
    fn favicon_cache_registers_serves_and_rejects_invalid_mime() {
        let png_bytes = b"\x89PNG\r\n\x1a\nfakepng";
        let url =
            super::register_favicon_bytes("image/png", png_bytes.to_vec()).expect("valid png");
        assert!(url.starts_with("aether-chrome://localhost/favicon/"));
        assert_eq!(
            super::register_favicon_bytes("image/png", png_bytes.to_vec()).as_deref(),
            Some(url.as_str())
        );

        let resp = handle_aether_protocol(&url);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400, immutable")
        );
        assert_eq!(
            resp.headers()
                .get("Content-Security-Policy")
                .and_then(|v| v.to_str().ok()),
            Some(super::ASSET_SANDBOX_CSP)
        );
        assert_eq!(resp.body().as_ref(), png_bytes);

        let missing = handle_aether_protocol("aether-chrome://localhost/favicon/deadbeef");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            missing
                .headers()
                .get("Content-Security-Policy")
                .and_then(|v| v.to_str().ok()),
            Some(super::ASSET_SANDBOX_CSP)
        );

        assert!(super::register_favicon_bytes("image/svg+xml", b"<svg/>".to_vec()).is_none());
        super::clear_favicon_cache();
        assert_eq!(handle_aether_protocol(&url).status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn favicon_lru_cache_evicts_least_recently_used_entry() {
        let mut cache =
            super::ByteLruCache::<String>::with_limits(2, super::MAX_FAVICON_CACHE_BYTES);
        cache.insert("k1".into(), "image/png".into(), vec![1]);
        cache.insert("k2".into(), "image/png".into(), vec![2]);
        // Touch k1 so k2 becomes LRU
        assert!(cache.get("k1").is_some());
        cache.insert("k3".into(), "image/webp".into(), vec![3]);

        assert!(cache.get("k1").is_some());
        assert!(cache.get("k2").is_none());
        assert_eq!(
            cache
                .get("k3")
                .map(|(mime, bytes)| (mime, bytes.as_ref().to_vec())),
            Some(("image/webp".to_string(), vec![3]))
        );
    }

    #[test]
    fn register_favicon_bytes_and_byte_cap_eviction_work_without_base64() {
        let raw_png = b"\x89PNG\r\n\x1a\ndirect-raw-favicon".to_vec();
        let url = super::register_favicon_bytes("image/png", raw_png.clone())
            .expect("raw favicon registers");
        assert!(url.starts_with("aether-chrome://localhost/favicon/"));
        let resp = handle_aether_protocol(&url);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body().as_ref(), raw_png.as_slice());

        // Rejects private tabs, empty payloads, and non-image MIME types.
        assert!(
            super::register_favicon_bytes_if_not_private("image/png", raw_png.clone(), true)
                .is_none()
        );
        assert!(
            super::register_favicon_bytes_if_not_private("image/png", raw_png, false).is_some()
        );
        assert!(super::register_favicon_bytes("image/png", Vec::new()).is_none());
        assert!(super::register_favicon_bytes("text/html", vec![1, 2, 3]).is_none());

        // Byte-budget LRU eviction enforces strict total byte cap.
        let mut cache = super::ByteLruCache::<String>::with_limits(16, 10);
        assert!(cache.insert("a".into(), "image/png".into(), vec![1; 4]));
        assert!(cache.insert("b".into(), "image/png".into(), vec![2; 4]));
        assert!(cache.get("a").is_some()); // b is now LRU
        assert!(cache.insert("c".into(), "image/png".into(), vec![3; 5]));
        assert!(cache.get("a").is_some());
        assert!(cache.get("b").is_none());
        assert!(cache.get("c").is_some());
        assert!(cache.total_bytes <= 10);
        // Oversized single entry rejected.
        assert!(!cache.insert("huge".into(), "image/png".into(), vec![9; 11]));
    }

    #[test]
    fn thumbnail_cache_registers_serves_ignores_query_and_clears() {
        super::clear_tab_thumbnails();
        let png = b"\x89PNG\r\n\x1a\nthumb-data".to_vec();
        let url = super::register_tab_thumbnail_png("tab_abc-123", png.clone())
            .expect("valid thumbnail registers");
        assert_eq!(url, "aether-chrome://localhost/thumb/tab_abc-123");

        let resp = handle_aether_protocol(&format!("{url}?v=42"));
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(resp.body().as_ref(), png.as_slice());

        // Wry-rewritten origin also works
        let rewritten =
            handle_aether_protocol("https://aether-chrome.localhost/thumb/tab_abc-123?v=99");
        assert_eq!(rewritten.status(), StatusCode::OK);

        super::remove_tab_thumbnail("tab_abc-123");
        assert_eq!(handle_aether_protocol(&url).status(), StatusCode::NOT_FOUND);

        assert!(super::register_tab_thumbnail_png("../escape", png.clone()).is_none());
        assert!(super::register_tab_thumbnail_png("bad/id", png.clone()).is_none());
        assert!(super::register_tab_thumbnail_png("", png).is_none());
        assert!(super::register_tab_thumbnail_png("tab-empty", Vec::new()).is_none());
    }

    #[test]
    fn thumbnail_lru_cache_enforces_entry_and_byte_caps() {
        let mut cache = super::ByteLruCache::with_limits(3, 10);
        assert!(cache.insert("t1".into(), (), vec![1, 2, 3, 4]));
        assert!(cache.insert("t2".into(), (), vec![5, 6, 7, 8]));
        // Touch t1 so t2 is LRU
        assert!(cache.get("t1").is_some());
        // Adding 4 bytes exceeds 10-byte cap -> evicts t2 (LRU)
        assert!(cache.insert("t3".into(), (), vec![9, 10, 11, 12]));
        assert!(cache.get("t1").is_some());
        assert!(cache.get("t2").is_none());
        assert!(cache.get("t3").is_some());
        assert!(cache.total_bytes <= 10);

        // Entry cap test (24 entries max via constants)
        let mut cap_cache = super::ByteLruCache::with_limits(
            super::MAX_THUMBNAIL_CACHE_ENTRIES,
            super::MAX_THUMBNAIL_CACHE_BYTES,
        );
        for i in 0..30 {
            assert!(cap_cache.insert(format!("tab-{i}"), (), vec![i as u8; 16]));
        }
        assert_eq!(cap_cache.entries.len(), super::MAX_THUMBNAIL_CACHE_ENTRIES);
        assert!(cap_cache.get("tab-0").is_none());
        assert!(cap_cache.get("tab-29").is_some());

        // Oversized single payload is rejected
        assert!(!cap_cache.insert(
            "too-big".into(),
            (),
            vec![0u8; super::MAX_THUMBNAIL_CACHE_BYTES + 1]
        ));

        cap_cache.clear();
        assert_eq!(cap_cache.entries.len(), 0);
        assert_eq!(cap_cache.total_bytes, 0);
    }
}
