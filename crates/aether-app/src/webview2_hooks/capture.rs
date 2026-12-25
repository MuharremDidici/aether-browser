//! Live tab thumbnail capture via `ICoreWebView2::CapturePreview` (PNG) with bounded `IStream`
//! reads and off-thread thumbnail downscaling to <=320x200 (~25-80 KB instead of 1-2 MB 4K PNGs).

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use std::io::{Read, Write};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

type BgTask = Box<dyn FnOnce() + Send + 'static>;
const BG_POOL_WORKERS: usize = 2;

/// Submits a short-lived blocking task (thumbnail downscaling, screenshot JSON/disk I/O,
/// download MOTW/hashing, icon warming, stale dir pruning) to a shared 2-thread bounded
/// background pool instead of spawning unbounded OS threads.
pub(crate) fn spawn_bg_task<F>(task: F) -> bool
where
    F: FnOnce() + Send + 'static,
{
    static BG_POOL_TX: OnceLock<Mutex<mpsc::Sender<BgTask>>> = OnceLock::new();
    let tx = BG_POOL_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<BgTask>();
        let shared_rx = Arc::new(Mutex::new(rx));
        for idx in 0..BG_POOL_WORKERS {
            let rx_worker = Arc::clone(&shared_rx);
            if let Err(err) = std::thread::Builder::new()
                .name(format!("aether-bg-{idx}"))
                .spawn(move || loop {
                    let next_job = {
                        let Ok(guard) = rx_worker.lock() else {
                            return;
                        };
                        guard.recv()
                    };
                    match next_job {
                        Ok(job) => job(),
                        Err(_) => return,
                    }
                })
            {
                eprintln!("[aether-capture] failed to spawn aether-bg-{idx} worker thread: {err}");
            }
        }
        Mutex::new(tx)
    });
    tx.lock()
        .map(|sender| sender.send(Box::new(task)).is_ok())
        .unwrap_or(false)
}

/// Default maximum byte size for a captured tab thumbnail PNG (2 MB).
pub const MAX_PREVIEW_PNG_BYTES: usize = 2 * 1024 * 1024;
/// Maximum raw pre-downscale PNG size read from WebView2 `CapturePreview` (16 MB for 4K viewports).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(in crate::webview2_hooks) const MAX_RAW_CAPTURE_PNG_BYTES: usize = 16 * 1024 * 1024;
/// Target maximum thumbnail width in pixels.
pub const THUMBNAIL_MAX_WIDTH: u32 = 320;
/// Target maximum thumbnail height in pixels.
pub const THUMBNAIL_MAX_HEIGHT: u32 = 200;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_DECODE_DIMENSION: u32 = 8192;
const MAX_DECODE_PIXELS: u64 = 16_777_216;

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn validate_bounded_preview_len(len: usize, max_bytes: usize) -> Result<usize, String> {
    if max_bytes == 0 {
        return Err("Preview byte limit must be non-zero".to_string());
    }
    if len == 0 {
        return Err("CapturePreview returned empty PNG stream".to_string());
    }
    if len > max_bytes {
        return Err(format!(
            "Tab preview PNG exceeds bounded size cap ({len} > {max_bytes} bytes)"
        ));
    }
    Ok(len)
}

/// Computes aspect-ratio-preserving thumbnail dimensions fitting inside `max_w x max_h`.
pub fn compute_thumbnail_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (src_w.max(1), src_h.max(1));
    }
    if src_w <= max_w && src_h <= max_h {
        return (src_w, src_h);
    }
    let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(1, max_w);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(1, max_h);
    (dst_w, dst_h)
}

#[inline]
fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

struct DecodedPng {
    width: u32,
    height: u32,
    bpp: usize,
    pixels: Vec<u8>,
}

