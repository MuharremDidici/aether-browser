use super::AsWebViewRef;
use crate::events::UserEvent;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;

static RECORDING_SHORTCUT: AtomicBool = AtomicBool::new(false);

pub fn set_shortcut_recording(recording: bool) {
    RECORDING_SHORTCUT.store(recording, Ordering::Release);
}

static TAB_WINDOW_MAP: LazyLock<Mutex<HashMap<String, WindowId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_tab_window_id(tab_id: &str, window_id: WindowId) {
    if let Ok(mut map) = TAB_WINDOW_MAP.lock() {
        map.insert(tab_id.to_string(), window_id);
    }
}

pub fn unregister_tab_window_id(tab_id: &str) {
    if let Ok(mut map) = TAB_WINDOW_MAP.lock() {
        map.remove(tab_id);
    }
}

pub fn window_id_for_tab(tab_id: &str) -> Option<WindowId> {
    TAB_WINDOW_MAP
        .lock()
        .ok()
        .and_then(|map| map.get(tab_id).copied())
}

#[cfg(target_os = "windows")]
fn resolve_tab_window_id(tab_id: &str) -> Option<WindowId> {
    window_id_for_tab(tab_id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub vk: u32,
}

/// Detects Windows AltGr (`VK_LCONTROL` + `VK_RMENU` synthetic pair without `VK_RCONTROL`)
/// so layouts like Turkish Q (`@`, `€`, `{`, `}`, `\`, `|`) never trigger `Ctrl+Alt` shortcuts.
pub fn is_windows_alt_gr(lctrl: bool, rctrl: bool, ralt: bool) -> bool {
    lctrl && ralt && !rctrl
}

fn canonical_action_id(raw: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if let Some(suffix) = raw.strip_prefix("tab.select-") {
        if suffix.len() == 1 && matches!(suffix.as_bytes()[0], b'1'..=b'9') {
            return Cow::Owned(format!("tab.index.{suffix}"));
        }
    }
    match raw {
        "security.shieldPopover" => Cow::Borrowed("privacy.shieldPanel"),
        "nav.focus-omnibox" => Cow::Borrowed("nav.focusOmnibox"),
        "ui.command-palette" => Cow::Borrowed("view.commandPalette"),
        "view.settings" => Cow::Borrowed("app.settings"),
        "view.bookmarksPage" => Cow::Borrowed("tools.bookmarks"),
        "tools.readerMode" => Cow::Borrowed("view.readerMode"),
        _ => Cow::Borrowed(raw),
    }
}

fn parse_main_vk(key: &str) -> Option<u32> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "tab" => return Some(0x09),
        "enter" | "return" => return Some(0x0D),
        "esc" | "escape" => return Some(0x1B),
        "space" | "spacebar" => return Some(0x20),
        "pageup" | "pgup" => return Some(0x21),
        "pagedown" | "pgdn" => return Some(0x22),
        "end" => return Some(0x23),
        "home" => return Some(0x24),
        "left" | "arrowleft" => return Some(0x25),
        "up" | "arrowup" => return Some(0x26),
        "right" | "arrowright" => return Some(0x27),
        "down" | "arrowdown" => return Some(0x28),
        "insert" => return Some(0x2D),
        "del" | "delete" => return Some(0x2E),
        "backspace" => return Some(0x08),
        "+" | "plus" | "=" | "equal" => return Some(0xBB),
        "-" | "minus" => return Some(0xBD),
        "," | "comma" => return Some(0xBC),
        "." | "period" => return Some(0xBE),
        "/" | "slash" => return Some(0xBF),
        "\\" | "backslash" => return Some(0xDC),
        "[" | "bracketleft" => return Some(0xDB),
        "]" | "bracketright" => return Some(0xDD),
        ";" | "semicolon" => return Some(0xBA),
        "'" | "quote" => return Some(0xDE),
        "`" | "backquote" => return Some(0xC0),
        _ => {}
    }

    if let Some(num_str) = lower.strip_prefix('f') {
        if let Ok(n) = num_str.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x6F + n);
            }
        }
    }

    if trimmed.len() == 1 {
        let ch = trimmed.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as u32);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u32);
        }
    }

    None
}

