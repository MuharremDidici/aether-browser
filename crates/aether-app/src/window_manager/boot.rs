//! Chrome WebView2 boot script construction, initial creation, and fallback reveal timer.

use super::{should_dispatch_chrome_ipc, window_raw_hwnd};
use crate::app_runtime::AppRuntime;
use crate::compositor;
use crate::events::UserEvent;
use crate::webview2_hooks::{self, AetherWebView, ChromeWebViewSpec};
use std::sync::Arc;
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use tao::window::{Window, WindowId};

#[cfg(target_os = "windows")]
const CHROME_UI_INITIAL_URL: &str = "aether-chrome://localhost/index.html";

pub(super) fn resolve_boot_accent_hex_for_polarity(
    accent_id: &str,
    custom_accent_hex: &str,
    is_dark: bool,
) -> String {
    let custom = custom_accent_hex.trim();
    if (accent_id.eq_ignore_ascii_case("custom") || !custom.is_empty())
        && custom.starts_with('#')
        && (custom.len() == 4 || custom.len() == 7)
        && custom[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return custom.to_ascii_lowercase();
    }
    match accent_id.trim().to_ascii_lowercase().as_str() {
        "cobalt" => {
            if is_dark {
                "#5b8def"
            } else {
                "#2563eb"
            }
        }
        "indigo" => {
            if is_dark {
                "#818cf8"
            } else {
                "#4338ca"
            }
        }
        "emerald" => {
            if is_dark {
                "#10b981"
            } else {
                "#047857"
            }
        }
        "cyan" => {
            if is_dark {
                "#06b6d4"
            } else {
                "#0e7490"
            }
        }
        "violet" => {
            if is_dark {
                "#a78bfa"
            } else {
                "#6d28d9"
            }
        }
        "rose" => {
            if is_dark {
                "#f43f5e"
            } else {
                "#be123c"
            }
        }
        "amber" => {
            if is_dark {
                "#f59e0b"
            } else {
                "#b45309"
            }
        }
        "sky" => {
            if is_dark {
                "#0ea5e9"
            } else {
                "#0369a1"
            }
        }
        "teal" => {
            if is_dark {
                "#14b8a6"
            } else {
                "#0f766e"
            }
        }
        _ => {
            if is_dark {
                "#5b8def"
            } else {
                "#2563eb"
            }
        }
    }
    .to_string()
}

#[cfg(test)]
pub(super) fn resolve_boot_accent_hex(accent_id: &str, custom_accent_hex: &str) -> String {
    resolve_boot_accent_hex_for_polarity(accent_id, custom_accent_hex, true)
}

