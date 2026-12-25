//! Bounce-tracking defense for Aether Shield.
//!
//! Detects short-lived (`< 2000 ms`) automated redirect chains
//! `(origin_a -> intermediate_b -> origin_c)` lacking a user gesture on the
//! intermediate origin, and queues non-allowlisted intermediate origins for
//! delayed cookie/storage purging.

use std::collections::{HashMap, HashSet};

use crate::{is_local_host, matches_domain_set, normalize_hostname, same_registrable_domain_fast};

/// Maximum dwell time (ms) on an intermediate hop to qualify as an automated bounce.
pub const DEFAULT_BOUNCE_WINDOW_MS: u64 = 2_000;
const MAX_HOPS_PER_TAB: usize = 8;
const MAX_TRACKED_TABS: usize = 512;
const MAX_PENDING_PURGE: usize = 2_048;

#[derive(Debug, Clone)]
struct TabHop {
    origin: String,
    host: String,
    entered_ms: u64,
    had_user_gesture: bool,
}

#[derive(Debug, Default, Clone)]
struct TabRedirectState {
    hops: Vec<TabHop>,
    last_seen_seq: u64,
}

#[derive(Debug, Clone, Copy)]
struct PendingPurgeEntry {
    flagged_ms: u64,
    seq: u64,
}

/// Tracks per-tab navigation redirect chains to identify bounce trackers due for
/// cookie and site-storage cleanup.
#[derive(Debug, Clone)]
pub struct BounceTracker {
    bounce_window_ms: u64,
    protected_domains: HashSet<String>,
    tabs: HashMap<String, TabRedirectState>,
    pending_purge: HashMap<String, PendingPurgeEntry>,
    seq: u64,
}

impl Default for BounceTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl BounceTracker {
    pub fn new() -> Self {
        Self {
            bounce_window_ms: DEFAULT_BOUNCE_WINDOW_MS,
            protected_domains: HashSet::new(),
            tabs: HashMap::new(),
            pending_purge: HashMap::new(),
            seq: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        self.seq
    }

    fn touch_tab_mut(&mut self, tab_id: &str) -> &mut TabRedirectState {
        let seq = self.next_seq();
        if !self.tabs.contains_key(tab_id) && self.tabs.len() >= MAX_TRACKED_TABS {
            if let Some(oldest_key) = self
                .tabs
                .iter()
                .min_by_key(|(_, st)| st.last_seen_seq)
                .map(|(k, _)| k.clone())
            {
                self.tabs.remove(&oldest_key);
            }
        }
        let tab = self.tabs.entry(tab_id.to_string()).or_default();
        tab.last_seen_seq = seq;
        tab
    }

    fn queue_pending_purge(&mut self, origin: String, now_ms: u64) {
        if self.pending_purge.contains_key(&origin) {
            return;
        }
        let seq = self.next_seq();
        if self.pending_purge.len() >= MAX_PENDING_PURGE {
            if let Some(oldest_origin) = self
                .pending_purge
                .iter()
                .min_by_key(|(_, entry)| (entry.flagged_ms, entry.seq))
                .map(|(k, _)| k.clone())
            {
                self.pending_purge.remove(&oldest_origin);
            }
        }
        self.pending_purge.insert(
            origin,
            PendingPurgeEntry {
                flagged_ms: now_ms,
                seq,
            },
        );
    }

    /// Clears all tracked per-tab redirect chains and pending purge origins (e.g. panic burn).
    pub fn clear(&mut self) {
        self.tabs.clear();
        self.pending_purge.clear();
    }

    pub fn with_protected_origins<I, S>(origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut tracker = Self::new();
        for item in origins {
            tracker.add_protected_origin(item.as_ref());
        }
        tracker
    }

    pub fn with_bounce_window_ms(mut self, window_ms: u64) -> Self {
        self.bounce_window_ms = window_ms;
        self
    }

    /// Adds an origin or hostname to the protected allowlist so it will never be purged.
    pub fn add_protected_origin(&mut self, origin_or_host: &str) {
        let host = normalize_hostname(origin_or_host);
        if host.is_empty() {
            return;
        }
        self.protected_domains.insert(host);
        self.pending_purge.retain(|origin, _| {
            let h = normalize_hostname(origin);
            !matches_domain_set(&h, &self.protected_domains)
        });
    }

    pub fn remove_protected_origin(&mut self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        if host.is_empty() {
            return false;
        }
        self.protected_domains.remove(&host)
    }

    pub fn is_protected_origin(&self, origin_or_host: &str) -> bool {
        let host = normalize_hostname(origin_or_host);
        host.is_empty()
            || is_local_host(&host)
            || matches_domain_set(&host, &self.protected_domains)
    }

    /// Marks the active hop in `tab_id` as having received a user gesture, preventing it
    /// from being flagged as an automated bounce tracker.
    pub fn record_user_gesture(&mut self, tab_id: &str, origin_or_url: &str) {
        let gesture_host = normalize_hostname(origin_or_url);
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            if let Some(last) = tab.hops.last_mut() {
                if gesture_host.is_empty()
                    || last.host == gesture_host
                    || same_registrable_domain_fast(&last.host, &gesture_host)
                {
                    last.had_user_gesture = true;
                }
            }
        }
    }