/// Parses a canonical combo string like `"Ctrl+Alt+Shift+V"` or `"Ctrl+\\"` into a `KeyCombo`.
pub fn parse_key_combo(raw: &str) -> Option<KeyCombo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut main_key = String::new();

    if trimmed == "+" {
        main_key = "+".to_string();
    } else if let Some(prefix) = trimmed.strip_suffix("++") {
        main_key = "+".to_string();
        for part in prefix.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "commandorcontrol" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "" => {}
                _ => return None,
            }
        }
    } else {
        let parts: Vec<&str> = trimmed.split('+').collect();
        for (idx, part) in parts.iter().enumerate() {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if idx + 1 < parts.len() {
                match token.to_ascii_lowercase().as_str() {
                    "ctrl" | "control" | "cmd" | "command" | "commandorcontrol" => ctrl = true,
                    "alt" | "option" => alt = true,
                    "shift" => shift = true,
                    _ => return None,
                }
            } else {
                main_key = token.to_string();
            }
        }
    }

    let vk = parse_main_vk(&main_key)?;
    Some(KeyCombo {
        ctrl,
        shift,
        alt,
        vk,
    })
}

/// Returns `true` for standard web-editor/terminal shortcuts (`Ctrl+B/U/K/D/E/G`,
/// `Ctrl+Shift+C`, `Alt+Z/Up/Down`) that must pass through to web content tabs unless
/// the user explicitly configured an override binding for that combo.
pub fn is_web_editor_reserved_combo(combo: KeyCombo) -> bool {
    if combo.ctrl && !combo.shift && !combo.alt {
        return matches!(combo.vk, 0x42 | 0x55 | 0x4B | 0x44 | 0x45 | 0x47);
    }
    if combo.ctrl && combo.shift && !combo.alt {
        return combo.vk == 0x43;
    }
    if !combo.ctrl && !combo.shift && combo.alt {
        return matches!(combo.vk, 0x5A | 0x26 | 0x28);
    }
    false
}

/// Dynamic shortcut table synced from `BrowserSettings.shortcut_overrides`.
#[derive(Debug, Clone)]
pub struct ShortcutMap {
    bindings: HashMap<KeyCombo, String>,
    overridden_combos: HashSet<KeyCombo>,
}

