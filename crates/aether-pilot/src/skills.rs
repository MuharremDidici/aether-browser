//! Declarative Pilot skills registry, strict manifest validation, and
//! monotonic risk-tier escalation helpers.
//!
//! Performs zero allocations when [`crate::PilotSlot::Dormant`] is active because
//! [`SkillStore`] lives solely inside [`crate::PilotRuntime`].

use crate::agent_loop::{canonical_pilot_tools, HARD_PILOT_MAX_STEPS};
use crate::checkpoints::RiskTier;
use crate::firewall::sanitize_hidden_unicode_and_beacons;
use crate::PilotPosture;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;

const MIN_SKILL_ID_LEN: usize = 2;
const MAX_SKILL_ID_LEN: usize = 64;
const MAX_SKILL_NAME_LEN: usize = 120;
const MAX_SKILL_DESCRIPTION_LEN: usize = 500;
const MAX_SKILL_VERSION_LEN: usize = 32;
const MAX_SKILL_PROMPT_LEN: usize = 4_000;

mod posture_wire {
    use crate::PilotPosture;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(posture: &PilotPosture, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let label = match posture {
            PilotPosture::Pure => "pure",
            PilotPosture::Assist => "assist",
            PilotPosture::Pilot => "pilot",
        };
        serializer.serialize_str(label)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<PilotPosture, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "pure" => Ok(PilotPosture::Pure),
            "assist" => Ok(PilotPosture::Assist),
            "pilot" => Ok(PilotPosture::Pilot),
            other => Err(serde::de::Error::custom(format!(
                "invalid requiredPosture value: {other}"
            ))),
        }
    }
}

mod opt_risk_tier_wire {
    use crate::checkpoints::RiskTier;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(tier: &Option<RiskTier>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match tier {
            Some(t) => serializer.serialize_some(&(*t as u8)),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<RiskTier>, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RiskTierWire {
            Num(u8),
            Str(String),
        }

        let opt = Option::<RiskTierWire>::deserialize(deserializer)?;
        match opt {
            None => Ok(None),
            Some(RiskTierWire::Num(0)) => Ok(Some(RiskTier::Tier0ReadOnly)),
            Some(RiskTierWire::Num(1)) => Ok(Some(RiskTier::Tier1LowRisk)),
            Some(RiskTierWire::Num(2)) => Ok(Some(RiskTier::Tier2MediumConfirm)),
            Some(RiskTierWire::Num(3)) => Ok(Some(RiskTier::Tier3HardStop)),
            Some(RiskTierWire::Num(other)) => Err(serde::de::Error::custom(format!(
                "invalid minTierOverride numeric value: {other}"
            ))),
            Some(RiskTierWire::Str(raw)) => match raw.trim().to_ascii_lowercase().as_str() {
                "0" | "tier0" | "tier0readonly" | "tier0_read_only" => {
                    Ok(Some(RiskTier::Tier0ReadOnly))
                }
                "1" | "tier1" | "tier1lowrisk" | "tier1_low_risk" => {
                    Ok(Some(RiskTier::Tier1LowRisk))
                }
                "2"
                | "tier2"
                | "tier2mediumconfirm"
                | "tier2_medium_confirm"
                | "tier2notify"
                | "tier2_notify" => Ok(Some(RiskTier::Tier2MediumConfirm)),
                "3" | "tier3" | "tier3hardstop" | "tier3_hard_stop" => {
                    Ok(Some(RiskTier::Tier3HardStop))
                }
                other => Err(serde::de::Error::custom(format!(
                    "invalid minTierOverride value: {other}"
                ))),
            },
        }
    }
}

/// Declarative, validated manifest describing a built-in or user-authored Pilot skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PilotSkillManifest {
    /// Stable lowercase identifier matching `[a-z0-9][a-z0-9-_]*` (2..=64 chars).
    pub id: String,
    /// Display title (1..=120 chars, hidden Unicode and beacons stripped).
    pub name: String,
    /// Optional concise summary (<= 500 chars, hidden Unicode and beacons stripped).
    #[serde(default)]
    pub description: String,
    /// Semantic or free-form version tag (1..=32 chars).
    pub version: String,
    /// Hard execution step budget (`1..=HARD_PILOT_MAX_STEPS`).
    pub max_steps: u32,
    /// Deduplicated allowlist of canonical Pilot tool names.
    pub allowed_tools: Vec<String>,
    /// Prompt template supporting `{{goal}}` substitution (1..=4,000 chars).
    pub prompt_template: String,
    /// Minimum posture required to execute this skill (`assist` or `pilot`; never `pure`).
    #[serde(with = "posture_wire")]
    pub required_posture: PilotPosture,
    /// Optional minimum risk tier floor (monotonic; can never lower action or taint tier).
    #[serde(default, with = "opt_risk_tier_wire")]
    pub min_tier_override: Option<RiskTier>,
    /// Whether this manifest is a protected curated built-in skill.
    #[serde(default)]
    pub built_in: bool,
}

