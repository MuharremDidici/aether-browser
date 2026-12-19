//! Tab lifecycle: creation, activation, close, and navigation.

mod activate_close_nav;
mod create_open;
mod helpers;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use super::tab_ops::prepare_adopted_live_tab;
pub(super) use super::tab_ops::select_next_tab_in_workspace;
