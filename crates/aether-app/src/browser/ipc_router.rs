//! Top-level Chrome WebView2 IPC parser and router dispatching to domain IPC modules.

use super::BrowserEngine;
use crate::events::UserEvent;
use serde::Deserialize;
use serde_json::{json, Value};
use tao::window::Window;

#[derive(Debug, Deserialize)]
pub(crate) struct IpcMessage {
    pub id: String,
    pub channel: String,
    #[serde(default)]
    pub args: Vec<Value>,
}

pub(crate) fn parse_ipc_message(raw: &str) -> Option<IpcMessage> {
    serde_json::from_str::<IpcMessage>(raw).ok()
}

#[derive(Debug)]
pub enum IpcReply {
    Immediate(String, bool, Value),
    Deferred,
}

pub(super) fn arg_str(args: &[Value], idx: usize) -> String {
    args.get(idx)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

pub(super) fn require_str<'a>(
    args: &'a [Value],
    idx: usize,
    name: &str,
) -> Result<&'a str, String> {
    args.get(idx)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Expected string argument '{name}' at index {idx}"))
}

pub(super) fn opt_str(args: &[Value], idx: usize) -> Option<&str> {
    args.get(idx).and_then(|v| v.as_str())
}

pub(super) fn require_bool(args: &[Value], idx: usize, name: &str) -> Result<bool, String> {
    args.get(idx)
        .and_then(|v| v.as_bool())
        .ok_or_else(|| format!("Expected boolean argument '{name}' at index {idx}"))
}

pub(super) fn require_u64(args: &[Value], idx: usize, name: &str) -> Result<u64, String> {
    args.get(idx)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("Expected unsigned integer argument '{name}' at index {idx}"))
}

pub(super) fn require_obj<'a>(
    args: &'a [Value],
    idx: usize,
    name: &str,
) -> Result<&'a serde_json::Map<String, Value>, String> {
    args.get(idx)
        .and_then(|v| v.as_object())
        .ok_or_else(|| format!("Expected object argument '{name}' at index {idx}"))
}

const MAX_JSON_MERGE_DEPTH: usize = 64;

const SENSITIVE_CREDENTIAL_FIELDS: &[&str] = &[
    "webdavPassword",
    "webdavToken",
    "masterPassword",
    "apiKey",
    "aiApiKey",
    "currentPassword",
    "newPassword",
    "password",
    "pairingSecret",
    "passphraseOrSecret",
    "bearerToken",
    "secretValue",
    "cardNumber",
    "cvc",
    "code",
    "roomToken",
    "passphrase",
    "recoveryKey",
    "privateKey",
    "totpSecret",
    "value",
    "audioWavBase64",
    "customProxyUrl",
];

const POSITIONAL_SECRET_CHANNELS: &[&str] = &[
    "vault:unlock",
    "vault:setup",
    "vault:change-master-password",
    "vault:setup-mode",
    "vault:switch-mode",
    "vault:hello-enable",
    "vault:unlock-hello",
    "vault:unlock-device",
    "vault:import-passwords",
    "vault:export-passwords",
    "sync:setup-key",
    "sync:export-bundle",
    "sync:import-bundle",
    "sync:join-pairing",
    "clipboard:write-sensitive",
    "clipboard:clear-if-matches",
];

fn zeroize_sensitive_value_recursive(val: &mut Value, depth: usize, zeroize_notes: bool) {
    if depth > MAX_JSON_MERGE_DEPTH {
        return;
    }
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let is_sensitive = SENSITIVE_CREDENTIAL_FIELDS.contains(&k.as_str())
                    || (zeroize_notes && k == "notes");
                if is_sensitive {
                    if let Value::String(secret) = v {
                        zeroize::Zeroize::zeroize(secret);
                    } else {
                        zeroize_sensitive_value_recursive(v, depth + 1, zeroize_notes);
                    }
                } else {
                    zeroize_sensitive_value_recursive(v, depth + 1, zeroize_notes);
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                zeroize_sensitive_value_recursive(item, depth + 1, zeroize_notes);
            }
        }
        _ => {}
    }
}

