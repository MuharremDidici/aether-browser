//! Declarative Pilot skill persistence, CRUD handlers, and posture-aware skill routing.

use super::super::BrowserEngine;
use super::{pilot_skills_file_path, skill_to_json};
use aether_core::storage::{harden_sensitive_file, write_bytes_atomic};
use aether_pilot::{PilotPosture, PilotSkillManifest};
use serde_json::{json, Value};

pub(super) fn render_skill_prompt(template: &str, goal: &str) -> String {
    let trimmed = goal.trim();
    if template.contains("{{goal}}") {
        template.replace("{{goal}}", trimmed)
    } else if trimmed.is_empty() {
        template.to_string()
    } else {
        format!("{template}\n\nGoal: {trimmed}")
    }
}

pub(super) fn is_expedition_skill(
    skill: &PilotSkillManifest,
    tab_ids_len: usize,
    posture: PilotPosture,
) -> bool {
    if tab_ids_len > 1 {
        return true;
    }
    let has_mutating = skill
        .allowed_tools
        .iter()
        .any(|t| matches!(t.as_str(), "click" | "type_text" | "navigate"));
    if matches!(skill.id.as_str(), "compare-tabs" | "research-brief") {
        return true;
    }
    if !has_mutating && skill.allowed_tools.iter().any(|t| t == "list_tabs") {
        return true;
    }
    posture != PilotPosture::Pilot && !has_mutating
}

const MAX_SKILLS_FILE_BYTES: u64 = 1024 * 1024;

impl BrowserEngine {
    /// Loads persisted custom skills from `<data_dir>/pilot_skills.json` when Pilot is active.
    pub(crate) fn load_pilot_skills_from_disk(&mut self) {
        let data_dir = self.runtime.data_dir.clone();
        let path = pilot_skills_file_path(&data_dir);
        let raw = match super::super::ipc_v4::read_bounded_regular_file(
            &path,
            MAX_SKILLS_FILE_BYTES,
            "pilot skills",
        ) {
            Ok(Some(content)) => content,
            Ok(None) => return,
            Err(err) => {
                eprintln!("[aether-pilot] warning: {err}");
                return;
            }
        };
        if raw.trim().is_empty() {
            return;
        }
        let mut slot = self.pilot_lock();
        let Some(rt) = slot.runtime_mut() else {
            return;
        };
        if let Err(err) = rt.skills.import_custom_json(&raw) {
            eprintln!("[aether-pilot] warning: failed to import pilot skills: {err}");
        }
    }

    /// Persists custom skills to `<data_dir>/pilot_skills.json` atomically with hardened ACLs.
    pub(crate) fn save_pilot_skills_to_disk(&self) -> Result<(), String> {
        let json = {
            let slot = self.pilot_lock();
            let rt = slot
                .runtime()
                .ok_or_else(|| "Aether Pilot is dormant in Pure mode".to_string())?;
            rt.skills
                .export_custom_json()
                .map_err(|e| format!("Failed to export pilot skills: {e}"))?
        };
        let path = pilot_skills_file_path(&self.runtime.data_dir);
        write_bytes_atomic(&path, json.as_bytes())
            .map_err(|e| format!("Failed to save pilot skills: {e}"))?;
        harden_sensitive_file(&path).map_err(|err| {
            let _ = std::fs::remove_file(&path);
            format!(
                "Refusing to persist pilot skills without hardened ACL on {}: {err}",
                path.display()
            )
        })?;
        let _ = self
            .proxy
            .send_event(crate::events::UserEvent::PilotStateReloadBroadcast {
                source_window_id: self.window_id,
                kind: "skills".to_string(),
            });
        Ok(())
    }

    /// Lists all curated built-in and custom Pilot skills.
    pub(crate) fn handle_pilot_skills_list(&self) -> Value {
        let skills: Option<Vec<Value>> = {
            let slot = self.pilot_lock();
            slot.runtime()
                .map(|rt| rt.skills.list().iter().map(skill_to_json).collect())
        };
        match skills {
            Some(skills) => json!({ "ok": true, "skills": skills }),
            None => json!({ "ok": false, "error": "Aether Pilot is dormant in Pure mode" }),
        }
    }