impl Default for ShortcutMap {
    fn default() -> Self {
        let mut bindings = HashMap::new();
        let mut add = |ctrl: bool, shift: bool, alt: bool, vk: u32, id: &str| {
            bindings.insert(
                KeyCombo {
                    ctrl,
                    shift,
                    alt,
                    vk,
                },
                id.to_string(),
            );
        };

        // Defaults synchronized with src/shared/shortcuts.ts (with Vertical Tabs on Alt+Shift+V)
        add(true, false, false, 0x54, "tab.new");
        add(true, false, false, 0x57, "tab.close");
        add(true, false, false, 0x73, "tab.close");
        add(true, true, false, 0x54, "tab.reopen");
        add(true, true, false, 0x41, "tab.search");
        add(true, true, false, 0x45, "tab.hibernateAll");
        add(true, true, false, 0x43, "nav.copy-clean-url");
        add(false, false, true, 0x5A, "ui.toggle-zen-mode");
        add(true, true, false, 0x2E, "privacy.clear-data");
        add(true, true, false, 0x4E, "privacy.privateTab");
        add(true, false, false, 0x4E, "window.new");
        add(false, false, false, 0x72, "tools.findNext");
        add(false, true, false, 0x72, "tools.findPrev");
        add(true, false, false, 0x09, "tab.next");
        add(true, false, false, 0x22, "tab.next");
        add(true, true, false, 0x09, "tab.prev");
        add(true, false, false, 0x21, "tab.prev");
        for n in 1u32..=9 {
            add(true, false, false, 0x30 + n, &format!("tab.index.{n}"));
        }
        for n in 1u32..=9 {
            add(
                false,
                false,
                true,
                0x30 + n,
                &format!("workspace.select-{n}"),
            );
        }
        add(false, true, true, 0x50, "tab.pinEssential");
        add(true, false, true, 0xDC, "view.splitCycleLayout");
        add(false, false, true, 0x53, "view.compactSidebar");
        add(false, false, true, 0x47, "view.glance");
        add(true, true, false, 0x20, "tools.globalLauncher");
        add(false, false, true, 0x28, "workspace.next");
        add(false, false, true, 0x26, "workspace.prev");
        add(false, false, true, 0x4C, "workspace.lock");

        add(true, false, false, 0x4C, "nav.focusOmnibox");
        add(false, false, true, 0x44, "nav.focusOmnibox");
        add(false, false, false, 0x75, "nav.focusOmnibox");
        add(true, false, false, 0x4B, "view.commandPalette");
        add(true, true, false, 0x50, "view.commandPalette");
        add(true, false, false, 0x52, "nav.reload");
        add(false, false, false, 0x74, "nav.reload");
        add(true, true, false, 0x52, "nav.hardReload");
        add(true, false, false, 0x74, "nav.hardReload");
        add(false, false, true, 0x25, "nav.back");
        add(false, false, true, 0x27, "nav.forward");
        add(false, false, true, 0x24, "nav.home");

        add(true, false, false, 0x46, "tools.findInPage");
        add(true, false, false, 0x48, "tools.history");
        add(true, false, false, 0x4A, "tools.downloads");
        add(true, false, false, 0x44, "tools.bookmark");
        add(true, false, false, 0x42, "view.sidebar");
        add(true, true, false, 0x42, "view.bookmarksBar");
        add(false, true, true, 0x56, "view.verticalTabs");
        add(true, false, true, 0x52, "view.readerMode");
        add(true, true, false, 0x53, "tools.screenshot");
        add(true, true, false, 0x59, "tab.visual-switcher");
        add(true, true, false, 0x55, "privacy.shieldPanel");
        add(true, false, false, 0xBC, "app.settings");
        add(true, false, false, 0x50, "tools.print");
        add(true, false, false, 0x55, "tools.viewSource");
        add(true, false, false, 0xDC, "view.splitView");
        add(false, false, false, 0x7A, "window.fullscreen");
        add(false, false, false, 0x7B, "tools.devTools");
        add(true, true, false, 0x49, "tools.devTools");

        // Zoom shortcuts (both = / - / 0 and Numpad + / - / 0, with/without Shift for +)
        add(true, false, false, 0xBB, "view.zoomIn");
        add(true, true, false, 0xBB, "view.zoomIn");
        add(true, false, false, 0x6B, "view.zoomIn");
        add(true, true, false, 0x6B, "view.zoomIn");
        add(true, false, false, 0xBD, "view.zoomOut");
        add(true, true, false, 0xBD, "view.zoomOut");
        add(true, false, false, 0x6D, "view.zoomOut");
        add(true, true, false, 0x6D, "view.zoomOut");
        add(true, false, false, 0x30, "view.zoomReset");
        add(true, false, false, 0x60, "view.zoomReset");

        // Wave 2 extra defaults
        add(true, true, false, 0x4F, "tools.bookmarks");
        add(true, false, false, 0x4D, "tab.mute");
        add(true, false, false, 0x45, "nav.focusSearch");
        add(true, false, false, 0x47, "tools.findNext");
        add(true, true, false, 0x47, "tools.findPrev");

        Self {
            bindings,
            overridden_combos: HashSet::new(),
        }
    }
}

