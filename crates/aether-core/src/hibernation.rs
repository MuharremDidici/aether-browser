use crate::models::{EcoMode, EcoPolicy, SplitViewState, Tab, INTERNAL_PROTOCOL};

const ESTIMATED_MB_PER_HIBERNATED_TAB: u64 = 85;
const ESTIMATED_CPU_PER_HIBERNATED_TAB: f32 = 1.8;

/// Pure predicate determining whether a tab is eligible for automatic hibernation.
pub fn is_tab_eligible_for_hibernation(
    tab: &Tab,
    active_tab_id: Option<&str>,
    split_view: &SplitViewState,
    now_ms: u64,
    threshold_minutes: u32,
) -> bool {
    if threshold_minutes == 0 {
        return false;
    }
    if tab.is_hibernated || tab.is_pinned || tab.is_audible {
        return false;
    }
    if active_tab_id == Some(tab.id.as_str()) {
        return false;
    }
    if split_view.enabled
        && (split_view.left_tab_id.as_deref() == Some(tab.id.as_str())
            || split_view.right_tab_id.as_deref() == Some(tab.id.as_str()))
    {
        return false;
    }
    if tab.url.is_empty()
        || tab.url.starts_with(INTERNAL_PROTOCOL)
        || tab.url == "about:blank"
    {
        return false;
    }

    let threshold_ms = (threshold_minutes as u64) * 60 * 1000;
    now_ms.saturating_sub(tab.last_active_at) >= threshold_ms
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
                    && active_tab_id != Some(t.id.as_str())
                    && !(split_view.enabled
                        && (split_view.left_tab_id.as_deref() == Some(t.id.as_str())
                            || split_view.right_tab_id.as_deref() == Some(t.id.as_str())))
                    && !t.url.is_empty()
                    && !t.url.starts_with(INTERNAL_PROTOCOL)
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
        let cpu = ((hibernated_tab_count as f32) * ESTIMATED_CPU_PER_HIBERNATED_TAB + adblock_cpu)
            * 10.0;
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

        let split = SplitViewState::default();
        assert!(is_tab_eligible_for_hibernation(&idle, Some("t2"), &split, now, 5));
        assert!(!is_tab_eligible_for_hibernation(&active, Some("t2"), &split, now, 5));
        assert!(!is_tab_eligible_for_hibernation(&pinned, Some("t2"), &split, now, 5));
        assert!(!is_tab_eligible_for_hibernation(&audible, Some("t2"), &split, now, 5));
        assert!(!is_tab_eligible_for_hibernation(&internal, Some("t2"), &split, now, 5));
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
        };
        assert!(!is_tab_eligible_for_hibernation(&tab, Some("t-left"), &split, now, 2));

        let mut engine = HibernationEngine::new(EcoPolicy::for_mode(EcoMode::Performance));
        assert_eq!(engine.policy().hibernate_after_minutes, 0);
        engine.set_eco_mode(EcoMode::UltraEco);
        assert_eq!(engine.policy().hibernate_after_minutes, 2);
        assert_eq!(engine.policy().background_frame_rate, 1);
    }
}
