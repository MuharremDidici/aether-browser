//! Inline autofill dropdown payloads, deferred reveal verification tickets, and fill dispatch.

use super::super::super::{BrowserEngine, IpcMessage, IpcReply};
use super::super::helpers::{
    fill_address_in_tab, fill_card_in_tab, validate_inline_autofill_request_context,
    vault_protection_mode, zeroize_vault_address, zeroize_vault_card, zeroize_vault_entry,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use aether_core::models::now_millis;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const VERIFIED_CARD_TICKET_TTL: Duration = Duration::from_secs(15);
const MAX_CARD_FILL_TICKETS: usize = 64;

struct VerifiedCardFillTicket {
    ipc_id: String,
    channel: String,
    tab_id: String,
    item_id: Option<String>,
    tab_origin: String,
    expires_at: Instant,
}

fn verified_card_ticket_store() -> &'static Mutex<HashMap<String, VerifiedCardFillTicket>> {
    static STORE: OnceLock<Mutex<HashMap<String, VerifiedCardFillTicket>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn issue_verified_autofill_ticket(
    ipc_id: String,
    channel: String,
    tab_id: String,
    item_id: Option<String>,
    tab_origin: String,
) -> Option<String> {
    let token = aether_vault::generate_hex_token_256().to_string();
    let now = Instant::now();
    let mut map = verified_card_ticket_store().lock().ok()?;
    map.retain(|_, v| v.expires_at > now);
    if map.len() >= MAX_CARD_FILL_TICKETS {
        return None;
    }
    map.insert(
        token.clone(),
        VerifiedCardFillTicket {
            ipc_id,
            channel,
            tab_id,
            item_id,
            tab_origin,
            expires_at: now + VERIFIED_CARD_TICKET_TTL,
        },
    );
    Some(token)
}

pub(super) fn consume_verified_autofill_ticket(
    token: &str,
    ipc_id: &str,
    channel: &str,
    tab_id: &str,
    item_id: &Option<String>,
    tab_origin: &str,
) -> bool {
    let Ok(mut map) = verified_card_ticket_store().lock() else {
        return false;
    };
    let now = Instant::now();
    map.retain(|_, v| v.expires_at > now);
    let Some(ticket) = map.remove(token) else {
        return false;
    };
    ticket.ipc_id == ipc_id
        && ticket.channel == channel
        && ticket.tab_id == tab_id
        && &ticket.item_id == item_id
        && ticket.tab_origin == tab_origin
}

fn reply_autofill_payload(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    ipc_id: &str,
    payload: Value,
    deferred_ticket: bool,
) -> IpcReply {
    if deferred_ticket {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id.to_string(),
            ok: true,
            payload,
        });
        IpcReply::Deferred
    } else {
        IpcReply::Immediate(ipc_id.to_string(), true, payload)
    }
}