fn decode_png_rgb_or_rgba(data: &[u8]) -> Result<DecodedPng, String> {
    if data.len() < 33 || &data[..8] != PNG_SIGNATURE {
        return Err("Invalid PNG signature".into());
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bpp = 0usize;
    let mut saw_ihdr = false;
    let mut idat = Vec::new();

    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let chunk_type = &data[pos + 4..pos + 8];
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(len)
            .and_then(|end| end.checked_add(4))
            .ok_or_else(|| "PNG chunk length overflow".to_string())?;
        if payload_end > data.len() {
            return Err("Truncated PNG chunk".into());
        }
        let payload = &data[payload_start..payload_start + len];
        pos = payload_end;

        match chunk_type {
            b"IHDR" => {
                if len != 13 {
                    return Err("Invalid IHDR length".into());
                }
                width = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                height = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
                let bit_depth = payload[8];
                let color_type = payload[9];
                let compression = payload[10];
                let filter = payload[11];
                let interlace = payload[12];
                if width == 0
                    || height == 0
                    || width > MAX_DECODE_DIMENSION
                    || height > MAX_DECODE_DIMENSION
                    || (width as u64).saturating_mul(height as u64) > MAX_DECODE_PIXELS
                {
                    return Err("PNG dimensions out of safe bounds".into());
                }
                if bit_depth != 8 || compression != 0 || filter != 0 || interlace != 0 {
                    return Err("Unsupported PNG encoding flags".into());
                }
                bpp = match color_type {
                    2 => 3,
                    6 => 4,
                    _ => return Err("Unsupported PNG color type".into()),
                };
                saw_ihdr = true;
            }
            b"IDAT" => {
                idat.extend_from_slice(payload);
            }
            b"IEND" => break,
            _ => {}
        }
    }

    if !saw_ihdr || idat.is_empty() {
        return Err("PNG missing IHDR or IDAT".into());
    }

    let stride = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| "PNG row stride overflow".to_string())?;
    let expected_raw = (height as usize)
        .checked_mul(stride + 1)
        .ok_or_else(|| "PNG buffer size overflow".to_string())?;

    let mut raw = Vec::with_capacity(expected_raw);
    let mut decoder = ZlibDecoder::new(idat.as_slice()).take(expected_raw as u64 + 1);
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| format!("PNG zlib decode failed: {e}"))?;
    if raw.len() != expected_raw {
        return Err(format!(
            "Unexpected PNG inflated size: {} != {expected_raw}",
            raw.len()
        ));
    }

    let mut pixels = vec![0u8; (height as usize) * stride];
    for y in 0..height as usize {
        let row_in = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let filter_type = row_in[0];
        let src = &row_in[1..];
        let row_start = y * stride;

        for x in 0..stride {
            let a = if x >= bpp {
                pixels[row_start + x - bpp]
            } else {
                0
            };
            let b = if y > 0 {
                pixels[row_start - stride + x]
            } else {
                0
            };
            let c = if y > 0 && x >= bpp {
                pixels[row_start - stride + x - bpp]
            } else {
                0
            };
            let recon = match filter_type {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((a as u16 + b as u16) >> 1) as u8),
                4 => src[x].wrapping_add(paeth_predictor(a, b, c)),
                _ => return Err(format!("Unsupported PNG scanline filter {filter_type}")),
            };
            pixels[row_start + x] = recon;
        }
    }

    Ok(DecodedPng {
        width,
        height,
        bpp,
        pixels,
    })
}

