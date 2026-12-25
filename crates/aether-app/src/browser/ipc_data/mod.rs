//! Domain dispatcher and re-exports for browser data, settings, boosts, sessions,
//! updater, installer, importer, bookmarks, history, downloads, and clipboard IPC.

mod bookmarks_history;
mod boost_css;
mod sessions_eco;
mod settings_boosts;
mod updater_installer;

#[cfg(test)]
mod tests;

use super::{BrowserEngine, IpcMessage, IpcReply};
use serde_json::Value;
use tao::window::Window;

pub(super) use bookmarks_history::mark_downloads_deleted;
pub(crate) use bookmarks_history::validate_http_https_url;
pub use boost_css::compile_boost_css;
#[cfg(test)]
pub use boost_css::parse_site_boost_payload;
pub(in crate::browser) use boost_css::sanitize_boost_css;
pub(super) use sessions_eco::build_session_data;
#[cfg(test)]
pub(super) use sessions_eco::{build_session_data_from_parts, SessionBuildInput};
#[cfg(test)]
pub use sessions_eco::{parse_limiter_update, resolve_session_save_tabs};
#[cfg(test)]
pub(crate) use settings_boosts::theme_or_schedule_changed;
#[cfg(test)]
pub use updater_installer::parse_importer_run_args;

impl BrowserEngine {
    pub(super) fn handle_ipc_data_deferred(
        &mut self,
        msg: &IpcMessage,
        window: &Window,
    ) -> Option<IpcReply> {
        let (domain, _) = msg.channel.split_once(':')?;
        match domain {
            "importer" => self.handle_ipc_importer_deferred(msg),
            "dialog" => self.handle_ipc_dialog_deferred(msg, window),
            "perf" => self.handle_ipc_perf_deferred(msg, window),
            "settings" => self.handle_ipc_settings_deferred(msg, window),
            _ => None,
        }
    }

    pub(super) fn handle_ipc_data(
        &mut self,
        channel: &str,
        args: &[Value],
        window: &Window,
    ) -> Option<Result<Value, String>> {
        let (domain, action) = channel.split_once(':')?;
        match domain {
            "omnibox" => (channel == "omnibox:suggest").then(|| self.handle_omnibox_suggest(args)),
            "bookmarks" => self.handle_ipc_bookmarks(channel, args),
            "history" => self.handle_ipc_history(channel, args),
            "downloads" | "shell" => self.handle_ipc_downloads(channel, args),
            "updater" => self.handle_ipc_updater(channel),
            "app" => self.handle_ipc_installer(channel, args),
            "perf" => self.handle_ipc_perf_and_eco(channel, args, window),
            "settings" => self.handle_ipc_settings_get(channel),
            "reading-list" | "notes" | "clipboard" => {
                self.handle_ipc_reading_notes_and_clipboard(channel, args)
            }
            "tab" => {
                if action == "copy-clean-url" {
                    self.handle_ipc_reading_notes_and_clipboard(channel, args)
                } else {
                    self.handle_ipc_boosts(channel, args)
                }
            }
            "boosts" | "boost" => self.handle_ipc_boosts(channel, args),
            "sessions" | "session" => self.handle_ipc_sessions(channel, args, window),
            _ => None,
        }
    }
}