    /// Validates, saves, and persists a custom Pilot skill manifest.
    pub(crate) fn handle_pilot_skills_upsert(&mut self, args: &[Value]) -> Value {
        let Some(raw_val) = args.first() else {
            return json!({ "ok": false, "error": "Missing skill manifest payload" });
        };
        let manifest_val = raw_val.get("skill").unwrap_or(raw_val);
        let manifest: PilotSkillManifest = match serde_json::from_value(manifest_val.clone()) {
            Ok(m) => m,
            Err(err) => {
                return json!({ "ok": false, "error": format!("Invalid skill manifest: {err}") })
            }
        };
        let (prev_skills, saved) = {
            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                return json!({ "ok": false, "error": "Aether Pilot is dormant in Pure mode" });
            };
            let prev = rt.skills.clone();
            match rt.skills.upsert(manifest) {
                Ok(s) => (prev, s),
                Err(err) => return json!({ "ok": false, "error": err.to_string() }),
            }
        };
        if let Err(err) = self.save_pilot_skills_to_disk() {
            let mut slot = self.pilot_lock();
            if let Some(rt) = slot.runtime_mut() {
                rt.skills = prev_skills;
            }
            return json!({ "ok": false, "error": err });
        }
        let skills: Vec<Value> = {
            let slot = self.pilot_lock();
            slot.runtime()
                .map(|rt| rt.skills.list().iter().map(skill_to_json).collect())
                .unwrap_or_default()
        };
        json!({ "ok": true, "skill": skill_to_json(&saved), "skills": skills })
    }

    /// Deletes a custom Pilot skill and persists the updated registry.
    pub(crate) fn handle_pilot_skills_delete(&mut self, args: &[Value]) -> Value {
        let id = args
            .first()
            .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|i| i.as_str())))
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() {
            return json!({ "ok": false, "error": "Missing skill id" });
        }
        let prev_skills = {
            let mut slot = self.pilot_lock();
            let Some(rt) = slot.runtime_mut() else {
                return json!({ "ok": false, "error": "Aether Pilot is dormant in Pure mode" });
            };
            let prev = rt.skills.clone();
            if let Err(err) = rt.skills.delete(id) {
                return json!({ "ok": false, "error": err.to_string() });
            }
            prev
        };
        if let Err(err) = self.save_pilot_skills_to_disk() {
            let mut slot = self.pilot_lock();
            if let Some(rt) = slot.runtime_mut() {
                rt.skills = prev_skills;
            }
            return json!({ "ok": false, "error": err });
        }
        let skills: Vec<Value> = {
            let slot = self.pilot_lock();
            slot.runtime()
                .map(|rt| rt.skills.list().iter().map(skill_to_json).collect())
                .unwrap_or_default()
        };
        json!({ "ok": true, "deletedId": id, "skills": skills })
    }

    /// Executes a declarative skill, routing multi-tab/compare skills to Aether Work expeditions
    /// and single-tab/agentic skills to a constrained Pilot ReAct run.
    pub(crate) fn handle_pilot_skills_run(
        &mut self,
        args: &[Value],
        window: Option<&tao::window::Window>,
    ) -> Value {
        self.execute_skill_with_optional_task_id(args, None, window)
    }

    /// Executes a declarative skill on behalf of a scheduled task, tagging the actor as
    /// `AgentActor::ScheduledTask` (never exposed to untrusted renderer IPC).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_skill_for_scheduled_task(
        &mut self,
        skill_id: &str,
        goal: &str,
        workspace_id: &str,
        allowed_origins: &[String],
        max_steps: u32,
        max_duration_secs: u64,
        task_id: &str,
        window: Option<&tao::window::Window>,
    ) -> Value {
        let payload = json!({
            "id": skill_id,
            "goal": goal,
            "workspaceId": workspace_id,
            "allowedOrigins": allowed_origins,
            "maxSteps": max_steps,
            "maxDurationSecs": max_duration_secs,
        });
        self.execute_skill_with_optional_task_id(&[payload], Some(task_id), window)
    }

    fn execute_skill_with_optional_task_id(
        &mut self,
        args: &[Value],
        scheduled_task_id: Option<&str>,
        window: Option<&tao::window::Window>,
    ) -> Value {
        let (is_dormant, posture) = self.pilot_dormant_and_posture();
        if is_dormant {
            return json!({ "ok": false, "error": "Aether Pilot is dormant in Pure mode" });
        }
        let Some(obj) = args.first().and_then(|v| v.as_object()) else {
            return json!({ "ok": false, "error": "Expected object payload for pilot:skills-run" });
        };
        let skill_id = obj
            .get("skillId")
            .or_else(|| obj.get("id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if skill_id.is_empty() {
            return json!({ "ok": false, "error": "Missing skill id" });
        }
        let skill = {
            let slot = self.pilot_lock();
            slot.runtime()
                .and_then(|rt| rt.skills.get(skill_id).cloned())
        };
        let Some(skill) = skill else {
            return json!({ "ok": false, "error": format!("Skill not found: {skill_id}") });
        };

        if skill.required_posture == PilotPosture::Pilot && posture != PilotPosture::Pilot {
            return json!({
                "ok": false,
                "error": format!("Skill '{}' requires Pilot mode", skill.id)
            });
        }

        let user_goal = obj
            .get("goal")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let effective_goal = if user_goal.is_empty() {
            skill.description.as_str()
        } else {
            user_goal
        };
        let rendered_prompt = render_skill_prompt(&skill.prompt_template, effective_goal);

        let workspace_id = obj
            .get("workspaceId")
            .or_else(|| obj.get("workspace_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let allowed_origins: Vec<String> = obj
            .get("allowedOrigins")
            .or_else(|| obj.get("allowed_origins"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| aether_pilot::canonical_origin(s).ok())
                    .collect()
            })
            .unwrap_or_default();
        let has_allowed_origins_filter = obj
            .get("allowedOrigins")
            .or_else(|| obj.get("allowed_origins"))
            .is_some();
        let max_duration_secs = obj
            .get("maxDurationSecs")
            .or_else(|| obj.get("max_duration_secs"))
            .and_then(|v| v.as_u64())
            .filter(|&s| s > 0);
        let forgetful_domains = self
            .storage_lock()
            .settings_ref()
            .shield
            .forgetful_domains
            .clone();

        if let Some(ref ws_id) = workspace_id {
            let ws_ctx = self.workspace_policy_context(ws_id);
            let locked = self.locked_workspace_ids();
            if ws_id == "ws-private"
                || locked.contains(&ws_id.as_str())
                || ws_ctx.is_private
                || ws_ctx.strict_isolation
                || ws_ctx.configured_policy == aether_pilot::ExternalAgentPolicy::Blocked
            {
                return json!({
                    "ok": false,
                    "error": format!("Workspace '{ws_id}' blocks skill execution")
                });
            }
        }
        if has_allowed_origins_filter && allowed_origins.is_empty() {
            return json!({
                "ok": false,
                "error": "Skill execution blocked: allowedOrigins contains no valid HTTP(S) origins"
            });
        }
        if allowed_origins
            .iter()
            .any(|orig| super::super::forgetful::is_url_forgetful(orig, &forgetful_domains))
        {
            return json!({
                "ok": false,
                "error": "Skill execution blocked: allowedOrigins includes a forgetful domain"
            });
        }

        let tab_id = obj
            .get("tabId")
            .or_else(|| obj.get("tab_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let mut tab_ids: Vec<String> = obj
            .get("tabIds")
            .or_else(|| obj.get("tab_ids"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let tab_matches_scope = |tid: &str| -> bool {
            let Some(tab) = self.tabs.iter().find(|t| t.id == tid) else {
                return false;
            };
            if tab.is_private
                || super::super::forgetful::is_url_forgetful(&tab.url, &forgetful_domains)
            {
                return false;
            }
            if let Some(ref ws_id) = workspace_id {
                if &tab.workspace_id != ws_id {
                    return false;
                }
            }
            if !allowed_origins.is_empty() {
                let Ok(origin) = aether_pilot::canonical_origin(&tab.url) else {
                    return false;
                };
                if !allowed_origins.contains(&origin) {
                    return false;
                }
            }
            true
        };

        if workspace_id.is_some() || !allowed_origins.is_empty() {
            if let Some(ref tid) = tab_id {
                if !tab_matches_scope(tid) {
                    return json!({
                        "ok": false,
                        "error": format!("Tab '{tid}' is outside the authorized workspaceId/allowedOrigins scope")
                    });
                }
            }
            if !tab_ids.is_empty() {
                tab_ids.retain(|tid| tab_matches_scope(tid));
                if tab_ids.is_empty() {
                    return json!({
                        "ok": false,
                        "error": "No requested tabs match the authorized workspaceId/allowedOrigins scope"
                    });
                }
            } else if tab_id.is_none() {
                tab_ids = self
                    .tabs
                    .iter()
                    .filter(|t| tab_matches_scope(&t.id))
                    .map(|t| t.id.clone())
                    .collect();
                if tab_ids.is_empty() {
                    return json!({
                        "ok": false,
                        "error": "No open tabs match the authorized workspaceId/allowedOrigins scope"
                    });
                }
            }
        }

        if is_expedition_skill(&skill, tab_ids.len(), posture) {
            let mut payload = json!({
                "goal": rendered_prompt,
                "maxSteps": skill.max_steps,
            });
            if !tab_ids.is_empty() {
                payload["tabIds"] = json!(tab_ids);
            } else if let Some(tid) = tab_id {
                payload["tabIds"] = json!([tid]);
            }
            if let Some(ws_id) = workspace_id {
                payload["workspaceId"] = json!(ws_id);
            }
            if !allowed_origins.is_empty() {
                payload["allowedOrigins"] = json!(allowed_origins);
            }
            if let Some(secs) = max_duration_secs {
                payload["maxDurationSecs"] = json!(secs);
            }
            let mut res = self.handle_work_expedition_start(&[payload], window);
            if let Some(map) = res.as_object_mut() {
                map.insert("kind".to_string(), json!("expedition"));
                map.insert("skillId".to_string(), json!(skill.id));
            }
            return res;
        }

        let target_tab = tab_id.or_else(|| tab_ids.into_iter().next());
        let bounds = super::super::pilot_runner::PilotRunBounds {
            allowed_tools: Some(skill.allowed_tools),
            min_tier_override: skill.min_tier_override,
            allowed_origins: (!allowed_origins.is_empty()).then_some(allowed_origins),
            scheduled_task_id: scheduled_task_id.map(String::from),
            max_duration_secs,
        };
        match self.start_pilot_run_with_struct(
            &rendered_prompt,
            target_tab.as_deref(),
            skill.max_steps,
            bounds,
        ) {
            Ok(res) => json!({
                "ok": true,
                "kind": "pilotRun",
                "skillId": skill.id,
                "run": res.get("run").cloned().unwrap_or(Value::Null),
            }),
            Err(err) => json!({ "ok": false, "error": err }),
        }
    }
}
