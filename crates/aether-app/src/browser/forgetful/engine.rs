//! `BrowserEngine` forgetful origin-burn dispatch, parking, and mount-time flushing.

use super::super::ipc_vault::extract_origin_strict;
use super::super::{BrowserEngine, TabWebView};
use super::burns::{
    complete_pending_origin_burn, enqueue_pending_origin_burns, pending_origin_burns_for_partition,
    PendingOriginBurn,
};
use super::domain::{
    dispose_parked_burn_webview, extract_domain_host_from_url, hosts_share_registrable_domain,
    is_host_forgetful, is_url_forgetful, matched_forgetful_domain, select_burn_webview_tab_id,
    should_burn_domain_for_tabs,
};
use crate::events::UserEvent;
use crate::webview2_hooks;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

impl BrowserEngine {
    fn pick_webview_for_origin_burn(
        &self,
        workspace_id: &str,
        preferred_tab_id: &str,
        closing_set: &HashSet<&str>,
    ) -> Option<(String, bool)> {
        let mounted: HashSet<&str> = self
            .tab_state
            .tab_webviews
            .keys()
            .map(String::as_str)
            .collect();
        let (tid, is_closing) = select_burn_webview_tab_id(
            &self.tabs,
            &mounted,
            workspace_id,
            preferred_tab_id,
            closing_set,
        )?;
        Some((tid.to_string(), is_closing))
    }