fn downscale_to_rgb(decoded: &DecodedPng, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let src_w = decoded.width as usize;
    let src_h = decoded.height as usize;
    let bpp = decoded.bpp;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut out = vec![0u8; dw * dh * 3];

    for dy in 0..dh {
        let y0 = (dy * src_h) / dh;
        let y1 = (((dy + 1) * src_h) / dh).max(y0 + 1).min(src_h);
        let step_y = ((y1 - y0) / 4).max(1);

        for dx in 0..dw {
            let x0 = (dx * src_w) / dw;
            let x1 = (((dx + 1) * src_w) / dw).max(x0 + 1).min(src_w);
            let step_x = ((x1 - x0) / 4).max(1);

            let (mut r_sum, mut g_sum, mut b_sum, mut count) = (0u64, 0u64, 0u64, 0u64);
            let mut sy = y0;
            while sy < y1 {
                let row_off = sy * src_w * bpp;
                let mut sx = x0;
                while sx < x1 {
                    let px = row_off + sx * bpp;
                    r_sum += decoded.pixels[px] as u64;
                    g_sum += decoded.pixels[px + 1] as u64;
                    b_sum += decoded.pixels[px + 2] as u64;
                    count += 1;
                    sx += step_x;
                }
                sy += step_y;
            }
            let dst_off = (dy * dw + dx) * 3;
            let denom = count.max(1);
            out[dst_off] = ((r_sum + denom / 2) / denom) as u8;
            out[dst_off + 1] = ((g_sum + denom / 2) / denom) as u8;
            out[dst_off + 2] = ((b_sum + denom / 2) / denom) as u8;
        }
    }
    out
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    let mut crc = Crc::new();
    crc.update(chunk_type);
    crc.update(data);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

fn encode_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    let stride = (width as usize) * 3;
    if rgb.len() != (height as usize) * stride {
        return Err("RGB buffer length mismatch".into());
    }

    // Apply PNG Sub filter (type 1) per row for substantially better deflate compression on UI captures.
    let mut raw = Vec::with_capacity((height as usize) * (stride + 1));
    for y in 0..height as usize {
        let row = &rgb[y * stride..(y + 1) * stride];
        raw.push(1u8);
        for x in 0..stride {
            let left = if x >= 3 { row[x - 3] } else { 0 };
            raw.push(row[x].wrapping_sub(left));
        }
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(&raw)
        .map_err(|e| format!("PNG zlib encode failed: {e}"))?;
    let idat = encoder
        .finish()
        .map_err(|e| format!("PNG zlib finish failed: {e}"))?;

    let mut out = Vec::with_capacity(64 + idat.len());
    out.extend_from_slice(PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // 8-bit depth
    ihdr[9] = 2; // RGB color type
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &idat);
    write_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// Downscales an arbitrary 8-bit RGB/RGBA PNG to fit inside `max_w x max_h` (preserving aspect
/// ratio). Returns the original bytes untouched if the PNG is already within bounds or uses an
/// unsupported variant.
pub fn downscale_thumbnail_png(raw_png: Vec<u8>, max_w: u32, max_h: u32) -> Vec<u8> {
    let Ok(decoded) = decode_png_rgb_or_rgba(&raw_png) else {
        return raw_png;
    };
    let (dst_w, dst_h) = compute_thumbnail_dimensions(decoded.width, decoded.height, max_w, max_h);
    if dst_w == decoded.width && dst_h == decoded.height {
        return raw_png;
    }
    let rgb = downscale_to_rgb(&decoded, dst_w, dst_h);
    match encode_png_rgb(dst_w, dst_h, &rgb) {
        Ok(small) if !small.is_empty() && small.len() < raw_png.len() => small,
        _ => raw_png,
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::{
        downscale_thumbnail_png, validate_bounded_preview_len, MAX_PREVIEW_PNG_BYTES,
        MAX_RAW_CAPTURE_PNG_BYTES, THUMBNAIL_MAX_HEIGHT, THUMBNAIL_MAX_WIDTH,
    };
    use std::sync::{Arc, Mutex};
    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    /// Reads at most `max_bytes` from a live Win32 COM `IStream`.
    ///
    /// # Safety
    /// Caller must invoke on a COM-initialized thread owning a valid `IStream` reference.
    pub(in crate::webview2_hooks) unsafe fn read_bounded_istream_bytes(
        stream: &IStream,
        max_bytes: usize,
    ) -> Result<Vec<u8>, String> {
        if max_bytes == 0 {
            return Err("Preview byte limit must be non-zero".to_string());
        }
        let mut stat = STATSTG::default();
        let exact_len = if stream.Stat(&mut stat, STATFLAG_NONAME).is_ok() {
            let sz = usize::try_from(stat.cbSize).unwrap_or(usize::MAX);
            if sz > max_bytes {
                return Err(format!(
                    "Tab preview PNG exceeds bounded size cap ({sz} > {max_bytes} bytes)"
                ));
            }
            Some(sz)
        } else {
            None
        };

        if let Ok(hglobal) = GetHGlobalFromStream(stream) {
            let alloc_size = GlobalSize(hglobal);
            let copy_len = match exact_len {
                Some(len) => len.min(alloc_size),
                None => alloc_size,
            };
            validate_bounded_preview_len(copy_len, max_bytes)?;
            let ptr = GlobalLock(hglobal) as *const u8;
            if ptr.is_null() {
                return Err("GlobalLock failed on CapturePreview stream".to_string());
            }
            let bytes = std::slice::from_raw_parts(ptr, copy_len).to_vec();
            let _ = GlobalUnlock(hglobal);
            return Ok(bytes);
        }

        let _ = stream.Seek(0, STREAM_SEEK_SET, None);
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read_n = 0u32;
            let hr = stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read_n));
            if hr.is_err() || read_n == 0 {
                break;
            }
            let n = read_n as usize;
            if out.len().saturating_add(n) > max_bytes {
                return Err(format!(
                    "Tab preview PNG exceeds bounded size cap (> {max_bytes} bytes)"
                ));
            }
            out.extend_from_slice(&buf[..n]);
        }
        validate_bounded_preview_len(out.len(), max_bytes)?;
        Ok(out)
    }

    /// Asynchronously captures a live tab preview PNG via `ICoreWebView2::CapturePreview`,
    /// downscaling off-thread to <=320x200 before enforcing `max_bytes` and invoking `on_done`.
    pub fn capture_tab_preview_png_with_limit<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        max_bytes: usize,
        on_done: F,
    ) where
        F: FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(on_done)));
        let finish = |res: Result<Vec<u8>, String>| {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        let Some(core) = webview.wv_core() else {
            finish(Err("CoreWebView2 unavailable".to_string()));
            return;
        };

        // SAFETY: Runs on the UI STA thread owning `core`, creates an HGLOBAL-backed `IStream`
        // freed on release, and reads the completed stream inside the WebView2 completion callback.
        unsafe {
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                finish(Err("CreateStreamOnHGlobal failed".to_string()));
                return;
            };
            let stream_clone = stream.clone();
            let cb_done = Arc::clone(&cb_slot);
            let raw_cap = max_bytes.max(MAX_RAW_CAPTURE_PNG_BYTES);
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                let raw_res = if hr.is_err() {
                    Err(format!("CapturePreview failed (hr={hr:?})"))
                } else {
                    read_bounded_istream_bytes(&stream_clone, raw_cap)
                };
                match raw_res {
                    Ok(raw_bytes) => {
                        let cb_worker = Arc::clone(&cb_done);
                        let queued = super::spawn_bg_task(move || {
                            let scaled = downscale_thumbnail_png(
                                raw_bytes,
                                THUMBNAIL_MAX_WIDTH,
                                THUMBNAIL_MAX_HEIGHT,
                            );
                            let final_res = validate_bounded_preview_len(scaled.len(), max_bytes)
                                .map(|_| scaled);
                            if let Some(cb) = cb_worker.lock().ok().and_then(|mut g| g.take()) {
                                cb(final_res);
                            }
                        });
                        if !queued {
                            if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                                cb(Err("Failed queuing thumbnail downscale worker".into()));
                            }
                        }
                    }
                    Err(err) => {
                        if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                            cb(Err(err));
                        }
                    }
                }
                Ok(())
            }));

            if let Err(e) = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            ) {
                finish(Err(format!("CapturePreview COM call failed: {e}")));
            }
        }
    }

    /// Asynchronously captures a live tab preview PNG downscaled to <=320x200 and capped at
    /// [`MAX_PREVIEW_PNG_BYTES`] (2 MB).
    pub fn capture_tab_preview_png<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
    where
        F: FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    {
        capture_tab_preview_png_with_limit(webview, MAX_PREVIEW_PNG_BYTES, on_done);
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::super::AsWebViewRef;
    use super::MAX_PREVIEW_PNG_BYTES;

    pub fn capture_tab_preview_png_with_limit<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _max_bytes: usize,
        on_done: F,
    ) where
        F: FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    {
        on_done(Err("CapturePreview unsupported on non-Windows".into()));
    }

    pub fn capture_tab_preview_png<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
    where
        F: FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    {
        capture_tab_preview_png_with_limit(webview, MAX_PREVIEW_PNG_BYTES, on_done);
    }
}