/// Builds a tiny, CSP-safe `AddScriptToExecuteOnDocumentCreated` boot script injected into
/// `chrome_webview` before `Navigate("aether-chrome://localhost/index.html")` so first paint
/// applies `data-theme`, `html.aether-mica`, private/high-contrast flags, and `window.__AETHER_BOOT__`
/// with zero white flash.
pub(crate) fn build_chrome_boot_script(
    theme: &str,
    settings: &aether_core::models::BrowserSettings,
    mica_active: bool,
    is_private: bool,
) -> String {
    let clean_theme = if theme.trim().is_empty() {
        "dark"
    } else {
        theme.trim()
    };
    let is_dark = is_private
        || aether_shell_native::ThemePreset::from_name_with_system(
            clean_theme,
            compositor::system_prefers_dark_theme(),
        )
        .is_dark();
    let accent_color = if is_private {
        if settings.high_contrast {
            "#c4b5fd".to_string()
        } else {
            "#a78bfa".to_string()
        }
    } else {
        resolve_boot_accent_hex_for_polarity(
            &settings.accent_id,
            &settings.custom_accent_hex,
            is_dark,
        )
    };
    let eco_mode = serde_json::to_value(settings.eco.mode)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| "eco".to_string());
    let chrome_style = if (settings.tab_layout == "horizontal"
        && settings.chrome_style == "spatial")
        || settings.chrome_style.trim().is_empty()
    {
        "island"
    } else {
        settings.chrome_style.trim()
    };
    let tab_layout = if settings.tab_layout.trim() == "vertical" {
        "vertical"
    } else {
        "horizontal"
    };
    let boot_json = serde_json::json!({
        "theme": clean_theme,
        "accentColor": accent_color,
        "accentId": settings.accent_id,
        "customAccentHex": settings.custom_accent_hex,
        "studioPalette": settings.studio_palette,
        "language": settings.language,
        "micaBackdrop": mica_active,
        "isPrivate": is_private,
        "highContrast": settings.high_contrast,
        "ecoMode": eco_mode,
        "eco": { "mode": eco_mode },
        "chromeStyle": chrome_style,
        "tabLayout": tab_layout,
    })
    .to_string();
    format!(
        "(()=>{{try{{const r=document.documentElement;const b={boot_json};window.__AETHER_BOOT__=b;r.setAttribute('data-theme',b.theme);if(b.tabLayout)r.setAttribute('data-tab-layout',b.tabLayout);if(b.micaBackdrop){{r.classList.add('aether-mica');r.setAttribute('data-mica-backdrop','true');}}if(b.isPrivate){{r.classList.add('aether-private-mode','dark');r.setAttribute('data-private-mode','true');}}if(b.highContrast)r.classList.add('high-contrast');const t=b.theme;const dk=b.isPrivate||t==='dark'||t==='midnight'||t==='nord'||t==='rose-pine'||t==='forest'||((t==='system'||t==='auto')&&window.matchMedia&&window.matchMedia('(prefers-color-scheme:dark)').matches);if(dk)r.classList.add('dark');if(!b.isPrivate&&t!=='dark'&&t!=='light'&&t!=='system'&&t!=='auto')r.classList.add('theme-'+t);if(b.eco&&b.eco.mode==='ultra-eco')r.classList.add('eco-reduced-motion','aether-eco');r.style.setProperty('--aether-accent',b.accentColor);}}catch(_){{}}}})();"
    )
}

pub(super) struct ChromeWebViewBootConfig<'a> {
    pub(super) mica_active: bool,
    pub(super) initial_theme: &'a str,
    pub(super) bg_colorref: u32,
    pub(super) is_private: bool,
}

