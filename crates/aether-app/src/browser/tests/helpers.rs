//! Shared builders for browser unit and headless integration tests.

use aether_core::models::Tab;

pub(super) fn dummy_tab(id: &str, ws: &str, is_pinned: bool, last_active_at: u64) -> Tab {
    Tab {
        id: id.to_string(),
        url: format!("https://{id}.example"),
        title: id.to_string(),
        favicon: String::new(),
        is_loading: false,
        can_go_back: false,
        can_go_forward: false,
        is_pinned,
        is_muted: false,
        is_audible: false,
        is_hibernated: false,
        group_id: None,
        workspace_id: ws.to_string(),
        memory_kb: 0,
        cpu_percent: 0.0,
        last_active_at,
        is_private: false,
        zoom_factor: 1.0,
        scroll_y: None,
        blocked_count: None,
        parent_tab_id: None,
        island_id: None,
        is_suspended: false,
        media_paused: false,
        is_pip: false,
        thumbnail_url: None,
        pin_tier: "none".into(),
        essential_container_id: None,
        folder_id: None,
        last_touched_at: last_active_at,
    }
}

pub(super) fn make_headless_test_event_loop() -> tao::event_loop::EventLoop<crate::events::UserEvent>
{
    let mut builder =
        tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    builder.build()
}
