pub mod data;
pub mod extensions;
pub mod profiles;
pub mod security;
pub mod settings;
pub mod tabs;
pub mod telemetry;

pub use data::*;
pub use extensions::*;
pub use profiles::*;
pub use security::*;
pub use settings::*;
pub use tabs::*;
pub use telemetry::*;

pub const APP_NAME: &str = "Aether Browser";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INTERNAL_NEW_TAB_URL: &str = "aether://newtab";
pub const INTERNAL_ERROR_URL: &str = "aether://error";
pub const INTERNAL_PROTOCOL: &str = "aether:";

pub(super) fn default_true() -> bool {
    true
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
