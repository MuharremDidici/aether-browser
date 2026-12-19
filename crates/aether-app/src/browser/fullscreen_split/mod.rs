//! Borderless / HTML fullscreen transitions and Split View IPC / pane management.

mod fullscreen;
mod split_engine;
mod split_logic;

#[cfg(test)]
mod tests;

pub use split_logic::restore_validated_split_view;
#[cfg(test)]
pub use split_logic::{resolve_split_fallback_right, swap_split_panes, validate_split_pair};
