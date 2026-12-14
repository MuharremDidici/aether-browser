//! Per-tab WebView2 renderer PID attribution using `ICoreWebView2Environment13::GetProcessExtendedInfos`
//! frame URLs (`AssociatedFrameInfos`) with workspace-scoped URL -> origin -> host -> active-tab fallback.

use super::forgetful::normalize_domain_host;
use super::ipc_vault::extract_origin_strict;
use crate::webview2_hooks::ProcessExtendedInfo;
use aether_core::telemetry::ProcessRole;
use std::collections::{HashMap, HashSet};

/// Lightweight snapshot of an open tab for renderer process attribution.
#[derive(Debug, Clone)]
pub struct TabAttributionCandidate {
    pub tab_id: String,
    pub title: String,
    pub url: String,
    pub workspace_id: String,
    pub is_private: bool,
    pub is_active: bool,
}

/// Process batch returned by querying one WebView2 environment (one workspace or private context).
#[derive(Debug, Clone)]
pub struct EnvProcessBatch {
    pub workspace_id: String,
    pub is_private: bool,
    pub fallback_tab_id: String,
    pub processes: Vec<ProcessExtendedInfo>,
}

pub fn map_kind_to_role(kind: &str) -> ProcessRole {
    let lower = kind.to_ascii_lowercase();
    if lower.contains("gpu") {
        ProcessRole::Gpu
    } else if lower.contains("renderer") {
        ProcessRole::Renderer
    } else if lower.contains("browser") {
        ProcessRole::Browser
    } else if lower.contains("plugin") || lower.contains("ppapi") {
        ProcessRole::Plugin
    } else {
        ProcessRole::Utility
    }
}

fn normalize_url_for_exact_match(raw: &str) -> String {
    let no_frag = raw.split('#').next().unwrap_or(raw).trim();
    no_frag.trim_end_matches('/').to_ascii_lowercase()
}

fn match_renderer_to_candidate<'a>(
    candidates: &[&'a TabAttributionCandidate],
    frame_urls: &[String],
    fallback_tab_id: &str,
) -> Option<&'a TabAttributionCandidate> {
    if candidates.is_empty() {
        return None;
    }

    let ordered = |list: Vec<&'a TabAttributionCandidate>| -> Option<&'a TabAttributionCandidate> {
        list.iter()
            .copied()
            .find(|c| c.is_active)
            .or_else(|| list.into_iter().next())
    };

    if !frame_urls.is_empty() {
        // 1. Exact URL match (ignoring fragment & trailing slash)
        let exact_matches: Vec<&'a TabAttributionCandidate> = candidates
            .iter()
            .copied()
            .filter(|cand| {
                let cand_norm = normalize_url_for_exact_match(&cand.url);
                !cand_norm.is_empty()
                    && frame_urls
                        .iter()
                        .any(|fu| normalize_url_for_exact_match(fu) == cand_norm)
            })
            .collect();
        if let Some(hit) = ordered(exact_matches) {
            return Some(hit);
        }

        // 2. Origin match (`scheme://host[:port]`)
        let frame_origins: Vec<String> = frame_urls
            .iter()
            .filter_map(|u| extract_origin_strict(u))
            .collect();
        if !frame_origins.is_empty() {
            let origin_matches: Vec<&'a TabAttributionCandidate> = candidates
                .iter()
                .copied()
                .filter(|cand| {
                    extract_origin_strict(&cand.url)
                        .map(|co| frame_origins.iter().any(|fo| fo == &co))
                        .unwrap_or(false)
                })
                .collect();
            if let Some(hit) = ordered(origin_matches) {
                return Some(hit);
            }
        }

        // 3. Host match
        let frame_hosts: Vec<String> = frame_urls
            .iter()
            .map(|u| normalize_domain_host(u))
            .filter(|h| !h.is_empty())
            .collect();
        if !frame_hosts.is_empty() {
            let host_matches: Vec<&'a TabAttributionCandidate> = candidates
                .iter()
                .copied()
                .filter(|cand| {
                    let cand_host = normalize_domain_host(&cand.url);
                    !cand_host.is_empty() && frame_hosts.iter().any(|fh| fh == &cand_host)
                })
                .collect();
            if let Some(hit) = ordered(host_matches) {
                return Some(hit);
            }
        }
    }

    // 4. Fallback: active tab in same workspace -> mounted batch tab -> first workspace tab
    candidates
        .iter()
        .copied()
        .find(|c| c.is_active)
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .find(|c| c.tab_id == fallback_tab_id)
        })
        .or_else(|| candidates.first().copied())
}

