//! Omnibox input classification state and Command Palette filtering.

use super::GpuiShellState;
use aether_core::models::AiPosture;
use aether_core::omnibox::resolve_omnibox_input;
use serde::{Deserialize, Serialize};

/// Classification of the current Omnibox input text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OmniboxInputKind {
    Empty,
    InternalPage,
    Bang,
    LocalhostOrIp,
    Url,
    Search,
}

/// Classified Omnibox result with pill metadata and resolved target URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmniboxClassification {
    pub kind: OmniboxInputKind,
    pub resolved_url: String,
    pub pill_label: &'static str,
}

const fn default_shield_enabled() -> bool {
    true
}

/// Interactive Omnibox state and status pills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OmniboxState {
    pub input: String,
    pub focused: bool,
    pub default_search_engine_id: String,
    #[serde(default = "default_shield_enabled")]
    pub shield_enabled: bool,
    pub shield_blocked_count: u64,
    pub route_mode: String,
    pub zoom_percent: u16,
    pub is_https: bool,
}

impl Default for OmniboxState {
    fn default() -> Self {
        Self {
            input: "https://aetherbrowser.dev".to_string(),
            focused: false,
            default_search_engine_id: "duckduckgo".to_string(),
            shield_enabled: true,
            shield_blocked_count: 14,
            route_mode: "direct".to_string(),
            zoom_percent: 100,
            is_https: true,
        }
    }
}

impl OmniboxState {
    /// Classifies `raw` into [`OmniboxInputKind`] and resolves the navigable URL.
    pub fn classify(&self, raw: &str) -> OmniboxClassification {
        classify_omnibox_input(raw, &self.default_search_engine_id)
    }

    /// Classifies the current omnibox input buffer.
    pub fn current_classification(&self) -> OmniboxClassification {
        self.classify(&self.input)
    }
}

/// Pure function classifying Omnibox input as URL, internal page, bang, localhost/IP, or Search.
pub fn classify_omnibox_input(
    raw_input: &str,
    default_search_engine_id: &str,
) -> OmniboxClassification {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return OmniboxClassification {
            kind: OmniboxInputKind::Empty,
            resolved_url: resolve_omnibox_input("", default_search_engine_id),
            pill_label: "New Tab",
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("aether://") || lower == "about:blank" {
        return OmniboxClassification {
            kind: OmniboxInputKind::InternalPage,
            resolved_url: resolve_omnibox_input(trimmed, default_search_engine_id),
            pill_label: "Aether",
        };
    }

    let resolved = resolve_omnibox_input(trimmed, default_search_engine_id);

    if trimmed.starts_with('!') && trimmed.split_once(char::is_whitespace).is_some() {
        // Check if resolve_omnibox_input matched a bang rather than falling back to default search
        let default_search = resolve_omnibox_input(
            trimmed.split_once(char::is_whitespace).map_or("", |x| x.1),
            default_search_engine_id,
        );
        if resolved != default_search && !resolved.contains(&url_encode_bang_probe(trimmed)) {
            return OmniboxClassification {
                kind: OmniboxInputKind::Bang,
                resolved_url: resolved,
                pill_label: "Bang",
            };
        }
    }

    if lower.starts_with("http://") || lower.starts_with("https://") {
        let is_local = lower.starts_with("http://localhost")
            || lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://[::1]");
        return OmniboxClassification {
            kind: if is_local {
                OmniboxInputKind::LocalhostOrIp
            } else {
                OmniboxInputKind::Url
            },
            resolved_url: resolved,
            pill_label: if is_local { "Local" } else { "URL" },
        };
    }

    if resolved == format!("http://{trimmed}") {
        return OmniboxClassification {
            kind: OmniboxInputKind::LocalhostOrIp,
            resolved_url: resolved,
            pill_label: "Local",
        };
    }

    if resolved == format!("https://{trimmed}") {
        return OmniboxClassification {
            kind: OmniboxInputKind::Url,
            resolved_url: resolved,
            pill_label: "URL",
        };
    }

    OmniboxClassification {
        kind: OmniboxInputKind::Search,
        resolved_url: resolved,
        pill_label: "Search",
    }
}

fn url_encode_bang_probe(raw: &str) -> String {
    raw.replace(' ', "+")
}

/// Filter category for Command Palette (`Ctrl+K` / `Ctrl+Shift+Space`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PaletteFilter {
    #[default]
    All,
    Tabs,
    Spaces,
    Actions,
    Pilot,
}