impl ShortcutMap {
    pub fn from_overrides(overrides: &HashMap<String, String>) -> Self {
        let mut map = Self::default();
        map.sync_overrides(overrides);
        map
    }

    pub fn sync_overrides(&mut self, overrides: &HashMap<String, String>) {
        *self = Self::default();
        for (raw_id, combo_str) in overrides {
            let action_id = canonical_action_id(raw_id.trim());
            if action_id.is_empty() {
                continue;
            }
            self.bindings
                .retain(|_, existing| canonical_action_id(existing).as_ref() != action_id.as_ref());
            if let Some(combo) = parse_key_combo(combo_str) {
                self.bindings.insert(combo, action_id.into_owned());
                self.overridden_combos.insert(combo);
            }
        }
    }

    /// Resolves `(vk, ctrl, shift, alt)` against the full canonical shortcut table.
    /// `chrome_webview` never emits `nav.escape` so Escape is never double-fired into Chrome UI.
    pub fn lookup(
        &self,
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
        is_chrome_webview: bool,
    ) -> Option<(String, bool)> {
        if vk == 0x1B && !ctrl && !shift && !alt {
            if is_chrome_webview {
                return None;
            }
            return Some(("nav.escape".to_string(), false));
        }
        let key = KeyCombo {
            ctrl,
            shift,
            alt,
            vk,
        };
        self.bindings.get(&key).map(|id| (id.clone(), true))
    }

    /// Resolves an accelerator key press inside WebView2 `AcceleratorKeyPressed`, letting
    /// default web-editor shortcuts (`Ctrl+B/U/K/D/E/G`, `Ctrl+Shift+C`, `Alt+Z/Up/Down`)
    /// pass through untouched to web tabs unless explicitly bound in `shortcut_overrides`.
    pub fn lookup_for_accelerator(
        &self,
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
        is_chrome_webview: bool,
    ) -> Option<(String, bool)> {
        if !is_chrome_webview {
            let key = KeyCombo {
                ctrl,
                shift,
                alt,
                vk,
            };
            if is_web_editor_reserved_combo(key) && !self.overridden_combos.contains(&key) {
                return None;
            }
        }
        self.lookup(vk, ctrl, shift, alt, is_chrome_webview)
    }
}