    /// Records a top-level navigation hop in `tab_id` at `now_ms`.
    ///
    /// When a 3-hop chain `(origin_a -> intermediate_b -> origin_c)` completes with
    /// `intermediate_b` visited for `< 2000 ms` without an explicit `record_user_gesture`
    /// on `intermediate_b`, returns `Some(intermediate_b_origin)` and schedules it for purging.
    ///
    /// Note: `_has_user_gesture` on the outgoing navigation is intentionally NOT applied
    /// retroactively to the previous hop so automated redirects cannot suppress bounce detection;
    /// callers must call `record_user_gesture` on the active hop when the user interacts with it.
    pub fn record_navigation(
        &mut self,
        tab_id: &str,
        url_or_origin: &str,
        now_ms: u64,
        _has_user_gesture: bool,
    ) -> Option<String> {
        let (origin_c, host_c) = canonical_origin_and_host(url_or_origin)?;
        let bounce_window_ms = self.bounce_window_ms;
        let flagged_candidate: Option<(String, String)> = {
            let tab = self.touch_tab_mut(tab_id);

            // Collapse consecutive same-site (same registrable domain) hops so multi-subdomain
            // bounce chains (e.g. a.tracker.net -> b.tracker.net -> dest.example) preserve
            // the original entry time and gesture state for `tracker.net`.
            if let Some(last) = tab.hops.last() {
                if last.origin == origin_c || same_registrable_domain_fast(&last.host, &host_c) {
                    return None;
                }
            }

            let candidate = if tab.hops.len() >= 2 {
                let hop_a = &tab.hops[tab.hops.len() - 2];
                let hop_b = &tab.hops[tab.hops.len() - 1];
                let dwell_ms = now_ms.saturating_sub(hop_b.entered_ms);

                if !hop_b.had_user_gesture
                    && dwell_ms < bounce_window_ms
                    && is_distinct_bounce_triple(&hop_a.host, &hop_b.host, &host_c)
                    && !is_local_host(&hop_b.host)
                {
                    Some((hop_b.origin.clone(), hop_b.host.clone()))
                } else {
                    None
                }
            } else {
                None
            };

            tab.hops.push(TabHop {
                origin: origin_c,
                host: host_c,
                entered_ms: now_ms,
                had_user_gesture: false,
            });
            if tab.hops.len() > MAX_HOPS_PER_TAB {
                let excess = tab.hops.len() - MAX_HOPS_PER_TAB;
                tab.hops.drain(..excess);
            }
            candidate
        };

        let flagged = flagged_candidate.and_then(|(orig, host)| {
            if matches_domain_set(&host, &self.protected_domains) {
                None
            } else {
                Some(orig)
            }
        });

        if let Some(ref orig) = flagged {
            self.queue_pending_purge(orig.clone(), now_ms);
        }

        flagged
    }

