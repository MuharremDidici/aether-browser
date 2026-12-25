//! Tab lifecycle, navigation, zoom, context-menu, screenshot, and WebView2 callback IPC handlers.

mod handlers_context;
mod handlers_core;
mod handlers_lifecycle;
mod handlers_media_zoom;
mod helpers;

#[cfg(test)]
mod tests;

pub(in crate::browser) use handlers_context::clear_selection_cancel_flag;
pub(super) use helpers::clear_pending_history_tab;
#[cfg(test)]
pub(crate) use helpers::{build_cdp_screenshot_payload, parse_screenshot_request};
#[cfg(test)]
pub use helpers::{reorder_tab_in_list, toggle_pin_and_reposition};