impl BrowserEngine {
    pub(in crate::browser) fn build_inline_autofill_event_payload(
        &mut self,
        tab_id: &str,
        verified_origin: &str,
        kind: &str,
        page_rect: Option<crate::webview2_hooks::ipc_bridge::InlineAutofillAnchorRect>,
    ) -> Option<Value> {
        let anchor_rect = page_rect.map(|pr| {
            match super::super::super::layout_chrome::get_tab_logical_bounds(tab_id) {
                Some(tab_rect) => {
                    super::super::super::layout_chrome::translate_inline_anchor_to_chrome(
                        pr, tab_rect,
                    )
                }
                None => pr,
            }
        });
        let profile_dir = self.runtime.data_dir.clone();
        let mut vault = self.vault_lock();
        let initialized = vault.status().initialized;
        let protection_mode = vault_protection_mode(&profile_dir, &vault);
        let mut payload = if !vault.is_unlocked() {
            json!({
                "tabId": tab_id,
                "origin": verified_origin,
                "kind": kind,
                "locked": true,
                "initialized": initialized,
                "protectionMode": protection_mode,
                "entries": [],
                "cards": [],
                "addresses": [],
            })
        } else {
            vault.touch(now_millis());
            match kind {
                "password" => {
                    let entries = vault.list(Some(verified_origin));
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "entries": entries,
                    })
                }
                "card" => {
                    let cards = vault.list_cards();
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "cards": cards,
                    })
                }
                "address" => {
                    let addresses = vault.list_addresses();
                    json!({
                        "tabId": tab_id,
                        "origin": verified_origin,
                        "kind": kind,
                        "locked": false,
                        "initialized": initialized,
                        "protectionMode": protection_mode,
                        "addresses": addresses,
                    })
                }
                _ => return None,
            }
        };
        if let (Some(obj), Some(rect)) = (payload.as_object_mut(), anchor_rect) {
            obj.insert("anchorRect".to_string(), json!(rect));
        }
        Some(payload)
    }

    pub fn on_inline_autofill_requested(
        &mut self,
        tab_id: &str,
        origin: &str,
        kind: &str,
        page_rect: Option<crate::webview2_hooks::ipc_bridge::InlineAutofillAnchorRect>,
    ) {
        self.check_vault_auto_lock();
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let tor_eph = self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id);
        let Some(verified_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            origin,
            kind,
        ) else {
            return;
        };

        if kind == "password" {
            self.on_password_form_detected(tab_id.to_string(), verified_origin.clone(), true);
        }

        if let Some(payload) =
            self.build_inline_autofill_event_payload(tab_id, &verified_origin, kind, page_rect)
        {
            self.emit("event:inline-autofill-requested", payload);
        }
    }

    /// Deferred handler for `vault:autofill-inline`: runs off-UI-thread OS verification when
    /// `require_verify_on_reveal` is active for any autofill kind (`password`, `card`, `address`),
    /// then re-validates context and fills back on the UI thread via a one-shot 256-bit ticket.
    pub(in crate::browser::ipc_vault) fn handle_vault_autofill_inline_deferred(
        &mut self,
        msg: &IpcMessage,
    ) -> IpcReply {
        self.check_vault_auto_lock();
        let first = msg.args.first();
        let raw_tab_id = first
            .and_then(|v| v.get("tabId").and_then(|s| s.as_str()))
            .unwrap_or("");
        let kind = first
            .and_then(|v| v.get("kind").and_then(|s| s.as_str()))
            .unwrap_or("")
            .to_string();
        let item_id = first
            .and_then(|v| {
                v.get("itemId")
                    .or_else(|| v.get("entryId"))
                    .and_then(|s| s.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let verified_ticket = first
            .and_then(|v| v.get("_verifiedTicket").and_then(|s| s.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        if !matches!(kind.as_str(), "password" | "card" | "address") {
            let payload = json!({ "ok": false, "reason": "invalid-kind" });
            return reply_autofill_payload(
                &self.proxy,
                &msg.id,
                payload,
                verified_ticket.is_some(),
            );
        }

        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id.to_string()
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            let payload = json!({ "ok": false, "reason": "tab-not-found" });
            return reply_autofill_payload(
                &self.proxy,
                &msg.id,
                payload,
                verified_ticket.is_some(),
            );
        };
        let tor_eph = self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id);
        let Some(tab_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            &tab.url,
            &kind,
        ) else {
            let payload = json!({ "ok": false, "reason": "disallowed-context" });
            return reply_autofill_payload(
                &self.proxy,
                &msg.id,
                payload,
                verified_ticket.is_some(),
            );
        };

        if let Some(ref ticket) = verified_ticket {
            if !consume_verified_autofill_ticket(
                ticket,
                &msg.id,
                "vault:autofill-inline",
                &target_tab_id,
                &item_id,
                &tab_origin,
            ) {
                return reply_autofill_payload(
                    &self.proxy,
                    &msg.id,
                    json!({ "ok": false, "reason": "invalid-or-expired-ticket" }),
                    true,
                );
            }
            let payload = self.fill_inline_verified(&kind, &target_tab_id, &item_id, &tab_origin);
            return reply_autofill_payload(&self.proxy, &msg.id, payload, true);
        }

        if !self.tab_state.tab_webviews.contains_key(&target_tab_id) {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "reason": "webview-unmounted" }),
            );
        }

        let profile_dir = self.runtime.data_dir.clone();
        let (is_unlocked, need_verify) = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                (false, false)
            } else {
                vault.touch(now_millis());
                (
                    true,
                    super::super::handlers_core::requires_reveal_verification(&profile_dir, &vault),
                )
            }
        };
        if !is_unlocked {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({ "ok": false, "reason": "vault-locked" }),
            );
        }
        if !need_verify {
            let payload = self.fill_inline_verified(&kind, &target_tab_id, &item_id, &tab_origin);
            return IpcReply::Immediate(msg.id.clone(), true, payload);
        }

        let Some(window_id) = self.window_id else {
            return IpcReply::Immediate(
                msg.id.clone(),
                true,
                json!({
                    "ok": false,
                    "reason": "window-unavailable",
                    "error": "Active window unavailable for verified autofill.",
                }),
            );
        };

        let proxy = self.proxy.clone();
        let ipc_id = msg.id.clone();
        std::thread::spawn(move || {
            let outcome = crate::vault_hello::request_os_verification(
                crate::vault_hello::localized_hello_prompt_message(),
            );
            if outcome != crate::vault_hello::HelloVerificationOutcome::Verified {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "reason": "verification-required",
                        "error": "Identity verification required to autofill vault details.",
                    }),
                });
                return;
            }
            let Some(ticket) = issue_verified_autofill_ticket(
                ipc_id.clone(),
                "vault:autofill-inline".to_string(),
                target_tab_id.clone(),
                item_id.clone(),
                tab_origin,
            ) else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": false,
                        "reason": "ticket-store-full",
                        "error": "Too many pending autofill verifications; retry shortly.",
                    }),
                });
                return;
            };
            let mut arg_obj = serde_json::Map::new();
            arg_obj.insert("tabId".into(), json!(target_tab_id));
            arg_obj.insert("kind".into(), json!(kind));
            if let Some(id) = item_id {
                arg_obj.insert("itemId".into(), json!(id));
            }
            arg_obj.insert("_verifiedTicket".into(), json!(ticket));
            let raw = json!({
                "id": ipc_id,
                "channel": "vault:autofill-inline",
                "args": [Value::Object(arg_obj)],
            })
            .to_string();
            let _ = proxy.send_event(UserEvent::IpcRequest { window_id, raw });
        });
        IpcReply::Deferred
    }

    fn fill_inline_verified(
        &self,
        kind: &str,
        target_tab_id: &str,
        item_id: &Option<String>,
        tab_origin: &str,
    ) -> Value {
        match kind {
            "password" => self.fill_inline_password_verified(target_tab_id, item_id, tab_origin),
            "card" => self.fill_inline_card_verified(target_tab_id, item_id, tab_origin),
            "address" => self.fill_inline_address_verified(target_tab_id, item_id, tab_origin),
            _ => json!({ "ok": false, "reason": "invalid-kind" }),
        }
    }

    fn fill_inline_password_verified(
        &self,
        target_tab_id: &str,
        item_id: &Option<String>,
        tab_origin: &str,
    ) -> Value {
        let Some(wv) = self.tab_state.tab_webviews.get(target_tab_id) else {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        };
        let is_auto_fallback = item_id.is_none();
        let mut entry = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                return json!({ "ok": false, "reason": "vault-locked" });
            }
            vault.touch(now_millis());
            if let Some(ref eid) = item_id {
                vault.get(eid)
            } else {
                vault
                    .list(Some(tab_origin))
                    .into_iter()
                    .find(|s| aether_vault::origins_match_exact(&s.origin, tab_origin))
                    .and_then(|s| vault.get(&s.id))
            }
        };
        let Some(ref mut ent) = entry else {
            return json!({ "ok": false, "reason": "entry-not-found" });
        };
        let origin_ok = if is_auto_fallback {
            aether_vault::origins_match_exact(&ent.origin, tab_origin)
        } else {
            aether_vault::origins_match(&ent.origin, tab_origin)
        };
        if !origin_ok {
            zeroize_vault_entry(ent);
            return json!({ "ok": false, "reason": "origin-mismatch" });
        }
        if webview2_hooks::fill_credentials_in_tab_for_origin(
            wv,
            &ent.username,
            &ent.password,
            tab_origin,
        )
        .is_err()
        {
            zeroize_vault_entry(ent);
            return json!({ "ok": false, "reason": "origin-invalid" });
        }
        let used_id = ent.id.clone();
        zeroize_vault_entry(ent);
        let _ = self.vault_lock().touch_last_used(&used_id, now_millis());
        json!({ "ok": true, "kind": "password" })
    }

    fn fill_inline_card_verified(
        &self,
        target_tab_id: &str,
        item_id: &Option<String>,
        tab_origin: &str,
    ) -> Value {
        let Some(wv) = self.tab_state.tab_webviews.get(target_tab_id) else {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        };
        let mut card = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                return json!({ "ok": false, "reason": "vault-locked" });
            }
            vault.touch(now_millis());
            if let Some(ref cid) = item_id {
                vault.get_card(cid)
            } else {
                vault
                    .list_cards()
                    .into_iter()
                    .next()
                    .and_then(|s| vault.get_card(&s.id))
            }
        };
        let Some(ref mut c) = card else {
            return json!({ "ok": false, "reason": "card-not-found" });
        };
        fill_card_in_tab(wv, c, tab_origin);
        zeroize_vault_card(c);
        json!({ "ok": true, "kind": "card" })
    }

    fn fill_inline_address_verified(
        &self,
        target_tab_id: &str,
        item_id: &Option<String>,
        tab_origin: &str,
    ) -> Value {
        let Some(wv) = self.tab_state.tab_webviews.get(target_tab_id) else {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        };
        let mut addr = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                return json!({ "ok": false, "reason": "vault-locked" });
            }
            vault.touch(now_millis());
            if let Some(ref aid) = item_id {
                vault.get_address(aid)
            } else {
                vault.list_addresses().into_iter().next()
            }
        };
        let Some(ref mut a) = addr else {
            return json!({ "ok": false, "reason": "address-not-found" });
        };
        fill_address_in_tab(wv, a, tab_origin);
        zeroize_vault_address(a);
        json!({ "ok": true, "kind": "address" })
    }

    pub(in crate::browser::ipc_vault) fn handle_autofill_inline(
        &mut self,
        args: &[Value],
    ) -> Value {
        self.check_vault_auto_lock();
        let first = args.first();
        let raw_tab_id = first
            .and_then(|v| v.get("tabId").and_then(|s| s.as_str()))
            .unwrap_or("");
        let kind = first
            .and_then(|v| v.get("kind").and_then(|s| s.as_str()))
            .unwrap_or("");
        let item_id = first
            .and_then(|v| {
                v.get("itemId")
                    .or_else(|| v.get("entryId"))
                    .and_then(|s| s.as_str())
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        if !matches!(kind, "password" | "card" | "address") {
            return json!({ "ok": false, "reason": "invalid-kind" });
        }

        let target_tab_id = if raw_tab_id.is_empty() {
            self.tab_state.active_tab_id.clone().unwrap_or_default()
        } else {
            raw_tab_id.to_string()
        };
        let Some(tab) = self.tabs.iter().find(|t| t.id == target_tab_id).cloned() else {
            return json!({ "ok": false, "reason": "tab-not-found" });
        };
        let tor_eph = self.is_tor_ephemeral_private_active_for_workspace(&tab.workspace_id);
        let Some(tab_origin) = validate_inline_autofill_request_context(
            &tab.url,
            tab.is_private,
            tor_eph,
            &tab.url,
            kind,
        ) else {
            return json!({ "ok": false, "reason": "disallowed-context" });
        };
        if !self.tab_state.tab_webviews.contains_key(&target_tab_id) {
            return json!({ "ok": false, "reason": "webview-unmounted" });
        }

        let profile_dir = self.runtime.data_dir.clone();
        let (unlocked, need_verify) = {
            let mut vault = self.vault_lock();
            if !vault.is_unlocked() {
                (false, false)
            } else {
                vault.touch(now_millis());
                (
                    true,
                    super::super::handlers_core::requires_reveal_verification(&profile_dir, &vault),
                )
            }
        };
        if !unlocked {
            return json!({ "ok": false, "reason": "vault-locked" });
        }
        if need_verify {
            return json!({
                "ok": false,
                "reason": "verification-required",
                "error": "Identity verification required to autofill vault details.",
            });
        }
        self.fill_inline_verified(kind, &target_tab_id, &item_id, &tab_origin)
    }
}
