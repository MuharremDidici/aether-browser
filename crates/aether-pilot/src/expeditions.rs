use crate::checkpoints::ActionKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use url::Url;
use uuid::Uuid;

/// Lifecycle state of an isolated background [`Expedition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExpeditionStatus {
    /// Created and ready to start.
    Pending,
    /// Actively executing steps within its step budget.
    Running,
    /// Paused awaiting Tier-3 HITL checkpoint approval.
    PausedForCheckpoint,
    /// Finished successfully.
    Completed,
    /// Halted because `steps_used` reached `max_steps`.
    BudgetExhausted,
    /// Cancelled by the user or posture downgrade.
    Cancelled,
}

/// Recorded step inside an [`Expedition`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpeditionStep {
    /// 1-based step counter.
    pub step_index: u32,
    /// Action performed.
    pub action: ActionKind,
    /// Target URL visited or acted upon.
    pub target_url: String,
    /// Short human-readable summary.
    pub summary: String,
    /// Unix timestamp in seconds.
    pub timestamp_unix: u64,
}

/// Isolated background agent task running inside a `ws-pilot-<id>` container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    /// Unique expedition identifier.
    pub id: String,
    /// Isolated container ID (`ws-pilot-<id>`).
    pub container_id: String,
    /// User goal prompt.
    pub goal: String,
    /// Hard maximum step budget.
    pub max_steps: u32,
    /// Number of steps consumed so far.
    pub steps_used: u32,
    /// Current lifecycle state.
    pub status: ExpeditionStatus,
    /// Distinct origins visited during this expedition.
    pub visited_origins: Vec<String>,
    /// Chronological execution log.
    pub steps: Vec<ExpeditionStep>,
}

/// Errors produced by [`ExpeditionManager`] and [`WorkCanvasBuilder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpeditionError {
    /// Requested expedition ID does not exist.
    NotFound(String),
    /// Invalid configuration (e.g. zero step budget or empty goal).
    InvalidSpec(String),
    /// Operation cannot proceed in the expedition's current state.
    InvalidState(ExpeditionStatus),
    /// Step budget has been exhausted.
    BudgetExhausted {
        /// Expedition ID.
        id: String,
        /// Configured budget cap.
        max_steps: u32,
    },
}

impl fmt::Display for ExpeditionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "expedition not found: {id}"),
            Self::InvalidSpec(msg) => write!(f, "invalid expedition spec: {msg}"),
            Self::InvalidState(st) => write!(f, "invalid expedition state: {st:?}"),
            Self::BudgetExhausted { id, max_steps } => {
                write!(f, "expedition {id} exhausted step budget ({max_steps})")
            }
        }
    }
}

impl std::error::Error for ExpeditionError {}

/// Manages step-budgeted background expeditions in isolated `ws-pilot-*` containers.
#[derive(Debug, Default)]
pub struct ExpeditionManager {
    expeditions: HashMap<String, Expedition>,
}

impl ExpeditionManager {
    /// Creates an empty expedition manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a new expedition with a strict `max_steps` budget and isolated `ws-pilot-<id>` container.
    pub fn start_expedition(
        &mut self,
        goal: &str,
        max_steps: u32,
    ) -> Result<Expedition, ExpeditionError> {
        const MAX_EXPEDITIONS: usize = 64;
        const MAX_EXPEDITION_STEPS: u32 = 100;
        if self.expeditions.len() >= MAX_EXPEDITIONS {
            return Err(ExpeditionError::InvalidSpec(format!(
                "maximum of {MAX_EXPEDITIONS} expeditions reached"
            )));
        }
        if goal.trim().is_empty() {
            return Err(ExpeditionError::InvalidSpec(
                "expedition goal cannot be empty".to_string(),
            ));
        }
        if max_steps == 0 || max_steps > MAX_EXPEDITION_STEPS {
            return Err(ExpeditionError::InvalidSpec(format!(
                "expedition max_steps must be between 1 and {MAX_EXPEDITION_STEPS}"
            )));
        }
        let id = Uuid::new_v4().to_string();
        let exp = Expedition {
            container_id: format!("ws-pilot-{id}"),
            id: id.clone(),
            goal: goal.trim().to_string(),
            max_steps,
            steps_used: 0,
            status: ExpeditionStatus::Running,
            visited_origins: Vec::new(),
            steps: Vec::new(),
        };
        self.expeditions.insert(id, exp.clone());
        Ok(exp)
    }

