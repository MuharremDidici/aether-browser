//! Profiles IPC (`profiles:*`): list, create, update, delete, and switch/launch profile windows.

use super::{arg_str, BrowserEngine};
use serde_json::{json, Value};

pub(crate) fn validate_profile_delete_id(raw_id: &str) -> Result<String, String> {
    let trimmed = raw_id.trim();
    if trimmed.is_empty() {
        return Err("Missing profile id".to_string());
    }
    if trimmed.eq_ignore_ascii_case("default") {
        return Err("Cannot delete the default profile".to_string());
    }
    Ok(trimmed.to_string())
}

impl BrowserEngine {
    pub(super) fn handle_ipc_profiles(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Option<Result<Value, String>> {
        let res = match channel {
            "profiles:list" => Ok(json!(self.runtime.get_profiles())),
            "profiles:create" => {
                let first = args.first();
                let name = first
                    .and_then(|v| {
                        v.as_str()
                            .or_else(|| v.get("name").and_then(|n| n.as_str()))
                    })
                    .unwrap_or_default()
                    .trim();
                let avatar_color = first
                    .and_then(|v| v.get("avatarColor").or_else(|| v.get("avatar_color")))
                    .and_then(|v| v.as_str());
                let avatar_emoji = first
                    .and_then(|v| v.get("avatarEmoji").or_else(|| v.get("avatar_emoji")))
                    .and_then(|v| v.as_str());
                if name.is_empty() {
                    return Some(Err("Profile name cannot be empty".to_string()));
                }
                match self
                    .runtime
                    .create_profile(name, avatar_color, avatar_emoji)
                {
                    Ok(created) => {
                        let payload = json!(self.runtime.get_profiles());
                        self.emit("event:profiles-updated", payload.clone());
                        let _ = self
                            .proxy
                            .send_event(crate::events::UserEvent::BroadcastEvent {
                                source_window_id: self.window_id,
                                channel: "event:profiles-updated".to_string(),
                                payload,
                            });
                        Ok(json!(created))
                    }
                    Err(err) => Err(err),
                }
            }
            "profiles:update" => {
                let first = args.first();
                let id = first
                    .and_then(|v| v.get("id").and_then(|s| s.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(id) = id else {
                    return Some(Err("Missing profile id".to_string()));
                };
                let name = first.and_then(|v| v.get("name").and_then(|s| s.as_str()));
                let avatar_color = first
                    .and_then(|v| v.get("avatarColor").or_else(|| v.get("avatar_color")))
                    .and_then(|v| v.as_str());
                let avatar_emoji = first
                    .and_then(|v| v.get("avatarEmoji").or_else(|| v.get("avatar_emoji")))
                    .and_then(|v| v.as_str());
                match self
                    .runtime
                    .update_profile(id, name, avatar_color, avatar_emoji)
                {
                    Ok(updated) => {
                        let payload = json!(self.runtime.get_profiles());
                        self.emit("event:profiles-updated", payload.clone());
                        let _ = self
                            .proxy
                            .send_event(crate::events::UserEvent::BroadcastEvent {
                                source_window_id: self.window_id,
                                channel: "event:profiles-updated".to_string(),
                                payload,
                            });
                        Ok(json!(updated))
                    }
                    Err(err) => Err(err),
                }
            }
            "profiles:delete" => {
                let raw_id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default();
                let id = match validate_profile_delete_id(raw_id) {
                    Ok(v) => v,
                    Err(err) => return Some(Err(err)),
                };
                match self.runtime.delete_profile(&id) {
                    Ok(manifest) => {
                        let payload = json!(manifest);
                        self.emit("event:profiles-updated", payload.clone());
                        let _ = self
                            .proxy
                            .send_event(crate::events::UserEvent::BroadcastEvent {
                                source_window_id: self.window_id,
                                channel: "event:profiles-updated".to_string(),
                                payload,
                            });
                        Ok(json!(manifest))
                    }
                    Err(err) => Err(err),
                }
            }
            "profiles:switch" => {
                let raw_id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| arg_str(args, 0));
                if raw_id.trim().is_empty() {
                    return Some(Err("Missing profile id".to_string()));
                }
                match self
                    .runtime
                    .set_active_profile(&raw_id)
                    .and_then(|manifest| {
                        let pid = self.runtime.launch_profile_window(&raw_id)?;
                        Ok((manifest, pid))
                    }) {
                    Ok((manifest, pid)) => {
                        self.emit("event:profiles-updated", json!(manifest));
                        Ok(json!({
                            "ok": true,
                            "profileId": raw_id,
                            "pid": pid,
                            "manifest": manifest,
                        }))
                    }
                    Err(err) => Err(err),
                }
            }
            _ => return None,
        };
        Some(res)
    }
}

#[cfg(test)]
mod tests {
    use super::validate_profile_delete_id;

    #[test]
    fn profile_delete_validation_rejects_empty_and_default() {
        assert!(validate_profile_delete_id("").is_err());
        assert!(validate_profile_delete_id("   ").is_err());
        assert!(validate_profile_delete_id("default").is_err());
        assert!(validate_profile_delete_id("DEFAULT").is_err());
        assert_eq!(validate_profile_delete_id("work").unwrap(), "work");
    }
}
