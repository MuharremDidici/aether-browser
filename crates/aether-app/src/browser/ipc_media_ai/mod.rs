//! Domain dispatcher and re-exports for media, PiP, translation,
//! and AI assistant IPC.

mod ai_collectors;
mod ai_context;
mod ai_core;
mod ai_workers;
mod handlers_ai;
mod handlers_media;
mod media_helpers;
mod translate_jobs;
mod translate_state;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use serde_json::Value;
use tao::window::Window;

pub(in crate::browser) use ai_collectors::discard_multi_tab_collector;
pub(crate) use ai_core::clear_ai_attachments;
#[cfg(test)]
pub(crate) use ai_core::validate_ollama_list_models_endpoint;
pub(in crate::browser) use ai_core::{
    ai_concurrency_limit_error, ai_concurrency_saturated, effective_ai_origin,
    format_memory_preferences_block, parse_captured_viewport_png, record_saved_ai_key_origin,
    resolve_effective_ai_config, set_ai_key_origins_data_dir, take_streaming_ipc_id,
    take_strict_isolation_ipc_id, try_acquire_ai_request_slot, AiConcurrencyGuard,
};
pub(in crate::browser) use ai_workers::cancel_active_ai_requests;
pub use ai_workers::AiPageContextRequest;
#[cfg(test)]
pub(crate) use media_helpers::should_update_media_paused;
pub(crate) use translate_state::TranslateJobState;

impl BrowserEngine {
    pub(in crate::browser) fn handle_ipc_media_ai_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> Option<IpcReply> {
        match msg.channel.as_str() {
            "tab:translate-in-place" => Some(self.handle_tab_translate_in_place_deferred(msg)),
            "tab:translate-cancel" => Some(self.handle_tab_translate_cancel(msg)),
            "tab:translate-set-mode" => Some(self.handle_tab_translate_set_mode(msg)),
            "translate:text" => Some(self.handle_translate_text_deferred(msg)),
            "ai:chat" => Some(self.handle_ai_chat_deferred(msg)),
            "ai:chat-stream" => Some(self.handle_ai_chat_stream_deferred(msg)),
            "ai:summarize-tab" => Some(self.handle_ai_summarize_tab_deferred(msg)),
            "ai:rewrite-selection" => Some(self.handle_ai_rewrite_deferred(msg)),
            "ai:list-models" => Some(self.handle_ai_list_models_deferred(msg)),
            "ai:capture-tab-screenshot" => {
                Some(self.handle_ai_capture_tab_screenshot_deferred(msg))
            }
            "ai:cancel" => Some(self.handle_ai_cancel_deferred(msg)),
            "media:control" => self.handle_media_control_deferred(msg),
            _ => None,
        }
    }

    pub(in crate::browser) fn handle_ipc_media_ai(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "tab:translate-restore" => Ok(self.handle_tab_translate_restore(args)),
            "tab:translate" => self.handle_tab_translate(args, window),
            "media:list" => Ok(self.handle_media_list()),
            "media:control" => Ok(self.handle_media_mute_control(args)),
            "media:redock-pip" => Ok(self.handle_media_redock_pip(args, window)),
            _ => return None,
        };
        Some(res)
    }
}
