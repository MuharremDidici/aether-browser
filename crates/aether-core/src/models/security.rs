use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::default_true;

fn default_doh_provider() -> String {
    "cloudflare".into()
}

fn default_tunnel_mode() -> String {
    "off".into()
}

fn default_dpi_chunk_size() -> u16 {
    2
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TunnelConfig {
    #[serde(default = "default_tunnel_mode")]
    pub mode: String,
    #[serde(default)]
    pub auto_connect_on_start: bool,
    #[serde(default = "default_true")]
    pub dpi_split_sni: bool,
    #[serde(default = "default_dpi_chunk_size")]
    pub dpi_chunk_size: u16,
    #[serde(default = "default_true")]
    pub block_lan_in_tor: bool,
    #[serde(default)]
    pub tor_exit_country: String,
    #[serde(default)]
    pub custom_proxy_url: String,
    #[serde(default)]
    pub tor_bridges: Vec<String>,
    #[serde(default = "default_true")]
    pub tor_ephemeral_private: bool,
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
            mode: default_tunnel_mode(),
            auto_connect_on_start: false,
            dpi_split_sni: true,
            dpi_chunk_size: default_dpi_chunk_size(),
            block_lan_in_tor: true,
            tor_exit_country: String::new(),
            custom_proxy_url: String::new(),
            tor_bridges: Vec::new(),
            tor_ephemeral_private: true,
        }
    }
}

impl TunnelConfig {
    /// Clamps and allow-lists tunnel configuration fields.
    pub fn sanitized(mut self) -> Self {
        let normalized = self.mode.trim().to_ascii_lowercase();
        self.mode = match normalized.as_str() {
            "off" | "doh" | "tor" => normalized,
            "fast-dpi" | "fastdpi" => "fast-dpi".to_string(),
            "proxy" | "custom-proxy" | "socks5" => "proxy".to_string(),
            _ => default_tunnel_mode(),
        };
        self.dpi_chunk_size = self.dpi_chunk_size.clamp(1, 32);
        let cc = self.tor_exit_country.trim().to_ascii_uppercase();
        self.tor_exit_country = if cc.len() == 2 && cc.chars().all(|c| c.is_ascii_alphabetic()) {
            cc
        } else {
            String::new()
        };
        let raw_proxy = self.custom_proxy_url.trim();
        let valid_proxy = !raw_proxy.is_empty()
            && raw_proxy.len() <= 512
            && !raw_proxy.chars().any(|c| {
                c == '\r' || c == '\n' || c == '\0' || c.is_control() || c.is_whitespace()
            })
            && url::Url::parse(raw_proxy)
                .map(|u| {
                    matches!(u.scheme(), "socks5" | "socks5h" | "http" | "https")
                        && u.host_str().map(|h| !h.is_empty()).unwrap_or(false)
                        && u.port() != Some(0)
                })
                .unwrap_or(false);
        self.custom_proxy_url = if valid_proxy {
            raw_proxy.to_string()
        } else {
            String::new()
        };
        self.tor_bridges = self
            .tor_bridges
            .into_iter()
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.is_empty()
                    || trimmed.len() > 512
                    || trimmed
                        .chars()
                        .any(|c| c == '\r' || c == '\n' || c == '\0' || c.is_control())
                {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            })
            .take(64)
            .collect();
        self
    }

    /// Zeroizes sensitive credential-bearing fields (custom proxy URL).
    pub fn zeroize_secrets(&mut self) {
        use zeroize::Zeroize;
        self.custom_proxy_url.zeroize();
    }
}