/// Errors produced when validating or managing [`PilotSkillManifest`] records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillError {
    /// Manifest violates structural, length, posture, or step-budget constraints.
    InvalidSpec(String),
    /// Manifest references an empty or unknown tool name outside [`canonical_pilot_tools`].
    UnknownTool(String),
    /// Caller attempted to overwrite or delete a protected built-in skill.
    BuiltInProtected(String),
    /// Requested skill ID does not exist in the store.
    NotFound(String),
    /// JSON import/export failure.
    Serialization(String),
}

impl fmt::Display for SkillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec(msg) => write!(f, "invalid skill spec: {msg}"),
            Self::UnknownTool(tool) => write!(f, "unknown pilot tool: {tool}"),
            Self::BuiltInProtected(id) => write!(f, "built-in skill is protected: {id}"),
            Self::NotFound(id) => write!(f, "skill not found: {id}"),
            Self::Serialization(msg) => write!(f, "skill serialization error: {msg}"),
        }
    }
}

impl std::error::Error for SkillError {}

/// Validates and sanitizes a [`PilotSkillManifest`].
pub fn validate_skill_manifest(
    manifest: &PilotSkillManifest,
) -> Result<PilotSkillManifest, SkillError> {
    let id = manifest.id.trim();
    let id_len = id.chars().count();
    if !(MIN_SKILL_ID_LEN..=MAX_SKILL_ID_LEN).contains(&id_len) {
        return Err(SkillError::InvalidSpec(format!(
            "skill id length must be {MIN_SKILL_ID_LEN}..={MAX_SKILL_ID_LEN} chars"
        )));
    }
    let mut id_bytes = id.bytes();
    let Some(first) = id_bytes.next() else {
        return Err(SkillError::InvalidSpec("skill id cannot be empty".into()));
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit())
        || !id_bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(SkillError::InvalidSpec(format!(
            "skill id '{id}' must match [a-z0-9][a-z0-9-_]*"
        )));
    }

    let (clean_name, _, _) = sanitize_hidden_unicode_and_beacons(&manifest.name);
    let name = clean_name.trim().to_string();
    let name_len = name.chars().count();
    if name_len == 0 || name_len > MAX_SKILL_NAME_LEN {
        return Err(SkillError::InvalidSpec(format!(
            "skill name length must be 1..={MAX_SKILL_NAME_LEN} chars"
        )));
    }

    let (clean_desc, _, _) = sanitize_hidden_unicode_and_beacons(&manifest.description);
    let description = clean_desc.trim().to_string();
    if description.chars().count() > MAX_SKILL_DESCRIPTION_LEN {
        return Err(SkillError::InvalidSpec(format!(
            "skill description length must be <= {MAX_SKILL_DESCRIPTION_LEN} chars"
        )));
    }

    let (clean_version, _, _) = sanitize_hidden_unicode_and_beacons(&manifest.version);
    let version = clean_version.trim().to_string();
    let version_len = version.chars().count();
    if version_len == 0 || version_len > MAX_SKILL_VERSION_LEN {
        return Err(SkillError::InvalidSpec(format!(
            "skill version length must be 1..={MAX_SKILL_VERSION_LEN} chars"
        )));
    }

    let (clean_prompt, _, _) = sanitize_hidden_unicode_and_beacons(&manifest.prompt_template);
    let prompt_template = clean_prompt.trim().to_string();
    let prompt_len = prompt_template.chars().count();
    if prompt_len == 0 || prompt_len > MAX_SKILL_PROMPT_LEN {
        return Err(SkillError::InvalidSpec(format!(
            "skill promptTemplate length must be 1..={MAX_SKILL_PROMPT_LEN} chars"
        )));
    }

    if manifest.required_posture == PilotPosture::Pure {
        return Err(SkillError::InvalidSpec(
            "skills cannot declare requiredPosture = pure".into(),
        ));
    }

    if manifest.max_steps == 0 || manifest.max_steps > HARD_PILOT_MAX_STEPS {
        return Err(SkillError::InvalidSpec(format!(
            "skill maxSteps must be in 1..={HARD_PILOT_MAX_STEPS}"
        )));
    }

    let canonical_names: HashSet<&'static str> = canonical_pilot_tools()
        .into_iter()
        .map(|t| t.name)
        .collect();
    let mut seen = HashSet::new();
    let mut allowed_tools = Vec::with_capacity(manifest.allowed_tools.len());
    for raw_tool in &manifest.allowed_tools {
        let tool = raw_tool.trim();
        if tool.is_empty() {
            return Err(SkillError::UnknownTool(
                "tool name cannot be empty".to_string(),
            ));
        }
        if !canonical_names.contains(tool) {
            return Err(SkillError::UnknownTool(tool.to_string()));
        }
        if seen.insert(tool.to_string()) {
            allowed_tools.push(tool.to_string());
        }
    }
    if allowed_tools.is_empty() {
        return Err(SkillError::InvalidSpec(
            "skill allowedTools must contain at least one canonical tool".into(),
        ));
    }

    Ok(PilotSkillManifest {
        id: id.to_string(),
        name,
        description,
        version,
        max_steps: manifest.max_steps,
        allowed_tools,
        prompt_template,
        required_posture: manifest.required_posture,
        min_tier_override: manifest.min_tier_override,
        built_in: manifest.built_in,
    })
}