/// Attributes WebView2 process PIDs to `ProcessRole` and maps renderer PIDs to `(tab_id, title)`
/// within the matching workspace using exact URL -> origin -> host -> active-tab fallback.
pub fn attribute_renderers_to_tabs(
    chrome_process_pids: &[(u32, String)],
    tabs: &[TabAttributionCandidate],
    batches: &[EnvProcessBatch],
) -> (HashMap<u32, ProcessRole>, HashMap<u32, (String, String)>) {
    let mut roles: HashMap<u32, ProcessRole> = HashMap::new();
    let mut tab_map: HashMap<u32, (String, String)> = HashMap::new();
    roles.insert(std::process::id(), ProcessRole::Browser);

    for (pid, kind) in chrome_process_pids {
        if *pid == 0 {
            continue;
        }
        roles.entry(*pid).or_insert_with(|| map_kind_to_role(kind));
    }

    for batch in batches {
        let candidates: Vec<&TabAttributionCandidate> = tabs
            .iter()
            .filter(|t| {
                if batch.is_private {
                    t.is_private
                } else {
                    !t.is_private && t.workspace_id == batch.workspace_id
                }
            })
            .collect();

        for proc_info in &batch.processes {
            if proc_info.pid == 0 {
                continue;
            }
            let role = map_kind_to_role(&proc_info.kind);
            roles.entry(proc_info.pid).or_insert(role);
            if role == ProcessRole::Renderer {
                if let Some(matched) = match_renderer_to_candidate(
                    &candidates,
                    &proc_info.frame_urls,
                    &batch.fallback_tab_id,
                ) {
                    tab_map
                        .entry(proc_info.pid)
                        .or_insert_with(|| (matched.tab_id.clone(), matched.title.clone()));
                }
            }
        }
    }

    (roles, tab_map)
}

impl super::BrowserEngine {
    pub(super) fn collect_webview_roles(
        &self,
    ) -> (
        HashMap<u32, aether_core::telemetry::ProcessRole>,
        HashMap<u32, (String, String)>,
    ) {
        let mut seen_envs: HashSet<usize> = HashSet::new();
        let mut seen_partitions: HashSet<String> = HashSet::new();
        let mut batches: Vec<EnvProcessBatch> = Vec::new();

        let candidates: Vec<TabAttributionCandidate> = self
            .tabs
            .iter()
            .map(|t| TabAttributionCandidate {
                tab_id: t.id.clone(),
                title: t.title.clone(),
                url: t.url.clone(),
                workspace_id: t.workspace_id.clone(),
                is_private: t.is_private,
                is_active: self.active_tab_id.as_deref() == Some(t.id.as_str()),
            })
            .collect();

        for (tid, wv) in &self.tab_webviews {
            let tab_meta = self.tabs.iter().find(|t| &t.id == tid);
            let is_private = tab_meta.map(|t| t.is_private).unwrap_or(false);
            let ws_id = tab_meta
                .map(|t| t.workspace_id.clone())
                .unwrap_or_else(|| self.active_workspace_id.clone());
            let ws_part = if is_private {
                "private:ephemeral".to_string()
            } else {
                self.workspace_partition(&ws_id)
            };

            let already_queried =
                if let Some(env_key) = crate::webview2_hooks::get_webview_env_key(wv) {
                    !seen_envs.insert(env_key)
                } else if !ws_part.is_empty() {
                    !seen_partitions.insert(ws_part)
                } else {
                    false
                };
            if already_queried {
                continue;
            }

            let processes = crate::webview2_hooks::get_webview_process_extended_infos(wv);
            batches.push(EnvProcessBatch {
                workspace_id: ws_id,
                is_private,
                fallback_tab_id: tid.clone(),
                processes,
            });
        }

        crate::webview2_hooks::prune_extended_cache(&seen_envs);
        attribute_renderers_to_tabs(&self.chrome_process_pids, &candidates, &batches)
    }
}

