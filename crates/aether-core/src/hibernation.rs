use crate::models::{EcoMode, EcoPolicy, SplitViewState, Tab, INTERNAL_PROTOCOL};

const ESTIMATED_MB_PER_HIBERNATED_TAB: u64 = 85;
const ESTIMATED_CPU_PER_HIBERNATED_TAB: f32 = 1.8;

fn is_protected_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.is_empty()
        || trimmed
            .get(..INTERNAL_PROTOCOL.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(INTERNAL_PROTOCOL))
        || trimmed.eq_ignore_ascii_case("about:blank")
}

fn is_in_split_view(tab_id: &str, split_view: &SplitViewState) -> bool {
    split_view.enabled
        && (split_view.left_tab_id.as_deref() == Some(tab_id)
            || split_view.right_tab_id.as_deref() == Some(tab_id)
            || split_view
                .panes
                .iter()
                .any(|p| p.tab_id.as_deref() == Some(tab_id)))
}

/// Pure predicate determining whether a tab is eligible for automatic hibernation.
pub(crate) fn is_tab_eligible_for_hibernation(
    tab: &Tab,
    active_tab_id: Option<&str>,
    split_view: &SplitViewState,
    now_ms: u64,
    threshold_minutes: u32,
) -> bool {
    if threshold_minutes == 0 {
        return false;
    }
    if tab.is_hibernated || tab.is_pinned || tab.is_audible || tab.is_pip {
        return false;
    }
    if active_tab_id == Some(tab.id.as_str()) {
        return false;
    }
    if is_in_split_view(&tab.id, split_view) {
        return false;
    }
    if is_protected_url(&tab.url) {
        return false;
    }

    let threshold_ms = (threshold_minutes as u64) * 60 * 1000;
    now_ms.saturating_sub(tab.last_active_at) >= threshold_ms
}

/// Selects background tabs eligible for WebView2 `TrySuspend()`, respecting audio, pinned,
/// active/split panes, already-suspended state, `about:blank`, and `policy.try_suspend_delay_secs`.
#[cfg(test)]
pub(crate) fn select_tabs_to_suspend(
    tabs: &[Tab],
    now_ms: u64,
    active_ids: &[&str],
    policy: &EcoPolicy,
) -> Vec<String> {
    if !policy.throttle_background_tabs {
        return Vec::new();
    }
    let delay_ms = policy.try_suspend_delay_secs.saturating_mul(1000);
    tabs.iter()
        .filter(|t| {
            !t.is_hibernated
                && !t.is_suspended
                && !t.is_loading
                && !t.is_pinned
                && !t.is_audible
                && !t.is_pip
                && !active_ids.contains(&t.id.as_str())
                && !is_protected_url(&t.url)
                && now_ms.saturating_sub(t.last_active_at) >= delay_ms
        })
        .map(|t| t.id.clone())
        .collect()
}

/// Selects heaviest idle background tabs to hibernate/reclaim when total RAM exceeds `limit_mb`
/// (Opera GX+ RAM Limiter). Never selects active/split, pinned, audible, or internal tabs.
pub fn select_tabs_for_ram_limit(
    tabs: &[Tab],
    active_ids: &[&str],
    current_ram_mb: u64,
    limit_mb: u64,
) -> Vec<String> {
    if limit_mb == 0 || current_ram_mb <= limit_mb {
        return Vec::new();
    }
    let mut excess_mb = current_ram_mb.saturating_sub(limit_mb);
    let mut candidates: Vec<&Tab> = tabs
        .iter()
        .filter(|t| {
            !t.is_hibernated
                && !t.is_pinned
                && !t.is_audible
                && !t.is_pip
                && !active_ids.contains(&t.id.as_str())
                && !is_protected_url(&t.url)
        })
        .collect();

    // Heaviest memory consumers first; tie-break by least recently active.
    candidates.sort_by_key(|t| (std::cmp::Reverse(t.memory_kb), t.last_active_at));

    let mut selected = Vec::new();
    for tab in candidates {
        if excess_mb == 0 {
            break;
        }
        selected.push(tab.id.clone());
        let tab_mb = if tab.memory_kb > 0 {
            (tab.memory_kb / 1024).max(1)
        } else {
            ESTIMATED_MB_PER_HIBERNATED_TAB
        };
        excess_mb = excess_mb.saturating_sub(tab_mb);
    }
    selected
}

