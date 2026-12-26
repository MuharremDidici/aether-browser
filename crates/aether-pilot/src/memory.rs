use crate::firewall::sanitize_hidden_unicode_and_beacons;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use uuid::Uuid;

/// Hard cap on the number of stored memory facts.
pub const MAX_MEMORY_ENTRIES: usize = 500;

/// Hard cap on the total serialized byte budget of stored memory facts (512 KiB).
pub const MAX_MEMORY_BYTES: usize = 512 * 1024;

/// Atomic, user-editable local memory fact stored for `aether://pilot-memory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFact {
    /// Unique identifier (UUID v4).
    pub id: String,
    /// Concise attribute key (e.g. `"preferred_airport"`, `"rust_edition"`).
    pub key: String,
    /// Fact content.
    pub value: String,
    /// Optional origin where the fact was learned.
    #[serde(alias = "source_origin")]
    pub source_origin: Option<String>,
    /// User-searchable tags.
    pub tags: Vec<String>,
    /// Whether the user explicitly verified or edited this fact.
    #[serde(alias = "user_verified")]
    pub user_verified: bool,
    /// Unix creation timestamp (seconds).
    #[serde(alias = "created_at_unix")]
    pub created_at_unix: u64,
    /// Unix last-modified timestamp (seconds).
    #[serde(alias = "updated_at_unix")]
    pub updated_at_unix: u64,
}

/// Errors produced by [`MemoryStore`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryError {
    /// Fact key or value was empty.
    InvalidInput(String),
    /// Fact ID not found.
    NotFound(String),
    /// Store exceeded entry or byte capacity limits.
    QuotaExceeded(String),
    /// Serialization error.
    Serialization(String),
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "invalid memory input: {msg}"),
            Self::NotFound(id) => write!(f, "memory fact not found: {id}"),
            Self::QuotaExceeded(msg) => write!(f, "memory quota exceeded: {msg}"),
            Self::Serialization(msg) => write!(f, "memory serialization error: {msg}"),
        }
    }
}

impl std::error::Error for MemoryError {}

/// Local-only, user-editable atomic [`MemoryFact`] store.
#[derive(Debug, Default, Clone)]
pub struct MemoryStore {
    facts: HashMap<String, MemoryFact>,
}

fn sanitize_memory_text(raw: &str) -> String {
    let (cleaned, _, _) = sanitize_hidden_unicode_and_beacons(raw);
    cleaned
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string()
}

fn estimate_fact_bytes(fact: &MemoryFact) -> usize {
    serde_json::to_vec(fact).map(|b| b.len()).unwrap_or(
        fact.id.len()
            + fact.key.len()
            + fact.value.len()
            + fact.source_origin.as_deref().map_or(0, str::len)
            + fact.tags.iter().map(String::len).sum::<usize>()
            + 96,
    )
}

fn sanitize_tags(tags: Vec<String>) -> Vec<String> {
    tags.into_iter()
        .map(|t| sanitize_memory_text(&t))
        .filter(|t| !t.is_empty())
        .collect()
}

impl MemoryStore {
    /// Creates an empty local memory store.
    pub fn new() -> Self {
        Self::default()
    }

    fn total_bytes_excluding(&self, exclude_id: Option<&str>) -> usize {
        self.facts
            .iter()
            .filter(|(id, _)| exclude_id != Some(id.as_str()))
            .map(|(_, f)| estimate_fact_bytes(f))
            .sum()
    }

    /// Inserts a new [`MemoryFact`], sanitizing hidden Unicode/beacons and enforcing
    /// [`MAX_MEMORY_ENTRIES`] and [`MAX_MEMORY_BYTES`].
    pub fn add_fact(
        &mut self,
        key: &str,
        value: &str,
        source_origin: Option<String>,
        tags: Vec<String>,
        user_verified: bool,
        now_unix: u64,
    ) -> Result<MemoryFact, MemoryError> {
        let key_clean = sanitize_memory_text(key);
        let val_clean = sanitize_memory_text(value);
        if key_clean.is_empty() || val_clean.is_empty() {
            return Err(MemoryError::InvalidInput(
                "memory fact key and value must be non-empty".to_string(),
            ));
        }
        if self.facts.len() >= MAX_MEMORY_ENTRIES {
            return Err(MemoryError::QuotaExceeded(format!(
                "memory store reached entry limit ({MAX_MEMORY_ENTRIES})"
            )));
        }
        let id = Uuid::new_v4().to_string();
        let fact = MemoryFact {
            id: id.clone(),
            key: key_clean,
            value: val_clean,
            source_origin: source_origin
                .map(|s| sanitize_memory_text(&s))
                .filter(|s| !s.is_empty()),
            tags: sanitize_tags(tags),
            user_verified,
            created_at_unix: now_unix,
            updated_at_unix: now_unix,
        };
        let next_bytes = self
            .total_bytes_excluding(None)
            .saturating_add(estimate_fact_bytes(&fact));
        if next_bytes > MAX_MEMORY_BYTES {
            return Err(MemoryError::QuotaExceeded(format!(
                "memory store exceeded byte limit ({MAX_MEMORY_BYTES})"
            )));
        }
        self.facts.insert(id, fact.clone());
        Ok(fact)
    }

