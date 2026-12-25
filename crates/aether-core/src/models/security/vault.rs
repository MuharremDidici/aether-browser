use crate::secrets::zeroize_string_in_place;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    #[serde(default)]
    pub password_updated_at: u64,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

impl Drop for VaultEntry {
    fn drop(&mut self) {
        zeroize_string_in_place(&mut self.id);
        zeroize_string_in_place(&mut self.title);
        zeroize_string_in_place(&mut self.origin);
        zeroize_string_in_place(&mut self.username);
        zeroize_string_in_place(&mut self.password);
        if let Some(ref mut notes) = self.notes {
            zeroize_string_in_place(notes);
        }
        if let Some(ref mut totp) = self.totp_secret {
            zeroize_string_in_place(totp);
        }
        for tag in &mut self.tags {
            zeroize_string_in_place(tag);
        }
        self.tags.clear();
        if let Some(ref mut cat) = self.category {
            zeroize_string_in_place(cat);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntrySummary {
    pub id: String,
    pub title: String,
    pub origin: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(default)]
    pub has_totp: bool,
    #[serde(default)]
    pub password_updated_at: u64,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

impl From<&VaultEntry> for VaultEntrySummary {
    fn from(e: &VaultEntry) -> Self {
        Self {
            id: e.id.clone(),
            title: e.title.clone(),
            origin: e.origin.clone(),
            username: e.username.clone(),
            notes: e.notes.clone(),
            created_at: e.created_at,
            updated_at: e.updated_at,
            last_used_at: e.last_used_at,
            has_totp: e
                .totp_secret
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
            password_updated_at: e.password_updated_at,
            favorite: e.favorite,
            tags: e.tags.clone(),
            category: e.category.clone(),
        }
    }
}

/// Extracts the last up to 4 ASCII digits from a card number string.
pub fn extract_card_last4(card_number: &str) -> String {
    let digits: String = card_number.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 4 {
        digits[digits.len() - 4..].to_string()
    } else {
        digits
    }
}

/// Best-effort payment network detection from a card number prefix.
pub fn detect_card_brand(card_number: &str) -> &'static str {
    let digits: String = card_number.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.starts_with('4') {
        "Visa"
    } else if digits.starts_with("34") || digits.starts_with("37") {
        "Amex"
    } else if digits.starts_with("6011") || digits.starts_with("65") {
        "Discover"
    } else if digits
        .get(..2)
        .and_then(|p| p.parse::<u8>().ok())
        .is_some_and(|n| (51..=55).contains(&n))
        || digits
            .get(..4)
            .and_then(|p| p.parse::<u16>().ok())
            .is_some_and(|n| (2221..=2720).contains(&n))
    {
        "Mastercard"
    } else {
        "Card"
    }
}

/// Encrypted payment card stored inside the AEAD + HMAC-authenticated vault envelope.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub cardholder_name: String,
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub last4: String,
    #[serde(default)]
    pub card_number: String,
    #[serde(default)]
    pub exp_month: u8,
    #[serde(default)]
    pub exp_year: u16,
    #[serde(default)]
    pub cvc: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Drop for VaultCard {
    fn drop(&mut self) {
        zeroize_string_in_place(&mut self.id);
        zeroize_string_in_place(&mut self.label);
        zeroize_string_in_place(&mut self.cardholder_name);
        zeroize_string_in_place(&mut self.brand);
        zeroize_string_in_place(&mut self.last4);
        zeroize_string_in_place(&mut self.card_number);
        zeroize_string_in_place(&mut self.cvc);
        self.exp_month = 0;
        self.exp_year = 0;
    }
}

/// Masked card summary returned in vault listing APIs (never exposes full `card_number` or `cvc`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultCardSummary {
    pub id: String,
    pub label: String,
    pub cardholder_name: String,
    pub brand: String,
    pub last4: String,
    pub exp_month: u8,
    pub exp_year: u16,
    pub created_at: u64,
    pub updated_at: u64,
}

impl From<&VaultCard> for VaultCardSummary {
    fn from(c: &VaultCard) -> Self {
        let last4 = if c.last4.trim().is_empty() {
            extract_card_last4(&c.card_number)
        } else {
            c.last4.trim().to_string()
        };
        let brand = if c.brand.trim().is_empty() {
            detect_card_brand(&c.card_number).to_string()
        } else {
            c.brand.trim().to_string()
        };
        Self {
            id: c.id.clone(),
            label: c.label.clone(),
            cardholder_name: c.cardholder_name.clone(),
            brand,
            last4,
            exp_month: c.exp_month,
            exp_year: c.exp_year,
            created_at: c.created_at,
            updated_at: c.updated_at,
        }
    }
}

/// Encrypted autofill address / identity profile stored inside the AEAD + HMAC-authenticated vault envelope.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultAddress {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub line1: String,
    #[serde(default)]
    pub line2: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub postal_code: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Drop for VaultAddress {
    fn drop(&mut self) {
        zeroize_string_in_place(&mut self.id);
        zeroize_string_in_place(&mut self.label);
        zeroize_string_in_place(&mut self.full_name);
        zeroize_string_in_place(&mut self.email);
        zeroize_string_in_place(&mut self.phone);
        zeroize_string_in_place(&mut self.line1);
        zeroize_string_in_place(&mut self.line2);
        zeroize_string_in_place(&mut self.city);
        zeroize_string_in_place(&mut self.state);
        zeroize_string_in_place(&mut self.postal_code);
        zeroize_string_in_place(&mut self.country);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHelloStatus {
    pub available: bool,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biometric_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_on_lock: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub initialized: bool,
    pub unlocked: bool,
    pub entry_count: usize,
    pub uses_safe_storage: bool,
    pub auto_lock_minutes: u32,
    #[serde(default)]
    pub failed_attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hello_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hello_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_master_password: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_verify_on_reveal: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addresses_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passkeys_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_count: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TotpCode {
    pub code: String,
    pub remaining_secs: u64,
    pub period: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHealthIssue {
    pub entry_id: String,
    pub title: String,
    pub origin: String,
    pub username: String,
    pub issue: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHealthReport {
    pub score: u8,
    pub total_entries: usize,
    pub weak_count: usize,
    pub short_count: usize,
    pub reused_count: usize,
    pub old_count: usize,
    pub missing_totp_count: usize,
    pub weak_ids: Vec<String>,
    #[serde(default, rename = "shortIds")]
    pub short_ids: Vec<String>,
    pub reused_ids: Vec<String>,
    pub old_ids: Vec<String>,
    #[serde(default)]
    pub totp_enabled_count: usize,
    #[serde(default)]
    pub issues: Vec<VaultHealthIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultBreachEntry {
    pub id: String,
    pub title: String,
    pub count: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultBreachReport {
    pub checked_count: usize,
    pub breached_entries: Vec<VaultBreachEntry>,
    pub checked_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityAuditSummary {
    pub csp_enforced: bool,
    pub sandbox_enabled: bool,
    pub context_isolation: bool,
    pub node_integration_disabled: bool,
    pub https_only: bool,
    pub anti_fingerprint: bool,
    pub shield_enabled: bool,
    pub vault_status: VaultStatus,
}