    /// Records one step against the expedition's budget, transitioning to `BudgetExhausted` at the cap.
    pub fn record_step(
        &mut self,
        id: &str,
        action: ActionKind,
        target_url: &str,
        summary: &str,
        timestamp_unix: u64,
    ) -> Result<ExpeditionStatus, ExpeditionError> {
        let exp = self
            .expeditions
            .get_mut(id)
            .ok_or_else(|| ExpeditionError::NotFound(id.to_string()))?;

        if exp.status == ExpeditionStatus::BudgetExhausted {
            return Err(ExpeditionError::BudgetExhausted {
                id: exp.id.clone(),
                max_steps: exp.max_steps,
            });
        }
        if exp.status != ExpeditionStatus::Running {
            return Err(ExpeditionError::InvalidState(exp.status));
        }
        if exp.steps_used >= exp.max_steps {
            exp.status = ExpeditionStatus::BudgetExhausted;
            return Err(ExpeditionError::BudgetExhausted {
                id: exp.id.clone(),
                max_steps: exp.max_steps,
            });
        }

        exp.steps_used += 1;
        if let Ok(parsed) = Url::parse(target_url) {
            if parsed.origin().is_tuple() {
                let origin = parsed.origin().ascii_serialization();
                if !exp.visited_origins.contains(&origin) {
                    exp.visited_origins.push(origin);
                }
            }
        }
        exp.steps.push(ExpeditionStep {
            step_index: exp.steps_used,
            action,
            target_url: target_url.to_string(),
            summary: summary.to_string(),
            timestamp_unix,
        });

        if exp.steps_used >= exp.max_steps {
            exp.status = ExpeditionStatus::BudgetExhausted;
        }
        Ok(exp.status)
    }

    /// Marks an expedition completed.
    pub fn complete(&mut self, id: &str) -> Result<(), ExpeditionError> {
        let exp = self
            .expeditions
            .get_mut(id)
            .ok_or_else(|| ExpeditionError::NotFound(id.to_string()))?;
        if matches!(
            exp.status,
            ExpeditionStatus::Cancelled | ExpeditionStatus::Completed
        ) {
            return Err(ExpeditionError::InvalidState(exp.status));
        }
        exp.status = ExpeditionStatus::Completed;
        Ok(())
    }

    /// Cancels an active expedition; refuses to overwrite terminal states.
    pub fn cancel(&mut self, id: &str) -> Result<(), ExpeditionError> {
        let exp = self
            .expeditions
            .get_mut(id)
            .ok_or_else(|| ExpeditionError::NotFound(id.to_string()))?;
        if matches!(
            exp.status,
            ExpeditionStatus::Completed
                | ExpeditionStatus::BudgetExhausted
                | ExpeditionStatus::Cancelled
        ) {
            return Err(ExpeditionError::InvalidState(exp.status));
        }
        exp.status = ExpeditionStatus::Cancelled;
        Ok(())
    }

    /// Cancels all active expeditions (e.g. when downgrading posture to `Pure`).
    pub fn cancel_all(&mut self) {
        for exp in self.expeditions.values_mut() {
            if matches!(
                exp.status,
                ExpeditionStatus::Pending
                    | ExpeditionStatus::Running
                    | ExpeditionStatus::PausedForCheckpoint
            ) {
                exp.status = ExpeditionStatus::Cancelled;
            }
        }
    }

    /// Returns a snapshot of expedition `id`.
    pub fn get(&self, id: &str) -> Option<&Expedition> {
        self.expeditions.get(id)
    }

    /// Lists all tracked expeditions in deterministic ID order.
    pub fn list(&self) -> Vec<&Expedition> {
        let mut items: Vec<&Expedition> = self.expeditions.values().collect();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
    }

