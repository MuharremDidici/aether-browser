use super::super::default_true;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

fn default_doh_provider() -> String {
    "cloudflare".into()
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

impl ShieldConfig {
    /// Returns a `ShieldConfig` with aggressive privacy and isolation defaults enabled
    /// (including `strict_origin_isolation` and `strict_tracking_prevention`).
    pub fn aggressive_defaults() -> Self {
        let mut cfg = Self::default();
        cfg.apply_aggressive_defaults();
        cfg
    }

    /// Enables aggressive Shield protection flags in place while preserving user-authored
    /// whitelists, blocklists, site overrides, forgetful domains, and DoH provider settings.
    pub fn apply_aggressive_defaults(&mut self) {
        self.enabled = true;
        self.block_ads = true;
        self.block_trackers = true;
        self.block_cryptominers = true;
        self.block_malware = true;
        self.https_only = true;
        self.anti_fingerprint = true;
        self.block_third_party_cookies = true;
        self.strip_tracking_params = true;
        self.block_annoyances = true;
        self.block_cookie_banners = true;
        self.safe_browsing = true;
        self.block_popups = true;
        self.doh_enabled = true;
        self.smartscreen_enabled = true;
        self.strict_origin_isolation = true;
        self.strict_tracking_prevention = true;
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
