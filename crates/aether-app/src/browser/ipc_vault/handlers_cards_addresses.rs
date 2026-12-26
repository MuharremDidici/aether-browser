//! Payment card and postal address IPC handlers for the password vault.

use super::super::BrowserEngine;
use super::handlers_core::{get_addresses_with_verifier, get_card_with_verifier};
use aether_core::models::{now_millis, VaultAddress, VaultCard};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

impl BrowserEngine {
    pub(super) fn handle_card_address_vault_ipc(
        &mut self,
        channel: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        match channel {
            "vault:get-cards" => {
                self.check_vault_auto_lock();
                let mut vault = self.vault_lock();
                vault.touch(now_millis());
                Ok(json!(vault.list_cards()))
            }
            "vault:get-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_card_with_verifier(&vault, &profile_dir, &id, || {
                    crate::vault_hello::request_os_verification(
                        crate::vault_hello::localized_hello_prompt_message(),
                    )
                })
            }
            "vault:save-card" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let card: VaultCard = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultCard payload: {e}"))?;
                let (saved, cards) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let saved = vault.save_card(card)?;
                    (saved, vault.list_cards())
                };
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(saved))
            }
            "vault:delete-card" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let (deleted, cards) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let deleted = vault.delete_card(&id)?;
                    (deleted, vault.list_cards())
                };
                self.emit("event:vault-cards-updated", json!(cards));
                Ok(json!(deleted))
            }
            "vault:get-addresses" => {
                self.check_vault_auto_lock();
                let profile_dir = self.runtime.data_dir.clone();
                let vault = self.runtime.vault.clone();
                get_addresses_with_verifier(&vault, &profile_dir, || {
                    crate::vault_hello::request_os_verification(
                        crate::vault_hello::localized_hello_prompt_message(),
                    )
                })
            }
            "vault:save-address" => {
                self.check_vault_auto_lock();
                let raw = args.first().cloned().unwrap_or(json!({}));
                let addr: VaultAddress = serde_json::from_value(raw)
                    .map_err(|e| format!("Invalid VaultAddress payload: {e}"))?;
                let (saved, addrs) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let saved = vault.save_address(addr)?;
                    (saved, vault.list_addresses())
                };
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(saved))
            }
            "vault:delete-address" => {
                self.check_vault_auto_lock();
                let id = args
                    .first()
                    .and_then(|v| v.as_str().or_else(|| v.get("id").and_then(|s| s.as_str())))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let (deleted, addrs) = {
                    let mut vault = self.vault_lock();
                    self.ensure_vault_writable_under_lock()?;
                    self.runtime.vault_write_gen.fetch_add(1, Ordering::AcqRel);
                    let deleted = vault.delete_address(&id)?;
                    (deleted, vault.list_addresses())
                };
                self.emit("event:vault-addresses-updated", json!(addrs));
                Ok(json!(deleted))
            }
            _ => Err(format!("Unsupported card/address vault channel: {channel}")),
        }
    }
}