    /// Returns the number of active (`Pending`, `Running`, or `PausedForCheckpoint`) expeditions.
    pub fn active_count(&self) -> usize {
        self.expeditions
            .values()
            .filter(|exp| {
                matches!(
                    exp.status,
                    ExpeditionStatus::Pending
                        | ExpeditionStatus::Running
                        | ExpeditionStatus::PausedForCheckpoint
                )
            })
            .count()
    }
}

/// Clickable source citation chip attached to a [`WorkCanvas`] cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCitation {
    /// Source tab ID.
    pub tab_id: String,
    /// Source page URL.
    pub url: String,
    /// Human-readable page title.
    pub title: String,
    /// Short quoted excerpt supporting the cell value.
    pub excerpt: String,
}

/// Single comparison cell with zero or more verifiable source citations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparisonCell {
    /// Synthesized cell value.
    pub value: String,
    /// Supporting tab citations.
    pub citations: Vec<SourceCitation>,
}

/// One row (comparison criterion) inside a [`WorkCanvas`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparisonRow {
    /// Comparison attribute/criterion label (e.g. `"Idle RAM"`, `"License"`).
    pub criterion: String,
    /// Optional verified direct URL for the row's item/product.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Cell values matching `WorkCanvas.columns` order.
    pub cells: Vec<ComparisonCell>,
}

/// Multi-tab comparison matrix rendered inside `aether://work`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkCanvas {
    /// Matrix title.
    pub title: String,
    /// Column headers (e.g. compared products/papers/tabs).
    pub columns: Vec<String>,
    /// Comparison rows.
    pub rows: Vec<ComparisonRow>,
}

fn escape_md_table_cell(raw: &str) -> String {
    raw.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .replace('|', "\\|")
}