pub(super) fn build_chrome_webview_for_window(
    window: &Window,
    window_id: WindowId,
    runtime: &Arc<AppRuntime>,
    proxy: EventLoopProxy<UserEvent>,
    boot: ChromeWebViewBootConfig<'_>,
) -> Result<AetherWebView, String> {
    let ChromeWebViewBootConfig {
        mica_active,
        initial_theme,
        bg_colorref,
        is_private,
    } = boot;
    let initial_phys = window.inner_size();
    let boot_script = runtime
        .storage
        .lock()
        .map(|s| build_chrome_boot_script(initial_theme, s.settings_ref(), mica_active, is_private))
        .unwrap_or_else(|_| {
            build_chrome_boot_script(
                initial_theme,
                &aether_core::models::BrowserSettings::default(),
                mica_active,
                is_private,
            )
        });
    let ipc_proxy = proxy.clone();
    // Keep `visible: false` and `initial_url: ""` during creation so we set the theme-matched
    // WebView2 DefaultBackgroundColor, preferred color scheme, and `NavigationStarting` guard
    // BEFORE revealing the controller and triggering a single clean navigation (zero white flash,
    // zero NavigationStarting race).
    let spec = ChromeWebViewSpec {
        bounds: (
            0,
            0,
            initial_phys.width.max(1) as i32,
            initial_phys.height.max(1) as i32,
        ),
        visible: false,
        z_order_bottom: true,
        transparent_background: mica_active,
        devtools_enabled: cfg!(debug_assertions),
        disable_reputation_checking: true,
        initial_url: String::new(),
        boot_script: Some(boot_script),
        expose_window_ipc: true,
        ipc_handler: Some(Arc::new(move |_source, raw| {
            let _ = ipc_proxy.send_event(UserEvent::IpcRequest {
                window_id,
                raw: raw.to_string(),
            });
        })),
        ipc_origin_verifier: Some(Arc::new(|uri| {
            let ok = should_dispatch_chrome_ipc(uri);
            if !ok {
                eprintln!("[aether] dropped IPC message from untrusted URI: {uri}");
            }
            ok
        })),
        protocol_handler: Some(Arc::new(crate::assets::handle_aether_protocol)),
    };

    let raw_hwnd = window_raw_hwnd(window);
    let env_mgr = runtime.get_or_init_tab_env_manager(raw_hwnd, None);
    let chrome_webview = {
        #[cfg(target_os = "windows")]
        {
            let parent = windows::Win32::Foundation::HWND(raw_hwnd as *mut _);
            webview2_hooks::env_manager::create_chrome_webview_unlocked(&env_mgr, parent, spec)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let mut mgr = env_mgr.lock().unwrap_or_else(|e| e.into_inner());
            mgr.create_chrome_webview(raw_hwnd, spec)
        }
    }
    .map_err(|e| format!("Failed to create Chrome WebView2: {e}"))?;

    compositor::apply_webview_theme_background(&chrome_webview, bg_colorref, mica_active);
    webview2_hooks::set_preferred_color_scheme(&chrome_webview, initial_theme);
    // Re-read live client size after controller creation (`wait_with_pump` may have drained an
    // async `clamp_window_to_monitor` resize on laptops since `initial_phys` was captured).
    let current_phys = window.inner_size();
    webview2_hooks::sync_webview_to_client_rect(
        &chrome_webview,
        current_phys.width.max(1),
        current_phys.height.max(1),
    );
    webview2_hooks::attach_chrome_webview_hooks(
        &chrome_webview,
        window_id,
        runtime.shortcut_map.clone(),
        proxy,
    );
    #[cfg(target_os = "windows")]
    {
        chrome_webview
            .set_visible(true)
            .map_err(|e| format!("Failed to reveal Chrome WebView2: {e}"))?;
        chrome_webview
            .load_url(CHROME_UI_INITIAL_URL)
            .map_err(|e| format!("Failed to navigate Chrome WebView2: {e}"))?;
    }
    Ok(chrome_webview)
}

/// Maximum time an initial or secondary window stays hidden waiting for `chrome:ready`
/// before the safety fallback timer reveals it automatically.
pub(super) const WINDOW_REVEAL_FALLBACK_DELAY: Duration = Duration::from_millis(150);

pub(super) fn schedule_window_reveal_fallback(
    proxy: EventLoopProxy<UserEvent>,
    window_id: WindowId,
) {
    let fallback_proxy = proxy.clone();
    if let Err(err) = crate::browser::bg_pool::shared_timer_scheduler().schedule_after(
        WINDOW_REVEAL_FALLBACK_DELAY,
        move || {
            let _ = proxy.send_event(UserEvent::ShowWindowFallback(window_id));
        },
    ) {
        eprintln!("[aether-window] failed to schedule window reveal fallback: {err}");
        let _ = fallback_proxy.send_event(UserEvent::ShowWindowFallback(window_id));
    }
}

#[cfg(test)]
mod tests {
    use super::{build_chrome_boot_script, WINDOW_REVEAL_FALLBACK_DELAY};
    use aether_core::models::BrowserSettings;
    use std::time::Duration;

    #[test]
    fn window_reveal_fallback_delay_is_bounded_around_150ms() {
        assert_eq!(WINDOW_REVEAL_FALLBACK_DELAY, Duration::from_millis(150));
    }

    #[test]
    fn boot_script_emits_tab_layout_and_sets_data_tab_layout_pre_paint() {
        let mut settings = BrowserSettings {
            tab_layout: "horizontal".into(),
            ..BrowserSettings::default()
        };
        let horiz = build_chrome_boot_script("paper", &settings, true, false);
        assert!(horiz.contains("\"tabLayout\":\"horizontal\""));
        assert!(horiz.contains("r.setAttribute('data-tab-layout',b.tabLayout)"));

        settings.tab_layout = "vertical".into();
        let vert = build_chrome_boot_script("dark", &settings, false, false);
        assert!(vert.contains("\"tabLayout\":\"vertical\""));
    }
}