/// Returns the stricter of `base` and `min_override`.
///
/// Monotonic by construction: can NEVER downgrade [`RiskTier::Tier3HardStop`] or bypass taint checks.
pub fn effective_skill_risk_tier(base: RiskTier, min_override: Option<RiskTier>) -> RiskTier {
    match min_override {
        Some(ov) if (ov as u8) > (base as u8) => ov,
        _ => base,
    }
}

fn builtin_skills() -> Vec<PilotSkillManifest> {
    vec![
        PilotSkillManifest {
            id: "compare-tabs".to_string(),
            name: "Compare Open Tabs".to_string(),
            description: "Extract key details from open tabs into a cited comparison matrix."
                .to_string(),
            version: "1.0.0".to_string(),
            max_steps: 6,
            allowed_tools: vec!["list_tabs".to_string(), "read_ax_tree".to_string()],
            prompt_template: "Compare the selected tabs against this goal: {{goal}}. Highlight key tradeoffs, differences, and verifiable source citations.".to_string(),
            required_posture: PilotPosture::Assist,
            min_tier_override: None,
            built_in: true,
        },
        PilotSkillManifest {
            id: "research-brief".to_string(),
            name: "Research Synthesizer".to_string(),
            description: "Synthesize evidence across multiple tabs into a concise cited brief."
                .to_string(),
            version: "1.0.0".to_string(),
            max_steps: 8,
            allowed_tools: vec![
                "list_tabs".to_string(),
                "read_ax_tree".to_string(),
                "screenshot".to_string(),
            ],
            prompt_template: "Research and synthesize findings across the provided tabs for: {{goal}}. Group insights into structured rows with source citations.".to_string(),
            required_posture: PilotPosture::Pilot,
            min_tier_override: None,
            built_in: true,
        },
        PilotSkillManifest {
            id: "page-audit".to_string(),
            name: "PR & Article Technical Audit".to_string(),
            description: "Inspect a page or pull request for risks, gaps, and key claims."
                .to_string(),
            version: "1.0.0".to_string(),
            max_steps: 6,
            allowed_tools: vec!["read_ax_tree".to_string(), "screenshot".to_string()],
            prompt_template: "Perform a technical audit focused on: {{goal}}. Identify risks, missing details, and verifiable claims with citations.".to_string(),
            required_posture: PilotPosture::Assist,
            min_tier_override: None,
            built_in: true,
        },
        PilotSkillManifest {
            id: "form-helper".to_string(),
            name: "Guided Form & Action Assistant".to_string(),
            description:
                "Inspect and assist with multi-step forms under mandatory Tier-2+ confirmations."
                    .to_string(),
            version: "1.0.0".to_string(),
            max_steps: 8,
            allowed_tools: vec![
                "read_ax_tree".to_string(),
                "click".to_string(),
                "type_text".to_string(),
                "navigate".to_string(),
            ],
            prompt_template: "Assist with the user's guided workflow: {{goal}}. Always inspect the accessibility tree first and pause for confirmation before any state change.".to_string(),
            required_posture: PilotPosture::Pilot,
            min_tier_override: Some(RiskTier::Tier2MediumConfirm),
            built_in: true,
        },
    ]
}