    /// Directly records an observed 3-hop redirect chain `(origin_a -> intermediate_b -> origin_c)`
    /// with dwell duration `elapsed_ms` at timestamp `now_ms`.
    /// Returns `true` if `intermediate_b` was flagged for purging.
    #[allow(clippy::too_many_arguments)]
    pub fn record_redirect_chain(
        &mut self,
        tab_id: &str,
        origin_a: &str,
        intermediate_b: &str,
        origin_c: &str,
        elapsed_ms: u64,
        has_user_gesture: bool,
        now_ms: u64,
    ) -> bool {
        let Some((_, host_a)) = canonical_origin_and_host(origin_a) else {
            return false;
        };
        let Some((orig_b, host_b)) = canonical_origin_and_host(intermediate_b) else {
            return false;
        };
        let Some((orig_c, host_c)) = canonical_origin_and_host(origin_c) else {
            return false;
        };

        {
            let tab = self.touch_tab_mut(tab_id);
            tab.hops.push(TabHop {
                origin: orig_c,
                host: host_c.clone(),
                entered_ms: now_ms,
                had_user_gesture: false,
            });
            if tab.hops.len() > MAX_HOPS_PER_TAB {
                let excess = tab.hops.len() - MAX_HOPS_PER_TAB;
                tab.hops.drain(..excess);
            }
        }

        if has_user_gesture || elapsed_ms >= self.bounce_window_ms {
            return false;
        }
        if !is_distinct_bounce_triple(&host_a, &host_b, &host_c) {
            return false;
        }
        if is_local_host(&host_b) || matches_domain_set(&host_b, &self.protected_domains) {
            return false;
        }

        self.queue_pending_purge(orig_b, now_ms);
        true
    }

    /// Drains and returns all flagged bounce-tracker origins whose age at `now_ms`
    /// is at least `min_age_ms`, ready for cookie/storage purging.
    pub fn drain_purgeable_origins(&mut self, now_ms: u64, min_age_ms: u64) -> Vec<String> {
        self.pending_purge.retain(|origin, _| {
            let host = normalize_hostname(origin);
            !host.is_empty()
                && !is_local_host(&host)
                && !matches_domain_set(&host, &self.protected_domains)
        });

        let mut ready: Vec<String> = self
            .pending_purge
            .iter()
            .filter_map(|(origin, entry)| {
                if now_ms.saturating_sub(entry.flagged_ms) >= min_age_ms {
                    Some(origin.clone())
                } else {
                    None
                }
            })
            .collect();

        for origin in &ready {
            self.pending_purge.remove(origin);
        }
        ready.sort();
        ready
    }

    /// Removes per-tab redirect state when a tab closes.
    pub fn prune_tab(&mut self, tab_id: &str) {
        self.tabs.remove(tab_id);
    }

    /// Number of origins currently queued for cookie/storage purge.
    pub fn pending_purge_count(&self) -> usize {
        self.pending_purge.len()
    }
}

fn is_distinct_bounce_triple(host_a: &str, host_b: &str, host_c: &str) -> bool {
    !same_registrable_domain_fast(host_a, host_b) && !same_registrable_domain_fast(host_b, host_c)
}