/// Zeroizes sensitive credential string fields inside an owned IPC argument list after dispatch
/// completes.
pub(crate) fn zeroize_sensitive_ipc_args(args: &mut [Value]) {
    for arg in args.iter_mut() {
        zeroize_sensitive_value_recursive(arg, 0, false);
    }
}

/// Zeroizes both named credential fields (including `notes` on `vault:*` channels) and positional
/// secret string arguments on secret vault, sync, and sensitive clipboard channels.
pub(crate) fn zeroize_sensitive_ipc_args_for_channel(channel: &str, args: &mut [Value]) {
    if POSITIONAL_SECRET_CHANNELS.contains(&channel) {
        for arg in args.iter_mut() {
            if let Value::String(secret) = arg {
                zeroize::Zeroize::zeroize(secret);
            }
        }
    }
    let zeroize_notes = channel.starts_with("vault:");
    for arg in args.iter_mut() {
        zeroize_sensitive_value_recursive(arg, 0, zeroize_notes);
    }
}

fn merge_json_values_recursive(cur: &mut Value, patch: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_JSON_MERGE_DEPTH {
        return Err(format!(
            "JSON patch nesting depth exceeds maximum ({MAX_JSON_MERGE_DEPTH})"
        ));
    }
    match (cur, patch) {
        (Value::Object(cur_map), Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                if k == "featureCapabilitiesOverride" && v.is_null() {
                    cur_map.remove(k);
                    continue;
                }
                match cur_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json_values_recursive(existing, v, depth + 1)?;
                    }
                    _ => {
                        cur_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
    Ok(())
}

pub fn merge_json_object_patch(
    cur: &mut Value,
    patch: Option<&Value>,
    label: &str,
) -> Result<(), String> {
    let Some(arg) = patch else {
        return Ok(());
    };
    if !arg.is_object() {
        return Err(format!("Expected JSON object patch for {label}"));
    }
    if !cur.is_object() {
        return Err(format!("Internal serialization failure for {label}"));
    }
    merge_json_values_recursive(cur, arg, 0)
}

struct ZeroizeArgsGuard {
    channel: String,
    args: Vec<Value>,
}

impl ZeroizeArgsGuard {
    fn new(channel: impl Into<String>, args: Vec<Value>) -> Self {
        Self {
            channel: channel.into(),
            args,
        }
    }
}

impl Drop for ZeroizeArgsGuard {
    fn drop(&mut self) {
        zeroize_sensitive_ipc_args_for_channel(&self.channel, &mut self.args);
    }
}

struct ZeroizeIpcMsgGuard(IpcMessage);

impl Drop for ZeroizeIpcMsgGuard {
    fn drop(&mut self) {
        zeroize_sensitive_ipc_args_for_channel(&self.0.channel, &mut self.0.args);
    }
}

impl BrowserEngine {
    fn handle_ipc_voice_deferred(&self, msg: &IpcMessage) -> Option<IpcReply> {
        if !matches!(msg.channel.as_str(), "voice:start" | "voice:model-download") {
            return None;
        }
        let data_dir = self.runtime.data_dir.clone();
        let is_pure = self.pilot_is_dormant();
        // Guard guarantees cloned IPC args (e.g., audioWavBase64) are zeroized on normal return,
        // thread panic, and when `thread::Builder::spawn` returns `Err` (dropping the closure).
        let args = ZeroizeArgsGuard::new(msg.channel.clone(), msg.args.clone());
        let ipc_id = msg.id.clone();
        let proxy = self.proxy.clone();
        match msg.channel.as_str() {
            "voice:start" => {
                let spawned = std::thread::Builder::new()
                    .name("aether-voice-start".into())
                    .spawn(move || {
                        let (reply, evt) =
                            crate::voice_local::voice_start(&data_dir, is_pure, &args.args);
                        drop(args);
                        if let Some(payload) = evt {
                            let _ = proxy.send_event(UserEvent::VoiceEvent {
                                channel: "event:voice-transcript".to_string(),
                                payload,
                            });
                        }
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: reply,
                        });
                    });
                if spawned.is_ok() {
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    false,
                    json!("Failed to spawn local voice worker thread"),
                ))
            }
            "voice:model-download" => {
                let spawned = std::thread::Builder::new()
                    .name("aether-voice-dl".into())
                    .spawn(move || {
                        let reply = crate::voice_local::voice_model_download(
                            &data_dir, is_pure, &args.args,
                        );
                        drop(args);
                        let _ = proxy.send_event(UserEvent::ResolveIpc {
                            id: ipc_id,
                            ok: true,
                            payload: reply,
                        });
                    });
                if spawned.is_ok() {
                    return Some(IpcReply::Deferred);
                }
                Some(IpcReply::Immediate(
                    msg.id.clone(),
                    false,
                    json!("Failed to spawn voice model download worker thread"),
                ))
            }
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn handle_ipc_raw(&mut self, raw: &str, window: &Window) -> Option<IpcReply> {
        let mut msg = parse_ipc_message(raw)?;
        self.handle_ipc_message(&mut msg, window)
    }

    pub(crate) fn handle_ipc_message(
        &mut self,
        msg: &mut IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        self.refresh_from_sync_if_dirty();

        let guard = ZeroizeIpcMsgGuard(IpcMessage {
            id: msg.id.clone(),
            channel: msg.channel.clone(),
            args: std::mem::take(&mut msg.args),
        });
        self.dispatch_ipc_message(&guard.0, window)
    }

    fn dispatch_ipc_message(&mut self, msg: &IpcMessage, window: &Window) -> Option<IpcReply> {
        if let Some((domain, _)) = msg.channel.split_once(':') {
            let deferred = match domain {
                "tab" | "screenshot" => self
                    .handle_ipc_tabs_deferred(msg)
                    .or_else(|| self.handle_ipc_media_ai_deferred(msg)),
                "translate" | "ai" | "media" => self.handle_ipc_media_ai_deferred(msg),
                "security" | "shield" | "privacy" => self.handle_ipc_security_deferred(msg),
                "tunnel" => self.handle_ipc_tunnel_deferred(msg),
                "vault" => self.handle_ipc_vault_deferred(msg),
                "sync" => self.handle_ipc_sync_deferred(msg),
                "importer" | "dialog" | "perf" | "settings" => {
                    self.handle_ipc_data_deferred(msg, window)
                }
                "extensions" => self.handle_ipc_extensions_deferred(msg, window),
                "pilot" | "pwa" | "folders" => self.handle_ipc_v4_deferred(msg),
                "workspace" => self.handle_ipc_workspaces_deferred(msg, window),
                "voice" => self.handle_ipc_voice_deferred(msg),
                _ => None,
            };
            if let Some(reply) = deferred {
                return Some(reply);
            }
        }

        let result = self.dispatch_channel(&msg.channel, &msg.args, window);
        match result {
            Ok(val) => Some(IpcReply::Immediate(msg.id.clone(), true, val)),
            Err(err) => Some(IpcReply::Immediate(msg.id.clone(), false, json!(err))),
        }
    }

    fn dispatch_channel(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Result<Value, String> {
        let Some((domain, action)) = channel.split_once(':') else {
            return Err(format!("Unknown IPC channel: {channel}"));
        };

        let routed = match domain {
            "chrome" | "window" | "shortcuts" | "split" => {
                self.handle_ipc_layout_chrome(channel, args, window)
            }
            "group" => self.handle_ipc_tab_groups(channel, args),
            "workspace" => self.handle_ipc_workspaces(channel, args, window),
            "tab" => match action {
                "set-group" => self.handle_ipc_tab_groups(channel, args),
                "move-to-workspace" => self.handle_ipc_workspaces(channel, args, window),
                "apply-boost" | "copy-clean-url" => self.handle_ipc_data(channel, args, window),
                "translate" | "translate-restore" => {
                    self.handle_ipc_media_ai(channel, args, window)
                }
                _ => self.handle_ipc_tabs(channel, args, window),
            },
            "tabs" => match action {
                "archive-today" => self.handle_ipc_v4(channel, args, window),
                _ => self.handle_ipc_tabs(channel, args, window),
            },
            "app" => match action {
                "get-snapshot" => self.handle_ipc_tabs(channel, args, window),
                _ => self.handle_ipc_data(channel, args, window),
            },
            "zoom" => self.handle_ipc_tabs(channel, args, window),
            "security" | "shield" | "privacy" => self.handle_ipc_security(channel, args, window),
            "tunnel" => self.handle_ipc_tunnel(channel, args, window),
            "vault" => self.handle_ipc_vault(channel, args),
            "sync" => self.handle_ipc_sync(channel, args),
            "omnibox" | "bookmarks" | "history" | "downloads" | "shell" | "updater"
            | "settings" | "perf" | "reading-list" | "notes" | "clipboard" | "boosts" | "boost"
            | "sessions" | "session" => self.handle_ipc_data(channel, args, window),
            "media" => self.handle_ipc_media_ai(channel, args, window),
            "sidebar" => self.handle_ipc_sidebar(channel, args, window),
            "extensions" => self.handle_ipc_extensions(channel, args),
            "profiles" => self.handle_ipc_profiles(channel, args),
            "glance" | "pilot" | "work" | "pwa" | "mods" | "folders" => {
                self.handle_ipc_v4(channel, args, window)
            }
            "rag" => match channel {
                "rag:reindex" => Some(Ok(self.handle_rag_reindex())),
                "rag:search" => Some(Ok(self.handle_rag_search(args))),
                "rag:clear" => Some(Ok(self.handle_rag_clear())),
                _ => None,
            },
            "voice" => {
                let data_dir = self.runtime.data_dir.clone();
                let is_pure = self.pilot_is_dormant();
                match channel {
                    "voice:status" => {
                        Some(Ok(crate::voice_local::voice_status(&data_dir, is_pure)))
                    }
                    "voice:stop" => Some(Ok(crate::voice_local::voice_stop(&data_dir))),
                    _ => None,
                }
            }
            _ => None,
        };

        routed.unwrap_or_else(|| Err(format!("Unknown IPC channel: {channel}")))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        arg_str, merge_json_object_patch, opt_str, require_bool, require_obj, require_str,
        require_u64, IpcMessage,
    };
    use serde_json::json;

    #[test]
    fn ipc_message_deserializes_and_arg_str_handles_missing_and_non_strings() {
        let msg: IpcMessage = serde_json::from_str(r#"{"id":"1","channel":"tabs:list"}"#).unwrap();
        assert_eq!(msg.id, "1");
        assert_eq!(msg.channel, "tabs:list");
        assert!(msg.args.is_empty());

        let args = vec![json!("hello"), json!(42), serde_json::Value::Null];
        assert_eq!(arg_str(&args, 0), "hello");
        assert_eq!(arg_str(&args, 1), "");
        assert_eq!(arg_str(&args, 9), "");
    }

    #[test]
    fn typed_arg_extractors_validate_types_strictly() {
        let args = vec![
            json!("ok"),
            json!(true),
            json!(42),
            json!({ "k": "v" }),
            json!(-1),
            serde_json::Value::Null,
        ];
        assert_eq!(require_str(&args, 0, "s").unwrap(), "ok");
        assert!(require_str(&args, 1, "s").is_err());
        assert!(require_str(&args, 9, "s").is_err());

        assert_eq!(opt_str(&args, 0), Some("ok"));
        assert_eq!(opt_str(&args, 5), None);
        assert_eq!(opt_str(&args, 9), None);

        assert!(require_bool(&args, 1, "b").unwrap());
        assert!(require_bool(&args, 0, "b").is_err());

        assert_eq!(require_u64(&args, 2, "n").unwrap(), 42);
        assert!(require_u64(&args, 4, "n").is_err());
        assert!(require_u64(&args, 0, "n").is_err());

        assert_eq!(
            require_obj(&args, 3, "o").unwrap().get("k"),
            Some(&json!("v"))
        );
        assert!(require_obj(&args, 0, "o").is_err());
    }

    #[test]
    fn merge_json_object_patch_merges_nested_objects_and_rejects_non_objects() {
        let mut cur = json!({
            "shield": { "enabled": true, "level": "strict" },
            "theme": "obsidian"
        });
        let patch = json!({
            "shield": { "level": "aggressive" },
            "language": "en"
        });
        merge_json_object_patch(&mut cur, Some(&patch), "Settings").unwrap();
        assert_eq!(cur["shield"]["enabled"], json!(true));
        assert_eq!(cur["shield"]["level"], json!("aggressive"));
        assert_eq!(cur["theme"], json!("obsidian"));
        assert_eq!(cur["language"], json!("en"));

        assert!(merge_json_object_patch(&mut cur, None, "Settings").is_ok());
        assert!(merge_json_object_patch(&mut cur, Some(&json!("bad")), "Settings").is_err());

        // Explicit null for featureCapabilitiesOverride removes prior override object cleanly.
        let mut settings_json = json!({
            "theme": "dark",
            "featureCapabilitiesOverride": { "glanceEnabled": false, "splitMaxPanes": 3 }
        });
        let clear_patch = json!({ "featureCapabilitiesOverride": null });
        merge_json_object_patch(&mut settings_json, Some(&clear_patch), "BrowserSettings").unwrap();
        assert!(settings_json.get("featureCapabilitiesOverride").is_none());
        let parsed: aether_core::models::BrowserSettings =
            serde_json::from_value(settings_json).unwrap();
        assert!(parsed.feature_capabilities_override.is_none());
    }

    #[test]
    fn merge_json_object_patch_caps_recursion_depth_at_64() {
        let build_nested = |depth: usize| {
            let mut v = json!({ "leaf": true });
            for _ in 0..depth {
                v = json!({ "n": v });
            }
            v
        };
        let mut cur_ok = build_nested(64);
        let patch_ok = build_nested(64);
        assert!(merge_json_object_patch(&mut cur_ok, Some(&patch_ok), "ok").is_ok());

        let mut cur_deep = build_nested(66);
        let patch_deep = build_nested(66);
        let err = merge_json_object_patch(&mut cur_deep, Some(&patch_deep), "deep").unwrap_err();
        assert!(err.contains("nesting depth"));
    }

    #[test]
    fn zeroize_sensitive_ipc_args_wipes_credential_fields_and_keeps_metadata() {
        let mut args = vec![
            json!({
                "webdavPassword": "secret-dav-password",
                "webdavToken": "secret-dav-token",
                "masterPassword": "secret-master-password",
                "apiKey": "sk-secret-api-key",
                "username": "alice",
                "nested": [{ "apiKey": "nested-key", "url": "https://example.com" }],
            }),
            json!("non-object"),
        ];
        super::zeroize_sensitive_ipc_args(&mut args);
        assert_eq!(args[0]["webdavPassword"], json!(""));
        assert_eq!(args[0]["webdavToken"], json!(""));
        assert_eq!(args[0]["masterPassword"], json!(""));
        assert_eq!(args[0]["apiKey"], json!(""));
        assert_eq!(args[0]["nested"][0]["apiKey"], json!(""));
        assert_eq!(args[0]["username"], json!("alice"));
        assert_eq!(args[0]["nested"][0]["url"], json!("https://example.com"));
        assert_eq!(args[1], json!("non-object"));

        let mut ext_args = vec![
            json!({
                "currentPassword": "old-pw",
                "newPassword": "new-pw",
                "password": "pw",
                "pairingSecret": "pair",
                "code": "123456",
                "roomToken": "rt",
                "passphrase": "pp",
                "recoveryKey": "rk",
                "privateKey": "pk",
                "totpSecret": "ts",
                "value": "val",
                "audioWavBase64": "UklGRg==",
                "customProxyUrl": "socks5://user:pass@proxy.example:1080",
            }),
            json!("positional-secret"),
        ];
        super::zeroize_sensitive_ipc_args_for_channel("vault:unlock", &mut ext_args);
        for key in [
            "currentPassword",
            "newPassword",
            "password",
            "pairingSecret",
            "code",
            "roomToken",
            "passphrase",
            "recoveryKey",
            "privateKey",
            "totpSecret",
            "value",
            "audioWavBase64",
            "customProxyUrl",
        ] {
            assert_eq!(ext_args[0][key], json!(""), "expected {key} zeroized");
        }
        assert_eq!(ext_args[1], json!(""));
    }

    #[test]
    fn zeroize_covers_extended_fields_vault_notes_positional_channels_and_unwind() {
        let mut vault_args = vec![
            json!({
                "aiApiKey": "sk-ai",
                "passphraseOrSecret": "top-secret",
                "bearerToken": "tok-bearer",
                "secretValue": "sec-val",
                "cardNumber": "4111111111111111",
                "cvc": "123",
                "notes": "seed phrase inside vault",
                "title": "My Login",
            }),
            json!("positional-vault-secret"),
        ];
        super::zeroize_sensitive_ipc_args_for_channel("vault:import-passwords", &mut vault_args);
        for key in [
            "aiApiKey",
            "passphraseOrSecret",
            "bearerToken",
            "secretValue",
            "cardNumber",
            "cvc",
            "notes",
        ] {
            assert_eq!(vault_args[0][key], json!(""), "expected {key} zeroized");
        }
        assert_eq!(vault_args[0]["title"], json!("My Login"));
        assert_eq!(vault_args[1], json!(""));

        // Non-vault channels preserve `notes` text (e.g., regular browser notes).
        let mut note_args = vec![json!({ "notes": "shopping list", "bearerToken": "secret" })];
        super::zeroize_sensitive_ipc_args_for_channel("notes:save", &mut note_args);
        assert_eq!(note_args[0]["notes"], json!("shopping list"));
        assert_eq!(note_args[0]["bearerToken"], json!(""));

        for ch in [
            "sync:setup-key",
            "sync:export-bundle",
            "sync:import-bundle",
            "sync:join-pairing",
            "vault:unlock-device",
            "vault:import-passwords",
            "clipboard:write-sensitive",
            "clipboard:clear-if-matches",
        ] {
            let mut pos = vec![json!("sensitive-pos-arg")];
            super::zeroize_sensitive_ipc_args_for_channel(ch, &mut pos);
            assert_eq!(
                pos[0],
                json!(""),
                "expected positional arg zeroized for {ch}"
            );
        }

        // Verify zeroize drop-guard wipes secrets even when dispatch panics/unwinds (no UB).
        let mut unwind_args = vec![json!("unwind-secret-payload")];
        struct UnwindZeroizeCheck<'a>(&'a str, &'a mut [serde_json::Value]);
        impl Drop for UnwindZeroizeCheck<'_> {
            fn drop(&mut self) {
                super::zeroize_sensitive_ipc_args_for_channel(self.0, self.1);
            }
        }
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = UnwindZeroizeCheck("sync:setup-key", &mut unwind_args);
            panic!("simulated dispatch panic");
        }));
        assert!(panicked.is_err());
        assert_eq!(unwind_args[0], json!(""));

        // Verify ZeroizeArgsGuard drops cleanly on unwind.
        let owned_guard = super::ZeroizeArgsGuard::new("sync:setup-key", vec![json!("secret-123")]);
        let panicked2 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _moved = owned_guard;
            panic!("simulated worker panic");
        }));
        assert!(panicked2.is_err());
    }
}
