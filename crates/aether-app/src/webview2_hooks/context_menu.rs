#[cfg(target_os = "windows")]
use crate::events::UserEvent;
#[cfg(target_os = "windows")]
use tao::event_loop::EventLoopProxy;

#[cfg(target_os = "windows")]
pub(super) unsafe fn attach_context_menu_handler(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    tab_id: &str,
    proxy: EventLoopProxy<UserEvent>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment9, ICoreWebView2_11, ICoreWebView2_2,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO,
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

                let mut link_uri: Option<String> = None;
                let mut selection_text: Option<String> = None;
                let mut is_video = false;

                if let Ok(target) = args.ContextMenuTarget() {
                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_PAGE;
                    if target.Kind(&mut kind).is_ok() {
                        is_video = kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO;
                    }
                    let mut has_link = windows::core::BOOL(0);
                    if target.HasLinkUri(&mut has_link).is_ok() && has_link.as_bool() {
                        let mut raw = PWSTR::null();
                        if target.LinkUri(&mut raw).is_ok() {
                            let s = take_pwstr(raw);
                            if !s.is_empty() {
                                link_uri = Some(s);
                            }
                        }
                    }
                    let mut has_sel = windows::core::BOOL(0);
                    if target.HasSelection(&mut has_sel).is_ok() && has_sel.as_bool() {
                        let mut raw = PWSTR::null();
                        if target.SelectionText(&mut raw).is_ok() {
                            let s = take_pwstr(raw);
                            if !s.trim().is_empty() {
                                selection_text = Some(s);
                            }
                        }
                    }
                }

                let add_cmd = |idx: &mut u32,
                               label: &str,
                               action: &'static str,
                               payload: String| {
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

                let mut top_idx = 0u32;
                if let Some(ref link) = link_uri {
                    add_cmd(
                        &mut top_idx,
                        "Open Link in New Tab",
                        "open-link-tab",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Open Link in New Window",
                        "open-link-window",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Open link in Split View",
                        "open-link-split",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Open link in Private tab",
                        "open-link-private",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Copy Link Address",
                        "copy-link",
                        link.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Save link to Reading List",
                        "save-reading-list",
                        link.clone(),
                    );
                    add_sep(&mut top_idx);
                }
                if let Some(ref sel) = selection_text {
                    add_cmd(
                        &mut top_idx,
                        "Search in new tab",
                        "search-selection",
                        sel.clone(),
                    );
                    add_cmd(
                        &mut top_idx,
                        "Translate selection",
                        "translate-selection",
                        sel.clone(),
                    );
                    add_sep(&mut top_idx);
                }
                if is_video {
                    add_cmd(&mut top_idx, "Picture-in-Picture", "pip", String::new());
                    add_sep(&mut top_idx);
                }

                let mut end_idx = 0u32;
                let _ = menu_items.Count(&mut end_idx);
                add_sep(&mut end_idx);
                add_cmd(&mut end_idx, "Translate page", "translate-page", String::new());
                add_cmd(&mut end_idx, "Save as PDF", "save-pdf", String::new());
                add_cmd(&mut end_idx, "Take Screenshot", "screenshot", String::new());
                add_sep(&mut end_idx);
                add_cmd(&mut end_idx, "View Page Source", "view-source", String::new());
                add_cmd(&mut end_idx, "Inspect Element", "inspect", String::new());

                Ok(())
            }));
        let mut token = 0i64;
        let _ = core11.add_ContextMenuRequested(&ctx_handler, &mut token);
    }
}
