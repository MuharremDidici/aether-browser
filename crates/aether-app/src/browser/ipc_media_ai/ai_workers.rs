use super::super::{DraftAiConfig, PendingAiJob};
use super::ai_core::{
    format_ai_stream_chunk_payload, format_ai_stream_done_payload, AiConcurrencyGuard,
};
use crate::events::UserEvent;
use crate::translator::{self, AiImageAttachment};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zeroize::Zeroizing;

pub(super) struct AiWorkerContext {
    pub(super) proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) provider: String,
    pub(super) endpoint: String,
    pub(super) model: String,
    pub(super) api_key: Zeroizing<String>,
    pub(super) messages: Vec<(String, String)>,
    pub(super) attachments: Vec<AiImageAttachment>,
    pub(super) concurrency_guard: AiConcurrencyGuard<'static>,
}

pub(super) fn spawn_ai_stream_worker(
    ctx: AiWorkerContext,
    window_id: Option<tao::window::WindowId>,
    request_id: String,
) {
    let err_proxy = ctx.proxy.clone();
    let err_provider = ctx.provider.clone();
    let err_model = ctx.model.clone();
    let err_request_id = request_id.clone();
    if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
        let AiWorkerContext {
            proxy,
            cancel_flag,
            provider,
            endpoint,
            model,
            api_key,
            messages,
            attachments,
            concurrency_guard,
        } = ctx;
        let _concurrency_guard = concurrency_guard;
        let mut seq: u64 = 0;
        let mut last_full_text = String::new();
        let result = translator::ai_chat_stream_cancellable_with_images(
            &provider,
            &endpoint,
            &model,
            &api_key,
            &messages,
            &attachments,
            Some(&cancel_flag),
            |delta, full_text| {
                last_full_text.clear();
                last_full_text.push_str(full_text);
                if delta.is_empty() {
                    return;
                }
                seq += 1;
                if let Some(wid) = window_id {
                    let _ = proxy.send_event(UserEvent::EmitEvent {
                        window_id: wid,
                        channel: "event:ai-stream-chunk".to_string(),
                        payload: format_ai_stream_chunk_payload(
                            &request_id,
                            delta,
                            full_text,
                            seq,
                            &provider,
                            &model,
                        ),
                    });
                }
            },
        );

        let cancelled = cancel_flag.load(Ordering::Acquire);
        let done_payload = format_ai_stream_done_payload(
            &request_id,
            result,
            &last_full_text,
            cancelled,
            &provider,
            &model,
        );
        if let Some(wid) = window_id {
            let _ = proxy.send_event(UserEvent::EmitEvent {
                window_id: wid,
                channel: "event:ai-stream-done".to_string(),
                payload: done_payload,
            });
        }
    }) {
        eprintln!("[aether-ai] failed to queue AI stream worker: {err}");
        if let Some(wid) = window_id {
            let done_payload = format_ai_stream_done_payload(
                &err_request_id,
                Err(format!("Failed to queue AI worker: {err}")),
                "",
                false,
                &err_provider,
                &err_model,
            );
            let _ = err_proxy.send_event(UserEvent::EmitEvent {
                window_id: wid,
                channel: "event:ai-stream-done".to_string(),
                payload: done_payload,
            });
        }
    }
}

pub(super) fn spawn_ai_sync_worker(ctx: AiWorkerContext, ipc_id: String) {
    let err_proxy = ctx.proxy.clone();
    let err_provider = ctx.provider.clone();
    let err_model = ctx.model.clone();
    let err_ipc_id = ipc_id.clone();
    if let Err(err) = crate::browser::bg_pool::shared_bg_io_pool().submit(move || {
        let AiWorkerContext {
            proxy,
            cancel_flag,
            provider,
            endpoint,
            model,
            api_key,
            messages,
            attachments,
            concurrency_guard,
        } = ctx;
        let _concurrency_guard = concurrency_guard;
        let payload = match translator::ai_chat_sync_cancellable_with_images(
            &provider,
            &endpoint,
            &model,
            &api_key,
            &messages,
            &attachments,
            Some(&cancel_flag),
        ) {
            Ok(reply) => json!({
                "ok": true,
                "message": reply,
                "provider": provider,
                "model": model,
            }),
            Err(err) => json!({
                "ok": false,
                "message": "",
                "error": err,
                "cancelled": cancel_flag.load(Ordering::Acquire),
                "provider": provider,
                "model": model,
            }),
        };
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload,
        });
    }) {
        eprintln!("[aether-ai] failed to queue AI sync worker: {err}");
        let _ = err_proxy.send_event(UserEvent::ResolveIpc {
            id: err_ipc_id,
            ok: true,
            payload: json!({
                "ok": false,
                "message": "",
                "error": format!("Failed to queue AI worker: {err}"),
                "cancelled": false,
                "provider": err_provider,
                "model": err_model,
            }),
        });
    }
}

pub struct AiPageContextRequest {
    pub ipc_id: String,
    pub request_id: String,
    pub cancel_flag: Arc<AtomicBool>,
    pub messages: Vec<(String, String)>,
    pub page_title: String,
    pub page_url: String,
    pub page_text: String,
    pub summarize_lang: Option<String>,
    pub tab_is_private: bool,
    pub draft_config: Option<DraftAiConfig>,
}

pub(crate) fn cancel_active_ai_requests(
    active: &mut HashMap<String, (String, Arc<AtomicBool>)>,
    pending_jobs: &mut HashMap<String, PendingAiJob>,
    request_id: Option<&str>,
) -> Vec<String> {
    active.retain(|_, (_, flag)| Arc::strong_count(flag) > 1);
    let mut cancelled_ipc_ids = Vec::new();
    match request_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(target_id) => {
            if let Some((ipc_id, flag)) = active.remove(target_id) {
                flag.store(true, Ordering::Release);
                cancelled_ipc_ids.push(ipc_id);
            }
            let job_keys: Vec<String> = pending_jobs
                .iter()
                .filter(|(_, job)| {
                    job.request_id == target_id
                        || job.ipc_id == target_id
                        || cancelled_ipc_ids.iter().any(|cid| cid == &job.ipc_id)
                })
                .map(|(k, _)| k.clone())
                .collect();
            for key in job_keys {
                if let Some(job) = pending_jobs.remove(&key) {
                    job.cancel_flag.store(true, Ordering::Release);
                    if !cancelled_ipc_ids.contains(&job.ipc_id) {
                        cancelled_ipc_ids.push(job.ipc_id);
                    }
                }
            }
        }
        None => {
            for (_, (ipc_id, flag)) in active.drain() {
                flag.store(true, Ordering::Release);
                cancelled_ipc_ids.push(ipc_id);
            }
            for (_, job) in pending_jobs.drain() {
                job.cancel_flag.store(true, Ordering::Release);
                if !cancelled_ipc_ids.contains(&job.ipc_id) {
                    cancelled_ipc_ids.push(job.ipc_id);
                }
            }
        }
    }
    cancelled_ipc_ids
}
