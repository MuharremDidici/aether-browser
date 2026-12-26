//! Reconciliation between `SyncLocalState` and live `StorageManager` collections.

use std::collections::HashMap;
use std::fs;

use crate::models::{
    Bookmark, BrowserSettings, HistoryEntry, ReadingListItem, SavedTab, Workspace,
};
use crate::storage::{harden_sensitive_file, write_bytes_atomic, StorageManager};

use super::merge::{extract_synced_settings_map, json_values_equal, vault_envelope_updated_at};
use super::sanitize::{
    is_private_partition_or_workspace, is_safe_synced_url, is_valid_encrypted_vault_envelope_json,
    is_vault_envelope_downgrade, sanitize_settings_value_for_key, sanitize_synced_favicon,
};
use super::types::{
    SyncCollectionsConfig, SyncCounts, SyncLocalState, SyncRecord, SyncSnapshot, SyncedBookmark,
    SyncedReadingListItem, SyncedWorkspace,
};
fn ai_endpoint_origin(raw: &str) -> Option<(String, String, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some((
        parsed.scheme().to_ascii_lowercase(),
        host,
        parsed.port_or_known_default(),
    ))
}

fn enforce_local_settings_policy_floors(
    mut next_settings: BrowserSettings,
    local_prev: BrowserSettings,
) -> BrowserSettings {
    // Never pair a local AI API key with a changed endpoint or provider.
    let endpoint_changed = ai_endpoint_origin(&next_settings.ai_endpoint)
        != ai_endpoint_origin(&local_prev.ai_endpoint)
        || next_settings.ai_provider != local_prev.ai_provider;
    if endpoint_changed {
        use zeroize::Zeroize;
        next_settings.ai_api_key.zeroize();
        next_settings.ai_api_key_configured = false;
    } else {
        next_settings.ai_api_key = local_prev.ai_api_key;
        next_settings.ai_api_key_configured = local_prev.ai_api_key_configured;
    }
    // Strictly preserve local-only OS paths, proxy secrets, and tunnel security policy.
    next_settings.download_directory = local_prev.download_directory;
    next_settings.tunnel.custom_proxy_url = local_prev.tunnel.custom_proxy_url;
    next_settings.tunnel.mode = local_prev.tunnel.mode;
    next_settings.tunnel.tor_ephemeral_private = local_prev.tunnel.tor_ephemeral_private;
    next_settings.tunnel.block_lan_in_tor = local_prev.tunnel.block_lan_in_tor;
    next_settings.tunnel.tor_exit_country = local_prev.tunnel.tor_exit_country;
    next_settings.tunnel.tor_bridges = local_prev.tunnel.tor_bridges;
    next_settings.tunnel.dpi_split_sni = local_prev.tunnel.dpi_split_sni;
    // Enforce local policy floors for security-critical Shield settings.
    next_settings.shield.enabled |= local_prev.shield.enabled;
    next_settings.shield.safe_browsing |= local_prev.shield.safe_browsing;
    next_settings.shield.smartscreen_enabled |= local_prev.shield.smartscreen_enabled;
    next_settings.shield.doh_enabled |= local_prev.shield.doh_enabled;
    next_settings.shield.https_only |= local_prev.shield.https_only;
    next_settings.shield.block_malware |= local_prev.shield.block_malware;
    next_settings.shield.anti_fingerprint |= local_prev.shield.anti_fingerprint;
    next_settings.shield.block_ads |= local_prev.shield.block_ads;
    next_settings.shield.block_trackers |= local_prev.shield.block_trackers;
    next_settings.shield.block_cryptominers |= local_prev.shield.block_cryptominers;
    next_settings.shield.block_popups |= local_prev.shield.block_popups;
    next_settings.shield.block_third_party_cookies |= local_prev.shield.block_third_party_cookies;
    next_settings.shield.strip_tracking_params |= local_prev.shield.strip_tracking_params;
    next_settings.shield.strict_origin_isolation |= local_prev.shield.strict_origin_isolation;
    next_settings.shield.strict_tracking_prevention |= local_prev.shield.strict_tracking_prevention;
    next_settings.shield.doh_provider = local_prev.shield.doh_provider;
    next_settings.shield.doh_custom_url = local_prev.shield.doh_custom_url;
    next_settings.shield.custom_filter_urls = local_prev.shield.custom_filter_urls;
    next_settings.shield.forgetful_domains = local_prev.shield.forgetful_domains;
    next_settings.shield.custom_whitelist = local_prev.shield.custom_whitelist;
    next_settings.shield.site_overrides = local_prev.shield.site_overrides;
    next_settings.auto_check_updates |= local_prev.auto_check_updates;
    if !local_prev.extensions_enabled {
        next_settings.extensions_enabled = false;
    }
    if local_prev.vault_auto_lock_minutes > 0 {
        next_settings.vault_auto_lock_minutes = if next_settings.vault_auto_lock_minutes == 0 {
            local_prev.vault_auto_lock_minutes
        } else {
            next_settings
                .vault_auto_lock_minutes
                .min(local_prev.vault_auto_lock_minutes)
        };
    }
    next_settings.resource_limiter = next_settings.resource_limiter.clamped();
    next_settings.tunnel = next_settings.tunnel.sanitized();
    next_settings
}

