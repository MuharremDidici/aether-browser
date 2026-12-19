use super::policy::is_launchable_external_protocol_uri;
use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ, REG_EXPAND_SZ,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::{
    AssocQueryStringW, ShellExecuteW, ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_EXECUTABLE,
    ASSOCSTR_FRIENDLYAPPNAME,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn is_valid_scheme_token(scheme: &str) -> bool {
    let bytes = scheme.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Queries the Windows protocol handler association for `scheme`, returning the registered
/// friendly application name (or executable stem / protocol name) when registered, or `None`.
pub(super) fn lookup_registered_protocol_app(scheme: &str) -> Option<String> {
    if !is_valid_scheme_token(scheme) {
        return None;
    }
    let scheme_lower = scheme.to_ascii_lowercase();
    let scheme_h = HSTRING::from(scheme_lower.as_str());

    let assoc_query = |kind: ASSOCSTR| -> Option<String> {
        let mut cch = 0u32;
        // SAFETY: `scheme_h` is a valid `HSTRING`; null output buffer queries required character length into `cch`.
        let hr_len = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                kind,
                &scheme_h,
                PCWSTR::null(),
                None,
                &mut cch,
            )
        };
        if !hr_len.is_ok() || !(2..=1024).contains(&cch) {
            return None;
        }
        let mut buf = vec![0u16; cch as usize];
        // SAFETY: `buf` is allocated to `cch` UTF-16 code units matching the size parameter passed to `AssocQueryStringW`.
        let hr_val = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                kind,
                &scheme_h,
                PCWSTR::null(),
                Some(PWSTR(buf.as_mut_ptr())),
                &mut cch,
            )
        };
        if !hr_val.is_ok() {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let decoded = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    };

    if let Some(friendly) = assoc_query(ASSOCSTR_FRIENDLYAPPNAME) {
        return Some(friendly);
    }
    if let Some(exe_path) = assoc_query(ASSOCSTR_EXECUTABLE) {
        let stem = std::path::Path::new(&exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return Some(stem.unwrap_or(scheme_lower));
    }

    // Registry fallback: HKEY_CLASSES_ROOT\<scheme> must contain "URL Protocol"
    let mut hkey = HKEY::default();
    // SAFETY: `scheme_h` is a valid `HSTRING` and `hkey` receives an owned read-only key handle closed on exit.
    if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &scheme_h, Some(0), KEY_READ, &mut hkey) }.is_err()
    {
        return None;
    }
    let mut cb = 0u32;
    // SAFETY: `hkey` is an open registry key; null output buffer only checks presence of `"URL Protocol"`.
    let has_url_protocol =
        unsafe { RegQueryValueExW(hkey, w!("URL Protocol"), None, None, None, Some(&mut cb)) }
            .is_ok();
    if !has_url_protocol {
        // SAFETY: Closes the open registry key handle owned by this function.
        let _ = unsafe { RegCloseKey(hkey) };
        return None;
    }

    let mut val_type = REG_VALUE_TYPE(0);
    let mut byte_len = 0u32;
    let mut resolved_name = None;
    // SAFETY: `hkey` is open; null output buffer queries the default value's type and byte length.
    if unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
    }
    .is_ok()
        && (val_type == REG_SZ || val_type == REG_EXPAND_SZ)
        && (2..=2048).contains(&byte_len)
    {
        let mut bytes = vec![0u8; byte_len as usize];
        // SAFETY: `bytes` is allocated to `byte_len` bytes matching the length parameter passed to `RegQueryValueExW`.
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut val_type),
                Some(bytes.as_mut_ptr()),
                Some(&mut byte_len),
            )
        }
        .is_ok()
        {
            let u16_slice: Vec<u16> = bytes[..byte_len as usize]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = u16_slice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(u16_slice.len());
            let raw_desc = String::from_utf16_lossy(&u16_slice[..end]);
            let trimmed = raw_desc.trim();
            let stripped = if trimmed
                .get(..4)
                .is_some_and(|p| p.eq_ignore_ascii_case("url:"))
            {
                trimmed[4..].trim()
            } else {
                trimmed
            };
            if !stripped.is_empty() {
                resolved_name = Some(stripped.to_string());
            }
        }
    }
    // SAFETY: Closes the open registry key handle owned by this function.
    let _ = unsafe { RegCloseKey(hkey) };
    Some(resolved_name.unwrap_or(scheme_lower))
}

pub(super) fn launch_external_uri_safely(raw_uri: &str) -> Result<(), String> {
    let trimmed = raw_uri.trim();
    if !is_launchable_external_protocol_uri(trimmed) {
        return Err("Blocked or invalid external protocol URI".to_string());
    }
    let uri_h = HSTRING::from(trimmed);
    // SAFETY: `uri_h` is a validated null-terminated `HSTRING` passed to `ShellExecuteW("open", ...)`.
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &uri_h,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = res.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed with code {code}"))
    }
}
