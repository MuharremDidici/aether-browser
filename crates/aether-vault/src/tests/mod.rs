//! Unit tests for `PasswordVault`, split by domain.

mod auth_and_lockout;
mod entries_and_origins;
mod migration_and_hello;
mod v4_records;

use std::fs;
use std::path::PathBuf;

use uuid::Uuid;

use crate::VaultEntry;

pub(crate) fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-vault-test-{}-{}", name, Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn sample_entry(
    title: &str,
    origin: &str,
    username: &str,
    password: &str,
) -> VaultEntry {
    VaultEntry {
        id: String::new(),
        title: title.into(),
        origin: origin.into(),
        username: username.into(),
        password: password.into(),
        notes: None,
        created_at: 0,
        updated_at: 0,
        last_used_at: None,
        totp_secret: None,
        password_updated_at: 0,
        favorite: false,
        tags: Vec::new(),
        category: None,
    }
}
