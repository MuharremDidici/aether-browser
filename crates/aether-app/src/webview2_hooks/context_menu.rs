#[cfg(target_os = "windows")]
use crate::app_runtime::LocaleStrings;
#[cfg(target_os = "windows")]
use crate::events::UserEvent;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "windows")]
use std::sync::{Arc, Mutex};
#[cfg(target_os = "windows")]
use tao::event_loop::EventLoopProxy;

const AI_CONTEXT_MENU_DEFAULT_ENABLED: bool = false;
static AI_CONTEXT_MENU_ENABLED: AtomicBool = AtomicBool::new(AI_CONTEXT_MENU_DEFAULT_ENABLED);
#[cfg(test)]
pub(crate) static AI_CONTEXT_MENU_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn set_ai_context_menu_enabled(enabled: bool) {
    AI_CONTEXT_MENU_ENABLED.store(enabled, Ordering::Release);
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn non_empty_context_value(raw: String, trim_check: bool) -> Option<String> {
    let empty = if trim_check {
        raw.trim().is_empty()
    } else {
        raw.is_empty()
    };
    if empty {
        None
    } else {
        Some(raw)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ContextMenuTargetFlags {
    pub has_link: bool,
    pub has_image: bool,
    pub has_selection: bool,
    pub is_video: bool,
}

/// Returns `true` when a WebView2 built-in context menu item (`ICoreWebView2ContextMenuItem::Name`)
/// is replaced or duplicated by Aether's localized native context menu items and should be removed
/// via `RemoveValueAtIndex` to prevent duplicate entries and mixed-locale menus.
pub(crate) fn should_remove_builtin_context_menu_item(
    name: &str,
    flags: ContextMenuTargetFlags,
) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "inspectelement"
            | "viewsource"
            | "webcapture"
            | "translate"
            | "translateto"
            | "share"
            | "moreactions"
    ) {
        return true;
    }
    if flags.has_link
        && matches!(
            lower.as_str(),
            "openlinkinnewtab"
                | "openlinkinnewwindow"
                | "openlinkininprivatewindow"
                | "copylinklocation"
                | "copylink"
        )
    {
        return true;
    }
    if flags.has_image
        && matches!(
            lower.as_str(),
            "openimageinnewtab" | "openimageinnewwindow" | "copyimagelocation" | "saveimageas"
        )
    {
        return true;
    }
    if flags.has_selection
        && matches!(
            lower.as_str(),
            "searchwebfor"
                | "websearch"
                | "searchinsidebar"
                | "sidebarsearch"
                | "translateselection"
        )
    {
        return true;
    }
    if flags.is_video && lower == "pictureinpicture" {
        return true;
    }
    false
}

/// Returns descending indices of leading, trailing, or consecutive duplicate separators so
/// callers can remove them cleanly via `RemoveValueAtIndex` without index shift.
pub(crate) fn redundant_separator_indices_desc(is_separator: &[bool]) -> Vec<usize> {
    let mut keep = vec![true; is_separator.len()];
    let mut prev_was_sep = true; // Drop leading separators.
    for (idx, &is_sep) in is_separator.iter().enumerate() {
        if is_sep {
            if prev_was_sep {
                keep[idx] = false;
            }
            prev_was_sep = true;
        } else {
            prev_was_sep = false;
        }
    }
    // Drop trailing separators.
    for idx in (0..is_separator.len()).rev() {
        if !keep[idx] {
            continue;
        }
        if is_separator[idx] {
            keep[idx] = false;
        } else {
            break;
        }
    }
    keep.iter()
        .enumerate()
        .rev()
        .filter_map(|(idx, &k)| (!k).then_some(idx))
        .collect()
}

/// Attaches the localized native context-menu handler to a tab WebView2.
///
/// # Safety
/// Must be called on the UI STA thread owning `core` while `core` is a live `ICoreWebView2`.
#[cfg(target_os = "windows")]
pub(super) unsafe fn attach_context_menu_handler(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    tab_id: &str,
    locale_strings: Arc<Mutex<LocaleStrings>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment9, ICoreWebView2_11, ICoreWebView2_2,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO,
    };
    use webview2_com::{
        take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PWSTR};

    if let Ok(core11) = core.cast::<ICoreWebView2_11>() {
        let tab_id_ctx = tab_id.to_string();
        let ctx_handler =
            ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                let Ok(core2) = sender.cast::<ICoreWebView2_2>() else {
                    return Ok(());
                };
                let Ok(env) = core2.Environment() else {
                    return Ok(());
                };
                let Ok(env9) = env.cast::<ICoreWebView2Environment9>() else {
                    return Ok(());
                };
                let Ok(menu_items) = args.MenuItems() else {
                    return Ok(());
                };

                let loc = locale_strings
                    .lock()
                    .map(|l| l.clone())
                    .unwrap_or_else(|_| LocaleStrings::for_language("en"));

                let mut link_uri: Option<String> = None;
                let mut image_uri: Option<String> = None;
                let mut selection_text: Option<String> = None;
                let mut is_video = false;

                if let Ok(target) = args.ContextMenuTarget() {
                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
                    if target.Kind(&mut kind).is_ok() {
                        is_video = kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO;
                        if kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE {
                            let mut has_src = windows::core::BOOL(0);
                            if target.HasSourceUri(&mut has_src).is_ok() && has_src.as_bool() {
                                let mut raw = PWSTR::null();
                                if target.SourceUri(&mut raw).is_ok() {
                                    image_uri = non_empty_context_uri_take(take_pwstr(raw), false);
                                }
                            }
                        }
                    }
                    let mut has_link = windows::core::BOOL(0);
                    if target.HasLinkUri(&mut has_link).is_ok() && has_link.as_bool() {
                        let mut raw = PWSTR::null();
                        if target.LinkUri(&mut raw).is_ok() {
                            link_uri = non_empty_context_uri_take(take_pwstr(raw), false);
                        }
                    }
                    let mut has_sel = windows::core::BOOL(0);
                    if target.HasSelection(&mut has_sel).is_ok() && has_sel.as_bool() {
                        let mut raw = PWSTR::null();
                        if target.SelectionText(&mut raw).is_ok() {
                            selection_text = non_empty_context_uri_take(take_pwstr(raw), true);
                        }
                    }
                }

                let add_cmd =
                    |idx: &mut u32, label: &str, action: &'static str, payload: String| {
                        let label_h = HSTRING::from(label);
                        if let Ok(item) = env9.CreateContextMenuItem(
                            &label_h,
                            None,
                            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                        ) {
                            let tid = tab_id_ctx.clone();
                            let prx = proxy.clone();
                            let handler =
                                CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                                    let _ = prx.send_event(UserEvent::NativeContextAction {
                                        tab_id: tid.clone(),
                                        action: action.to_string(),
                                        payload: payload.clone(),
                                    });
                                    Ok(())
                                }));
                            let mut tok = 0i64;
                            let _ = item.add_CustomItemSelected(&handler, &mut tok);
                            if menu_items.InsertValueAtIndex(*idx, &item).is_ok() {
                                *idx += 1;
                            }
                        }
                    };

                let add_sep = |idx: &mut u32| {
                    if let Ok(sep) = env9.CreateContextMenuItem(
                        &HSTRING::new(),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                    ) {
                        if menu_items.InsertValueAtIndex(*idx, &sep).is_ok() {
                            *idx += 1;
                        }
                    }
                };

                // Remove WebView2 built-in items that Aether replaces with localized entries so
                // there are never duplicate actions or mixed-locale labels in the context menu.
                let target_flags = ContextMenuTargetFlags {
                    has_link: link_uri.is_some(),
                    has_image: image_uri.is_some(),
                    has_selection: selection_text.is_some(),
                    is_video,
                };
                let mut existing_count = 0u32;
                if menu_items.Count(&mut existing_count).is_ok() {
                    for idx in (0..existing_count).rev() {
                        if let Ok(item) = menu_items.GetValueAtIndex(idx) {
                            let mut raw_name = PWSTR::null();
                            if item.Name(&mut raw_name).is_ok() {
                                let item_name = take_pwstr(raw_name);
                                if should_remove_builtin_context_menu_item(&item_name, target_flags)
                                {
                                    let _ = menu_items.RemoveValueAtIndex(idx);
                                }
                            }
                        }
                    }
                }

                let mut top_idx = 0u32;
                if let Some(ref link) = link_uri {
                    add_cmd(
                        &mut top_idx,
                        loc.open_link_tab,
                        "open-link-tab",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        loc.open_link_window,
                        "open-link-window",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        loc.open_link_split,
                        "open-link-split",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        loc.open_link_private,
                        "open-link-private",
                        link.clone(),
                    );
                    add_cmd(&mut top_idx, loc.copy_link, "copy-link", link.clone());
                    add_cmd(
                        &mut top_idx,
                        loc.save_reading_list,
                        "save-reading-list",
                        link.clone(),
                    );
                    add_sep(&mut top_idx);
                }
                if let Some(ref img) = image_uri {
                    add_cmd(
                        &mut top_idx,
                        loc.open_image_tab,
                        "open-image-tab",
                        img.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        loc.copy_image_address,
                        "copy-image",
                        img.clone(),
                    );
                    add_cmd(&mut top_idx, loc.save_image_as, "save-image", img.clone());
                    add_sep(&mut top_idx);
                }
                if let Some(ref sel) = selection_text {
                    add_cmd(
                        &mut top_idx,
                        loc.search_selection,
                        "search-selection",
                        sel.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        loc.translate_selection,
                        "translate-selection",
                        sel.clone(),
                    );
                    if AI_CONTEXT_MENU_ENABLED.load(Ordering::Acquire) {
                        add_cmd(
                            &mut top_idx,
                            loc.ask_ai_selection,
                            "ask-ai-selection",
                            sel.clone(),
                        );
                        add_cmd(
                            &mut top_idx,
                            loc.rewrite_ai_selection,
                            "rewrite-ai-selection",
                            sel.clone(),
                        );
                    }
                    add_sep(&mut top_idx);
                }
                if is_video {
                    add_cmd(&mut top_idx, loc.pip, "pip", String::new());
                    add_sep(&mut top_idx);
                }

                let mut end_idx = 0u32;
                let _ = menu_items.Count(&mut end_idx);
                add_sep(&mut end_idx);
                add_cmd(
                    &mut end_idx,
                    loc.translate_page,
                    "translate-page",
                    String::new(),
                );
                add_cmd(&mut end_idx, loc.save_pdf, "save-pdf", String::new());
                add_cmd(&mut end_idx, loc.screenshot, "screenshot", String::new());
                add_sep(&mut end_idx);
                add_cmd(&mut end_idx, loc.view_source, "view-source", String::new());
                add_cmd(&mut end_idx, loc.inspect, "inspect", String::new());

                // Collapse any leading, trailing, or consecutive separators left after removing
                // built-in items and splicing Aether's sections.
                let mut final_count = 0u32;
                if menu_items.Count(&mut final_count).is_ok() && final_count > 0 {
                    let mut is_sep = Vec::with_capacity(final_count as usize);
                    for idx in 0..final_count {
                        let sep = menu_items
                            .GetValueAtIndex(idx)
                            .ok()
                            .and_then(|item| {
                                let mut k = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
                                item.Kind(&mut k)
                                    .ok()
                                    .map(|()| k == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR)
                            })
                            .unwrap_or(false);
                        is_sep.push(sep);
                    }
                    for idx in redundant_separator_indices_desc(&is_sep) {
                        let _ = menu_items.RemoveValueAtIndex(idx as u32);
                    }
                }

                Ok(())
            }));
        let mut token = 0i64;
        let _ = core11.add_ContextMenuRequested(&ctx_handler, &mut token);
    }
}