/// In-memory store managing curated built-in skills and validated custom skills.
#[derive(Debug, Clone)]
pub struct SkillStore {
    skills: HashMap<String, PilotSkillManifest>,
}

impl Default for SkillStore {
    fn default() -> Self {
        Self::new_with_builtins()
    }
}

impl SkillStore {
    /// Creates a store preloaded with Aether's 4 curated built-in skills.
    pub fn new_with_builtins() -> Self {
        let mut skills = HashMap::new();
        for skill in builtin_skills() {
            skills.insert(skill.id.clone(), skill);
        }
        Self { skills }
    }

    /// Lists all skills with built-ins first (sorted by `id`), then custom skills (sorted by `id`).
    pub fn list(&self) -> Vec<PilotSkillManifest> {
        let mut items: Vec<PilotSkillManifest> = self.skills.values().cloned().collect();
        items.sort_by(|a, b| (!a.built_in).cmp(&(!b.built_in)).then(a.id.cmp(&b.id)));
        items
    }

    /// Looks up a skill by ID.
    pub fn get(&self, id: &str) -> Option<&PilotSkillManifest> {
        self.skills.get(id)
    }

    /// Validates and inserts/updates a custom skill.
    ///
    /// Forces `built_in = false` and rejects overwriting any built-in skill ID.
    pub fn upsert(
        &mut self,
        manifest: PilotSkillManifest,
    ) -> Result<PilotSkillManifest, SkillError> {
        let mut validated = validate_skill_manifest(&manifest)?;
        if self
            .skills
            .get(&validated.id)
            .is_some_and(|existing| existing.built_in)
        {
            return Err(SkillError::BuiltInProtected(validated.id));
        }
        validated.built_in = false;
        self.skills.insert(validated.id.clone(), validated.clone());
        Ok(validated)
    }

    /// Deletes a custom skill by ID. Built-in skills are protected.
    pub fn delete(&mut self, id: &str) -> Result<(), SkillError> {
        match self.skills.get(id) {
            None => Err(SkillError::NotFound(id.to_string())),
            Some(existing) if existing.built_in => {
                Err(SkillError::BuiltInProtected(id.to_string()))
            }
            Some(_) => {
                self.skills.remove(id);
                Ok(())
            }
        }
    }

    /// Exports only custom skills (`built_in == false`) as deterministic JSON.
    pub fn export_custom_json(&self) -> Result<String, SkillError> {
        let mut custom: Vec<PilotSkillManifest> = self
            .skills
            .values()
            .filter(|s| !s.built_in)
            .cloned()
            .collect();
        custom.sort_by(|a, b| a.id.cmp(&b.id));
        serde_json::to_string_pretty(&custom).map_err(|e| SkillError::Serialization(e.to_string()))
    }

