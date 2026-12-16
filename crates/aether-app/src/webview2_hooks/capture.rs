//! Live tab thumbnail capture via `ICoreWebView2::CapturePreview` (PNG) with bounded `IStream` reads.

#![allow(dead_code)]

/// Default maximum byte size for a captured tab thumbnail PNG (2 MB).
pub const MAX_PREVIEW_PNG_BYTES: usize = 2 * 1024 * 1024;

#[allow(dead_code)]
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

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::{validate_bounded_preview_len, MAX_PREVIEW_PNG_BYTES};
    use std::sync::{mpsc, Arc, Mutex};
    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    pub(super) unsafe fn read_bounded_istream_bytes(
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
    /// reading the `IStream` up to `max_bytes` and invoking `on_done` with the PNG bytes.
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

        unsafe {
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                finish(Err("CreateStreamOnHGlobal failed".to_string()));
                return;
            };
            let stream_clone = stream.clone();
            let cb_done = Arc::clone(&cb_slot);
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                let res = if hr.is_err() {
                    Err(format!("CapturePreview failed (hr={hr:?})"))
                } else {
                    read_bounded_istream_bytes(&stream_clone, max_bytes)
                };
                if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                    cb(res);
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

    /// Asynchronously captures a live tab preview PNG capped at [`MAX_PREVIEW_PNG_BYTES`] (2 MB).
    pub fn capture_tab_preview_png<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
    where
        F: FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    {
        capture_tab_preview_png_with_limit(webview, MAX_PREVIEW_PNG_BYTES, on_done);
    }

    /// Captures a live tab preview PNG synchronously on the UI STA thread via `wait_with_pump`,
    /// capped at [`MAX_PREVIEW_PNG_BYTES`] (2 MB).
    pub fn capture_tab_preview_png_sync<W: AsWebViewRef + ?Sized>(
        webview: &W,
    ) -> Result<Vec<u8>, String> {
        let (tx, rx) = mpsc::channel();
        capture_tab_preview_png(webview, move |res| {
            let _ = tx.send(res);
        });
        webview2_com::wait_with_pump(rx).map_err(|e| format!("CapturePreview wait failed: {e}"))?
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

    pub fn capture_tab_preview_png_sync<W: AsWebViewRef + ?Sized>(
        _webview: &W,
    ) -> Result<Vec<u8>, String> {
        Err("CapturePreview unsupported on non-Windows".into())
    }
}

pub use imp::{
    capture_tab_preview_png, capture_tab_preview_png_sync, capture_tab_preview_png_with_limit,
};

#[cfg(test)]
mod tests {
    use super::{validate_bounded_preview_len, MAX_PREVIEW_PNG_BYTES};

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

    #[cfg(target_os = "windows")]
    #[test]
    fn read_bounded_istream_bytes_reads_exact_bytes_and_rejects_oversized() {
        use super::imp::read_bounded_istream_bytes;
        use windows::Win32::UI::Shell::SHCreateMemStream;

        let sample = b"\x89PNG\r\n\x1a\nhello-preview-payload";
        let stream = unsafe { SHCreateMemStream(Some(sample)) }.expect("mem stream");
        let read = unsafe { read_bounded_istream_bytes(&stream, 1024) }.unwrap();
        assert_eq!(read, sample);

        let stream2 = unsafe { SHCreateMemStream(Some(sample)) }.expect("mem stream");
        let err = unsafe { read_bounded_istream_bytes(&stream2, 8) }.unwrap_err();
        assert!(err.contains("exceeds bounded size cap"));
    }
}
