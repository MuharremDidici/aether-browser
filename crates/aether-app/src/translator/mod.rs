//! Real native in-place page & selection translator, hardened image downloader,
//! and privacy-first AI Assistant proxy (Ollama / OpenAI / Anthropic BYOK)
//! powered by `ureq` (pure-Rust TLS).

mod ai_chat;
mod ai_errors;
mod ai_stream;
mod image_download;
mod net;
mod translate;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use ai_chat::ai_chat_sync;
pub use ai_chat::{
    ai_chat_sync_cancellable, effective_ai_model, list_ollama_models_sync,
    validate_ai_chat_preflight,
};
pub use ai_stream::ai_chat_stream_cancellable;
#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use ai_stream::StreamingThinkFilter;
pub use image_download::download_image_to_dir;
pub use net::{
    active_proxy_is_tor, active_proxy_url, build_proxy_ureq_agent, is_forbidden_ssrf_ip,
    set_active_proxy_mode,
};
#[cfg(test)]
pub use net::{set_active_proxy_url, validate_loopback_socket_addrs};
#[cfg(test)]
pub use translate::split_batch_translation;
pub use translate::{clear_translation_cache, translate_batch_scoped, translate_single_scoped};