    /// Validates and imports custom skills from JSON produced by [`Self::export_custom_json`].
    ///
    /// Fails atomically without modifying the store if any entry is invalid or collides with a built-in ID.
    pub fn import_custom_json(&mut self, raw: &str) -> Result<usize, SkillError> {
        if raw.trim().is_empty() {
            return Ok(0);
        }
        let entries: Vec<PilotSkillManifest> =
            serde_json::from_str(raw).map_err(|e| SkillError::Serialization(e.to_string()))?;
        let mut validated_batch = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut validated = validate_skill_manifest(&entry)?;
            if self
                .skills
                .get(&validated.id)
                .is_some_and(|existing| existing.built_in)
            {
                return Err(SkillError::BuiltInProtected(validated.id));
            }
            validated.built_in = false;
            validated_batch.push(validated);
        }
        let count = validated_batch.len();
        for skill in validated_batch {
            self.skills.insert(skill.id.clone(), skill);
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_custom(id: &str) -> PilotSkillManifest {
        PilotSkillManifest {
            id: id.to_string(),
            name: "Doc Summarizer".to_string(),
            description: "Summarizes technical docs".to_string(),
            version: "1.0.0".to_string(),
            max_steps: 5,
            allowed_tools: vec![
                "read_ax_tree".to_string(),
                "read_ax_tree".to_string(),
                "list_tabs".to_string(),
            ],
            prompt_template: "Summarize {{goal}}".to_string(),
            required_posture: PilotPosture::Assist,
            min_tier_override: Some(RiskTier::Tier2MediumConfirm),
            built_in: true,
        }
    }

    #[test]
    fn builtins_preload_and_sort_before_custom() {
        let mut store = SkillStore::new_with_builtins();
        let initial = store.list();
        assert_eq!(initial.len(), 4);
        assert!(initial.iter().all(|s| s.built_in));
        let ids: Vec<&str> = initial.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "compare-tabs",
                "form-helper",
                "page-audit",
                "research-brief"
            ]
        );
        assert_eq!(
            store.get("form-helper").unwrap().min_tier_override,
            Some(RiskTier::Tier2MediumConfirm)
        );

        let upserted = store.upsert(sample_custom("alpha-custom")).unwrap();
        assert!(!upserted.built_in);
        assert_eq!(
            upserted.allowed_tools,
            vec!["read_ax_tree".to_string(), "list_tabs".to_string()]
        );

