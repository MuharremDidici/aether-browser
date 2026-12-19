/// All 15 supported Aether Browser UI locales (`en`, `tr`, `de`, `fr`, `es`,
/// RTL `ar`, `he`, `fa`, CJK `ja`, `zh-CN`, `zh-TW`, `ko`, and Slavic `ru`, `uk`, `pl`).
pub const SUPPORTED_LOCALES: &[&str] = &[
    "en", "tr", "de", "fr", "es", "ar", "he", "fa", "ja", "zh-CN", "zh-TW", "ko", "ru", "uk", "pl",
];

/// Returns `true` when the locale code represents a Right-to-Left script (`ar`, `he`, `fa`).
pub fn is_rtl_locale(locale: &str) -> bool {
    let primary = locale
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(primary.as_str(), "ar" | "he" | "fa" | "iw")
}

/// Normalizes a BCP-47 locale tag (e.g. `"zh-Hans-CN"`, `"ar-SA"`, `"iw"`, `"en_US"`)
/// to one of the 15 canonical entries in [`SUPPORTED_LOCALES`], defaulting to `"en"`.
pub fn normalize_locale(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "en";
    }
    let normalized = trimmed.replace('_', "-").to_ascii_lowercase();
    if normalized == "zh-tw"
        || normalized == "zh-hk"
        || normalized == "zh-mo"
        || normalized.starts_with("zh-hant")
    {
        return "zh-TW";
    }
    if normalized == "zh"
        || normalized == "zh-cn"
        || normalized == "zh-sg"
        || normalized.starts_with("zh-hans")
    {
        return "zh-CN";
    }
    let primary = normalized.split('-').next().unwrap_or("");
    match primary {
        "tr" => "tr",
        "de" => "de",
        "fr" => "fr",
        "es" => "es",
        "ar" => "ar",
        "he" | "iw" => "he",
        "fa" => "fa",
        "ja" => "ja",
        "ko" => "ko",
        "ru" => "ru",
        "uk" => "uk",
        "pl" => "pl",
        _ => "en",
    }
}

/// Maps a Windows Win32 `LANGID` primary language identifier (`lang_id & 0x03FF`)
/// to the legacy 5-locale set (`"tr"`, `"de"`, `"fr"`, `"es"`, or `"en"`).
pub fn map_win32_lang_id_to_locale(lang_id: u16) -> &'static str {
    match lang_id & 0x03FF {
        0x1F => "tr",
        0x07 => "de",
        0x0C => "fr",
        0x0A => "es",
        _ => "en",
    }
}

/// Maps a Windows Win32 `LANGID` (primary + sublanguage) to all 15 supported
/// Aether Browser v4+ locales (`en`, `tr`, `de`, `fr`, `es`, `ar`, `he`, `fa`, `ja`,
/// `zh-CN`, `zh-TW`, `ko`, `ru`, `uk`, `pl`).
pub fn map_win32_lang_id_to_supported_locale(lang_id: u16) -> &'static str {
    let primary = lang_id & 0x03FF;
    let sub = (lang_id >> 10) & 0x3F;
    match primary {
        0x1F => "tr",
        0x07 => "de",
        0x0C => "fr",
        0x0A => "es",
        0x01 => "ar",
        0x0D => "he",
        0x29 => "fa",
        0x11 => "ja",
        0x04 => match sub {
            0x01 | 0x03 | 0x05 => "zh-TW",
            _ => "zh-CN",
        },
        0x12 => "ko",
        0x19 => "ru",
        0x22 => "uk",
        0x15 => "pl",
        _ => "en",
    }
}

/// Detects the current OS user UI language for initial browser defaults.
///
/// On Windows, queries `GetUserDefaultUILanguage`; on non-Windows platforms returns `"en"`.
pub fn detect_os_language() -> String {
    #[cfg(windows)]
    {
        // SAFETY: `GetUserDefaultUILanguage` takes no pointers and returns the user UI LANGID.
        let lang_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        map_win32_lang_id_to_locale(lang_id).to_string()
    }
    #[cfg(not(windows))]
    {
        "en".to_string()
    }
}