    fn park_closing_webview_for_origin_burn(
        &mut self,
        picked_tid: &str,
        part: &str,
        origins: Vec<String>,
    ) {
        if origins.is_empty() {
            return;
        }
        // Move the closing tab's WebView into pending_burn_webviews (hidden & muted) so
        // remove_tab_webview does not drop the COM controller before CDP finishes.
        let Some(wv) = self.tab_state.tab_webviews.remove(picked_tid) else {
            return;
        };
        crate::assets::remove_tab_thumbnail(picked_tid);
        let _ = wv.set_visible(false);
        webview2_hooks::set_webview_muted(&wv, true);
        self.cleanup_tab_metadata_and_hooks(picked_tid);

        let burn_id = format!("burn-{}", Uuid::new_v4());
        // Hold +1 sentinel across the dispatch loop so an async completion racing with a
        // subsequent failed dispatch can never miss releasing `burn_id` or drop early.
        let remaining_count = Arc::new(AtomicUsize::new(origins.len() + 1));
        for orig in origins {
            let proxy = self.proxy.clone();
            let part_c = part.to_string();
            let orig_c = orig.clone();
            let burn_id_c = burn_id.clone();
            let rem_c = Arc::clone(&remaining_count);
            let started = webview2_hooks::clear_origin_storage_cdp_with_done(
                &wv,
                &orig,
                Box::new(move |ok| {
                    let prev = rem_c.fetch_sub(1, Ordering::AcqRel);
                    let release_id = if prev == 1 { burn_id_c } else { String::new() };
                    let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id: release_id,
                        partition: part_c,
                        origin: orig_c,
                        ok,
                    });
                }),
            );
            if !started {
                remaining_count.fetch_sub(1, Ordering::AcqRel);
            }
        }

        let prev_before_sentinel_release = remaining_count.fetch_sub(1, Ordering::AcqRel);
        if prev_before_sentinel_release > 1 {
            self.security
                .pending_burn_webviews
                .insert(burn_id.clone(), wv);
            let proxy_timeout = self.proxy.clone();
            let err_proxy = self.proxy.clone();
            let err_burn_id = burn_id.clone();
            if let Err(err) = crate::browser::bg_pool::shared_timer_scheduler().schedule_after(
                std::time::Duration::from_secs(2),
                move || {
                    let _ = proxy_timeout.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id,
                        partition: String::new(),
                        origin: String::new(),
                        ok: false,
                    });
                },
            ) {
                eprintln!(
                    "[aether-forgetful] failed to schedule burn timeout ({err}); releasing immediately"
                );
                let _ = err_proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                    burn_id: err_burn_id,
                    partition: String::new(),
                    origin: String::new(),
                    ok: false,
                });
            }
        } else {
            dispose_parked_burn_webview(wv);
        }
    }

    pub(crate) fn on_forgetful_origin_burn_completed(
        &mut self,
        burn_id: String,
        partition: String,
        origin: String,
        ok: bool,
    ) {
        if !burn_id.is_empty() {
            if let Some(wv) = self.security.pending_burn_webviews.remove(&burn_id) {
                dispose_parked_burn_webview(wv);
            }
            if let Some((tid, url)) = self.security.pending_burn_navigations.remove(&burn_id) {
                if self.tabs.iter().any(|t| t.id == tid && t.url == url) {
                    if let Some(mounted) = self.tab_state.tab_webviews.get(&tid) {
                        let _ = mounted.load_url(&url);
                    }
                }
            }
        }
        if ok && !partition.is_empty() && !origin.is_empty() {
            let data_dir = self.storage_lock().data_dir().to_path_buf();
            complete_pending_origin_burn(&data_dir, &partition, &origin);
        }
    }

    pub(crate) fn flush_pending_forgetful_burns_for_partition(
        &mut self,
        partition: &str,
        wv: &TabWebView,
        tab_id: &str,
        target_url: &str,
    ) -> bool {
        let data_dir = self.storage_lock().data_dir().to_path_buf();
        let pending = pending_origin_burns_for_partition(&data_dir, partition);
        if pending.is_empty() {
            return false;
        }
        let should_gate_nav = !target_url.is_empty() && target_url != "about:blank";
        if !should_gate_nav {
            for item in pending {
                let proxy = self.proxy.clone();
                let part = item.partition.clone();
                let orig = item.origin.clone();
                let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                    wv,
                    &item.origin,
                    Box::new(move |ok| {
                        let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                            burn_id: String::new(),
                            partition: part,
                            origin: orig,
                            ok,
                        });
                    }),
                );
            }
            return false;
        }

        let gate_id = format!("navgate-{}", Uuid::new_v4());
        // +1 sentinel prevents a synchronous burn callback from releasing the gate before all items are dispatched.
        let remaining_count = Arc::new(AtomicUsize::new(pending.len().saturating_add(1)));
        let mut not_started = 0usize;
        let mut dispatched_any = false;
        for item in pending {
            let proxy = self.proxy.clone();
            let part = item.partition.clone();
            let orig = item.origin.clone();
            let gate_c = gate_id.clone();
            let rem_c = Arc::clone(&remaining_count);
            let started = webview2_hooks::clear_origin_storage_cdp_with_done(
                wv,
                &item.origin,
                Box::new(move |ok| {
                    let prev = rem_c.fetch_sub(1, Ordering::AcqRel);
                    let release_id = if prev == 1 { gate_c } else { String::new() };
                    let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id: release_id,
                        partition: part,
                        origin: orig,
                        ok,
                    });
                }),
            );
            if started {
                dispatched_any = true;
            } else {
                not_started += 1;
            }
        }
        let release_delta = 1usize.saturating_add(not_started);
        let prev_after_sentinel = remaining_count.fetch_sub(release_delta, Ordering::AcqRel);
        let still_pending = prev_after_sentinel > release_delta;

        if dispatched_any && still_pending {
            let proxy_timeout = self.proxy.clone();
            let gate_c = gate_id.clone();
            if let Err(err) = crate::browser::bg_pool::shared_timer_scheduler().schedule_after(
                std::time::Duration::from_millis(1500),
                move || {
                    let _ = proxy_timeout.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                        burn_id: gate_c,
                        partition: String::new(),
                        origin: String::new(),
                        ok: false,
                    });
                },
            ) {
                eprintln!(
                    "[aether-forgetful] failed to schedule burn navigation gate timeout ({err}); failing open only after dispatch"
                );
                return false;
            }
            self.security
                .pending_burn_navigations
                .insert(gate_id, (tab_id.to_string(), target_url.to_string()));
            true
        } else {
            false
        }
    }

    pub(crate) fn burn_forgetful_origins_for_closing_tabs(&mut self, closing_tab_ids: &[String]) {
        if closing_tab_ids.is_empty() {
            return;
        }
        let (forgetful, data_dir) = {
            let storage = self.storage_lock();
            (
                storage.settings_ref().shield.forgetful_domains.clone(),
                storage.data_dir().to_path_buf(),
            )
        };
        if forgetful.is_empty() {
            return;
        }
        let closing_set: HashSet<&str> = closing_tab_ids.iter().map(String::as_str).collect();

        // Remaining non-private hosts grouped by workspace_id AND global list for history scrub.
        let mut remaining_by_ws: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_remaining_hosts: Vec<String> = Vec::new();
        for tab in &self.tabs {
            if tab.is_private || closing_set.contains(tab.id.as_str()) {
                continue;
            }
            if let Some(host) = extract_domain_host_from_url(&tab.url) {
                remaining_by_ws
                    .entry(tab.workspace_id.clone())
                    .or_default()
                    .push(host.clone());
                all_remaining_hosts.push(host);
            }
        }

        // Collect (ws_id, partition, origin, preferred_tab_id) per workspace.
        let mut burns_by_ws: HashMap<String, (String, Vec<String>, String)> = HashMap::new();
        let mut seen_ws_origins: HashSet<(String, String)> = HashSet::new();
        let mut domains_to_scrub: Vec<String> = Vec::new();

        for tab in &self.tabs {
            if tab.is_private || !closing_set.contains(tab.id.as_str()) {
                continue;
            }
            let Some(host) = extract_domain_host_from_url(&tab.url) else {
                continue;
            };
            if !is_host_forgetful(&host, &forgetful) {
                continue;
            }
            let overlaps_ws = remaining_by_ws
                .get(&tab.workspace_id)
                .map(|list| {
                    list.iter()
                        .any(|rem| hosts_share_registrable_domain(&host, rem, &forgetful))
                })
                .unwrap_or(false);
            if overlaps_ws {
                continue;
            }

            let matched_root = matched_forgetful_domain(&host, &forgetful);
            let overlaps_global = all_remaining_hosts
                .iter()
                .any(|rem| hosts_share_registrable_domain(&host, rem, &forgetful));
            if !overlaps_global {
                let scrub = matched_root.clone().unwrap_or_else(|| host.clone());
                if !domains_to_scrub.contains(&scrub) {
                    domains_to_scrub.push(scrub);
                }
            }

            let Some(origin) = extract_origin_strict(&tab.url) else {
                continue;
            };
            let part = self.workspace_partition(&tab.workspace_id);
            let entry = burns_by_ws
                .entry(tab.workspace_id.clone())
                .or_insert_with(|| (part, Vec::new(), tab.id.clone()));
            if seen_ws_origins.insert((tab.workspace_id.clone(), origin.clone())) {
                entry.1.push(origin);
            }
            for scheme in ["https", "http"] {
                let host_origin = format!("{scheme}://{host}");
                if seen_ws_origins.insert((tab.workspace_id.clone(), host_origin.clone())) {
                    entry.1.push(host_origin);
                }
            }
            if let Some(ref root) = matched_root {
                if host != *root {
                    for scheme in ["https", "http"] {
                        let root_origin = format!("{scheme}://{root}");
                        if seen_ws_origins.insert((tab.workspace_id.clone(), root_origin.clone())) {
                            entry.1.push(root_origin);
                        }
                    }
                }
            }
        }

        if !burns_by_ws.is_empty() {
            let mut to_enqueue: Vec<PendingOriginBurn> = Vec::new();
            for (part, origins, _) in burns_by_ws.values() {
                for orig in origins {
                    to_enqueue.push(PendingOriginBurn {
                        partition: part.clone(),
                        origin: orig.clone(),
                    });
                }
            }
            enqueue_pending_origin_burns(&data_dir, &to_enqueue);
        }

        for (ws_id, (part, origins, preferred_tid)) in burns_by_ws {
            if origins.is_empty() || self.session.shutdown_done {
                continue;
            }
            let Some((picked_tid, is_closing)) =
                self.pick_webview_for_origin_burn(&ws_id, &preferred_tid, &closing_set)
            else {
                // No mounted WebView in this workspace; pending-forgetful-burns.json will flush
                // when a WebView in this partition next mounts.
                continue;
            };

            if is_closing {
                self.park_closing_webview_for_origin_burn(&picked_tid, &part, origins);
                continue;
            }

            if let Some(wv) = self.tab_state.tab_webviews.get(&picked_tid) {
                for orig in origins {
                    let proxy = self.proxy.clone();
                    let part_c = part.clone();
                    let orig_c = orig.clone();
                    let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                        wv,
                        &orig,
                        Box::new(move |ok| {
                            let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                                burn_id: String::new(),
                                partition: part_c,
                                origin: orig_c,
                                ok,
                            });
                        }),
                    );
                }
            }
        }

        if !domains_to_scrub.is_empty() {
            let mut storage = self.storage_lock();
            for domain in domains_to_scrub {
                storage.delete_history_matching_domain(&domain);
            }
        }
        self.tab_state
            .closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }

    pub(crate) fn maybe_burn_origin_on_leave(
        &mut self,
        tab_id: &str,
        old_url: &str,
        new_url: &str,
    ) {
        self.maybe_burn_origin_on_leave_with_closing(tab_id, old_url, new_url, false);
    }

    pub(crate) fn maybe_burn_origin_on_leave_with_closing(
        &mut self,
        tab_id: &str,
        old_url: &str,
        new_url: &str,
        tab_is_closing: bool,
    ) {
        let Some((is_private, ws_id)) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.is_private, t.workspace_id.clone()))
        else {
            return;
        };
        if is_private {
            return;
        }
        let Some(old_host) = extract_domain_host_from_url(old_url) else {
            return;
        };
        if extract_domain_host_from_url(new_url).as_deref() == Some(old_host.as_str()) {
            return;
        }
        let (forgetful, data_dir) = {
            let storage = self.storage_lock();
            (
                storage.settings_ref().shield.forgetful_domains.clone(),
                storage.data_dir().to_path_buf(),
            )
        };
        if !should_burn_domain_for_tabs(&self.tabs, &forgetful, &old_host, tab_id) {
            return;
        }
        let Some(old_origin) = extract_origin_strict(old_url) else {
            return;
        };
        let matched_root = matched_forgetful_domain(&old_host, &forgetful);
        let part = self.workspace_partition(&ws_id);
        let mut origins = vec![old_origin];
        for scheme in ["https", "http"] {
            let host_origin = format!("{scheme}://{old_host}");
            if !origins.contains(&host_origin) {
                origins.push(host_origin);
            }
        }
        if let Some(ref root) = matched_root {
            if old_host != *root {
                for scheme in ["https", "http"] {
                    let root_origin = format!("{scheme}://{root}");
                    if !origins.contains(&root_origin) {
                        origins.push(root_origin);
                    }
                }
            }
        }

        let enqueue_items: Vec<PendingOriginBurn> = origins
            .iter()
            .map(|orig| PendingOriginBurn {
                partition: part.clone(),
                origin: orig.clone(),
            })
            .collect();
        enqueue_pending_origin_burns(&data_dir, &enqueue_items);

        if !self.session.shutdown_done {
            let mut closing_set = HashSet::new();
            if tab_is_closing {
                closing_set.insert(tab_id);
            }
            if let Some((picked_tid, picked_is_closing)) =
                self.pick_webview_for_origin_burn(&ws_id, tab_id, &closing_set)
            {
                if picked_is_closing {
                    self.park_closing_webview_for_origin_burn(&picked_tid, &part, origins);
                } else if let Some(wv) = self.tab_state.tab_webviews.get(&picked_tid) {
                    for orig in origins {
                        let proxy = self.proxy.clone();
                        let part_c = part.clone();
                        let orig_c = orig.clone();
                        let _ = webview2_hooks::clear_origin_storage_cdp_with_done(
                            wv,
                            &orig,
                            Box::new(move |ok| {
                                let _ = proxy.send_event(UserEvent::ForgetfulOriginBurnCompleted {
                                    burn_id: String::new(),
                                    partition: part_c,
                                    origin: orig_c,
                                    ok,
                                });
                            }),
                        );
                    }
                }
            }
        }

        let any_other_ws_open = self.tabs.iter().any(|t| {
            t.id != tab_id
                && !t.is_private
                && extract_domain_host_from_url(&t.url)
                    .map(|h| hosts_share_registrable_domain(&old_host, &h, &forgetful))
                    .unwrap_or(false)
        });
        if !any_other_ws_open {
            let scrub_domain = matched_root.as_deref().unwrap_or(&old_host);
            self.storage_lock()
                .delete_history_matching_domain(scrub_domain);
        }
        self.tab_state
            .closed_tabs
            .retain(|c| !is_url_forgetful(&c.url, &forgetful));
    }
}
