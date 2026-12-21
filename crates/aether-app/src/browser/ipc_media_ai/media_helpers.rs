use super::super::arg_str;
use serde_json::Value;

pub(super) fn parse_tab_and_lang_args(
    args: &[Value],
    active_tab_id: Option<&str>,
    fallback_pos0_to_active: bool,
    default_lang: &str,
) -> (String, String) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        (
            obj.get("tabId")
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| active_tab_id.map(String::from))
                .unwrap_or_default(),
            obj.get("targetLang")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(default_lang)
                .to_string(),
        )
    } else {
        let id = args
            .first()
            .and_then(|v| v.as_str())
            .map(String::from)
            .or_else(|| {
                fallback_pos0_to_active
                    .then(|| active_tab_id.map(String::from))
                    .flatten()
            })
            .unwrap_or_default();
        let lang = args
            .get(1)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(default_lang)
            .to_string();
        (id, lang)
    }
}

pub(super) fn parse_media_control_args(args: &[Value]) -> (String, String) {
    if let Some(obj) = args.first().and_then(|v| v.as_object()) {
        (
            obj.get("tabId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            obj.get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        )
    } else {
        (arg_str(args, 0), arg_str(args, 1))
    }
}

pub(crate) fn should_update_media_paused(
    has_known_media: bool,
    current_paused: bool,
    action: &str,
) -> Option<bool> {
    if !has_known_media {
        return None;
    }
    match action {
        "play" => Some(false),
        "pause" => Some(true),
        "toggle" => Some(!current_paused),
        _ => None,
    }
}

pub(crate) fn build_google_translate_url(page_url: &str, target_lang: &str) -> String {
    let encoded_tl: String = url::form_urlencoded::byte_serialize(target_lang.as_bytes()).collect();
    let encoded_u: String = url::form_urlencoded::byte_serialize(page_url.as_bytes()).collect();
    format!("https://translate.google.com/translate?sl=auto&tl={encoded_tl}&u={encoded_u}")
}

/// Resolves the target tab's workspace and whether a workspace switch is needed for `media:redock-pip`.
pub(crate) fn plan_redock_pip(
    tabs: &[aether_core::models::Tab],
    active_workspace_id: &str,
    tab_id: &str,
) -> Option<(String, bool)> {
    if tab_id.trim().is_empty() {
        return None;
    }
    let tab = tabs.iter().find(|t| t.id == tab_id)?;
    let needs_switch = !tab.workspace_id.is_empty() && tab.workspace_id != active_workspace_id;
    Some((tab.workspace_id.clone(), needs_switch))
}
