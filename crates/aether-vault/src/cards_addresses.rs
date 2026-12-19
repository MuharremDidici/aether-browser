//! Encrypted payment card (`VaultCard`) and autofill address (`VaultAddress`) CRUD.

use std::time::{Instant, SystemTime};

use uuid::Uuid;

use aether_core::models::{
    detect_card_brand, extract_card_last4, now_millis, VaultAddress, VaultCard, VaultCardSummary,
};

use crate::crypto::{zeroize_address, zeroize_addresses_map, zeroize_card, zeroize_cards_map};
use crate::PasswordVault;

impl PasswordVault {
    // ========================================================================
    // Encrypted Payment Cards (`VaultCard`) & Addresses (`VaultAddress`)
    // ========================================================================

    /// Returns the number of stored payment cards (whether locked or unlocked).
    pub fn card_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.cards.len()
        } else {
            self.persisted.as_ref().map(|p| p.cards.len()).unwrap_or(0)
        }
    }

    /// Lists masked card summaries (`last4`, `brand`, `exp_month`, `exp_year`) without exposing
    /// full `card_number` or `cvc`. Returns empty when locked.
    pub fn list_cards(&self) -> Vec<VaultCardSummary> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let mut out: Vec<VaultCardSummary> =
            session.cards.values().map(VaultCardSummary::from).collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        out
    }

    /// Retrieves the full decrypted `VaultCard` (including `card_number` and `cvc`) when unlocked.
    pub fn get_card(&self, id: &str) -> Option<VaultCard> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.cards.get(id).cloned()
    }

    /// Creates or updates a `VaultCard` inside the encrypted AEAD + HMAC-authenticated vault envelope.
    pub fn save_card(&mut self, mut card: VaultCard) -> Result<VaultCardSummary, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            zeroize_card(&mut card);
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            if card.id.trim().is_empty() {
                card.id = Uuid::new_v4().to_string();
                card.created_at = now;
            } else if let Some(existing) = session.cards.get(&card.id) {
                card.created_at = existing.created_at;
            } else if card.created_at == 0 {
                card.created_at = now;
            }

            card.label = card.label.trim().to_string();
            card.cardholder_name = card.cardholder_name.trim().to_string();
            card.card_number = card.card_number.trim().to_string();
            card.cvc = card.cvc.trim().to_string();
            let computed_last4 = extract_card_last4(&card.card_number);
            if !computed_last4.is_empty() {
                card.last4 = computed_last4;
            } else {
                card.last4 = card.last4.trim().to_string();
            }
            if card.brand.trim().is_empty() {
                card.brand = detect_card_brand(&card.card_number).to_string();
            } else {
                card.brand = card.brand.trim().to_string();
            }
            card.updated_at = now;

            session.cards.clone()
        };

        let summary = VaultCardSummary::from(&card);
        if let Some(mut old) = staged.insert(card.id.clone(), card) {
            zeroize_card(&mut old);
        }
        if let Err(err) = self.persist_staged_cards(&staged) {
            zeroize_cards_map(&mut staged);
            return Err(err);
        }
        let mut old_cards = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.cards, staged)
        };
        zeroize_cards_map(&mut old_cards);
        Ok(summary)
    }

    /// Deletes a `VaultCard` by ID, zeroizing its removed copy, and persists the updated vault.
    pub fn delete_card(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.cards.contains_key(id) {
                return Ok(false);
            }
            session.cards.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_card(&mut removed);
        }
        if let Err(err) = self.persist_staged_cards(&staged) {
            zeroize_cards_map(&mut staged);
            return Err(err);
        }
        let mut old_cards = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.cards, staged)
        };
        zeroize_cards_map(&mut old_cards);
        Ok(true)
    }

    /// Returns the number of stored autofill addresses (whether locked or unlocked).
    pub fn address_count(&self) -> usize {
        let mut session = self.session_lock();
        if session.check_unlocked(self.auto_lock_minutes) {
            session.addresses.len()
        } else {
            self.persisted
                .as_ref()
                .map(|p| p.addresses.len())
                .unwrap_or(0)
        }
    }

    /// Lists all decrypted `VaultAddress` entries when unlocked (empty when locked).
    pub fn list_addresses(&self) -> Vec<VaultAddress> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return Vec::new();
        }
        let mut out: Vec<VaultAddress> = session.addresses.values().cloned().collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        out
    }

    /// Retrieves a decrypted `VaultAddress` by ID when unlocked.
    pub fn get_address(&self, id: &str) -> Option<VaultAddress> {
        let mut session = self.session_lock();
        if !session.check_unlocked(self.auto_lock_minutes) {
            return None;
        }
        session.addresses.get(id).cloned()
    }

    /// Creates or updates a `VaultAddress` inside the encrypted AEAD + HMAC-authenticated vault envelope.
    pub fn save_address(&mut self, mut addr: VaultAddress) -> Result<VaultAddress, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            zeroize_address(&mut addr);
            return Err("Password vault is locked".to_string());
        }

        let now = now_millis();
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now;
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());

            if addr.id.trim().is_empty() {
                addr.id = Uuid::new_v4().to_string();
                addr.created_at = now;
            } else if let Some(existing) = session.addresses.get(&addr.id) {
                addr.created_at = existing.created_at;
            } else if addr.created_at == 0 {
                addr.created_at = now;
            }

            addr.label = addr.label.trim().to_string();
            addr.full_name = addr.full_name.trim().to_string();
            addr.email = addr.email.trim().to_string();
            addr.phone = addr.phone.trim().to_string();
            addr.line1 = addr.line1.trim().to_string();
            addr.line2 = addr.line2.trim().to_string();
            addr.city = addr.city.trim().to_string();
            addr.state = addr.state.trim().to_string();
            addr.postal_code = addr.postal_code.trim().to_string();
            addr.country = addr.country.trim().to_string();
            addr.updated_at = now;

            session.addresses.clone()
        };

        let result = addr.clone();
        if let Some(mut old) = staged.insert(addr.id.clone(), addr) {
            zeroize_address(&mut old);
        }
        if let Err(err) = self.persist_staged_addresses(&staged) {
            zeroize_addresses_map(&mut staged);
            return Err(err);
        }
        let mut old_addresses = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.addresses, staged)
        };
        zeroize_addresses_map(&mut old_addresses);
        Ok(result)
    }

    /// Deletes a `VaultAddress` by ID, zeroizing its removed copy, and persists the updated vault.
    pub fn delete_address(&mut self, id: &str) -> Result<bool, String> {
        if self.check_auto_lock_monotonic() || !self.is_unlocked() {
            return Err("Password vault is locked".to_string());
        }
        let mut staged = {
            let mut session = self.session_lock();
            session.last_activity_ms = now_millis();
            session.last_activity_mono = Some(Instant::now());
            session.last_activity_wall = Some(SystemTime::now());
            if !session.addresses.contains_key(id) {
                return Ok(false);
            }
            session.addresses.clone()
        };
        if let Some(mut removed) = staged.remove(id) {
            zeroize_address(&mut removed);
        }
        if let Err(err) = self.persist_staged_addresses(&staged) {
            zeroize_addresses_map(&mut staged);
            return Err(err);
        }
        let mut old_addresses = {
            let mut session = self.session_lock();
            std::mem::replace(&mut session.addresses, staged)
        };
        zeroize_addresses_map(&mut old_addresses);
        Ok(true)
    }
}
