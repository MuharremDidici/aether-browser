use super::super::AsWebViewRef;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};

/// Windows Clipboard privacy metadata formats that exclude copied secrets from
/// clipboard monitors, Windows Clipboard History (`Win+V`), and Cloud Clipboard sync.
pub(super) const CLIPBOARD_PRIVACY_FORMATS: [(&str, u32); 3] = [
    ("ExcludeClipboardContentFromMonitorProcessing", 1),
    ("CanIncludeInClipboardHistory", 0),
    ("CanUploadToCloudClipboard", 0),
];

/// Places a 4-byte `DWORD` value under a registered custom Windows clipboard format on an
/// already-open clipboard, freeing the `HGLOBAL` on any error path.
///
/// # Safety
/// Caller must hold the Win32 clipboard open on the current thread via `OpenClipboard`.
unsafe fn set_clipboard_dword_format(format_name: PCWSTR, value: u32) -> bool {
    let fmt = RegisterClipboardFormatW(format_name);
    if fmt == 0 {
        return false;
    }
    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>()) else {
        return false;
    };
    let ptr = GlobalLock(hmem) as *mut u32;
    if ptr.is_null() {
        let _ = GlobalFree(Some(hmem));
        return false;
    }
    *ptr = value;
    let _ = GlobalUnlock(hmem);
    if SetClipboardData(fmt, Some(HANDLE(hmem.0))).is_ok() {
        true
    } else {
        let _ = GlobalFree(Some(hmem));
        false
    }
}

/// Attaches Windows clipboard privacy metadata (`ExcludeClipboardContentFromMonitorProcessing`,
/// `CanIncludeInClipboardHistory = 0`, `CanUploadToCloudClipboard = 0`) to the open clipboard.
///
/// # Safety
/// Caller must hold the Win32 clipboard open on the current thread via `OpenClipboard`.
unsafe fn apply_clipboard_privacy_metadata() {
    for &(format_name, value) in &CLIPBOARD_PRIVACY_FORMATS {
        let name_h = HSTRING::from(format_name);
        let _ = set_clipboard_dword_format(PCWSTR(name_h.as_ptr()), value);
    }
}

/// Writes UTF-16 text to the Windows clipboard with Windows clipboard privacy metadata
/// (`ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory = 0`,
/// `CanUploadToCloudClipboard = 0`), properly freeing `HGLOBAL` on any error and zeroizing
/// the temporary UTF-16 buffer across all exit paths.
pub fn write_text_to_clipboard(text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    // SAFETY: Standard Win32 clipboard ownership sequence on the current thread; `GlobalAlloc`
    // yields a writable buffer of `byte_len` bytes disjoint from `wide`, it is unlocked before
    // ownership transfers to `SetClipboardData`, and freed on every error path before `CloseClipboard`.
    let ok = unsafe {
        if OpenClipboard(None).is_err() {
            false
        } else {
            let _ = EmptyClipboard();
            let byte_len = wide.len() * std::mem::size_of::<u16>();
            let mut copied = false;
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
                let ptr = GlobalLock(hmem) as *mut u16;
                if ptr.is_null() {
                    let _ = GlobalFree(Some(hmem));
                } else {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    let _ = GlobalUnlock(hmem);
                    // CF_UNICODETEXT = 13; on success Windows owns hmem, on failure we must free it
                    if SetClipboardData(13, Some(HANDLE(hmem.0))).is_ok() {
                        apply_clipboard_privacy_metadata();
                        copied = true;
                    } else {
                        let _ = GlobalFree(Some(hmem));
                    }
                }
            }
            let _ = CloseClipboard();
            copied
        }
    };
    aether_vault::zeroize_u16_slice(&mut wide);
    ok
}

/// Returns the bounded prefix of `units` up to the first NUL or `max_units` / `byte_size / 2`.
pub(super) fn bounded_utf16_nul_slice(units: &[u16], byte_size: usize, max_units: usize) -> &[u16] {
    let cap = (byte_size / std::mem::size_of::<u16>())
        .min(max_units)
        .min(units.len());
    let mut len = 0usize;
    while len < cap && units[len] != 0 {
        len += 1;
    }
    &units[..len]
}

