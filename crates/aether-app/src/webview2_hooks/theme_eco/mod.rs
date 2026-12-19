//! WebView2 theme mapping, Chromium hardening & power-saving flags, Eco throttling, memory target,
//! media/audio controls, tracking prevention, User-Agent presets, and browsing data clearing.

mod controls;
mod flags;
mod scripts;
#[cfg(test)]
mod tests;

pub use controls::{
    apply_user_agent_preset, clear_webview2_browsing_data, clear_webview2_browsing_data_granular,
    clear_webview2_browsing_data_granular_with_done, set_preferred_color_scheme, set_webview_muted,
    set_zoom_factor, update_tracking_prevention_with_strict,
};
pub use flags::{
    build_chromium_hardening_args, detect_primary_monitor_refresh_hz, merge_mandatory_webview2_args,
};
pub use scripts::{
    apply_background_eco_throttle, apply_background_eco_throttle_for_tab, cleanup_tab_eco_script,
    control_tab_media_async, resume_webview, set_memory_usage_target_low, suspend_webview,
    toggle_pip_for_tab,
};
#[allow(unused_imports)]
pub(crate) use scripts::{should_apply_eco_throttle_memo, EcoScriptSlot};