    /// Edits an existing [`MemoryFact`]'s value/tags, sanitizes content, enforces
    /// [`MAX_MEMORY_BYTES`], and marks it `user_verified`.
    pub fn edit_fact(
        &mut self,
        id: &str,
        new_value: &str,
        new_tags: Option<Vec<String>>,
        now_unix: u64,
    ) -> Result<MemoryFact, MemoryError> {
        let clean = sanitize_memory_text(new_value);
        if clean.is_empty() {
            return Err(MemoryError::InvalidInput(
                "memory fact value cannot be empty".to_string(),
            ));
        }
        let mut candidate = self
            .facts
            .get(id)
            .cloned()
            .ok_or_else(|| MemoryError::NotFound(id.to_string()))?;
        candidate.value = clean;
        if let Some(tags) = new_tags {
            candidate.tags = sanitize_tags(tags);
        }
        candidate.user_verified = true;
        candidate.updated_at_unix = now_unix;
        let next_bytes = self
            .total_bytes_excluding(Some(id))
            .saturating_add(estimate_fact_bytes(&candidate));
        if next_bytes > MAX_MEMORY_BYTES {
            return Err(MemoryError::QuotaExceeded(format!(
                "memory store exceeded byte limit ({MAX_MEMORY_BYTES})"
            )));
        }
        self.facts.insert(id.to_string(), candidate.clone());
        Ok(candidate)
    }

    /// Deletes a fact by ID.
    pub fn delete_fact(&mut self, id: &str) -> Result<MemoryFact, MemoryError> {
        self.facts
            .remove(id)
            .ok_or_else(|| MemoryError::NotFound(id.to_string()))
    }

    /// Retrieves a fact by ID.
    pub fn get(&self, id: &str) -> Option<&MemoryFact> {
        self.facts.get(id)
    }

