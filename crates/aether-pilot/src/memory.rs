use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use uuid::Uuid;

/// Atomic, user-editable local memory fact stored for `aether://pilot-memory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFact {
    /// Unique identifier (UUID v4).
    pub id: String,
    /// Concise attribute key (e.g. `"preferred_airport"`, `"rust_edition"`).
    pub key: String,
    /// Fact content.
    pub value: String,
    /// Optional origin where the fact was learned.
    pub source_origin: Option<String>,
    /// User-searchable tags.
    pub tags: Vec<String>,
    /// Whether the user explicitly verified or edited this fact.
    pub user_verified: bool,
    /// Unix creation timestamp (seconds).
    pub created_at_unix: u64,
    /// Unix last-modified timestamp (seconds).
    pub updated_at_unix: u64,
}

/// Errors produced by [`MemoryStore`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryError {
    /// Fact key or value was empty.
    InvalidInput(String),
    /// Fact ID not found.
    NotFound(String),
    /// Serialization error.
    Serialization(String),
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "invalid memory input: {msg}"),
            Self::NotFound(id) => write!(f, "memory fact not found: {id}"),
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

impl MemoryStore {
    /// Creates an empty local memory store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a new [`MemoryFact`], returning its created record.
    pub fn add_fact(
        &mut self,
        key: &str,
        value: &str,
        source_origin: Option<String>,
        tags: Vec<String>,
        user_verified: bool,
        now_unix: u64,
    ) -> Result<MemoryFact, MemoryError> {
        let key_trimmed = key.trim();
        let val_trimmed = value.trim();
        if key_trimmed.is_empty() || val_trimmed.is_empty() {
            return Err(MemoryError::InvalidInput(
                "memory fact key and value must be non-empty".to_string(),
            ));
        }
        let id = Uuid::new_v4().to_string();
        let fact = MemoryFact {
            id: id.clone(),
            key: key_trimmed.to_string(),
            value: val_trimmed.to_string(),
            source_origin,
            tags,
            user_verified,
            created_at_unix: now_unix,
            updated_at_unix: now_unix,
        };
        self.facts.insert(id, fact.clone());
        Ok(fact)
    }

    /// Edits an existing [`MemoryFact`]'s value/tags and marks it `user_verified`.
    pub fn edit_fact(
        &mut self,
        id: &str,
        new_value: &str,
        new_tags: Option<Vec<String>>,
        now_unix: u64,
    ) -> Result<MemoryFact, MemoryError> {
        let trimmed = new_value.trim();
        if trimmed.is_empty() {
            return Err(MemoryError::InvalidInput(
                "memory fact value cannot be empty".to_string(),
            ));
        }
        let fact = self
            .facts
            .get_mut(id)
            .ok_or_else(|| MemoryError::NotFound(id.to_string()))?;
        fact.value = trimmed.to_string();
        if let Some(tags) = new_tags {
            fact.tags = tags;
        }
        fact.user_verified = true;
        fact.updated_at_unix = now_unix;
        Ok(fact.clone())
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

    /// Imports facts from a JSON array exported by [`Self::export_json`].
    pub fn import_json(&mut self, json: &str) -> Result<usize, MemoryError> {
        let items: Vec<MemoryFact> =
            serde_json::from_str(json).map_err(|e| MemoryError::Serialization(e.to_string()))?;
        let count = items.len();
        for item in items {
            if item.key.trim().is_empty() || item.value.trim().is_empty() {
                return Err(MemoryError::InvalidInput(
                    "imported memory fact has empty key or value".to_string(),
                ));
            }
            self.facts.insert(item.id.clone(), item);
        }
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
