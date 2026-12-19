use super::BrowserSettings;

/// Parses an `"HH:MM"` 24-hour time string into minutes since midnight (`0..1440`),
/// clamping hours to `0..=23` and minutes to `0..=59`, or returning `fallback` on invalid input.
pub fn parse_time_minutes(hhmm: &str, fallback: u16) -> u16 {
    let Some((h_str, m_str)) = hhmm.trim().split_once(':') else {
        return fallback;
    };
    let h_str = h_str.trim();
    let m_str = m_str.trim();
    if h_str.is_empty()
        || m_str.is_empty()
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
    {
        return fallback;
    }
    let (Ok(hours), Ok(mins)) = (h_str.parse::<u16>(), m_str.parse::<u16>()) else {
        return fallback;
    };
    hours.min(23) * 60 + mins.min(59)
}

/// Resolves the effective global theme for a specific minute of the day (`0..1440`),
/// matching frontend `resolveScheduledTheme` for both normal and overnight schedules.
pub fn resolve_scheduled_theme_at(settings: &BrowserSettings, minutes_of_day: u16) -> String {
    if !settings.theme_schedule_enabled {
        return settings.theme.clone();
    }
    let light_start = parse_time_minutes(&settings.theme_schedule_light_start, 7 * 60);
    let dark_start = parse_time_minutes(&settings.theme_schedule_dark_start, 20 * 60);

    let light_theme = if settings.theme_schedule_light_theme.trim().is_empty() {
        "light".to_string()
    } else {
        settings.theme_schedule_light_theme.clone()
    };
    let dark_theme = if settings.theme_schedule_dark_theme.trim().is_empty() {
        "dark".to_string()
    } else {
        settings.theme_schedule_dark_theme.clone()
    };

    if light_start == dark_start {
        return light_theme;
    }

    let current = minutes_of_day % (24 * 60);
    let is_daytime = if light_start < dark_start {
        current >= light_start && current < dark_start
    } else {
        current >= light_start || current < dark_start
    };

    if is_daytime {
        light_theme
    } else {
        dark_theme
    }
}

#[cfg(windows)]
fn local_minutes_of_day() -> u16 {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lpSystemTime: *mut SystemTime);
    }
    let mut st = SystemTime::default();
    // SAFETY: `st` is a valid stack-allocated `SYSTEMTIME` struct passed to Win32 `GetLocalTime`.
    unsafe { GetLocalTime(&mut st) };
    (st.hour % 24) * 60 + (st.minute % 60)
}

#[cfg(not(windows))]
fn local_minutes_of_day() -> u16 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs % 86_400) / 60) as u16
}

/// Resolves the active global theme for `settings`, evaluating the day/night schedule
/// against the current local time when `theme_schedule_enabled` is true.
pub fn effective_global_theme(settings: &BrowserSettings) -> String {
    if !settings.theme_schedule_enabled {
        return settings.theme.clone();
    }
    resolve_scheduled_theme_at(settings, local_minutes_of_day())
}
