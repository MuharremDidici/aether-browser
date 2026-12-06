//! Top-level Chrome WebView2 IPC parser and router dispatching to domain IPC modules.

use super::BrowserEngine;
use serde::Deserialize;
use serde_json::{json, Value};
use tao::window::Window;

#[derive(Debug, Deserialize)]
pub(super) struct IpcMessage {
    pub id: String,
    pub channel: String,
    #[serde(default)]
    pub args: Vec<Value>,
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
    pub fn handle_ipc_raw(&mut self, raw: &str, window: &Window) -> Option<IpcReply> {
        let msg: IpcMessage = serde_json::from_str(raw).ok()?;

        if let Some(reply) = self.handle_ipc_tabs_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_media_ai_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_security_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_tunnel_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_vault_deferred(&msg) {
            return Some(reply);
        }
        if let Some(reply) = self.handle_ipc_data_deferred(&msg, window) {
            return Some(reply);
        }

        let result = self.dispatch_channel(&msg.channel, &msg.args, window);
        match result {
            Ok(val) => Some(IpcReply::Immediate(msg.id, true, val)),
            Err(err) => Some(IpcReply::Immediate(msg.id, false, json!(err))),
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
        if let Some(res) = self.handle_ipc_tunnel(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_vault(channel, args) {
            return res;
        }
        if let Some(res) = self.handle_ipc_data(channel, args, window) {
            return res;
        }
        if let Some(res) = self.handle_ipc_media_ai(channel, args, window) {
            return res;
        }
        Err(format!("Unknown IPC channel: {channel}"))
    }
}