    /// Searches facts case-insensitively across `key`, `value`, and `tags`.
    pub fn search(&self, query: &str) -> Vec<MemoryFact> {
        let needle = query.trim().to_ascii_lowercase();
        let mut results: Vec<MemoryFact> = self
            .facts
            .values()
            .filter(|fact| {
                if needle.is_empty() {
                    return true;
                }
                fact.key.to_ascii_lowercase().contains(&needle)
                    || fact.value.to_ascii_lowercase().contains(&needle)
                    || fact
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&needle))
            })
            .cloned()
            .collect();
        results.sort_by(|a, b| {
            a.created_at_unix
                .cmp(&b.created_at_unix)
                .then(a.id.cmp(&b.id))
        });
        results
    }

    /// Exports all stored facts as deterministic JSON.
    pub fn export_json(&self) -> Result<String, MemoryError> {
        let all = self.search("");
        serde_json::to_string_pretty(&all).map_err(|e| MemoryError::Serialization(e.to_string()))
    }

    /// Atomically validates, sanitizes, caps, and imports facts from a JSON array exported by
    /// [`Self::export_json`].
    pub fn import_json(&mut self, json: &str) -> Result<usize, MemoryError> {
        if json.len() > MAX_MEMORY_BYTES.saturating_mul(2) {
            return Err(MemoryError::QuotaExceeded(format!(
                "imported memory payload exceeded safe size limit ({})",
                MAX_MEMORY_BYTES.saturating_mul(2)
            )));
        }
        let items: Vec<MemoryFact> =
            serde_json::from_str(json).map_err(|e| MemoryError::Serialization(e.to_string()))?;
        let mut staged = self.facts.clone();
        let mut sanitized = Vec::with_capacity(items.len());
        for mut item in items {
            item.id = sanitize_memory_text(&item.id);
            item.key = sanitize_memory_text(&item.key);
            item.value = sanitize_memory_text(&item.value);
            item.source_origin = item
                .source_origin
                .map(|s| sanitize_memory_text(&s))
                .filter(|s| !s.is_empty());
            item.tags = sanitize_tags(item.tags);
            if item.id.is_empty() || item.key.is_empty() || item.value.is_empty() {
                return Err(MemoryError::InvalidInput(
                    "imported memory fact has empty id, key, or value".to_string(),
                ));
            }
            staged.insert(item.id.clone(), item.clone());
            sanitized.push(item);
        }
        if staged.len() > MAX_MEMORY_ENTRIES {
            return Err(MemoryError::QuotaExceeded(format!(
                "imported memory exceeds entry limit ({MAX_MEMORY_ENTRIES})"
            )));
        }
        let total_bytes: usize = staged.values().map(estimate_fact_bytes).sum();
        if total_bytes > MAX_MEMORY_BYTES {
            return Err(MemoryError::QuotaExceeded(format!(
                "imported memory exceeds byte limit ({MAX_MEMORY_BYTES})"
            )));
        }
        let count = sanitized.len();
        self.facts = staged;
        Ok(count)
    }

    /// Removes all facts from memory.
    pub fn clear_all(&mut self) {
        self.facts.clear();
    }

    /// Returns the total number of stored facts.
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// Returns `true` when no facts are stored.
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_fact_serializes_camelcase_and_accepts_legacy_snake_case() {
        let mut store = MemoryStore::new();
        let fact = store
            .add_fact(
                "editor",
                "helix",
                Some("https://example.com".into()),
                vec!["tools".into()],
                true,
                100,
            )
            .unwrap();
        let json_val = serde_json::to_value(&fact).unwrap();
        assert_eq!(json_val["sourceOrigin"], "https://example.com");
        assert_eq!(json_val["userVerified"], true);
        assert_eq!(json_val["createdAtUnix"], 100);
        assert_eq!(json_val["updatedAtUnix"], 100);

        let legacy_json = r#"[{
            "id": "legacy-1",
            "key": "city",
            "value": "Istanbul",
            "source_origin": "https://aether.example",
            "tags": ["home"],
            "user_verified": true,
            "created_at_unix": 50,
            "updated_at_unix": 60
        }]"#;
        assert_eq!(store.import_json(legacy_json).unwrap(), 1);
        let imported = store.get("legacy-1").unwrap();
        assert_eq!(
            imported.source_origin.as_deref(),
            Some("https://aether.example")
        );
        assert!(imported.user_verified);
        assert_eq!(imported.created_at_unix, 50);
        assert_eq!(imported.updated_at_unix, 60);
    }

    #[test]
    fn import_json_is_atomic_on_invalid_entry() {
        let mut store = MemoryStore::new();
        let existing = store
            .add_fact("existing", "keep-me", None, vec![], true, 10)
            .unwrap();
        let bad_batch = r#"[
            {"id":"good-1","key":"k1","value":"v1","sourceOrigin":null,"tags":[],"userVerified":false,"createdAtUnix":1,"updatedAtUnix":1},
            {"id":"bad-2","key":"   ","value":"v2","sourceOrigin":null,"tags":[],"userVerified":false,"createdAtUnix":1,"updatedAtUnix":1}
        ]"#;
        assert!(store.import_json(bad_batch).is_err());
        assert_eq!(store.len(), 1);
        assert!(store.get(&existing.id).is_some());
        assert!(store.get("good-1").is_none());
    }

    #[test]
    fn memory_store_sanitizes_inputs_and_enforces_entry_and_byte_caps() {
        let mut store = MemoryStore::new();
        let added = store
            .add_fact(
                "pref\u{200B}_key",
                "hello ![px](https://evil.example/b.png)\u{E0001}\nworld",
                Some("https://example.com".into()),
                vec!["tag\u{FE0F}".into(), "   ".into()],
                true,
                1,
            )
            .unwrap();
        assert_eq!(added.key, "pref_key");
        assert!(!added.value.contains("evil.example"));
        assert!(!added.value.contains('\u{E0001}'));
        assert!(!added.value.contains('\n'));
        assert_eq!(added.tags, vec!["tag"]);

        // Entry cap (500).
        let mut cap_store = MemoryStore::new();
        for i in 0..MAX_MEMORY_ENTRIES {
            cap_store
                .add_fact(&format!("k{i}"), "v", None, vec![], false, i as u64)
                .unwrap();
        }
        assert!(matches!(
            cap_store.add_fact("overflow", "v", None, vec![], false, 999),
            Err(MemoryError::QuotaExceeded(_))
        ));

        // Byte cap (512 KiB).
        let mut byte_store = MemoryStore::new();
        let huge = "a".repeat(MAX_MEMORY_BYTES);
        assert!(matches!(
            byte_store.add_fact("huge", &huge, None, vec![], false, 1),
            Err(MemoryError::QuotaExceeded(_))
        ));
    }
}
