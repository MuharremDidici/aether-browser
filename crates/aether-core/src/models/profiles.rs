use serde::{Deserialize, Serialize};

fn default_profile_id() -> String {
    "default".into()
}

fn default_profile_name() -> String {
    "Default".into()
}

fn default_avatar_color() -> String {
    "#6366f1".into()
}

fn default_avatar_emoji() -> String {
    "🌐".into()
}

/// Persisted browser profile metadata stored in `profiles.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BrowserProfile {
    #[serde(default = "default_profile_id")]
    pub id: String,
    #[serde(default = "default_profile_name")]
    pub name: String,
    #[serde(default = "default_avatar_color")]
    pub avatar_color: String,
    #[serde(default = "default_avatar_emoji")]
    pub avatar_emoji: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub last_used_at: u64,
}

impl Default for BrowserProfile {
    fn default() -> Self {
        Self {
            id: default_profile_id(),
            name: default_profile_name(),
            avatar_color: default_avatar_color(),
            avatar_emoji: default_avatar_emoji(),
            created_at: 0,
            last_used_at: 0,
        }
    }
}

/// Top-level manifest persisted in `profiles.json` tracking available profiles and active selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfilesManifest {
    #[serde(default = "default_profile_id")]
    pub active_profile_id: String,
    #[serde(default)]
    pub profiles: Vec<BrowserProfile>,
}

impl Default for ProfilesManifest {
    fn default() -> Self {
        Self {
            active_profile_id: default_profile_id(),
            profiles: vec![BrowserProfile::default()],
        }
    }
}

impl ProfilesManifest {
    /// Returns the currently active profile, falling back to the first profile if needed.
    pub fn active_profile(&self) -> Option<&BrowserProfile> {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile_id)
            .or_else(|| self.profiles.first())
    }

    /// Inserts or updates a profile by `id`.
    pub fn upsert_profile(&mut self, profile: BrowserProfile) {
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
    }

    /// Sets `active_profile_id` if `id` exists in `profiles`.
    pub fn set_active_profile(&mut self, id: &str) -> bool {
        if self.profiles.iter().any(|p| p.id == id) {
            self.active_profile_id = id.to_string();
            true
        } else {
            false
        }
    }

    /// Removes a profile by `id` (refuses to remove the last remaining profile).
    pub fn remove_profile(&mut self, id: &str) -> bool {
        if self.profiles.len() <= 1 {
            return false;
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        let removed = self.profiles.len() < before;
        if removed && self.active_profile_id == id {
            if let Some(first) = self.profiles.first() {
                self.active_profile_id = first.id.clone();
            }
        }
        removed
    }
}