/// Reconciles `SyncLocalState.records` with the live `StorageManager` collections,
/// creating new records for additions/edits and tombstones for deletions.
pub fn reconcile_local_storage(state: &mut SyncLocalState, storage: &StorageManager, now_ms: u64) {
    let device_id = state.device_id.clone();

    // 1. Bookmarks
    let live_bookmarks: HashMap<String, SyncedBookmark> = storage
        .bookmarks_ref()
        .iter()
        .filter(|b| !b.id.is_empty() && is_safe_synced_url(&b.url, true))
        .map(|b| {
            (
                b.id.clone(),
                SyncedBookmark {
                    id: b.id.clone(),
                    title: b.title.clone(),
                    url: b.url.clone(),
                    favicon: sanitize_synced_favicon(&b.favicon),
                    folder: b.folder.clone(),
                    created_at: b.created_at,
                },
            )
        })
        .collect();
    for (id, bm) in &live_bookmarks {
        let changed = match state.records.bookmarks.get(id) {
            Some(prev) => prev.deleted || prev.payload.as_ref() != Some(bm),
            None => true,
        };
        if changed {
            state.records.bookmarks.insert(
                id.clone(),
                SyncRecord {
                    id: id.clone(),
                    updated_at: now_ms,
                    deleted: false,
                    deleted_at: None,
                    device_id: device_id.clone(),
                    payload: Some(bm.clone()),
                },
            );
        }
    }
    for (id, rec) in state.records.bookmarks.iter_mut() {
        if !rec.deleted && !live_bookmarks.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 2. Reading List
    let live_rl: HashMap<String, SyncedReadingListItem> = storage
        .list_reading_list()
        .into_iter()
        .filter(|r| !r.id.is_empty() && is_safe_synced_url(&r.url, false))
        .map(|r| {
            (
                r.id.clone(),
                SyncedReadingListItem {
                    id: r.id,
                    url: r.url,
                    title: r.title,
                    favicon: sanitize_synced_favicon(&r.favicon),
                    added_at: r.added_at,
                    is_read: r.is_read,
                },
            )
        })
        .collect();
    for (id, item) in &live_rl {
        let changed = match state.records.reading_list.get(id) {
            Some(prev) => prev.deleted || prev.payload.as_ref() != Some(item),
            None => true,
        };
        if changed {
            state.records.reading_list.insert(
                id.clone(),
                SyncRecord {
                    id: id.clone(),
                    updated_at: now_ms,
                    deleted: false,
                    deleted_at: None,
                    device_id: device_id.clone(),
                    payload: Some(item.clone()),
                },
            );
        }
    }
    for (id, rec) in state.records.reading_list.iter_mut() {
        if !rec.deleted && !live_rl.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 3. Workspaces (strictly non-private)
    let mut private_ws_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    private_ws_ids.insert("ws-private".to_string());
    for w in storage.workspaces() {
        if w.is_private
            || is_private_partition_or_workspace(&w.id)
            || is_private_partition_or_workspace(&w.partition)
        {
            private_ws_ids.insert(w.id.trim().to_ascii_lowercase());
        }
    }
    let is_excluded_ws = |ws_id: &str| -> bool {
        let lower = ws_id.trim().to_ascii_lowercase();
        is_private_partition_or_workspace(&lower) || private_ws_ids.contains(&lower)
    };
    let default_ws_map: HashMap<String, SyncedWorkspace> = crate::models::default_workspaces()
        .into_iter()
        .filter(|w| !w.is_private && !is_private_partition_or_workspace(&w.id))
        .map(|w| {
            (
                w.id.clone(),
                SyncedWorkspace {
                    id: w.id,
                    name: w.name,
                    icon: w.icon,
                    color: w.color,
                    partition: w.partition,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override,
                    accent_override: w.accent_override,
                },
            )
        })
        .collect();
    let live_ws: HashMap<String, SyncedWorkspace> = storage
        .workspaces()
        .into_iter()
        .filter(|w| {
            !w.is_private
                && !is_excluded_ws(&w.id)
                && !is_private_partition_or_workspace(&w.partition)
        })
        .map(|w| {
            (
                w.id.clone(),
                SyncedWorkspace {
                    id: w.id,
                    name: w.name,
                    icon: w.icon,
                    color: w.color,
                    partition: w.partition,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override,
                    accent_override: w.accent_override,
                },
            )
        })
        .collect();
    for (id, ws) in &live_ws {
        match state.records.workspaces.get(id) {
            Some(prev) => {
                if prev.deleted || prev.payload.as_ref() != Some(ws) {
                    state.records.workspaces.insert(
                        id.clone(),
                        SyncRecord {
                            id: id.clone(),
                            updated_at: now_ms,
                            deleted: false,
                            deleted_at: None,
                            device_id: device_id.clone(),
                            payload: Some(ws.clone()),
                        },
                    );
                }
            }
            None => {
                // Untouched built-in default workspaces receive ts=0 so customized remote workspaces win.
                let ts = if default_ws_map.get(id) == Some(ws) {
                    0
                } else {
                    now_ms
                };
                state.records.workspaces.insert(
                    id.clone(),
                    SyncRecord {
                        id: id.clone(),
                        updated_at: ts,
                        deleted: false,
                        deleted_at: None,
                        device_id: device_id.clone(),
                        payload: Some(ws.clone()),
                    },
                );
            }
        }
    }
    for (id, rec) in state.records.workspaces.iter_mut() {
        if !rec.deleted && !live_ws.contains_key(id) {
            rec.deleted = true;
            rec.deleted_at = Some(now_ms);
            rec.updated_at = now_ms;
            rec.device_id = device_id.clone();
            rec.payload = None;
        }
    }

    // 4. Settings (per-field LWW clocks; untouched defaults get ts=0)
    let default_settings_map = extract_synced_settings_map(&BrowserSettings::default());
    let live_settings_map = extract_synced_settings_map(storage.settings_ref());
    for (key, val) in live_settings_map {
        match state.records.settings.get(&key) {
            Some(prev) => {
                let same = !prev.deleted
                    && prev
                        .payload
                        .as_ref()
                        .is_some_and(|p| json_values_equal(p, &val));
                if !same {
                    state.records.settings.insert(
                        key.clone(),
                        SyncRecord {
                            id: key,
                            updated_at: now_ms,
                            deleted: false,
                            deleted_at: None,
                            device_id: device_id.clone(),
                            payload: Some(val),
                        },
                    );
                }
            }
            None => {
                let is_default = default_settings_map
                    .get(&key)
                    .is_some_and(|d| json_values_equal(d, &val));
                let ts = if is_default { 0 } else { now_ms };
                state.records.settings.insert(
                    key.clone(),
                    SyncRecord {
                        id: key,
                        updated_at: ts,
                        deleted: false,
                        deleted_at: None,
                        device_id: device_id.clone(),
                        payload: Some(val),
                    },
                );
            }
        }
    }

    // 5. Optional History, Open Tabs, and Encrypted Vault Envelope
    if state.collections.history {
        let safe_hist: Vec<HistoryEntry> = storage
            .all_history()
            .iter()
            .filter(|h| {
                !h.id.is_empty()
                    && !h.workspace_id.as_deref().is_some_and(is_excluded_ws)
                    && is_safe_synced_url(&h.url, false)
            })
            .take(5000)
            .cloned()
            .collect();
        state.records.history = Some(safe_hist);
    }
    if state.collections.open_tabs {
        if let Some(sess) = storage.session() {
            let safe_tabs: Vec<SavedTab> = sess
                .tabs
                .into_iter()
                .filter(|t| {
                    !t.id.is_empty()
                        && !is_excluded_ws(&t.workspace_id)
                        && is_safe_synced_url(&t.url, true)
                })
                .take(500)
                .collect();
            state.records.open_tabs = Some(safe_tabs);
        }
    }
    if state.collections.vault {
        let vault_path = storage.data_dir().join("vault.enc.json");
        if let Ok(raw_vault) = fs::read_to_string(&vault_path) {
            if is_valid_encrypted_vault_envelope_json(&raw_vault) {
                state.records.vault_envelope_json = Some(raw_vault);
            }
        }
    }
}

impl StorageManager {
    /// Applies a merged `SyncSnapshot` to the persistent profile stores, honoring enabled
    /// collection flags while preserving local-only secrets (`ai_api_key`, `download_directory`,
    /// `tunnel.custom_proxy_url`) and ephemeral private workspaces.
    pub fn apply_synced_snapshot(
        &mut self,
        snapshot: &SyncSnapshot,
        collections: &SyncCollectionsConfig,
    ) -> SyncCounts {
        let mut counts = SyncCounts::default();

        if collections.bookmarks {
            counts.bookmarks = self.apply_synced_bookmarks(snapshot);
        }
        if collections.reading_list {
            counts.reading_list = self.apply_synced_reading_list(snapshot);
        }

        let private_ws_ids = self.collect_excluded_sync_workspace_ids(snapshot);
        let is_excluded_ws = |ws_id: &str| -> bool {
            let lower = ws_id.trim().to_ascii_lowercase();
            is_private_partition_or_workspace(&lower) || private_ws_ids.contains(&lower)
        };

        if collections.workspaces {
            counts.workspaces = self.apply_synced_workspaces(snapshot, &is_excluded_ws);
        }
        if collections.settings {
            counts.settings = self.apply_synced_settings(snapshot);
        }
        if collections.history {
            if let Some(ref hist) = snapshot.history {
                let filtered: Vec<HistoryEntry> = hist
                    .iter()
                    .filter(|h| {
                        !h.id.is_empty()
                            && !h.workspace_id.as_deref().is_some_and(is_excluded_ws)
                            && is_safe_synced_url(&h.url, false)
                    })
                    .cloned()
                    .collect();
                counts.history = self.import_history_batch(filtered);
            }
        }
        if collections.open_tabs {
            if let Some(ref tabs) = snapshot.open_tabs {
                counts.open_tabs = tabs
                    .iter()
                    .filter(|t| {
                        !is_excluded_ws(&t.workspace_id) && is_safe_synced_url(&t.url, true)
                    })
                    .count();
            }
        }
        if collections.vault {
            if let Some(ref vault_json) = snapshot.vault_envelope_json {
                counts.vault = self.apply_synced_vault_envelope(vault_json);
            }
        }

        self.flush();
        counts
    }

    fn collect_excluded_sync_workspace_ids(
        &self,
        snapshot: &SyncSnapshot,
    ) -> std::collections::HashSet<String> {
        let mut private_ws_ids = std::collections::HashSet::new();
        private_ws_ids.insert("ws-private".to_string());
        for w in self.workspaces() {
            if w.is_private
                || is_private_partition_or_workspace(&w.id)
                || is_private_partition_or_workspace(&w.partition)
            {
                private_ws_ids.insert(w.id.trim().to_ascii_lowercase());
            }
        }
        for (id, rec) in &snapshot.workspaces {
            if is_private_partition_or_workspace(id) {
                private_ws_ids.insert(id.trim().to_ascii_lowercase());
            }
            if let Some(ref ws) = rec.payload {
                if is_private_partition_or_workspace(&ws.id)
                    || is_private_partition_or_workspace(&ws.partition)
                {
                    private_ws_ids.insert(ws.id.trim().to_ascii_lowercase());
                    private_ws_ids.insert(id.trim().to_ascii_lowercase());
                }
            }
        }
        private_ws_ids
    }

    fn apply_synced_bookmarks(&mut self, snapshot: &SyncSnapshot) -> usize {
        let mut next_bookmarks: Vec<Bookmark> = snapshot
            .bookmarks
            .values()
            .filter(|r| !r.deleted)
            .filter_map(|r| r.payload.as_ref())
            .filter(|bm| is_safe_synced_url(&bm.url, true))
            .map(|bm| Bookmark {
                id: bm.id.clone(),
                title: bm.title.clone(),
                url: bm.url.clone(),
                favicon: sanitize_synced_favicon(&bm.favicon),
                folder: bm.folder.clone(),
                created_at: bm.created_at,
            })
            .collect();
        next_bookmarks.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let len = next_bookmarks.len();
        self.bookmarks = std::sync::Arc::new(next_bookmarks);
        self.writer.schedule_arc(
            self.data_dir.join("bookmarks.json"),
            std::sync::Arc::clone(&self.bookmarks),
            true,
        );
        len
    }

    fn apply_synced_reading_list(&mut self, snapshot: &SyncSnapshot) -> usize {
        let mut next_rl: Vec<ReadingListItem> = snapshot
            .reading_list
            .values()
            .filter(|r| !r.deleted)
            .filter_map(|r| r.payload.as_ref())
            .filter(|item| is_safe_synced_url(&item.url, false))
            .map(|item| ReadingListItem {
                id: item.id.clone(),
                url: item.url.clone(),
                title: item.title.clone(),
                favicon: sanitize_synced_favicon(&item.favicon),
                added_at: item.added_at,
                is_read: item.is_read,
            })
            .collect();
        next_rl.sort_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.id.cmp(&b.id)));
        let len = next_rl.len();
        self.reading_list = std::sync::Arc::new(next_rl);
        self.writer.schedule_arc(
            self.data_dir.join("reading-list.json"),
            std::sync::Arc::clone(&self.reading_list),
            true,
        );
        len
    }

    fn apply_synced_workspaces(
        &mut self,
        snapshot: &SyncSnapshot,
        is_excluded_ws: &dyn Fn(&str) -> bool,
    ) -> usize {
        let mut local_by_id: HashMap<String, Workspace> = self
            .workspaces()
            .into_iter()
            .map(|w| (w.id.clone(), w))
            .collect();
        let mut next_ws: Vec<Workspace> = snapshot
            .workspaces
            .values()
            .filter(|r| !r.deleted)
            .filter_map(|r| r.payload.as_ref())
            .filter(|w| !is_excluded_ws(&w.id) && !is_private_partition_or_workspace(&w.partition))
            .map(|w| match local_by_id.remove(&w.id) {
                Some(local_ws)
                    if !local_ws.is_private
                        && !is_excluded_ws(&local_ws.id)
                        && !is_private_partition_or_workspace(&local_ws.partition) =>
                {
                    Workspace {
                        id: w.id.clone(),
                        name: w.name.clone(),
                        icon: w.icon.clone(),
                        color: w.color.clone(),
                        partition: w.partition.clone(),
                        is_private: false,
                        strict_isolation: w.strict_isolation,
                        theme_override: w.theme_override.clone(),
                        accent_override: w.accent_override.clone(),
                        // Preserve local security and routing policies across sync merges.
                        route_mode: local_ws.route_mode,
                        locked_by_biometric: local_ws.locked_by_biometric,
                        biometric_auto_lock_minutes: local_ws.biometric_auto_lock_minutes,
                        biometric_lock_on_blur: local_ws.biometric_lock_on_blur,
                        external_agent_policy: local_ws.external_agent_policy,
                        routing_rules: local_ws.routing_rules,
                    }
                }
                Some(private_local) => private_local,
                None => Workspace {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    icon: w.icon.clone(),
                    color: w.color.clone(),
                    partition: w.partition.clone(),
                    is_private: false,
                    strict_isolation: w.strict_isolation,
                    theme_override: w.theme_override.clone(),
                    accent_override: w.accent_override.clone(),
                    route_mode: "direct".into(),
                    locked_by_biometric: false,
                    biometric_auto_lock_minutes: 0,
                    biometric_lock_on_blur: false,
                    external_agent_policy: "read-only".into(),
                    routing_rules: Vec::new(),
                },
            })
            .collect();
        let private_preserved: Vec<Workspace> = local_by_id
            .into_values()
            .filter(|w| w.is_private || is_private_partition_or_workspace(&w.partition))
            .collect();
        if next_ws.is_empty() {
            next_ws = crate::models::default_workspaces();
        }
        for pw in private_preserved {
            if !next_ws.iter().any(|w| w.id == pw.id) {
                next_ws.push(pw);
            }
        }
        next_ws.sort_by(|a, b| a.id.cmp(&b.id));
        let saved_len = next_ws.len();
        if let Err(err) = self.save_workspaces(next_ws) {
            eprintln!("[aether-sync] warning: failed to persist reconciled workspaces: {err}");
            0
        } else {
            saved_len
        }
    }

    fn apply_synced_settings(&mut self, snapshot: &SyncSnapshot) -> usize {
        let mut applied_count = 0usize;
        let local_prev = self.settings();
        let mut merged_json = serde_json::to_value(&local_prev).unwrap_or_default();
        if let Some(obj) = merged_json.as_object_mut() {
            for (key, rec) in &snapshot.settings {
                if rec.deleted
                    || matches!(key.as_str(), "aiProvider" | "aiEndpoint" | "aiModel")
                    || !super::SYNCED_SETTINGS_KEYS.contains(&key.as_str())
                {
                    continue;
                }
                if let Some(ref val) = rec.payload {
                    if let Some(mut clean_val) = sanitize_settings_value_for_key(key, val) {
                        if key == "tunnel" {
                            if let Some(t_obj) = clean_val.as_object_mut() {
                                t_obj.insert(
                                    "customProxyUrl".to_string(),
                                    serde_json::json!(local_prev.tunnel.custom_proxy_url),
                                );
                            }
                        }
                        obj.insert(key.clone(), clean_val);
                        applied_count += 1;
                    }
                }
            }
        }
        if let Ok(next_settings) = serde_json::from_value::<BrowserSettings>(merged_json) {
            let next_settings = enforce_local_settings_policy_floors(next_settings, local_prev);
            self.update_settings(next_settings);
        }
        applied_count
    }

    fn apply_synced_vault_envelope(&self, vault_json: &str) -> usize {
        if !is_valid_encrypted_vault_envelope_json(vault_json) {
            return 0;
        }
        let vault_path = self.data_dir.join("vault.enc.json");
        let existing_raw = fs::read_to_string(&vault_path).ok();
        let should_write = match existing_raw.as_deref() {
            Some(existing) => {
                if is_vault_envelope_downgrade(existing, vault_json) {
                    eprintln!(
                        "[aether-sync] rejected synced vault envelope downgrade (version or KDF cost)"
                    );
                    return 0;
                }
                vault_envelope_updated_at(vault_json) > vault_envelope_updated_at(existing)
            }
            None => true,
        };
        if !should_write {
            return 0;
        }
        if let Some(existing) = existing_raw.as_deref() {
            if !self.backup_vault_before_sync_overwrite(existing.as_bytes()) {
                return 0;
            }
        }
        if let Err(err) = write_bytes_atomic(&vault_path, vault_json.as_bytes()) {
            eprintln!(
                "[aether-sync] failed to write synced vault {}: {err}",
                vault_path.display()
            );
            return 0;
        }
        if let Err(err) = harden_sensitive_file(&vault_path) {
            eprintln!(
                "[aether-sync] warning: could not harden ACL on {}: {err}",
                vault_path.display()
            );
        }
        1
    }

    fn backup_vault_before_sync_overwrite(&self, existing_bytes: &[u8]) -> bool {
        let pre_sync_path = self.data_dir.join("vault.enc.json.pre-sync.bak");
        if !pre_sync_path.exists() {
            if let Err(err) = write_bytes_atomic(&pre_sync_path, existing_bytes) {
                eprintln!(
                    "[aether-sync] aborting vault overwrite: failed to write pre-sync backup {}: {err}",
                    pre_sync_path.display()
                );
                return false;
            }
        }
        if let Err(err) = harden_sensitive_file(&pre_sync_path) {
            eprintln!(
                "[aether-sync] aborting vault overwrite: failed to harden pre-sync backup {}: {err}",
                pre_sync_path.display()
            );
            return false;
        }
        let backup_path = self.data_dir.join("vault.enc.json.bak");
        if let Err(err) = write_bytes_atomic(&backup_path, existing_bytes) {
            eprintln!(
                "[aether-sync] aborting vault overwrite: failed to write backup {}: {err}",
                backup_path.display()
            );
            return false;
        }
        if let Err(err) = harden_sensitive_file(&backup_path) {
            eprintln!(
                "[aether-sync] aborting vault overwrite: failed to harden backup {}: {err}",
                backup_path.display()
            );
            return false;
        }
        true
    }
}
