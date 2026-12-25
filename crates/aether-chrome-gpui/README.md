# `aether-chrome-gpui` (Archived / Frozen)

This crate is **archived and frozen** as a historical GPUI chrome prototype.

- Excluded from the root Cargo workspace (`Cargo.toml` `[workspace.exclude]`).
- Excluded from `Cargo.lock`, automated builds, Clippy checks, and CI workflows.
- Not consumed by `aether-app` or `aether-shell-native`.

The active browser shell lives in `crates/aether-app` (WebView2 chrome + `crates/aether-shell-native` Win32 DWM compositor). Do not add new dependencies or production features here.