#[cfg(target_os = "windows")]
#[inline]
fn cap_context_selection_text(raw: String) -> String {
    // Allow slightly more than MAX_SELECTION_CHARS so downstream normalization
    // accurately detects truncation without cloning huge selections into IPC events.
    const CAP: usize = 5005;
    if raw.chars().nth(CAP).is_none() {
        raw
    } else {
        raw.chars().take(CAP).collect()
    }
}

#[cfg(target_os = "windows")]
#[inline]
fn non_empty_context_uri_take(raw: String, trim_check: bool) -> Option<String> {
    let val = non_empty_context_value(raw, trim_check)?;
    if trim_check {
        Some(cap_context_selection_text(val))
    } else {
        Some(val)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        non_empty_context_value, redundant_separator_indices_desc,
        should_remove_builtin_context_menu_item, ContextMenuTargetFlags,
    };

    #[test]
    fn non_empty_context_value_filters_empty_uris_and_whitespace_selections() {
        assert_eq!(non_empty_context_value(String::new(), false), None);
        assert_eq!(
            non_empty_context_value("https://example.com".into(), false).as_deref(),
            Some("https://example.com")
        );
        assert_eq!(non_empty_context_value("   \t\n ".into(), true), None);
        assert_eq!(
            non_empty_context_value("  hello ".into(), true).as_deref(),
            Some("  hello ")
        );
    }

    #[test]
    fn builtin_context_menu_deduplication_removes_replaced_items_and_keeps_native_edit_ops() {
        let page_only = ContextMenuTargetFlags::default();
        assert!(should_remove_builtin_context_menu_item(
            "inspectElement",
            page_only
        ));
        assert!(should_remove_builtin_context_menu_item(
            "viewSource",
            page_only
        ));
        assert!(should_remove_builtin_context_menu_item(
            "webCapture",
            page_only
        ));
        assert!(should_remove_builtin_context_menu_item(
            "translate",
            page_only
        ));
        // Native navigation/clipboard items remain intact.
        assert!(!should_remove_builtin_context_menu_item("back", page_only));
        assert!(!should_remove_builtin_context_menu_item(
            "reload", page_only
        ));
        assert!(!should_remove_builtin_context_menu_item("copy", page_only));
        assert!(!should_remove_builtin_context_menu_item("paste", page_only));
        assert!(!should_remove_builtin_context_menu_item(
            "copyLinkLocation",
            page_only
        ));

        let with_link = ContextMenuTargetFlags {
            has_link: true,
            ..Default::default()
        };
        assert!(should_remove_builtin_context_menu_item(
            "openLinkInNewWindow",
            with_link
        ));
        assert!(should_remove_builtin_context_menu_item(
            "copyLinkLocation",
            with_link
        ));
        assert!(!should_remove_builtin_context_menu_item(
            "saveLinkAs",
            with_link
        ));

        let with_image = ContextMenuTargetFlags {
            has_image: true,
            ..Default::default()
        };
        assert!(should_remove_builtin_context_menu_item(
            "saveImageAs",
            with_image
        ));
        assert!(should_remove_builtin_context_menu_item(
            "copyImageLocation",
            with_image
        ));
        // Copying actual image pixels stays available.
        assert!(!should_remove_builtin_context_menu_item(
            "copyImage",
            with_image
        ));

        let with_video = ContextMenuTargetFlags {
            is_video: true,
            ..Default::default()
        };
        assert!(should_remove_builtin_context_menu_item(
            "pictureInPicture",
            with_video
        ));
    }

    #[test]
    fn redundant_separator_indices_collapses_leading_trailing_and_adjacent_separators() {
        // [sep, cmd, sep, sep, cmd, sep] -> drop indices 5, 3, 0
        assert_eq!(
            redundant_separator_indices_desc(&[true, false, true, true, false, true]),
            vec![5, 3, 0]
        );
        // [cmd, sep, cmd] -> nothing removed
        assert!(redundant_separator_indices_desc(&[false, true, false]).is_empty());
        // All separators -> remove all in descending order
        assert_eq!(redundant_separator_indices_desc(&[true, true]), vec![1, 0]);
    }

    #[test]
    fn ai_context_menu_defaults_to_disabled_and_toggles_cleanly() {
        use super::{
            set_ai_context_menu_enabled, AI_CONTEXT_MENU_DEFAULT_ENABLED, AI_CONTEXT_MENU_ENABLED,
            AI_CONTEXT_MENU_TEST_LOCK,
        };
        use std::sync::atomic::Ordering;

        let _guard = AI_CONTEXT_MENU_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = AI_CONTEXT_MENU_ENABLED.load(Ordering::Acquire);
        const {
            assert!(!AI_CONTEXT_MENU_DEFAULT_ENABLED);
        }
        set_ai_context_menu_enabled(false);
        assert!(!AI_CONTEXT_MENU_ENABLED.load(Ordering::Acquire));
        set_ai_context_menu_enabled(true);
        assert!(AI_CONTEXT_MENU_ENABLED.load(Ordering::Acquire));
        set_ai_context_menu_enabled(false);
        assert!(!AI_CONTEXT_MENU_ENABLED.load(Ordering::Acquire));
        set_ai_context_menu_enabled(prev);
    }
}
