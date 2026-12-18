//! Top-level Chrome WebView2 IPC parser and router dispatching to domain IPC modules.

use super::BrowserEngine;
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

fn merge_json_values_recursive(cur: &mut Value, patch: &Value) {
    match (cur, patch) {
        (Value::Object(cur_map), Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                match cur_map.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        merge_json_values_recursive(existing, v);
                    }
                    _ => {
                        cur_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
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
    merge_json_values_recursive(cur, arg);
    Ok(())
}

impl BrowserEngine {
    #[cfg(test)]
    pub fn handle_ipc_raw(&mut self, raw: &str, window: &Window) -> Option<IpcReply> {
        let msg = parse_ipc_message(raw)?;
        self.handle_ipc_message(&msg, window)
    }

    pub(crate) fn handle_ipc_message(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        self.refresh_from_sync_if_dirty();

        if let Some(reply) = self.handle_ipc_tabs_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_media_ai_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_security_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_tunnel_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_vault_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_sync_deferred(msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_data_deferred(msg, window) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_extensions_deferred(msg, window) {
            return Some(reply);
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
        if let Some(res) = self.handle_ipc_layout_chrome(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tab_groups(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_workspaces(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tabs(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_security(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_tunnel(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_vault(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_sync(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_data(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_media_ai(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_sidebar(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_extensions(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_profiles(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_v4(channel, args, window) {
            return res;
        }
        Err(format!("Unknown IPC channel: {channel}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{arg_str, merge_json_object_patch, IpcMessage};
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
    }
}