/// Reads bounded `CF_UNICODETEXT` from an already-open Windows clipboard.
///
/// # Safety
/// Caller must hold the Win32 clipboard open via `OpenClipboard` on the current thread so the
/// `CF_UNICODETEXT` handle stays valid and locked reads of `max_units` (`<= byte_size / 2`)
/// `u16` elements from the `GlobalAlloc`-aligned pointer remain in bounds until `GlobalUnlock`.
unsafe fn read_open_clipboard_text() -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    const MAX_U16_UNITS: usize = 1024 * 1024;
    let Ok(handle) = GetClipboardData(CF_UNICODETEXT) else {
        return None;
    };
    let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
    let byte_size = GlobalSize(hmem);
    let max_units = (byte_size / std::mem::size_of::<u16>()).min(MAX_U16_UNITS);
    if max_units == 0 {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u16;
    if ptr.is_null() {
        return None;
    }
    let raw_units = std::slice::from_raw_parts(ptr, max_units);
    let nul_bounded = bounded_utf16_nul_slice(raw_units, byte_size, MAX_U16_UNITS);
    let text = String::from_utf16_lossy(nul_bounded);
    let _ = GlobalUnlock(hmem);
    Some(text)
}

/// Reads UTF-16 text (`CF_UNICODETEXT`) from the Windows clipboard, bounded by `GlobalSize` and 1M UTF-16 code units.
pub fn read_text_from_clipboard() -> Option<String> {
    // SAFETY: Holds the clipboard open via `OpenClipboard(None)` for `read_open_clipboard_text`
    // and pairs it with `CloseClipboard()` before returning.
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = read_open_clipboard_text();
        let _ = CloseClipboard();
        result
    }
}

/// Clears the Windows clipboard (`EmptyClipboard`) only if its `CF_UNICODETEXT` matches `expected`.
/// Opens the clipboard once so the read-compare-empty sequence is atomic against other clipboard writers,
/// and zeroizes the temporary clipboard copy immediately after comparison.
pub fn clear_clipboard_if_matches(expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    // SAFETY: Holds the clipboard open via `OpenClipboard(None)` for `read_open_clipboard_text`
    // and conditional `EmptyClipboard()`, pairing with `CloseClipboard()` before returning.
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let cleared = match read_open_clipboard_text() {
            Some(mut current) => {
                let matches = current == expected;
                aether_vault::zeroize_string(&mut current);
                matches && EmptyClipboard().is_ok()
            }
            None => false,
        };
        let _ = CloseClipboard();
        cleared
    }
}

/// Pastes clipboard text into the active focused element of `webview` via CDP `Input.insertText`,
/// falling back to direct activeElement insertion for inputs, textareas, and contentEditable nodes,
/// and zeroizing all temporary plaintext `String` copies immediately after use.
pub fn paste_text_in_tab<W: AsWebViewRef + ?Sized>(webview: &W) {
    let Some(mut text) = read_text_from_clipboard() else {
        return;
    };
    if text.is_empty() {
        aether_vault::zeroize_string(&mut text);
        return;
    }
    // SAFETY: Invokes COM `ICoreWebView2::CallDevToolsProtocolMethod` on the live UI STA WebView2
    // instance with valid UTF-16 method and JSON parameter strings.
    let cdp_ok = unsafe {
        if let Some(core) = webview.wv_core() {
            let mut params_json = serde_json::json!({ "text": &text }).to_string();
            let params_h = HSTRING::from(params_json.as_str());
            let ok = core
                .CallDevToolsProtocolMethod(windows::core::w!("Input.insertText"), &params_h, None)
                .is_ok();
            aether_vault::zeroize_string(&mut params_json);
            ok
        } else {
            false
        }
    };
    if !cdp_ok {
        let mut text_literal = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
        let mut js = format!(
            r#"(() => {{
  const text = {text_literal};
  const el = document.activeElement;
  if (!el) return;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {{
    const s = typeof el.selectionStart === 'number' ? el.selectionStart : el.value.length;
    const e = typeof el.selectionEnd === 'number' ? el.selectionEnd : s;
    const next = el.value.slice(0, s) + text + el.value.slice(e);
    const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && desc.set) desc.set.call(el, next);
    else el.value = next;
    try {{ el.setSelectionRange(s + text.length, s + text.length); }} catch (_) {{}}
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  }} else if (el.isContentEditable) {{
    document.execCommand('insertText', false, text);
  }}
}})()"#
        );
        aether_vault::zeroize_string(&mut text_literal);
        let _ = webview.wv_eval(&js);
        aether_vault::zeroize_string(&mut js);
    }
    aether_vault::zeroize_string(&mut text);
}
