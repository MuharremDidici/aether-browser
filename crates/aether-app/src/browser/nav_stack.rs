//! Per-tab back/forward navigation stack and chrome theme transition guard.

use aether_core::models::HistoryEntry;

#[derive(Debug, Clone, Default)]
pub(crate) struct TabNavStack {
    pub(super) entries: Vec<HistoryEntry>,
    pub(super) cursor: Option<usize>,
    pub(super) next_seq: usize,
}

impl TabNavStack {
    pub(crate) fn record_navigation(
        &mut self,
        tab_id: &str,
        url: String,
        title: String,
        workspace_id: Option<String>,
        timestamp: u64,
    ) {
        if url.is_empty() || url.eq_ignore_ascii_case("about:blank") {
            return;
        }
        if let Some(cur) = self.cursor {
            if self.entries.get(cur).map(|e| e.url.as_str()) == Some(url.as_str()) {
                return;
            }
            if cur > 0 && self.entries.get(cur - 1).map(|e| e.url.as_str()) == Some(url.as_str()) {
                self.cursor = Some(cur - 1);
                return;
            }
            if self.entries.get(cur + 1).map(|e| e.url.as_str()) == Some(url.as_str()) {
                self.cursor = Some(cur + 1);
                return;
            }
            self.entries.truncate(cur + 1);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.push(HistoryEntry {
            id: format!("nav-{tab_id}-{seq}"),
            url: url.clone(),
            title: if title.is_empty() { url } else { title },
            favicon: None,
            visit_count: 1,
            last_visited_at: timestamp,
            workspace_id,
        });
        if self.entries.len() > 30 {
            let excess = self.entries.len() - 30;
            self.entries.drain(0..excess);
        }
        self.cursor = self.entries.len().checked_sub(1);
    }

    pub(crate) fn step_back(&mut self) {
        if let Some(cur) = self.cursor {
            if cur > 0 {
                self.cursor = Some(cur - 1);
            }
        }
    }

    pub(crate) fn step_forward(&mut self) {
        if let Some(cur) = self.cursor {
            if cur + 1 < self.entries.len() {
                self.cursor = Some(cur + 1);
            }
        }
    }

    pub(crate) fn step_back_url(&mut self) -> Option<String> {
        let cur = self.cursor?;
        if cur > 0 {
            self.cursor = Some(cur - 1);
            self.entries.get(cur - 1).map(|e| e.url.clone())
        } else {
            None
        }
    }

    pub(crate) fn step_forward_url(&mut self) -> Option<String> {
        let cur = self.cursor?;
        if cur + 1 < self.entries.len() {
            self.cursor = Some(cur + 1);
            self.entries.get(cur + 1).map(|e| e.url.clone())
        } else {
            None
        }
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.cursor.is_some_and(|cur| cur > 0)
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.cursor.is_some_and(|cur| cur + 1 < self.entries.len())
    }

    pub(crate) fn current_url(&self) -> Option<&str> {
        self.cursor
            .and_then(|cur| self.entries.get(cur))
            .map(|e| e.url.as_str())
    }

    pub(crate) fn update_current_meta(
        &mut self,
        url: &str,
        title: Option<&str>,
        favicon: Option<&str>,
    ) {
        let Some(cur) = self.cursor else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(cur) {
            if entry.url == url {
                if let Some(t) = title {
                    if !t.is_empty() {
                        entry.title = t.to_string();
                    }
                }
                if let Some(fav) = favicon {
                    if !fav.is_empty() {
                        entry.favicon = Some(fav.to_string());
                    }
                }
            }
        }
    }

    pub(crate) fn entries_for_dir(&self, dir: &str) -> Vec<HistoryEntry> {
        let Some(cur) = self.cursor else {
            return Vec::new();
        };
        if dir.eq_ignore_ascii_case("forward") {
            let start = cur + 1;
            if start >= self.entries.len() {
                return Vec::new();
            }
            self.entries[start..].iter().take(15).cloned().collect()
        } else {
            self.entries[..cur].iter().rev().take(15).cloned().collect()
        }
    }
}

pub(crate) fn check_chrome_theme_transition(
    last_applied: &mut String,
    next_effective: &str,
) -> Option<String> {
    if next_effective != last_applied.as_str() {
        *last_applied = next_effective.to_string();
        Some(next_effective.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::TabNavStack;

    #[test]
    fn tab_nav_stack_tracks_back_forward_and_truncates_on_branch() {
        let mut stack = TabNavStack::default();
        stack.record_navigation("t1", "about:blank".into(), "".into(), None, 1);
        assert!(stack.entries_for_dir("back").is_empty());
        assert!(stack.entries_for_dir("forward").is_empty());

        stack.record_navigation("t1", "https://a.example".into(), "A".into(), None, 10);
        stack.record_navigation("t1", "https://b.example".into(), "B".into(), None, 20);
        stack.record_navigation("t1", "https://c.example".into(), "C".into(), None, 30);

        let back = stack.entries_for_dir("back");
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].url, "https://b.example");
        assert_eq!(back[1].url, "https://a.example");
        assert!(stack.entries_for_dir("forward").is_empty());

        stack.step_back();
        stack.update_current_meta("https://b.example", Some("B Updated"), Some("fav-b"));
        let back_after = stack.entries_for_dir("back");
        let fwd_after = stack.entries_for_dir("forward");
        assert_eq!(back_after.len(), 1);
        assert_eq!(back_after[0].url, "https://a.example");
        assert_eq!(fwd_after.len(), 1);
        assert_eq!(fwd_after[0].url, "https://c.example");

        stack.record_navigation("t1", "https://d.example".into(), "D".into(), None, 40);
        assert!(stack.entries_for_dir("forward").is_empty());
        let back_final = stack.entries_for_dir("back");
        assert_eq!(back_final.len(), 2);
        assert_eq!(back_final[0].url, "https://b.example");
        assert_eq!(back_final[0].title, "B Updated");
        assert_eq!(back_final[0].favicon.as_deref(), Some("fav-b"));
        assert_eq!(back_final[1].url, "https://a.example");
    }
}