#[cfg(target_os = "windows")]
pub fn attach_accelerator_keys<W: AsWebViewRef + ?Sized>(
    webview: &W,
    window_id: WindowId,
    tab_id: Option<String>,
    is_chrome_webview: bool,
    shortcut_map: Arc<Mutex<ShortcutMap>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::AcceleratorKeyPressedEventHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_LCONTROL, VK_LMENU, VK_RCONTROL, VK_RMENU, VK_SHIFT,
    };

    if let Some(ref tid) = tab_id {
        register_tab_window_id(tid, window_id);
    }

    let Some(controller) = webview.wv_controller() else {
        return;
    };

    // SAFETY: Registers a WebView2 accelerator callback on the UI STA thread owning `controller`
    // and reads keyboard modifier state via Win32 `GetKeyState` inside the synchronous callback.
    unsafe {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_ctrl, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            let _ = args.KeyEventKind(&mut kind);
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }

            let mut vk = 0u32;
            let _ = args.VirtualKey(&mut vk);

            let lctrl = (GetKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0;
            let rctrl = (GetKeyState(VK_RCONTROL.0 as i32) as u16 & 0x8000) != 0;
            let lalt = (GetKeyState(VK_LMENU.0 as i32) as u16 & 0x8000) != 0;
            let ralt = (GetKeyState(VK_RMENU.0 as i32) as u16 & 0x8000) != 0;
            let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

            if is_windows_alt_gr(lctrl, rctrl, ralt) || vk == VK_RMENU.0 as u32 {
                return Ok(());
            }

            let ctrl = lctrl || rctrl;
            let alt = lalt || ralt;

            if is_chrome_webview && RECORDING_SHORTCUT.load(Ordering::Acquire) {
                return Ok(());
            }

            let matched = shortcut_map.lock().ok().and_then(|map| {
                map.lookup_for_accelerator(vk, ctrl, shift, alt, is_chrome_webview)
            });

            if let Some((shortcut_id, swallow)) = matched {
                if swallow {
                    let _ = args.SetHandled(true);
                }
                let target_window = tab_id
                    .as_deref()
                    .and_then(resolve_tab_window_id)
                    .unwrap_or(window_id);
                let _ = proxy.send_event(UserEvent::ShortcutTriggered {
                    window_id: Some(target_window),
                    shortcut_id,
                });
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn attach_accelerator_keys<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _window_id: WindowId,
    _tab_id: Option<String>,
    _is_chrome_webview: bool,
    _shortcut_map: Arc<Mutex<ShortcutMap>>,
    _proxy: EventLoopProxy<UserEvent>,
) {
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altgr_rejected_and_vertical_tabs_defaults_to_alt_shift_v() {
        assert!(is_windows_alt_gr(true, false, true));
        assert!(!is_windows_alt_gr(true, false, false));
        assert!(!is_windows_alt_gr(false, true, true));

        let map = ShortcutMap::default();
        assert_eq!(
            map.lookup(0x56, false, true, true, false),
            Some(("view.verticalTabs".to_string(), true))
        );
        // Ctrl+Shift+V must NOT steal paste-without-formatting
        assert_eq!(map.lookup(0x56, true, true, false, false), None);

        // Escape never emitted from chrome_webview, allowed without swallow from tab
        assert_eq!(map.lookup(0x1B, false, false, false, true), None);
        assert_eq!(
            map.lookup(0x1B, false, false, false, false),
            Some(("nav.escape".to_string(), false))
        );
    }

    #[test]
    fn dynamic_shortcut_overrides_replace_defaults_and_handle_aliases() {
        let mut overrides = HashMap::new();
        overrides.insert("tab.new".to_string(), "Ctrl+Alt+T".to_string());
        overrides.insert("privacy.shieldPanel".to_string(), "Alt+S".to_string());
        let map = ShortcutMap::from_overrides(&overrides);

        assert_eq!(map.lookup(0x54, true, false, false, false), None);
        assert_eq!(
            map.lookup(0x54, true, false, true, false),
            Some(("tab.new".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x53, false, false, true, false),
            Some(("privacy.shieldPanel".to_string(), true))
        );
    }

    #[test]
    fn alt_1_through_9_and_new_defaults_match_shared_shortcuts() {
        let map = ShortcutMap::default();
        for n in 1u32..=9 {
            assert_eq!(
                map.lookup(0x30 + n, false, false, true, false),
                Some((format!("workspace.select-{n}"), true))
            );
            assert_eq!(
                map.lookup(0x30 + n, false, false, true, true),
                Some((format!("workspace.select-{n}"), true))
            );
        }
        assert_eq!(
            map.lookup(0x50, false, true, true, false),
            Some(("tab.pinEssential".to_string(), true))
        );
        assert_eq!(
            map.lookup(0xDC, true, false, true, false),
            Some(("view.splitCycleLayout".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x53, false, false, true, false),
            Some(("view.compactSidebar".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x47, false, false, true, false),
            Some(("view.glance".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x20, true, true, false, false),
            Some(("tools.globalLauncher".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x28, false, false, true, false),
            Some(("workspace.next".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x26, false, false, true, false),
            Some(("workspace.prev".to_string(), true))
        );
        assert_eq!(
            map.lookup(0x4C, false, false, true, false),
            Some(("workspace.lock".to_string(), true))
        );
    }

    #[test]
    fn tab_select_aliases_override_and_clear_tab_index_bindings() {
        let mut overrides = HashMap::new();
        overrides.insert("tab.select-1".to_string(), "Ctrl+Alt+1".to_string());
        overrides.insert("tab.select-9".to_string(), String::new());
        let map = ShortcutMap::from_overrides(&overrides);

        assert_eq!(map.lookup(0x31, true, false, false, false), None);
        assert_eq!(
            map.lookup(0x31, true, false, true, false),
            Some(("tab.index.1".to_string(), true))
        );
        assert_eq!(map.lookup(0x39, true, false, false, false), None);
    }

    #[test]
    fn shield_panel_uses_canonical_id_and_migrates_legacy_override() {
        let map = ShortcutMap::default();
        assert_eq!(
            map.lookup(0x55, true, true, false, false),
            Some(("privacy.shieldPanel".to_string(), true))
        );
        let mut overrides = HashMap::new();
        overrides.insert(
            "security.shieldPopover".to_string(),
            "Ctrl+Alt+U".to_string(),
        );
        let custom = ShortcutMap::from_overrides(&overrides);
        assert_eq!(custom.lookup(0x55, true, true, false, false), None);
        assert_eq!(
            custom.lookup(0x55, true, false, true, false),
            Some(("privacy.shieldPanel".to_string(), true))
        );
    }

    #[test]
    fn web_editor_shortcuts_pass_through_in_web_tabs_unless_explicitly_overridden() {
        let map = ShortcutMap::default();
        let editor_combos = [
            (0x42u32, true, false, false, "view.sidebar"), // Ctrl+B
            (0x55, true, false, false, "tools.viewSource"), // Ctrl+U
            (0x4B, true, false, false, "view.commandPalette"), // Ctrl+K
            (0x44, true, false, false, "tools.bookmark"),  // Ctrl+D
            (0x45, true, false, false, "nav.focusSearch"), // Ctrl+E
            (0x47, true, false, false, "tools.findNext"),  // Ctrl+G
            (0x43, true, true, false, "nav.copy-clean-url"), // Ctrl+Shift+C
            (0x5A, false, false, true, "ui.toggle-zen-mode"), // Alt+Z
            (0x26, false, false, true, "workspace.prev"),  // Alt+Up
            (0x28, false, false, true, "workspace.next"),  // Alt+Down
        ];
        for (vk, ctrl, shift, alt, expected_id) in editor_combos {
            // Canonical map retains full parity AND Chrome UI still receives all 10 combos.
            assert_eq!(
                map.lookup(vk, ctrl, shift, alt, false),
                Some((expected_id.to_string(), true)),
                "canonical lookup must retain {expected_id}"
            );
            assert_eq!(
                map.lookup_for_accelerator(vk, ctrl, shift, alt, true),
                Some((expected_id.to_string(), true)),
                "chrome UI must still handle {expected_id}"
            );
            // Web tabs let all 10 editor shortcuts pass through by default.
            assert_eq!(
                map.lookup_for_accelerator(vk, ctrl, shift, alt, false),
                None,
                "web tab must not hijack editor combo for {expected_id}"
            );
        }

        // Core browser shortcuts still fire in web tabs.
        assert_eq!(
            map.lookup_for_accelerator(0x54, true, false, false, false),
            Some(("tab.new".to_string(), true))
        );
        assert_eq!(
            map.lookup_for_accelerator(0x4C, true, false, false, false),
            Some(("nav.focusOmnibox".to_string(), true))
        );
        assert_eq!(
            map.lookup_for_accelerator(0x4C, false, false, true, false),
            Some(("workspace.lock".to_string(), true))
        );

        // Explicit user override opts back into web-tab interception for that combo.
        let mut overrides = HashMap::new();
        overrides.insert("view.commandPalette".to_string(), "Ctrl+K".to_string());
        let custom = ShortcutMap::from_overrides(&overrides);
        assert_eq!(
            custom.lookup_for_accelerator(0x4B, true, false, false, false),
            Some(("view.commandPalette".to_string(), true))
        );
        // Unoverridden editor combos still pass through.
        assert_eq!(
            custom.lookup_for_accelerator(0x42, true, false, false, false),
            None
        );
    }
}