#[cfg(target_os = "windows")]
pub(in crate::webview2_hooks) use imp::read_bounded_istream_bytes;
pub use imp::capture_tab_preview_png;

#[cfg(test)]
mod tests {
    use super::{
        compute_thumbnail_dimensions, decode_png_rgb_or_rgba, downscale_thumbnail_png,
        encode_png_rgb, validate_bounded_preview_len, MAX_PREVIEW_PNG_BYTES, THUMBNAIL_MAX_HEIGHT,
        THUMBNAIL_MAX_WIDTH,
    };

    #[test]
    fn preview_size_validation_enforces_two_mb_cap_and_non_empty() {
        assert_eq!(MAX_PREVIEW_PNG_BYTES, 2 * 1024 * 1024);
        assert!(validate_bounded_preview_len(0, MAX_PREVIEW_PNG_BYTES).is_err());
        assert!(validate_bounded_preview_len(128, 0).is_err());
        assert_eq!(
            validate_bounded_preview_len(MAX_PREVIEW_PNG_BYTES, MAX_PREVIEW_PNG_BYTES).unwrap(),
            MAX_PREVIEW_PNG_BYTES
        );
        assert!(
            validate_bounded_preview_len(MAX_PREVIEW_PNG_BYTES + 1, MAX_PREVIEW_PNG_BYTES).is_err()
        );
    }

