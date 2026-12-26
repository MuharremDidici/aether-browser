//! Hardened raster image downloader with hop-by-hop SSRF checks, MIME/extension validation, and MOTW.

use super::net::{
    active_image_download_agent_and_proxy_flag, apply_no_lan_header_for_mode,
    validate_public_http_url,
};
use crate::limiter;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_IMAGE_BYTES: u64 = 30 * 1024 * 1024;
const SAFE_RASTER_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico"];

pub(super) fn safe_raster_ext_for_content_type(content_type: &str) -> Option<&'static str> {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match ct.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/bmp" => Some("bmp"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("ico"),
        _ => None, // Explicitly rejects image/svg+xml and all non-image types
    }
}

pub(super) fn force_safe_image_filename(raw_name: &str, default_ext: &str) -> String {
    let safe_base = limiter::sanitize_filename(raw_name);
    let existing_ext = Path::new(&safe_base)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if let Some(ext) = existing_ext {
        if SAFE_RASTER_EXTS.contains(&ext.as_str()) {
            return safe_base;
        }
    }
    let stem = Path::new(&safe_base)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("aether-image");
    format!("{stem}.{default_ext}")
}

/// Downloads an image URL to the user's Downloads folder with hop-by-hop SSRF protection
/// (`redirects(0)` + pre-hop validation), strict raster `image/*` validation (blocks SVG/executables),
/// hardened filename sanitization, and Windows MOTW.
pub fn download_image_to_dir(
    image_url: &str,
    download_dir: &Path,
) -> Result<(PathBuf, u64), String> {
    const MAX_REDIRECTS: usize = 5;
    let (agent, proxied) = active_image_download_agent_and_proxy_flag();

    let mut current_url = validate_public_http_url(image_url)?;
    let mut final_resp = None;

    for _hop in 0..=MAX_REDIRECTS {
        let resp =
            match apply_no_lan_header_for_mode(agent.get(current_url.as_str()), false, proxied)
                .set(
                    "User-Agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
                )
                .call()
            {
                Ok(r) => r,
                Err(ureq::Error::Status(code, _)) => {
                    return Err(format!("Image download failed with HTTP {code}"));
                }
                Err(e) => return Err(format!("Image download failed: {e}")),
            };

        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .header("Location")
                .ok_or_else(|| "Redirect missing Location header".to_string())?;
            let next_url = current_url
                .join(loc)
                .map_err(|_| "Invalid redirect Location URL".to_string())?;
            // Validate destination IP/host BEFORE making the redirected HTTP request
            current_url = validate_public_http_url(next_url.as_str())?;
            continue;
        }

        final_resp = Some(resp);
        break;
    }

    let resp = final_resp.ok_or_else(|| "Too many image redirects".to_string())?;

    let content_type = resp.content_type().to_ascii_lowercase();
    let Some(default_ext) = safe_raster_ext_for_content_type(&content_type) else {
        return Err(format!(
            "Refused unsafe or non-raster image Content-Type: {}",
            if content_type.is_empty() {
                "unknown"
            } else {
                &content_type
            }
        ));
    };

    let raw_name = current_url
        .path_segments()
        .and_then(|mut segs| segs.next_back().map(String::from))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "aether-image-{}.{default_ext}",
                aether_core::models::now_millis()
            )
        });

    let safe_name = force_safe_image_filename(&raw_name, default_ext);

    let _ = std::fs::create_dir_all(download_dir);

    if let Some(content_len) = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
    {
        if content_len > MAX_IMAGE_BYTES {
            return Err("Image exceeds maximum allowed size (30 MB)".into());
        }
    }

    let mut bytes = Vec::new();
    resp.into_reader()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading image bytes: {e}"))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err("Image exceeds maximum allowed size (30 MB)".into());
    }

    let (target, mut file) = create_unique_image_file(download_dir, &safe_name, default_ext)
        .map_err(|e| format!("Failed saving image: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Failed saving image: {e}"))?;
    drop(file);
    limiter::write_motw(&target, current_url.as_str());
    Ok((target, bytes.len() as u64))
}

pub(super) fn create_unique_image_file(
    dir: &Path,
    safe_name: &str,
    default_ext: &str,
) -> std::io::Result<(PathBuf, std::fs::File)> {
    let stem = Path::new(safe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = Path::new(safe_name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or(default_ext);
    let mut candidate = dir.join(safe_name);
    for counter in 1u32..=1000 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = dir.join(format!("{stem} ({counter}).{ext}"));
            }
            Err(err) => return Err(err),
        }
    }
    let fallback = dir.join(format!(
        "{stem}-{}.{ext}",
        &uuid::Uuid::new_v4().to_string()[..8]
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&fallback)?;
    Ok((fallback, file))
}