impl zeroize::Zeroize for TunnelConfig {
    fn zeroize(&mut self) {
        self.zeroize_secrets();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteShieldOverride {
    pub host: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub block_ads: bool,
    #[serde(default = "default_true")]
    pub block_trackers: bool,
    #[serde(default)]
    pub block_scripts: bool,
    #[serde(default = "default_true")]
    pub anti_fingerprint: bool,
    #[serde(default = "default_true")]
    pub block_third_party_cookies: bool,
    #[serde(default = "default_true")]
    pub https_only: bool,
}

impl SiteShieldOverride {
    pub fn for_host(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            enabled: true,
            block_ads: true,
            block_trackers: true,
            block_scripts: false,
            anti_fingerprint: true,
            block_third_party_cookies: true,
            https_only: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ShieldConfig {
    pub enabled: bool,
    pub block_ads: bool,
    pub block_trackers: bool,
    pub block_cryptominers: bool,
    pub block_malware: bool,
    pub https_only: bool,
    #[serde(default = "default_true")]
    pub anti_fingerprint: bool,
    pub block_third_party_cookies: bool,
    pub strip_tracking_params: bool,
    pub custom_whitelist: Vec<String>,
    pub custom_blocklist: Vec<String>,
    #[serde(default = "default_true")]
    pub block_annoyances: bool,
    #[serde(default = "default_true")]
    pub block_cookie_banners: bool,
    #[serde(default = "default_true")]
    pub safe_browsing: bool,
    #[serde(default = "default_true")]
    pub block_popups: bool,
    #[serde(default = "default_true")]
    pub doh_enabled: bool,
    #[serde(default = "default_doh_provider")]
    pub doh_provider: String,
    #[serde(default)]
    pub doh_custom_url: String,
    #[serde(default)]
    pub site_overrides: HashMap<String, SiteShieldOverride>,
    #[serde(default)]
    pub forgetful_domains: Vec<String>,
    #[serde(default)]
    pub disabled_filter_lists: Vec<String>,
    #[serde(default)]
    pub custom_filter_urls: Vec<String>,
    #[serde(default = "default_true")]
    pub smartscreen_enabled: bool,
    #[serde(default)]
    pub strict_origin_isolation: bool,
    #[serde(default)]
    pub strict_tracking_prevention: bool,
}

impl Default for ShieldConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            block_ads: true,
            block_trackers: true,
            block_cryptominers: true,
            block_malware: true,
            https_only: true,
            anti_fingerprint: true,
            block_third_party_cookies: true,
            strip_tracking_params: true,
            custom_whitelist: Vec::new(),
            custom_blocklist: Vec::new(),
            block_annoyances: true,
            block_cookie_banners: true,
            safe_browsing: true,
            block_popups: true,
            doh_enabled: true,
            doh_provider: default_doh_provider(),
            doh_custom_url: String::new(),
            site_overrides: HashMap::new(),
            forgetful_domains: Vec::new(),
            disabled_filter_lists: Vec::new(),
            custom_filter_urls: Vec::new(),
            smartscreen_enabled: true,
            strict_origin_isolation: false,
            strict_tracking_prevention: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShieldStats {
    pub total_blocked: u64,
    pub ad_block_count: u64,
    pub tracker_block_count: u64,
    pub cryptominer_block_count: u64,
    pub malware_block_count: u64,
    pub https_upgrades: u64,
    #[serde(default)]
    pub tracking_params_stripped: u64,
    #[serde(default)]
    pub popups_blocked: u64,
    #[serde(default)]
    pub cookie_banners_blocked: u64,
    pub estimated_bytes_saved: u64,
    pub estimated_time_saved_ms: u64,
    pub per_tab_blocked: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionRecord {
    pub origin: String,
    pub permission: String,
    pub decision: String,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionEntry {
    pub origin: String,
    pub permission: String,
    pub setting: String,
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearBrowsingDataOptions {
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub cookies: bool,
    #[serde(default)]
    pub cache: bool,
    #[serde(default)]
    pub downloads: bool,
    #[serde(default)]
    pub local_storage: bool,
    #[serde(default)]
    pub storage: bool,
    #[serde(default)]
    pub closed_tabs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<String>,
}

impl ClearBrowsingDataOptions {
    pub fn effective_local_storage(&self) -> bool {
        self.local_storage || self.storage
    }

    pub fn effective_range_ms(&self) -> Option<u64> {
        self.range_ms.or_else(|| {
            self.range
                .as_deref()
                .and_then(|r| match r.trim().to_ascii_lowercase().as_str() {
                    "hour" => Some(3_600_000),
                    "day" => Some(86_400_000),
                    "week" => Some(7 * 86_400_000),
                    _ => None,
                })
        })
    }
}

impl Default for ClearBrowsingDataOptions {
    fn default() -> Self {
        Self {
            history: true,
            cookies: true,
            cache: true,
            downloads: false,
            local_storage: false,
            storage: false,
            closed_tabs: false,
            range: None,
            range_ms: None,
            partition: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateSummary {
    pub subject_name: String,
    pub issuer_name: String,
    pub valid_start: u64,
    pub valid_expiry: u64,
    pub fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default = "default_true")]
    pub is_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteSecurityInfo {
    pub url: String,
    pub origin: String,
    pub state: String,
    pub is_https: bool,
    pub is_whitelisted: bool,
    pub blocked_on_page: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<CertificateSummary>,
    pub permissions: Vec<SitePermissionRecord>,
    pub mixed_content: bool,
}

impl SiteSecurityInfo {
    pub fn from_url(raw_url: &str) -> Self {
        let parsed = url::Url::parse(raw_url).ok();
        let scheme = parsed.as_ref().map(|u| u.scheme()).unwrap_or("");
        let host = parsed
            .as_ref()
            .and_then(|u| u.host_str())
            .map(|h| h.to_ascii_lowercase());
        let origin = parsed
            .as_ref()
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_else(|| raw_url.to_string());
        let is_https = scheme == "https";
        let is_local = matches!(
            host.as_deref(),
            Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
        );
        let state = if scheme == "aether" {
            "internal"
        } else if is_https {
            "secure"
        } else if is_local {
            "local"
        } else {
            "insecure"
        };
        Self {
            url: raw_url.to_string(),
            origin,
            state: state.into(),
            is_https,
            is_whitelisted: false,
            blocked_on_page: 0,
            certificate: None,
            permissions: Vec::new(),
            mixed_content: false,
        }
    }
}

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

pub(crate) fn zeroize_string_in_place(s: &mut String) {
    use zeroize::Zeroize;
    s.zeroize();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_security_info_uses_strict_localhost_host_match() {
        let ok_local = SiteSecurityInfo::from_url("http://localhost:3000/app");
        assert_eq!(ok_local.state, "local");

        let ok_loopback = SiteSecurityInfo::from_url("http://127.0.0.1:8080");
        assert_eq!(ok_loopback.state, "local");

        let spoofed_path = SiteSecurityInfo::from_url("http://evil.com/localhost/login");
        assert_eq!(spoofed_path.state, "insecure");

        let spoofed_host = SiteSecurityInfo::from_url("http://localhost.evil.com");
        assert_eq!(spoofed_host.state, "insecure");
    }

    #[test]
    fn defaults_and_legacy_json_deserialization() {
        let cfg = ShieldConfig::default();
        assert!(cfg.anti_fingerprint);
        assert!(cfg.block_annoyances);
        assert!(cfg.block_cookie_banners);
        assert!(cfg.safe_browsing);
        assert!(cfg.block_popups);
        assert!(cfg.doh_enabled);
        assert_eq!(cfg.doh_provider, "cloudflare");
        assert!(cfg.forgetful_domains.is_empty());
        assert!(cfg.smartscreen_enabled);
        assert!(!cfg.strict_origin_isolation);
        assert!(!cfg.strict_tracking_prevention);

        let legacy_json = r#"{
            "enabled": true,
            "blockAds": true,
            "blockTrackers": true,
            "blockCryptominers": true,
            "blockMalware": true,
            "httpsOnly": true,
            "antiFingerprint": false,
            "blockThirdPartyCookies": true,
            "stripTrackingParams": true,
            "customWhitelist": [],
            "customBlocklist": []
        }"#;
        let parsed: ShieldConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.anti_fingerprint);
        assert!(parsed.block_annoyances);
        assert!(parsed.doh_enabled);
        assert_eq!(parsed.doh_provider, "cloudflare");
        assert!(parsed.forgetful_domains.is_empty());
        assert!(parsed.smartscreen_enabled);
        assert!(!parsed.strict_origin_isolation);
        assert!(!parsed.strict_tracking_prevention);

        let with_forgetful = r#"{
            "enabled": true,
            "blockAds": true,
            "blockTrackers": true,
            "blockCryptominers": true,
            "blockMalware": true,
            "httpsOnly": true,
            "blockThirdPartyCookies": true,
            "stripTrackingParams": true,
            "customWhitelist": [],
            "customBlocklist": [],
            "forgetfulDomains": ["bank.example", "news.example"]
        }"#;
        let parsed_forgetful: ShieldConfig = serde_json::from_str(with_forgetful).unwrap();
        assert_eq!(
            parsed_forgetful.forgetful_domains,
            vec!["bank.example".to_string(), "news.example".to_string()]
        );
    }

    #[test]
    fn tunnel_config_defaults_and_sanitization() {
        let cfg = TunnelConfig::default();
        assert_eq!(cfg.mode, "off");
        assert!(!cfg.auto_connect_on_start);
        assert!(cfg.dpi_split_sni);
        assert_eq!(cfg.dpi_chunk_size, 2);
        assert!(cfg.block_lan_in_tor);
        assert!(cfg.tor_ephemeral_private);
        assert_eq!(cfg.tor_exit_country, "");

        let legacy = serde_json::from_str::<TunnelConfig>(r#"{"mode":"tor"}"#).unwrap();
        assert!(legacy.tor_ephemeral_private);
        let opt_out = serde_json::from_str::<TunnelConfig>(
            r#"{"mode":"tor","torEphemeralPrivate":false}"#,
        )
        .unwrap();
        assert!(!opt_out.tor_ephemeral_private);

        let parsed = serde_json::from_str::<TunnelConfig>(
            r#"{"mode":"TOR","autoConnectOnStart":true,"dpiSplitSni":false,"dpiChunkSize":99,"blockLanInTor":false,"torExitCountry":"ca"}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(parsed.mode, "tor");
        assert!(parsed.auto_connect_on_start);
        assert!(!parsed.dpi_split_sni);
        assert_eq!(parsed.dpi_chunk_size, 32);
        assert!(!parsed.block_lan_in_tor);
        assert_eq!(parsed.tor_exit_country, "CA");

        let doh_only = serde_json::from_str::<TunnelConfig>(r#"{"mode":"DoH"}"#)
            .unwrap()
            .sanitized();
        assert_eq!(doh_only.mode, "doh");

        let proxy_cfg = serde_json::from_str::<TunnelConfig>(
            r#"{"mode":"proxy","customProxyUrl":"  socks5://127.0.0.1:1080  "}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(proxy_cfg.mode, "proxy");
        assert_eq!(proxy_cfg.custom_proxy_url, "socks5://127.0.0.1:1080");

        let invalid = serde_json::from_str::<TunnelConfig>(
            r#"{"mode":"invalid-mode","dpiChunkSize":0,"torExitCountry":"invalid","customProxyUrl":"ftp://bad"}"#,
        )
        .unwrap()
        .sanitized();
        assert_eq!(invalid.mode, "off");
        assert_eq!(invalid.dpi_chunk_size, 1);
        assert_eq!(invalid.tor_exit_country, "");
        assert_eq!(invalid.custom_proxy_url, "");

        let fastdpi_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"fastdpi"}"#)
            .unwrap()
            .sanitized();
        assert_eq!(fastdpi_alias.mode, "fast-dpi");

        let custom_proxy_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"custom-proxy"}"#)
            .unwrap()
            .sanitized();
        assert_eq!(custom_proxy_alias.mode, "proxy");

        let socks5_alias = serde_json::from_str::<TunnelConfig>(r#"{"mode":"SOCKS5"}"#)
            .unwrap()
            .sanitized();
        assert_eq!(socks5_alias.mode, "proxy");
    }

    #[test]
    fn vault_health_report_serde_handles_short_ids_backward_compatibly() {
        let legacy = r#"{
            "score": 80,
            "totalEntries": 2,
            "weakCount": 1,
            "shortCount": 1,
            "reusedCount": 0,
            "oldCount": 0,
            "missingTotpCount": 2,
            "weakIds": ["a"],
            "reusedIds": [],
            "oldIds": []
        }"#;
        let parsed: VaultHealthReport = serde_json::from_str(legacy).unwrap();
        assert!(parsed.short_ids.is_empty());

        let with_short = VaultHealthReport {
            short_ids: vec!["a".into()],
            ..VaultHealthReport::default()
        };
        let serialized = serde_json::to_string(&with_short).unwrap();
        assert!(serialized.contains("\"shortIds\":[\"a\"]"));
    }

    #[test]
    fn clear_browsing_data_options_supports_partition_range_and_storage_aliases() {
        let parsed: ClearBrowsingDataOptions = serde_json::from_str(
            r#"{"cookies":true,"storage":true,"range":"hour","partition":"persist:work"}"#,
        )
        .unwrap();
        assert!(parsed.cookies);
        assert!(!parsed.history);
        assert!(parsed.effective_local_storage());
        assert_eq!(parsed.effective_range_ms(), Some(3_600_000));
        assert_eq!(parsed.partition.as_deref(), Some("persist:work"));
        assert_eq!(ClearBrowsingDataOptions::default().partition, None);

        let explicit: ClearBrowsingDataOptions =
            serde_json::from_str(r#"{"range":"day","rangeMs":1234,"localStorage":true}"#).unwrap();
        assert_eq!(explicit.effective_range_ms(), Some(1234));
        assert!(explicit.effective_local_storage());

        let all_time: ClearBrowsingDataOptions =
            serde_json::from_str(r#"{"range":"all","history":true}"#).unwrap();
        assert_eq!(all_time.effective_range_ms(), None);
    }
}