    #[test]
    fn thumbnail_dimensions_preserve_aspect_ratio_inside_320x200() {
        assert_eq!(
            compute_thumbnail_dimensions(3840, 2160, THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT),
            (320, 180)
        );
        assert_eq!(
            compute_thumbnail_dimensions(1920, 1200, THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT),
            (320, 200)
        );
        assert_eq!(
            compute_thumbnail_dimensions(1000, 1000, THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT),
            (200, 200)
        );
        assert_eq!(
            compute_thumbnail_dimensions(240, 160, THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT),
            (240, 160)
        );
    }

    #[test]
    fn downscale_thumbnail_png_shrinks_1080p_png_to_320x180_and_reduces_bytes() {
        let (w, h) = (1280u32, 720u32);
        let mut rgb = vec![0u8; (w * h * 3) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let off = (y * w as usize + x) * 3;
                rgb[off] = ((x * 3 + y * 5) & 0xFF) as u8;
                rgb[off + 1] = ((x ^ y) & 0xFF) as u8;
                rgb[off + 2] = ((y * 7) & 0xFF) as u8;
            }
        }
        let raw_png = encode_png_rgb(w, h, &rgb).expect("encode 720p PNG");
        let scaled_png =
            downscale_thumbnail_png(raw_png.clone(), THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT);
        assert!(scaled_png.len() < raw_png.len());
        assert!(scaled_png.len() < 120 * 1024);

        let decoded = decode_png_rgb_or_rgba(&scaled_png).expect("decode scaled PNG");
        assert_eq!((decoded.width, decoded.height), (320, 180));
        assert_eq!(decoded.bpp, 3);

        // Already-small PNG stays untouched.
        let untouched = downscale_thumbnail_png(
            scaled_png.clone(),
            THUMBNAIL_MAX_WIDTH,
            THUMBNAIL_MAX_HEIGHT,
        );
        assert_eq!(untouched, scaled_png);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn read_bounded_istream_bytes_reads_exact_bytes_and_rejects_oversized() {
        use super::imp::read_bounded_istream_bytes;
        use windows::Win32::UI::Shell::SHCreateMemStream;

        let sample = b"\x89PNG\r\n\x1a\nhello-preview-payload";
        // SAFETY: Creates an in-memory COM `IStream` initialized from `sample` for unit testing.
        let stream = unsafe { SHCreateMemStream(Some(sample)) }.expect("mem stream");
        // SAFETY: `stream` is a valid in-memory COM `IStream`.
        let read = unsafe { read_bounded_istream_bytes(&stream, 1024) }.unwrap();
        assert_eq!(read, sample);

        // SAFETY: Creates a second in-memory COM `IStream` to test bounded cap rejection.
        let stream2 = unsafe { SHCreateMemStream(Some(sample)) }.expect("mem stream");
        // SAFETY: `stream2` is a valid in-memory COM `IStream`.
        let err = unsafe { read_bounded_istream_bytes(&stream2, 8) }.unwrap_err();
        assert!(err.contains("exceeds bounded size cap"));
    }
}