fn canonical_origin_and_host(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || !trimmed.contains("://")
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let origin = match parsed.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    };
    Some((origin, host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounce_tracker_flags_fast_ungestured_redirect_chain_and_drains_by_age() {
        let mut bt = BounceTracker::new();

        assert!(bt
            .record_navigation("tab-1", "https://news.example/article", 1_000, true)
            .is_none());
        assert!(bt
            .record_navigation(
                "tab-1",
                "https://bounce.tracker.example/r?to=shop",
                1_050,
                false
            )
            .is_none());
        let flagged = bt.record_navigation("tab-1", "https://shop.example/item", 1_300, false);
        assert_eq!(flagged.as_deref(), Some("https://bounce.tracker.example"));
        assert_eq!(bt.pending_purge_count(), 1);

        // Not yet eligible before min_age_ms
        assert!(bt.drain_purgeable_origins(5_000, 10_000).is_empty());
        assert_eq!(bt.pending_purge_count(), 1);

        // Eligible once age >= min_age_ms
        let drained = bt.drain_purgeable_origins(12_000, 10_000);
        assert_eq!(drained, vec!["https://bounce.tracker.example"]);
        assert_eq!(bt.pending_purge_count(), 0);
    }

    #[test]
    fn bounce_tracker_ignores_slow_hops_user_gestures_same_site_and_allowlist() {
        let mut bt = BounceTracker::with_protected_origins(["auth.sso.example"]);

        // 1. Dwell >= 2000 ms is NOT a bounce
        bt.record_navigation("tab-slow", "https://a.example/", 1_000, true);
        bt.record_navigation("tab-slow", "https://mid.example/", 1_100, false);
        assert!(bt
            .record_navigation("tab-slow", "https://c.example/", 3_100, false)
            .is_none());

        // 2. User gesture on intermediate hop prevents flagging
        bt.record_navigation("tab-gesture", "https://a.example/", 1_000, true);
        bt.record_navigation("tab-gesture", "https://consent.example/", 1_050, false);
        bt.record_user_gesture("tab-gesture", "https://consent.example/");
        assert!(bt
            .record_navigation("tab-gesture", "https://c.example/", 1_200, false)
            .is_none());

        // 3. Same-registrable-domain redirects are NOT bounce trackers
        bt.record_navigation("tab-same", "https://www.shop.example/", 1_000, true);
        bt.record_navigation("tab-same", "https://login.shop.example/", 1_050, false);
        assert!(bt
            .record_navigation("tab-same", "https://checkout.shop.example/", 1_200, false)
            .is_none());

        // 4. Protected / allowlisted origin is NOT flagged
        assert!(!bt.record_redirect_chain(
            "tab-sso",
            "https://app.example/",
            "https://login.auth.sso.example/oauth",
            "https://app.example/callback",
            250,
            false,
            2_000,
        ));

        assert_eq!(bt.pending_purge_count(), 0);
    }

    #[test]
    fn bounce_tracker_handles_multi_hop_chains_and_late_allowlist_addition() {
        let mut bt = BounceTracker::new();
        assert!(bt.record_redirect_chain(
            "tab-2",
            "https://search.example/",
            "https://hop1-tracker.example/click",
            "https://hop2-tracker.net/sync",
            150,
            false,
            5_000,
        ));
        assert!(bt.record_redirect_chain(
            "tab-2",
            "https://hop1-tracker.example/click",
            "https://hop2-tracker.net/sync",
            "https://dest.example/",
            200,
            false,
            5_200,
        ));
        assert_eq!(bt.pending_purge_count(), 2);

        // Adding a domain to protected list retroactively removes it from pending purge
        bt.add_protected_origin("hop1-tracker.example");
        let drained = bt.drain_purgeable_origins(60_000, 1_000);
        assert_eq!(drained, vec!["https://hop2-tracker.net"]);
    }

    #[test]
    fn bounce_tracker_collapses_same_site_subdomain_hops_without_missing_bounce() {
        let mut bt = BounceTracker::new();
        bt.record_navigation("tab-sub", "https://news.example/", 1_000, true);
        bt.record_navigation("tab-sub", "https://a.tracker.net/1", 1_050, false);
        bt.record_navigation("tab-sub", "https://b.tracker.net/2", 1_100, false);
        let flagged = bt.record_navigation("tab-sub", "https://dest.example/", 1_200, false);
        assert_eq!(flagged.as_deref(), Some("https://a.tracker.net"));
    }

    #[test]
    fn bounce_tracker_caps_maps_rejects_bare_hosts_and_blocks_retroactive_gesture() {
        let mut bt = BounceTracker::new();

        // Bare hostnames (missing http(s)://) must be rejected so purgeable origins are always canonical.
        assert!(bt
            .record_navigation("tab-bare", "tracker.example", 1_000, false)
            .is_none());
        assert!(!bt.record_redirect_chain(
            "tab-bare",
            "news.example",
            "tracker.example",
            "shop.example",
            100,
            false,
            1_200,
        ));
        assert_eq!(bt.pending_purge_count(), 0);

        // Outgoing navigation gesture flag must NOT retroactively suppress flagging the previous hop.
        bt.record_navigation("tab-retro", "https://news.example/", 1_000, true);
        bt.record_navigation("tab-retro", "https://bounce.example/r", 1_050, false);
        let flagged = bt.record_navigation("tab-retro", "https://dest.example/", 1_200, true);
        assert_eq!(flagged.as_deref(), Some("https://bounce.example"));

        // pending_purge and tabs are strictly bounded.
        for i in 0..(MAX_PENDING_PURGE + 100) {
            let tab = format!("tab-cap-{i}");
            let mid = format!("https://mid-{i}.example/");
            assert!(bt.record_redirect_chain(
                &tab,
                "https://src.example/",
                &mid,
                "https://dst.example/",
                100,
                false,
                10_000 + i as u64,
            ));
        }
        assert!(bt.pending_purge_count() <= MAX_PENDING_PURGE);
        assert!(bt.tabs.len() <= MAX_TRACKED_TABS);

        bt.clear();
        assert_eq!(bt.pending_purge_count(), 0);
        assert!(bt.tabs.is_empty());
    }
}
