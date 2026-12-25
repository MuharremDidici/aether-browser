use super::super::default_true;
use serde::{Deserialize, Serialize};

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
