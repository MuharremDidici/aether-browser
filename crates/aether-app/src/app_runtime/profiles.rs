use super::AppRuntime;
use aether_core::models::{now_millis, BrowserProfile, ProfilesManifest};
use aether_core::storage::{load_profiles_manifest, save_profiles_manifest, StorageManager};
use std::path::Path;

impl AppRuntime {
    // --- Profile Management (`profiles.json` in `base_data_dir`) ---

    fn reload_profiles_locked(&self, guard: &mut ProfilesManifest) {
        *guard = load_profiles_manifest(&self.base_data_dir);
    }

    pub fn get_profiles(&self) -> ProfilesManifest {
        self.profiles
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| load_profiles_manifest(&self.base_data_dir))
    }

    pub fn create_profile(
        &self,
        name: &str,
        avatar_color: Option<&str>,
        avatar_emoji: Option<&str>,
    ) -> Result<BrowserProfile, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Profile name cannot be empty".to_string());
        }
        let clean_name: String = trimmed.chars().take(64).collect();
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        self.reload_profiles_locked(&mut guard);
        let base_slug = sanitize_profile_slug(&clean_name);
        let mut candidate = if base_slug == "default" {
            "profile".to_string()
        } else {
            base_slug.clone()
        };
        let mut suffix = 2usize;
        while guard.profiles.iter().any(|p| p.id == candidate) {
            candidate = format!("{base_slug}-{suffix}");
            suffix += 1;
        }
        let now = now_millis();
        let profile = BrowserProfile {
            id: candidate,
            name: clean_name,
            avatar_color: avatar_color
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("#6366f1")
                .chars()
                .take(32)
                .collect(),
            avatar_emoji: avatar_emoji
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("🌐")
                .chars()
                .take(8)
                .collect(),
            created_at: now,
            last_used_at: now,
        };
        guard.upsert_profile(profile.clone());
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(profile)
    }

    pub fn update_profile(
        &self,
        id: &str,
        name: Option<&str>,
        avatar_color: Option<&str>,
        avatar_emoji: Option<&str>,
    ) -> Result<BrowserProfile, String> {
        let clean_id = sanitize_profile_id(id);
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        self.reload_profiles_locked(&mut guard);
        let updated = {
            let Some(existing) = guard.profiles.iter_mut().find(|p| p.id == clean_id) else {
                return Err(format!("Profile not found: {clean_id}"));
            };
            if let Some(n) = name {
                let t = n.trim();
                if t.is_empty() {
                    return Err("Profile name cannot be empty".to_string());
                }
                existing.name = t.chars().take(64).collect();
            }
            if let Some(c) = avatar_color {
                let t = c.trim();
                if !t.is_empty() {
                    existing.avatar_color = t.chars().take(32).collect();
                }
            }
            if let Some(em) = avatar_emoji {
                let t = em.trim();
                if !t.is_empty() {
                    existing.avatar_emoji = t.chars().take(8).collect();
                }
            }
            existing.clone()
        };
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(updated)
    }

    pub fn delete_profile(&self, id: &str) -> Result<ProfilesManifest, String> {
        let clean_id = sanitize_profile_id(id);
        if clean_id == "default" {
            return Err("Cannot delete the default profile".to_string());
        }
        let profile_dir = self.base_data_dir.join("profiles").join(&clean_id);
        let canon_self =
            std::fs::canonicalize(&self.data_dir).unwrap_or_else(|_| self.data_dir.clone());
        let canon_target =
            std::fs::canonicalize(&profile_dir).unwrap_or_else(|_| profile_dir.clone());
        if canon_self == canon_target {
            return Err("Cannot delete the currently active profile".to_string());
        }
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        self.reload_profiles_locked(&mut guard);
        if guard.active_profile_id == clean_id {
            return Err("Cannot delete the active profile".to_string());
        }
        let lock_path = profile_dir.join("profile.lock");
        if lock_path.exists() {
            let lock_file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock_path)
                .map_err(|e| format!("Profile '{clean_id}' lock file cannot be opened: {e}"))?;
            lock_file
                .try_lock()
                .map_err(|_| format!("Cannot delete profile '{clean_id}': profile is currently open in another window"))?;
            drop(lock_file);
        }
        if !guard.remove_profile(&clean_id) {
            return Err(format!("Cannot remove profile: {clean_id}"));
        }
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        if profile_dir.is_dir() {
            if let Err(err) = std::fs::remove_dir_all(&profile_dir) {
                eprintln!(
                    "[aether-profiles] warning: failed removing profile dir {}: {err}",
                    profile_dir.display()
                );
            }
        }
        Ok(guard.clone())
    }

    pub fn set_active_profile(&self, id: &str) -> Result<ProfilesManifest, String> {
        let clean_id = sanitize_profile_id(id);
        let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
        self.reload_profiles_locked(&mut guard);
        if !guard.set_active_profile(&clean_id) {
            return Err(format!("Profile not found: {clean_id}"));
        }
        let now = now_millis();
        if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == clean_id) {
            p.last_used_at = now;
        }
        save_profiles_manifest(&self.base_data_dir, &guard)
            .map_err(|e| format!("Failed to save profiles manifest: {e}"))?;
        Ok(guard.clone())
    }

    pub fn launch_profile_window(&self, profile_id: &str) -> Result<u32, String> {
        let clean_id = sanitize_profile_id(profile_id);
        {
            let mut guard = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
            if clean_id != "default" && !guard.profiles.iter().any(|p| p.id == clean_id) {
                return Err(format!("Profile not found: {clean_id}"));
            }
            if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == clean_id) {
                p.last_used_at = now_millis();
            }
            if let Err(err) = save_profiles_manifest(&self.base_data_dir, &guard) {
                eprintln!("[aether-profiles] Failed to save profiles manifest: {err}");
            }
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate current executable: {e}"))?;
        let args = build_launch_profile_args(
            &self.base_data_dir,
            &StorageManager::default_data_dir(),
            &clean_id,
        );
        let child = std::process::Command::new(exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("Failed to launch profile '{clean_id}': {e}"))?;
        Ok(child.id())
    }
}

/// Returns `true` only when `profiles.json` is missing on disk or its active profile metadata
/// is dirty/uninitialized — avoiding synchronous disk + NTFS ACL writes on every repeat launch.
pub(crate) fn should_persist_profiles_on_startup(
    file_exists: bool,
    manifest: &ProfilesManifest,
    active_profile_id: &str,
) -> bool {
    if !file_exists {
        return true;
    }
    if manifest.active_profile_id != active_profile_id {
        return true;
    }
    manifest
        .profiles
        .iter()
        .find(|p| p.id == active_profile_id)
        .is_some_and(|p| p.last_used_at == 0)
}

/// Sanitizes a CLI or persisted profile identifier to `[a-zA-Z0-9_-]`, falling back to `"default"`.
pub fn sanitize_profile_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    let trimmed = cleaned.trim_matches(['-', '_']);
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        "default".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_profile_slug(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches(['-', '_']);
    if trimmed.is_empty() {
        "profile".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn build_launch_profile_args(
    base_data_dir: &Path,
    default_data_dir: &Path,
    profile_id: &str,
) -> Vec<String> {
    let clean_id = sanitize_profile_id(profile_id);
    let mut args = vec![format!("--profile={clean_id}")];
    if base_data_dir != default_data_dir {
        args.push(format!("--user-data-dir={}", base_data_dir.display()));
    }
    args
}