#[cfg(test)]
mod tests {
    use super::{attribute_renderers_to_tabs, EnvProcessBatch, TabAttributionCandidate};
    use crate::webview2_hooks::ProcessExtendedInfo;
    use aether_core::telemetry::ProcessRole;

    fn tab(
        id: &str,
        title: &str,
        url: &str,
        ws: &str,
        is_private: bool,
        is_active: bool,
    ) -> TabAttributionCandidate {
        TabAttributionCandidate {
            tab_id: id.into(),
            title: title.into(),
            url: url.into(),
            workspace_id: ws.into(),
            is_private,
            is_active,
        }
    }

    #[test]
    fn exact_url_and_origin_match_beat_active_tab_fallback() {
        let tabs = vec![
            tab(
                "t1",
                "GitHub",
                "https://github.com/aether",
                "ws-default",
                false,
                true,
            ),
            tab(
                "t2",
                "Docs",
                "https://docs.rs/wry/latest",
                "ws-default",
                false,
                false,
            ),
            tab(
                "t3",
                "Search",
                "https://duckduckgo.com/?q=rust",
                "ws-default",
                false,
                false,
            ),
        ];

        let batches = vec![EnvProcessBatch {
            workspace_id: "ws-default".into(),
            is_private: false,
            fallback_tab_id: "t1".into(),
            processes: vec![
                ProcessExtendedInfo {
                    pid: 1001,
                    kind: "gpu".into(),
                    frame_urls: vec![],
                },
                ProcessExtendedInfo {
                    pid: 2001,
                    kind: "renderer".into(),
                    frame_urls: vec!["https://github.com/aether#readme".into()],
                },
                ProcessExtendedInfo {
                    pid: 2002,
                    kind: "renderer".into(),
                    frame_urls: vec!["https://docs.rs/serde/latest".into()],
                },
                ProcessExtendedInfo {
                    pid: 2003,
                    kind: "renderer".into(),
                    frame_urls: vec!["http://duckduckgo.com/settings".into()],
                },
            ],
        }];

        let (roles, tab_map) =
            attribute_renderers_to_tabs(&[(900, "browser".into())], &tabs, &batches);
        assert_eq!(roles.get(&1001), Some(&ProcessRole::Gpu));
        assert_eq!(roles.get(&2001), Some(&ProcessRole::Renderer));
        assert_eq!(tab_map.get(&1001), None);
        assert_eq!(tab_map.get(&2001), Some(&("t1".into(), "GitHub".into())));
        assert_eq!(tab_map.get(&2002), Some(&("t2".into(), "Docs".into())));
        assert_eq!(tab_map.get(&2003), Some(&("t3".into(), "Search".into())));
    }

    #[test]
    fn respects_workspace_isolation_and_falls_back_to_active_tab_when_frames_empty() {
        let tabs = vec![
            tab(
                "t-pers",
                "Personal",
                "https://example.com/app",
                "ws-default",
                false,
                false,
            ),
            tab(
                "t-work-1",
                "Work Active",
                "https://mail.corp.example",
                "ws-work",
                false,
                true,
            ),
            tab(
                "t-work-2",
                "Work Other",
                "https://example.com/app",
                "ws-work",
                false,
                false,
            ),
        ];

        let batches = vec![EnvProcessBatch {
            workspace_id: "ws-work".into(),
            is_private: false,
            fallback_tab_id: "t-work-2".into(),
            processes: vec![
                // Empty frame_urls (GetProcessInfos fallback) picks active tab in ws-work
                ProcessExtendedInfo {
                    pid: 3001,
                    kind: "renderer".into(),
                    frame_urls: vec![],
                },
                // Matches t-work-2 in ws-work, never t-pers in ws-default
                ProcessExtendedInfo {
                    pid: 3002,
                    kind: "renderer".into(),
                    frame_urls: vec!["https://example.com/app".into()],
                },
            ],
        }];

        let (_roles, tab_map) = attribute_renderers_to_tabs(&[], &tabs, &batches);
        assert_eq!(
            tab_map.get(&3001),
            Some(&("t-work-1".into(), "Work Active".into()))
        );
        assert_eq!(
            tab_map.get(&3002),
            Some(&("t-work-2".into(), "Work Other".into()))
        );
    }
}
