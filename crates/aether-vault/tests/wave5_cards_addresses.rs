use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use uuid::Uuid;

use aether_vault::{PasswordVault, VaultAddress, VaultCard};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-vault-wave5-{name}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_card(label: &str, number: &str, cvc: &str) -> VaultCard {
    VaultCard {
        id: String::new(),
        label: label.into(),
        cardholder_name: "Ada Lovelace".into(),
        brand: String::new(),
        last4: String::new(),
        card_number: number.into(),
        exp_month: 12,
        exp_year: 2029,
        cvc: cvc.into(),
        created_at: 0,
        updated_at: 0,
    }
}

fn sample_address(label: &str) -> VaultAddress {
    VaultAddress {
        id: String::new(),
        label: label.into(),
        full_name: "Ada Lovelace".into(),
        email: "ada@analytical.example".into(),
        phone: "+44 20 7946 0999".into(),
        line1: "10 Downing Street".into(),
        line2: "Suite 4B".into(),
        city: "London".into(),
        state: "Greater London".into(),
        postal_code: "SW1A 2AA".into(),
        country: "GB".into(),
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn cards_and_addresses_encrypt_mask_and_roundtrip_inside_vault_envelope() {
    let dir = temp_dir("cards-addresses");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("MasterCards#2026").unwrap();

    // Save Visa and Mastercard cards
    let visa_summary = vault
        .save_card(sample_card("Personal Visa", "4111 1111 1111 4242", "789"))
        .unwrap();
    assert_eq!(visa_summary.brand, "Visa");
    assert_eq!(visa_summary.last4, "4242");

    let mc_summary = vault
        .save_card(sample_card("Work MC", "5500-0000-0000-1234", "456"))
        .unwrap();
    assert_eq!(mc_summary.brand, "Mastercard");
    assert_eq!(mc_summary.last4, "1234");
    assert_eq!(vault.card_count(), 2);

    // Summary listing never exposes full cardNumber or cvc fields
    let summaries = vault.list_cards();
    assert_eq!(summaries.len(), 2);
    let summary_val = serde_json::to_value(&summaries).unwrap();
    for item in summary_val.as_array().unwrap() {
        let obj = item.as_object().unwrap();
        assert!(!obj.contains_key("cardNumber"));
        assert!(!obj.contains_key("cvc"));
        assert!(obj.get("last4").and_then(|v| v.as_str()).is_some());
    }

    // Full card unlock returns PAN and CVC when unlocked
    let full_visa = vault.get_card(&visa_summary.id).unwrap();
    assert_eq!(full_visa.card_number, "4111 1111 1111 4242");
    assert_eq!(full_visa.cvc, "789");

    // Save address
    let saved_addr = vault.save_address(sample_address("Home")).unwrap();
    assert_eq!(vault.address_count(), 1);
    assert_eq!(vault.list_addresses().len(), 1);
    assert_eq!(
        vault.get_address(&saved_addr.id).unwrap().line1,
        "10 Downing Street"
    );

    // Zero plaintext leakage on disk AND sync-compatible envelope format
    let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    assert!(!disk_raw.contains("4111 1111 1111 4242"));
    assert!(!disk_raw.contains("Ada Lovelace"));
    assert!(!disk_raw.contains("10 Downing Street"));
    assert!(!disk_raw.contains("ada@analytical.example"));

    let disk_val: Value = serde_json::from_str(&disk_raw).unwrap();
    assert!(disk_val.get("version").is_some());
    assert!(disk_val.get("entries").unwrap().is_array());
    assert_eq!(disk_val.get("cards").unwrap().as_array().unwrap().len(), 2);
    assert_eq!(
        disk_val.get("addresses").unwrap().as_array().unwrap().len(),
        1
    );

    // Lock clears access and returns empty/None
    vault.lock();
    assert!(vault.list_cards().is_empty());
    assert!(vault.get_card(&visa_summary.id).is_none());
    assert!(vault.list_addresses().is_empty());
    assert!(vault.get_address(&saved_addr.id).is_none());
    assert!(vault
        .save_card(sample_card("Blocked", "4111111111111111", "111"))
        .is_err());
    assert!(vault.save_address(sample_address("Blocked")).is_err());
    assert_eq!(vault.card_count(), 2);
    assert_eq!(vault.address_count(), 1);

    // Reload from disk and unlock
    let mut reloaded = PasswordVault::new(dir.clone());
    assert!(reloaded.unlock("MasterCards#2026").unwrap());
    assert_eq!(
        reloaded.get_card(&visa_summary.id).unwrap().card_number,
        "4111 1111 1111 4242"
    );
    assert_eq!(reloaded.get_card(&mc_summary.id).unwrap().cvc, "456");
    assert_eq!(
        reloaded.get_address(&saved_addr.id).unwrap().postal_code,
        "SW1A 2AA"
    );

    assert!(reloaded.delete_card(&mc_summary.id).unwrap());
    assert!(!reloaded.delete_card("missing").unwrap());
    assert_eq!(reloaded.card_count(), 1);

    assert!(reloaded.delete_address(&saved_addr.id).unwrap());
    assert!(!reloaded.delete_address("missing").unwrap());
    assert_eq!(reloaded.address_count(), 0);

    let _ = fs::remove_dir_all(&dir);
}
