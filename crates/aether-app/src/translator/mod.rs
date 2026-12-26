//! Real native in-place page & selection translator, hardened image downloader,
//! and privacy-first AI Assistant proxy (Ollama / OpenAI / Anthropic BYOK)
//! powered by `ureq` (pure-Rust TLS).

mod ai_chat;
mod ai_errors;
mod ai_stream;
mod ai_tools;
mod cache;
mod image_download;
mod net;
mod providers;
mod translate;
mod types;

#[cfg(test)]
mod tests;

pub use ai_chat::{
    ai_chat_json_sync_cancellable, ai_chat_sync_cancellable_with_images, effective_ai_model,
    list_ollama_models_sync, validate_ai_chat_preflight, validate_image_attachments,
    AiImageAttachment, MAX_AI_IMAGE_DECODED_BYTES,
};
#[cfg(test)]
pub use ai_chat::{
    ai_chat_sync, ai_chat_sync_cancellable, build_provider_chat_request_body,
    build_provider_chat_request_body_with_options, MAX_AI_IMAGE_ATTACHMENTS,
    MAX_AI_IMAGE_TOTAL_DECODED_BYTES,
};
#[cfg(test)]
pub use ai_stream::ai_chat_stream_cancellable;
pub use ai_stream::ai_chat_stream_cancellable_with_images;
#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use ai_stream::StreamingThinkFilter;
pub use ai_tools::{ai_chat_with_tools_cancellable, LlmTurnMessage, LlmTurnOutcome};
#[cfg(test)]
pub use ai_tools::{
    build_tool_request_body, parse_tool_response, parse_tool_response_with_options,
};
pub use cache::clear_translation_cache;
pub use image_download::download_image_to_dir;
#[cfg(test)]
pub use net::{active_proxy_is_tor, set_active_proxy_url, validate_loopback_socket_addrs};
pub use net::{
    active_proxy_url, build_proxy_ureq_agent, is_forbidden_ssrf_ip, set_active_proxy_mode,
};
pub(crate) use net::{is_proxy_or_tor_active, SsrfSafePublicResolver};
#[cfg(test)]
pub use translate::{split_batch_translation, translate_single_scoped};
pub use translate::{translate_batch_detailed, translate_batch_scoped, translate_single_detailed};
pub use types::{
    langs_match, normalize_lang_code, TranslateError, TranslateErrorCode, TranslatePageStatus,
    TranslateRenderMode, TranslateResult,
};