fn escape_md_link_text(raw: &str) -> String {
    escape_md_table_cell(raw)
        .replace(']', "\\]")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

fn escape_md_link_url(raw: &str) -> String {
    raw.replace("\r\n", "")
        .replace(['\r', '\n'], "")
        .replace('|', "%7C")
        .replace(']', "%5D")
        .replace('(', "%28")
        .replace(')', "%29")
}

fn is_safe_markdown_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    matches!(
        Url::parse(trimmed),
        Ok(u) if (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some()
    )
}

impl WorkCanvas {
    /// Renders the comparison matrix as GitHub-Flavored Markdown with clickable citation chips.
    pub fn to_markdown(&self) -> String {
        let clean_title = self.title.replace("\r\n", " ").replace(['\r', '\n'], " ");
        let mut out = format!("# {clean_title}\n\n");
        out.push_str("| Criterion |");
        for col in &self.columns {
            out.push(' ');
            out.push_str(&escape_md_table_cell(col));
            out.push_str(" |");
        }
        out.push('\n');

        out.push_str("| :--- |");
        for _ in &self.columns {
            out.push_str(" :--- |");
        }
        out.push('\n');

        for row in &self.rows {
            out.push_str("| ");
            if let Some(url) = row.url.as_deref().filter(|u| is_safe_markdown_url(u)) {
                out.push_str(&format!(
                    "[{}]({})",
                    escape_md_link_text(&row.criterion),
                    escape_md_link_url(url)
                ));
            } else {
                out.push_str(&escape_md_table_cell(&row.criterion));
            }
            out.push_str(" |");
            for cell in &row.cells {
                out.push(' ');
                out.push_str(&escape_md_table_cell(&cell.value));
                for citation in &cell.citations {
                    if row.url.as_deref() == Some(citation.url.as_str()) {
                        continue;
                    }
                    if is_safe_markdown_url(&citation.url) {
                        out.push_str(&format!(
                            " [{}]({})",
                            escape_md_link_text(&citation.title),
                            escape_md_link_url(&citation.url)
                        ));
                    } else {
                        out.push_str(&format!(" {}", escape_md_table_cell(&citation.title)));
                    }
                }
                out.push_str(" |");
            }
            out.push('\n');
        }
        out
    }
}

/// Builder validating column alignment for [`WorkCanvas`] matrices.
#[derive(Debug, Clone)]
pub struct WorkCanvasBuilder {
    title: String,
    columns: Vec<String>,
    rows: Vec<ComparisonRow>,
}

impl WorkCanvasBuilder {
    /// Starts a new comparison matrix with `title`.
    pub fn new(title: impl Into<String>) -> Result<Self, ExpeditionError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(ExpeditionError::InvalidSpec(
                "work canvas title cannot be empty".to_string(),
            ));
        }
        Ok(Self {
            title,
            columns: Vec::new(),
            rows: Vec::new(),
        })
    }

    /// Appends a comparison column header.
    pub fn add_column(&mut self, name: impl Into<String>) -> Result<&mut Self, ExpeditionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ExpeditionError::InvalidSpec(
                "column name cannot be empty".to_string(),
            ));
        }
        self.columns.push(name);
        Ok(self)
    }

    /// Appends a row whose cell count must equal the declared column count, with an optional
    /// verified item/product URL.
    pub fn add_row_with_url(
        &mut self,
        criterion: impl Into<String>,
        url: Option<String>,
        cells: Vec<ComparisonCell>,
    ) -> Result<&mut Self, ExpeditionError> {
        if self.columns.is_empty() {
            return Err(ExpeditionError::InvalidSpec(
                "declare columns before adding rows".to_string(),
            ));
        }
        if cells.len() != self.columns.len() {
            return Err(ExpeditionError::InvalidSpec(format!(
                "row cell count ({}) does not match column count ({})",
                cells.len(),
                self.columns.len()
            )));
        }
        let cleaned_url = url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        self.rows.push(ComparisonRow {
            criterion: criterion.into(),
            url: cleaned_url,
            cells,
        });
        Ok(self)
    }

    /// Appends a row whose cell count must equal the declared column count.
    pub fn add_row(
        &mut self,
        criterion: impl Into<String>,
        cells: Vec<ComparisonCell>,
    ) -> Result<&mut Self, ExpeditionError> {
        self.add_row_with_url(criterion, None, cells)
    }

    /// Finalizes the [`WorkCanvas`].
    pub fn build(self) -> Result<WorkCanvas, ExpeditionError> {
        if self.columns.is_empty() {
            return Err(ExpeditionError::InvalidSpec(
                "work canvas requires at least one column".to_string(),
            ));
        }
        Ok(WorkCanvas {
            title: self.title,
            columns: self.columns,
            rows: self.rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expedition_manager_supports_prefix_get_list_and_cancel_all() {
        let mut mgr = ExpeditionManager::new();
        let e1 = mgr.start_expedition("First goal", 4).unwrap();
        let e2 = mgr.start_expedition("Second goal", 6).unwrap();

        assert!(e1.container_id.starts_with("ws-pilot-"));
        assert!(e2.container_id.starts_with("ws-pilot-"));
        assert_eq!(mgr.get(&e1.id).unwrap().goal, "First goal");
        assert!(mgr.get("missing-id").is_none());

        let listed = mgr.list();
        assert_eq!(listed.len(), 2);
        assert!(listed[0].id <= listed[1].id);
        assert_eq!(mgr.active_count(), 2);

        mgr.complete(&e1.id).unwrap();
        assert_eq!(mgr.active_count(), 1);

        mgr.cancel_all();
        assert_eq!(mgr.active_count(), 0);
        assert_eq!(mgr.get(&e1.id).unwrap().status, ExpeditionStatus::Completed);
        assert_eq!(mgr.get(&e2.id).unwrap().status, ExpeditionStatus::Cancelled);
    }

    #[test]
    fn work_canvas_to_markdown_escapes_link_injection_characters() {
        let mut builder = WorkCanvasBuilder::new("Security Test").unwrap();
        builder.add_column("Source").unwrap();
        builder
            .add_row(
                "Citation",
                vec![ComparisonCell {
                    value: "Check".to_string(),
                    citations: vec![SourceCitation {
                        tab_id: "tab-1".to_string(),
                        url: "https://example.com/wiki/Foo_(bar)]baz".to_string(),
                        title: "Title](https://evil.test/x)".to_string(),
                        excerpt: "ok".to_string(),
                    }],
                }],
            )
            .unwrap();
        let md = builder.build().unwrap().to_markdown();
        assert!(md.contains(
            r"[Title\]\(https://evil.test/x\)](https://example.com/wiki/Foo_%28bar%29%5Dbaz)"
        ));
        assert!(!md.contains("](https://evil.test/x)"));
    }

    #[test]
    fn work_canvas_row_url_renders_escaped_markdown_link_without_duplicating_citation() {
        let mut builder = WorkCanvasBuilder::new("Products").unwrap();
        builder.add_column("Price").unwrap();
        let product_url = "https://shop.example/item_(1)]a";
        let listing_url = "https://shop.example/list";
        builder
            .add_row_with_url(
                "Widget](evil)",
                Some(product_url.to_string()),
                vec![ComparisonCell {
                    value: "199 TL".to_string(),
                    citations: vec![
                        SourceCitation {
                            tab_id: "tab-1".to_string(),
                            url: product_url.to_string(),
                            title: "Widget".to_string(),
                            excerpt: "199 TL".to_string(),
                        },
                        SourceCitation {
                            tab_id: "tab-1".to_string(),
                            url: listing_url.to_string(),
                            title: "Listing".to_string(),
                            excerpt: "".to_string(),
                        },
                    ],
                }],
            )
            .unwrap();
        let md = builder.build().unwrap().to_markdown();
        assert!(md.contains("[Widget\\]\\(evil\\)](https://shop.example/item_%281%29%5Da)"));
        // The duplicate citation matching row.url is omitted, while distinct citations remain.
        assert_eq!(
            md.matches("https://shop.example/item_%281%29%5Da").count(),
            1
        );
        assert!(md.contains("[Listing](https://shop.example/list)"));
    }

    #[test]
    fn cancel_rejects_terminal_states_and_markdown_escapes_pipes_and_newlines() {
        let mut mgr = ExpeditionManager::new();
        let e1 = mgr.start_expedition("Finish me", 2).unwrap();
        mgr.complete(&e1.id).unwrap();
        assert_eq!(
            mgr.cancel(&e1.id),
            Err(ExpeditionError::InvalidState(ExpeditionStatus::Completed))
        );
        let e2 = mgr.start_expedition("Exhaust me", 1).unwrap();
        mgr.record_step(
            &e2.id,
            ActionKind::ReadDom,
            "https://example.com",
            "step",
            1,
        )
        .unwrap();
        assert_eq!(
            mgr.cancel(&e2.id),
            Err(ExpeditionError::InvalidState(
                ExpeditionStatus::BudgetExhausted
            ))
        );

        let mut builder = WorkCanvasBuilder::new("Line1\nLine2").unwrap();
        builder.add_column("A | B\nC").unwrap();
        builder
            .add_row(
                "Row | 1\r\nNext",
                vec![ComparisonCell {
                    value: "v1 | v2\nv3".into(),
                    citations: vec![],
                }],
            )
            .unwrap();
        let md = builder.build().unwrap().to_markdown();
        assert!(md.starts_with("# Line1 Line2\n\n"));
        assert!(md.contains("| Criterion | A \\| B C |"));
        assert!(md.contains("| Row \\| 1 Next | v1 \\| v2 v3 |"));
    }

    #[test]
    fn work_canvas_to_markdown_rejects_non_http_url_schemes() {
        let mut builder = WorkCanvasBuilder::new("Scheme Guard").unwrap();
        builder.add_column("Col").unwrap();
        builder
            .add_row_with_url(
                "Bad Row",
                Some("javascript:alert(1)".to_string()),
                vec![ComparisonCell {
                    value: "v".into(),
                    citations: vec![SourceCitation {
                        tab_id: "t1".into(),
                        url: "data:text/html,<script>1</script>".into(),
                        title: "Unsafe".into(),
                        excerpt: "".into(),
                    }],
                }],
            )
            .unwrap();
        let md = builder.build().unwrap().to_markdown();
        assert!(!md.contains("javascript:"));
        assert!(!md.contains("data:text/html"));
        assert!(md.contains("| Bad Row | v Unsafe |"));
    }
}