/// Single entry inside the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandPaletteItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category: PaletteFilter,
    pub shortcut: Option<String>,
}

/// Command Palette overlay state respecting `AiPosture::Pure`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommandPaletteState {
    pub is_open: bool,
    pub query: String,
    pub filter: PaletteFilter,
    pub selected_index: usize,
}

impl CommandPaletteState {
    /// Returns visible filter tabs, hiding `PaletteFilter::Pilot` when `ai_posture == AiPosture::Pure`.
    pub fn available_filters(ai_posture: AiPosture) -> Vec<PaletteFilter> {
        let mut filters = vec![
            PaletteFilter::All,
            PaletteFilter::Tabs,
            PaletteFilter::Spaces,
            PaletteFilter::Actions,
        ];
        if !matches!(ai_posture, AiPosture::Pure) {
            filters.push(PaletteFilter::Pilot);
        }
        filters
    }

    /// Collects matching items across open tabs, spaces, chrome actions, and (when active) Pilot.
    pub fn matching_items(&self, shell: &GpuiShellState) -> Vec<CommandPaletteItem> {
        let mut items = Vec::new();
        let q = self.query.trim().to_ascii_lowercase();

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Tabs) {
            for tab in &shell.tabs {
                let redacted = shell.locked_spaces.redact_tab(tab);
                items.push(CommandPaletteItem {
                    id: format!("tab:{}", tab.id),
                    title: redacted.title,
                    subtitle: redacted.url,
                    category: PaletteFilter::Tabs,
                    shortcut: None,
                });
            }
        }

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Spaces) {
            for (idx, ws) in shell.workspaces.iter().enumerate() {
                items.push(CommandPaletteItem {
                    id: format!("space:{}", ws.id),
                    title: format!("Switch Space: {}", ws.name),
                    subtitle: format!("Route: {}", ws.route_mode),
                    category: PaletteFilter::Spaces,
                    shortcut: (idx < 9).then(|| format!("Alt+{}", idx + 1)),
                });
            }
        }

        if matches!(self.filter, PaletteFilter::All | PaletteFilter::Actions) {
            items.extend([
                CommandPaletteItem {
                    id: "action:toggle-compact".into(),
                    title: "Toggle 0px Auto-Hide Compact Mode".into(),
                    subtitle: "Hide sidebar & top chrome to 0px".into(),
                    category: PaletteFilter::Actions,
                    shortcut: Some("Alt+S".into()),
                },
                CommandPaletteItem {
                    id: "action:toggle-strip-scope".into(),
                    title: "Switch Tab Strip Scope (Workspace / Unified)".into(),
                    subtitle: "Show active Space or Unified multi-container strip".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:split-grid4".into(),
                    title: "Toggle 4-Pane Grid Split".into(),
                    subtitle: "Cross-workspace 2x2 Grid4 split view".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-theme".into(),
                    title: "Cycle Theme Preset".into(),
                    subtitle: "Switch across all 8 native GPUI themes".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-chrome-style".into(),
                    title: "Cycle Chrome Layout (Spatial / Classic / Island)".into(),
                    subtitle: "Toggle vertical Spaces sidebar vs horizontal tab strip".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
                CommandPaletteItem {
                    id: "action:cycle-route".into(),
                    title: "Cycle Tunnel Route (Direct / DoH3 / DPI+ECH / Tor / WG)".into(),
                    subtitle: "Change active Space network route mode".into(),
                    category: PaletteFilter::Actions,
                    shortcut: None,
                },
            ]);
        }

        if !matches!(shell.ai_posture, AiPosture::Pure)
            && matches!(self.filter, PaletteFilter::All | PaletteFilter::Pilot)
        {
            items.push(CommandPaletteItem {
                id: "pilot:work-canvas".into(),
                title: "Open Aether Work Canvas".into(),
                subtitle: "aether://work multi-tab synthesis".into(),
                category: PaletteFilter::Pilot,
                shortcut: None,
            });
        }

        items
            .into_iter()
            .filter(|item| {
                q.is_empty()
                    || item.title.to_ascii_lowercase().contains(&q)
                    || item.subtitle.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }
}