#[derive(Debug, Clone)]
pub struct HibernationEngine {
    policy: EcoPolicy,
}

impl HibernationEngine {
    pub fn new(policy: EcoPolicy) -> Self {
        Self { policy }
    }

    pub fn policy(&self) -> EcoPolicy {
        self.policy.clone()
    }

    pub fn set_eco_mode(&mut self, mode: EcoMode) -> EcoPolicy {
        self.policy = EcoPolicy::for_mode(mode);
        self.policy.clone()
    }

    pub fn update_policy(&mut self, next: EcoPolicy) -> EcoPolicy {
        self.policy = next;
        self.policy.clone()
    }

    /// Returns tab IDs eligible for hibernation at timestamp `now_ms`.
    pub fn find_tabs_to_hibernate(
        &self,
        tabs: &[Tab],
        active_tab_id: Option<&str>,
        split_view: &SplitViewState,
        now_ms: u64,
    ) -> Vec<String> {
        if self.policy.hibernate_after_minutes == 0 {
            return Vec::new();
        }
        tabs.iter()
            .filter(|t| {
                is_tab_eligible_for_hibernation(
                    t,
                    active_tab_id,
                    split_view,
                    now_ms,
                    self.policy.hibernate_after_minutes,
                )
            })
            .map(|t| t.id.clone())
            .collect()
    }

    /// Returns all inactive non-pinned, non-audible, non-split-pane tabs for manual hibernation.
    pub fn find_all_inactive_tabs(
        &self,
        tabs: &[Tab],
        active_tab_id: Option<&str>,
        split_view: &SplitViewState,
    ) -> Vec<String> {
        tabs.iter()
            .filter(|t| {
                !t.is_hibernated
                    && !t.is_pinned
                    && !t.is_audible
                    && !t.is_pip
                    && active_tab_id != Some(t.id.as_str())
                    && !is_in_split_view(&t.id, split_view)
                    && !is_protected_url(&t.url)
            })
            .map(|t| t.id.clone())
            .collect()
    }

