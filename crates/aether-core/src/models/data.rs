use serde::{Deserialize, Serialize};

use super::default_true;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub folder: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub visit_count: u32,
    pub last_visited_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub filename: String,
    pub url: String,
    pub save_path: String,
    pub mime_type: String,
    pub total_bytes: u64,
    pub received_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub state: String,
    pub started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub is_dangerous: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OmniboxSuggestion {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingListItem {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon: Option<String>,
    pub added_at: u64,
    pub is_read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub profile_path: String,
    pub has_bookmarks: bool,
    pub bookmark_count_estimate: usize,
    #[serde(default)]
    pub has_history: bool,
    #[serde(default)]
    pub history_count_estimate: usize,
    #[serde(default)]
    pub has_passwords: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ImportOptions {
    #[serde(default = "default_true")]
    pub bookmarks: bool,
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub passwords: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passwords_csv: Option<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            bookmarks: true,
            history: false,
            passwords: false,
            passwords_csv: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub browser_id: String,
    pub bookmarks_imported: usize,
    pub skipped_duplicates: usize,
    #[serde(default)]
    pub history_imported: usize,
    #[serde(default)]
    pub passwords_imported: usize,
    #[serde(default)]
    pub passwords_require_csv: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedCredential {
    pub title: String,
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
}

impl zeroize::Zeroize for ImportedCredential {
    fn zeroize(&mut self) {
        self.title.zeroize();
        self.origin.zeroize();
        self.username.zeroize();
        self.password.zeroize();
        if let Some(ref mut notes) = self.notes {
            notes.zeroize();
        }
        if let Some(ref mut totp) = self.totp_secret {
            totp.zeroize();
        }
    }
}

impl Drop for ImportedCredential {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.zeroize();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenshotMode {
    #[default]
    Visible,
    Full,
    Region,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotClip {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotResult {
    pub ok: bool,
    pub mode: ScreenshotMode,
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub saved_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroize;

    #[test]
    fn imported_credential_zeroize_clears_sensitive_fields() {
        let mut cred = ImportedCredential {
            title: "Example".into(),
            origin: "https://example.com".into(),
            username: "alice".into(),
            password: "super-secret-password".into(),
            notes: Some("secret-note".into()),
            totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
        };
        cred.zeroize();
        assert!(cred.password.is_empty());
        assert!(cred.username.is_empty());
        assert_eq!(cred.notes.as_deref(), Some(""));
        assert_eq!(cred.totp_secret.as_deref(), Some(""));
    }
}