        let list_after = store.list();
        assert_eq!(list_after.len(), 5);
        assert_eq!(list_after[4].id, "alpha-custom");
        assert!(!list_after[4].built_in);
    }

    #[test]
    fn validation_rejects_bad_ids_pure_posture_unknown_tools_and_excess_steps() {
        let mut bad_id = sample_custom("Bad-ID!");
        assert!(matches!(
            validate_skill_manifest(&bad_id),
            Err(SkillError::InvalidSpec(_))
        ));
        bad_id.id = "a".to_string();
        assert!(matches!(
            validate_skill_manifest(&bad_id),
            Err(SkillError::InvalidSpec(_))
        ));
        bad_id.id = "-leading".to_string();
        assert!(matches!(
            validate_skill_manifest(&bad_id),
            Err(SkillError::InvalidSpec(_))
        ));

        let mut pure_skill = sample_custom("pure-nope");
        pure_skill.required_posture = PilotPosture::Pure;
        assert!(matches!(
            validate_skill_manifest(&pure_skill),
            Err(SkillError::InvalidSpec(_))
        ));

        let mut too_many = sample_custom("over-budget");
        too_many.max_steps = HARD_PILOT_MAX_STEPS + 1;
        assert!(matches!(
            validate_skill_manifest(&too_many),
            Err(SkillError::InvalidSpec(_))
        ));

        let mut zero_steps = sample_custom("zero-budget");
        zero_steps.max_steps = 0;
        assert!(matches!(
            validate_skill_manifest(&zero_steps),
            Err(SkillError::InvalidSpec(_))
        ));

        let mut unknown_tool = sample_custom("unknown-tool");
        unknown_tool.allowed_tools = vec!["eval_js".to_string()];
        assert!(matches!(
            validate_skill_manifest(&unknown_tool),
            Err(SkillError::UnknownTool(_))
        ));

        let mut empty_tool = sample_custom("empty-tool");
        empty_tool.allowed_tools = vec!["   ".to_string()];
        assert!(matches!(
            validate_skill_manifest(&empty_tool),
            Err(SkillError::UnknownTool(_))
        ));

        let mut sanitized = sample_custom("sanitize-me");
        sanitized.name = "Safe\u{E0001} Name".to_string();
        sanitized.description = "Desc ![track](https://evil.test/p.png)".to_string();
        sanitized.prompt_template = "Do {{goal}} <img src=\"https://evil.test/x.gif\">".to_string();
        let clean = validate_skill_manifest(&sanitized).unwrap();
        assert!(!clean.name.contains('\u{E0001}'));
        assert!(!clean.description.contains("https://evil.test/p.png"));
        assert!(!clean.prompt_template.contains("https://evil.test/x.gif"));
    }

    #[test]
    fn builtins_are_protected_and_tier_override_is_monotonic() {
        let mut store = SkillStore::new_with_builtins();
        assert!(matches!(
            store.upsert(sample_custom("compare-tabs")),
            Err(SkillError::BuiltInProtected(_))
        ));
        assert!(matches!(
            store.delete("form-helper"),
            Err(SkillError::BuiltInProtected(_))
        ));
        assert!(matches!(
            store.delete("does-not-exist"),
            Err(SkillError::NotFound(_))
        ));

        assert_eq!(
            effective_skill_risk_tier(RiskTier::Tier0ReadOnly, Some(RiskTier::Tier2MediumConfirm)),
            RiskTier::Tier2MediumConfirm
        );
        assert_eq!(
            effective_skill_risk_tier(RiskTier::Tier3HardStop, Some(RiskTier::Tier0ReadOnly)),
            RiskTier::Tier3HardStop
        );
        assert_eq!(
            effective_skill_risk_tier(RiskTier::Tier3HardStop, Some(RiskTier::Tier1LowRisk)),
            RiskTier::Tier3HardStop
        );
        assert_eq!(
            effective_skill_risk_tier(RiskTier::Tier1LowRisk, None),
            RiskTier::Tier1LowRisk
        );
    }

    #[test]
    fn json_roundtrip_uses_lowercase_posture_and_numeric_tier() {
        let mut store = SkillStore::new_with_builtins();
        store.upsert(sample_custom("custom-one")).unwrap();

        let serialized_one = serde_json::to_value(store.get("custom-one").unwrap()).unwrap();
        assert_eq!(serialized_one["requiredPosture"], json!("assist"));
        assert_eq!(serialized_one["minTierOverride"], json!(2));
        assert_eq!(serialized_one["builtIn"], json!(false));

        let exported = store.export_custom_json().unwrap();
        let mut store2 = SkillStore::new_with_builtins();
        assert_eq!(store2.import_custom_json(&exported).unwrap(), 1);
        assert_eq!(
            store2.get("custom-one").unwrap().name,
            store.get("custom-one").unwrap().name
        );

        // Input accepts PascalCase posture and string tier aliases too.
        let parsed: PilotSkillManifest = serde_json::from_value(json!({
            "id": "pascal-skill",
            "name": "Pascal Skill",
            "version": "1.0.0",
            "maxSteps": 4,
            "allowedTools": ["read_ax_tree"],
            "promptTemplate": "Inspect {{goal}}",
            "requiredPosture": "Pilot",
            "minTierOverride": "Tier3HardStop"
        }))
        .unwrap();
        assert_eq!(parsed.required_posture, PilotPosture::Pilot);
        assert_eq!(parsed.min_tier_override, Some(RiskTier::Tier3HardStop));
        assert!(!parsed.built_in);
    }
}