    pub fn estimate_savings(
        &self,
        hibernated_tab_count: usize,
        blocked_requests: u64,
    ) -> (u64, f32) {
        let adblock_mem = ((blocked_requests as f64) * 0.12).round().min(250.0) as u64;
        let adblock_cpu = ((blocked_requests as f32) * 0.015).min(12.0);
        let mem = (hibernated_tab_count as u64) * ESTIMATED_MB_PER_HIBERNATED_TAB + adblock_mem;
        let cpu =
            ((hibernated_tab_count as f32) * ESTIMATED_CPU_PER_HIBERNATED_TAB + adblock_cpu) * 10.0;
        (mem, cpu.round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tab(id: &str, url: &str, last_active_at: u64) -> Tab {
        Tab {
            id: id.into(),
            url: url.into(),
            title: "Test".into(),
            favicon: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            is_pinned: false,
            is_muted: false,
            is_audible: false,
            is_hibernated: false,
            group_id: None,
            workspace_id: "ws-default".into(),
            memory_kb: 100_000,
            cpu_percent: 2.0,
            last_active_at,
            is_private: false,
            zoom_factor: 1.0,
            scroll_y: None,
            blocked_count: None,
            parent_tab_id: None,
            island_id: None,
            is_suspended: false,
            media_paused: false,
            is_pip: false,
            thumbnail_url: None,
            pin_tier: "none".into(),
            essential_container_id: None,
            folder_id: None,
            last_touched_at: 0,
        }
    }

    #[test]
    fn hibernates_idle_background_tabs_only() {
        let now = 1_000_000;
        let idle = sample_tab("t1", "https://example.com", now - 10 * 60 * 1000);
        let active = sample_tab("t2", "https://rust-lang.org", now - 10 * 60 * 1000);
        let mut pinned = sample_tab("t3", "https://github.com", now - 10 * 60 * 1000);
        pinned.is_pinned = true;
        let mut audible = sample_tab("t4", "https://youtube.com", now - 10 * 60 * 1000);
        audible.is_audible = true;
        let internal = sample_tab("t5", "aether://newtab", now - 10 * 60 * 1000);
        let blank = sample_tab("t6", "about:blank", now - 10 * 60 * 1000);

        let split = SplitViewState::default();
        assert!(is_tab_eligible_for_hibernation(
            &idle,
            Some("t2"),
            &split,
            now,
            5
        ));
        assert!(!is_tab_eligible_for_hibernation(
            &active,
            Some("t2"),
            &split,
            now,
            5
        ));
        assert!(!is_tab_eligible_for_hibernation(
            &pinned,
            Some("t2"),
            &split,
            now,
            5
        ));
        assert!(!is_tab_eligible_for_hibernation(
            &audible,
            Some("t2"),
            &split,
            now,
            5
        ));
        assert!(!is_tab_eligible_for_hibernation(
            &internal,
            Some("t2"),
            &split,
            now,
            5
        ));
        assert!(!is_tab_eligible_for_hibernation(
            &blank,
            Some("t2"),
            &split,
            now,
            5
        ));

        let engine = HibernationEngine::new(EcoPolicy::for_mode(EcoMode::Eco));
        let inactive = engine.find_all_inactive_tabs(&[idle, blank], Some("t2"), &split);
        assert_eq!(inactive, vec!["t1".to_string()]);
    }

    #[test]
    fn respects_split_view_and_eco_presets() {
        let now = 1_000_000;
        let tab = sample_tab("t-right", "https://example.com", now - 10 * 60 * 1000);
        let split = SplitViewState {
            enabled: true,
            left_tab_id: Some("t-left".into()),
            right_tab_id: Some("t-right".into()),
            active_pane: "left".into(),
            ratio: 0.5,
            ..Default::default()
        };
        assert!(!is_tab_eligible_for_hibernation(
            &tab,
            Some("t-left"),
            &split,
            now,
            2
        ));

        let mut engine = HibernationEngine::new(EcoPolicy::for_mode(EcoMode::Performance));
        assert_eq!(engine.policy().hibernate_after_minutes, 0);
        assert!(!engine.policy().reduce_motion);
        assert!(engine.policy().hardware_acceleration);
        assert_eq!(engine.policy().try_suspend_delay_secs, 0);

        engine.set_eco_mode(EcoMode::Balanced);
        assert!(!engine.policy().reduce_motion);
        assert!(engine.policy().hardware_acceleration);
        assert_eq!(engine.policy().try_suspend_delay_secs, 30);

        engine.set_eco_mode(EcoMode::Eco);
        assert!(!engine.policy().reduce_motion);
        assert!(engine.policy().hardware_acceleration);
        assert_eq!(engine.policy().try_suspend_delay_secs, 10);

        engine.set_eco_mode(EcoMode::UltraEco);
        assert_eq!(engine.policy().hibernate_after_minutes, 2);
        assert_eq!(engine.policy().background_frame_rate, 1);
        assert!(engine.policy().reduce_motion);
        assert!(engine.policy().hardware_acceleration);
        assert_eq!(engine.policy().try_suspend_delay_secs, 5);
    }

    #[test]
    fn select_tabs_to_suspend_respects_delay_audio_pinned_and_suspended() {
        let now = 100_000;
        let eco = EcoPolicy::for_mode(EcoMode::Eco); // try_suspend_delay_secs = 10

        let old_bg = sample_tab("bg-old", "https://a.com", now - 15_000);
        let fresh_bg = sample_tab("bg-fresh", "https://b.com", now - 3_000);
        let mut audible = sample_tab("bg-aud", "https://c.com", now - 20_000);
        audible.is_audible = true;
        let mut pinned = sample_tab("bg-pin", "https://d.com", now - 20_000);
        pinned.is_pinned = true;
        let mut already = sample_tab("bg-susp", "https://e.com", now - 20_000);
        already.is_suspended = true;
        let mut loading = sample_tab("bg-load", "https://g.com", now - 20_000);
        loading.is_loading = true;
        let active = sample_tab("active", "https://f.com", now - 20_000);

        let tabs = vec![old_bg, fresh_bg, audible, pinned, already, loading, active];
        let to_suspend = select_tabs_to_suspend(&tabs, now, &["active"], &eco);
        assert_eq!(to_suspend, vec!["bg-old".to_string()]);

        assert!(is_protected_url("AETHER://settings"));
        assert!(is_protected_url("About:Blank"));
        assert!(is_protected_url("  about:blank  "));
        assert!(!is_protected_url("https://example.com"));

        let perf = EcoPolicy::for_mode(EcoMode::Performance);
        assert!(select_tabs_to_suspend(&tabs, now, &["active"], &perf).is_empty());
    }

    #[test]
    fn select_tabs_for_ram_limit_picks_heaviest_background_tabs() {
        let mut t1 = sample_tab("t1", "https://light.com", 1000);
        t1.memory_kb = 100 * 1024;
        let mut t2 = sample_tab("t2", "https://heavy.com", 2000);
        t2.memory_kb = 400 * 1024;
        let mut t3 = sample_tab("t3", "https://medium.com", 1500);
        t3.memory_kb = 250 * 1024;
        let mut active = sample_tab("active", "https://active.com", 3000);
        active.memory_kb = 900 * 1024;

        let tabs = vec![t1, t2, t3, active];
        // Excess is 500 MB -> should pick t2 (400 MB) then t3 (250 MB) = 650 MB reclaimed
        let picked = select_tabs_for_ram_limit(&tabs, &["active"], 1500, 1000);
        assert_eq!(picked, vec!["t2".to_string(), "t3".to_string()]);

        // Under limit -> nothing selected
        assert!(select_tabs_for_ram_limit(&tabs, &["active"], 900, 1000).is_empty());

        // Tabs with measured small memory (< 85 MB) use measured MB instead of 85 MB floor
        let mut small1 = sample_tab("s1", "https://s1.example", 1000);
        small1.memory_kb = 20 * 1024;
        let mut small2 = sample_tab("s2", "https://s2.example", 2000);
        small2.memory_kb = 20 * 1024;
        let mut small3 = sample_tab("s3", "https://s3.example", 3000);
        small3.memory_kb = 20 * 1024;
        let small_picked = select_tabs_for_ram_limit(&[small1, small2, small3], &[], 150, 100);
        assert_eq!(small_picked.len(), 3);
    }

    #[test]
    fn pip_tabs_are_never_suspended_or_hibernated() {
        let now = 10_000_000;
        let eco = EcoPolicy::for_mode(EcoMode::Eco);
        let split = SplitViewState::default();
        let engine = HibernationEngine::new(eco.clone());

        let mut pip_tab = sample_tab(
            "pip-tab",
            "https://video.example/watch",
            now - 60 * 60 * 1000,
        );
        pip_tab.is_pip = true;
        pip_tab.memory_kb = 800 * 1024;
        let bg_tab = sample_tab("bg-tab", "https://article.example", now - 60 * 60 * 1000);

        assert!(!is_tab_eligible_for_hibernation(
            &pip_tab,
            Some("active"),
            &split,
            now,
            5
        ));
        assert!(
            engine.find_tabs_to_hibernate(
                &[pip_tab.clone(), bg_tab.clone()],
                Some("active"),
                &split,
                now
            ) == vec!["bg-tab".to_string()]
        );
        assert!(
            engine.find_all_inactive_tabs(
                &[pip_tab.clone(), bg_tab.clone()],
                Some("active"),
                &split
            ) == vec!["bg-tab".to_string()]
        );
        assert!(
            select_tabs_to_suspend(&[pip_tab.clone(), bg_tab.clone()], now, &["active"], &eco)
                == vec!["bg-tab".to_string()]
        );
        assert!(
            select_tabs_for_ram_limit(&[pip_tab, bg_tab], &["active"], 2000, 1000)
                == vec!["bg-tab".to_string()]
        );
    }
}
