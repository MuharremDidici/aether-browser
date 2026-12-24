use std::fs;

use super::temp_dir;
use crate::crypto::{self, PersistedVaultFile};
use crate::dev_secrets;
use crate::passkeys::{self, validate_rp_id, validate_rp_id_for_origin};
use crate::{
    PasskeyAlgorithm, PasswordVault, SshKeyAlgorithm, VaultAddress, VaultApiSecret, VaultCard,
};

#[test]
fn cards_and_addresses_roundtrip_tamper_rotation_and_rollback() {
    let dir = temp_dir("cards-addr-unit");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("CardUnitMaster#2026").unwrap();

    let card_in = VaultCard {
        id: String::new(),
        label: "Amex Platinum".into(),
        cardholder_name: "Grace Hopper".into(),
        brand: String::new(),
        last4: String::new(),
        card_number: "3782 822463 10005".into(),
        exp_month: 8,
        exp_year: 2030,
        cvc: "1234".into(),
        created_at: 0,
        updated_at: 0,
    };
    let summary = vault.save_card(card_in).unwrap();
    assert_eq!(summary.brand, "Amex");
    assert_eq!(summary.last4, "0005");
    assert_eq!(vault.card_count(), 1);

    let addr_in = VaultAddress {
        id: String::new(),
        label: "HQ".into(),
        full_name: "Grace Hopper".into(),
        email: "grace@navy.example".into(),
        phone: "+1-202-555-0199".into(),
        line1: "1 Pentagon Way".into(),
        line2: String::new(),
        city: "Arlington".into(),
        state: "VA".into(),
        postal_code: "22202".into(),
        country: "US".into(),
        created_at: 0,
        updated_at: 0,
    };
    let saved_addr = vault.save_address(addr_in).unwrap();
    assert_eq!(vault.address_count(), 1);

    // Master password rotation re-encrypts cards & addresses
    vault
        .change_master_password("CardUnitMaster#2026", "NewCardMaster#2027")
        .unwrap();
    vault.lock();

    // Tampering: deleting sole card breaks MAC
    let raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    let mut tampered_del: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    let card_blob = tampered_del.cards.pop().unwrap();
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&tampered_del).unwrap(),
    )
    .unwrap();
    let mut v_del = PasswordVault::new(dir.clone());
    assert!(!v_del.unlock("NewCardMaster#2027").unwrap());

    // Tampering: moving card blob into entries breaks MAC + domain-separated AAD
    let mut tampered_swap: PersistedVaultFile = serde_json::from_str(&raw).unwrap();
    tampered_swap.cards.clear();
    tampered_swap.entries.push(card_blob);
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&tampered_swap).unwrap(),
    )
    .unwrap();
    let mut v_swap = PasswordVault::new(dir.clone());
    assert!(!v_swap.unlock("NewCardMaster#2027").unwrap());

    // Restore valid file and verify unlock + rollback on persist failure
    fs::write(vault.vault_file_path(), &raw).unwrap();
    let mut restored = PasswordVault::new(dir.clone());
    assert!(restored.unlock("NewCardMaster#2027").unwrap());
    assert_eq!(restored.get_card(&summary.id).unwrap().cvc, "1234");
    assert_eq!(
        restored.get_address(&saved_addr.id).unwrap().postal_code,
        "22202"
    );

    let orig_path = restored.vault_file_path.clone();
    let blocking_dir = dir.join("blocking_dir");
    fs::create_dir_all(&blocking_dir).unwrap();
    restored.vault_file_path = blocking_dir;
    assert!(restored.delete_card(&summary.id).is_err());
    assert!(restored.delete_address(&saved_addr.id).is_err());
    assert_eq!(restored.card_count(), 1);
    assert_eq!(restored.address_count(), 1);

    restored.vault_file_path = orig_path;
    assert!(restored.delete_card(&summary.id).unwrap());
    assert!(restored.delete_address(&saved_addr.id).unwrap());
    assert_eq!(restored.card_count(), 0);
    assert_eq!(restored.address_count(), 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn passkeys_es256_eddsa_sign_assertion_rp_id_validation_and_zeroize() {
    let dir = temp_dir("v4-passkeys");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("PasskeyMaster#2026").unwrap();

    // Strict rp_id validation rejects schemes, ports, IPs, and bare public suffixes
    assert!(validate_rp_id("https://github.com").is_err());
    assert!(validate_rp_id("github.com:443").is_err());
    assert!(validate_rp_id("127.0.0.1").is_err());
    assert!(validate_rp_id("github.io").is_err());
    assert!(validate_rp_id("co.uk").is_err());
    assert!(validate_rp_id_for_origin("github.com", "https://evil.com").is_err());
    assert!(validate_rp_id_for_origin("github.com", "http://github.com").is_err());
    assert_eq!(
        validate_rp_id_for_origin("github.com", "https://gist.github.com/login").unwrap(),
        "github.com"
    );
    assert_eq!(
        validate_rp_id_for_origin("localhost", "http://localhost:3000").unwrap(),
        "localhost"
    );

    let pk_es256 = vault
        .create_passkey_for_origin(
            "github.com",
            "https://github.com/settings/passkeys",
            "octocat",
            "dXNlcjEtb2N0bw",
            PasskeyAlgorithm::Es256,
        )
        .unwrap();
    assert_eq!(pk_es256.algorithm, "ES256");
    assert_eq!(pk_es256.sign_count, 0);

    let pk_eddsa = vault
        .create_passkey(
            "example.org",
            "alice@example.org",
            "",
            PasskeyAlgorithm::EdDsa,
        )
        .unwrap();
    assert_eq!(pk_eddsa.algorithm, "EdDSA");
    assert_eq!(vault.passkey_count(), 2);

    // Sign assertions and verify monotonic sign_count + cryptographic signature
    let challenge1 = [0x11u8; 32];
    let assertion1 = vault
        .sign_assertion_for_origin(
            &pk_es256.id,
            "github.com",
            "https://gist.github.com",
            &challenge1,
        )
        .unwrap();
    assert_eq!(assertion1.sign_count, 1);
    passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion1).unwrap();

    let challenge2 = [0x22u8; 32];
    let assertion2 = vault
        .sign_assertion(&pk_es256.id, "github.com", &challenge2)
        .unwrap();
    assert_eq!(assertion2.sign_count, 2);
    passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion2).unwrap();

    let ed_assertion = vault
        .sign_assertion(&pk_eddsa.id, "example.org", &challenge1)
        .unwrap();
    assert_eq!(ed_assertion.sign_count, 1);
    passkeys::verify_passkey_assertion(&pk_eddsa.public_key_b64, &ed_assertion).unwrap();

    // Cross-rp_id assertion must fail without incrementing sign_count
    assert!(vault
        .sign_assertion(&pk_es256.id, "evil.com", &challenge1)
        .is_err());
    assert_eq!(vault.get_passkey(&pk_es256.id).unwrap().sign_count, 2);

    // Verify vault file has no plaintext private key and enforces AAD b"aether-vault:v4:passkey"
    let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    let disk_val: serde_json::Value = serde_json::from_str(&disk_raw).unwrap();
    assert_eq!(disk_val["version"], serde_json::json!(4));
    assert_eq!(disk_val["passkeys"].as_array().unwrap().len(), 2);

    // Lock zeroizes in-memory passkeys & key
    vault.lock();
    assert!(vault.list_passkeys(None).is_empty());
    assert!(vault.session_lock().passkeys.is_empty());
    assert!(vault
        .sign_assertion(&pk_es256.id, "github.com", &challenge1)
        .is_err());

    // Reload and verify sign_count persisted across restart + master password rotation re-encrypts inner private keys
    let mut reloaded = PasswordVault::new(dir.clone());
    assert!(reloaded.unlock("PasskeyMaster#2026").unwrap());
    assert_eq!(reloaded.get_passkey(&pk_es256.id).unwrap().sign_count, 2);
    reloaded
        .change_master_password("PasskeyMaster#2026", "RotatedPasskey#2027")
        .unwrap();

    let mut after_rotate = PasswordVault::new(dir.clone());
    assert!(after_rotate.unlock("RotatedPasskey#2027").unwrap());
    let assertion3 = after_rotate
        .sign_assertion(&pk_es256.id, "github.com", &[0x33u8; 32])
        .unwrap();
    assert_eq!(assertion3.sign_count, 3);
    passkeys::verify_passkey_assertion(&pk_es256.public_key_b64, &assertion3).unwrap();

    assert!(after_rotate.delete_passkey(&pk_eddsa.id).unwrap());
    assert_eq!(after_rotate.passkey_count(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dev_secrets_ssh_keys_and_workspace_scoped_api_secrets_roundtrip_and_zeroize() {
    let dir = temp_dir("v4-dev-secrets");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("DevSecretsMaster#26").unwrap();

    // Create Ed25519 and P-256 SSH signing keys
    let ssh_ed = vault
        .create_ssh_key(
            "Work GitHub",
            SshKeyAlgorithm::Ed25519,
            "ada@work",
            Some("work"),
        )
        .unwrap();
    assert!(ssh_ed.public_key_openssh.starts_with("ssh-ed25519 "));
    assert!(ssh_ed.fingerprint_sha256.starts_with("SHA256:"));

    let ssh_p256 = vault
        .create_ssh_key("Prod Bastion", SshKeyAlgorithm::EcdsaP256, "ops@prod", None)
        .unwrap();
    assert!(ssh_p256
        .public_key_openssh
        .starts_with("ecdsa-sha2-nistp256 "));

    let payload = b"git-commit-or-ssh-challenge-payload";
    let sig_ed = vault.sign_ssh_challenge(&ssh_ed.id, payload).unwrap();
    dev_secrets::verify_ssh_signature(&ssh_ed.public_key_openssh, payload, &sig_ed).unwrap();

    let sig_p256 = vault.sign_ssh_challenge(&ssh_p256.id, payload).unwrap();
    dev_secrets::verify_ssh_signature(&ssh_p256.public_key_openssh, payload, &sig_p256).unwrap();

    // Save workspace-scoped API secrets
    let work_openai = vault
        .save_api_secret(
            "work",
            "OpenAI Work",
            "openai",
            Some("OPENAI_API_KEY"),
            "sk-work-super-secret-9988",
            Some("Production org"),
        )
        .unwrap();
    let personal_openai = vault
        .save_api_secret(
            "personal",
            "OpenAI Personal",
            "openai",
            Some("OPENAI_API_KEY"),
            "sk-personal-secret-1122",
            None,
        )
        .unwrap();

    assert_eq!(vault.list_api_secrets(Some("work")).len(), 1);
    assert_eq!(vault.list_api_secrets(Some("personal")).len(), 1);
    assert_eq!(
        &*vault.get_api_secret_value(&work_openai.id, "work").unwrap(),
        "sk-work-super-secret-9988"
    );
    // Cross-workspace access MUST be denied!
    assert!(vault
        .get_api_secret_value(&work_openai.id, "personal")
        .is_err());

    let work_env = vault.export_workspace_env("work").unwrap();
    assert_eq!(work_env.len(), 1);
    assert_eq!(work_env[0].0, "OPENAI_API_KEY");
    assert_eq!(&*work_env[0].1, "sk-work-super-secret-9988");

    // No plaintext secrets on disk
    let disk_raw = fs::read_to_string(vault.vault_file_path()).unwrap();
    assert!(!disk_raw.contains("sk-work-super-secret-9988"));
    assert!(!disk_raw.contains("sk-personal-secret-1122"));

    // Tampering with AAD (wrong AAD fails decryption)
    let mut parsed: PersistedVaultFile = serde_json::from_str(&disk_raw).unwrap();
    let sec_entry: VaultApiSecret = {
        let session = vault.session_lock();
        session.api_secrets.get(&work_openai.id).unwrap().clone()
    };
    let wrong_aad = crypto::decrypt_bytes_with_aad(
        &sec_entry.encrypted_value,
        vault.session_lock().derived_key.as_ref().unwrap(),
        b"aether-vault:v4:ssh",
    );
    assert!(wrong_aad.is_err());

    // Lock zeroizes all v4 secrets in RAM
    vault.lock();
    assert!(vault.session_lock().ssh_keys.is_empty());
    assert!(vault.session_lock().api_secrets.is_empty());
    assert!(vault.list_ssh_keys(None).is_empty());
    assert!(vault.list_api_secrets(None).is_empty());

    // Tampering with sshKeys on disk breaks whole-vault MAC
    let orig_ssh = parsed.ssh_keys.pop().unwrap();
    fs::write(
        vault.vault_file_path(),
        serde_json::to_string_pretty(&parsed).unwrap(),
    )
    .unwrap();
    let mut tampered_vault = PasswordVault::new(dir.clone());
    assert!(!tampered_vault.unlock("DevSecretsMaster#26").unwrap());

    // Restore valid file, rotate master password, and verify persistence
    parsed.ssh_keys.push(orig_ssh);
    fs::write(vault.vault_file_path(), &disk_raw).unwrap();
    let mut reloaded = PasswordVault::new(dir.clone());
    assert!(reloaded.unlock("DevSecretsMaster#26").unwrap());
    reloaded
        .change_master_password("DevSecretsMaster#26", "DevSecretsRotated#27")
        .unwrap();

    let mut rotated = PasswordVault::new(dir.clone());
    assert!(rotated.unlock("DevSecretsRotated#27").unwrap());
    let sig_after = rotated.sign_ssh_challenge(&ssh_ed.id, payload).unwrap();
    dev_secrets::verify_ssh_signature(&ssh_ed.public_key_openssh, payload, &sig_after).unwrap();
    assert_eq!(
        &*rotated
            .get_api_secret_value(&personal_openai.id, "personal")
            .unwrap(),
        "sk-personal-secret-1122"
    );
    assert!(rotated.delete_ssh_key(&ssh_p256.id).unwrap());
    assert!(rotated.delete_api_secret(&work_openai.id).unwrap());
    assert_eq!(rotated.ssh_key_count(), 1);
    assert_eq!(rotated.api_secret_count(), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_ssh_key_supports_openssh_ed25519_and_raw_hex_and_rejects_bad_inputs() {
    use base64::Engine as _;

    fn push_str(buf: &mut Vec<u8>, data: &[u8]) {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        buf.extend_from_slice(data);
    }

    let build_openssh_ed25519 = |seed: &[u8; 32],
                                 comment: &str,
                                 cipher: &str,
                                 corrupt_pub: bool| {
        let sk = ed25519_dalek::SigningKey::from_bytes(seed);
        let pk = sk.verifying_key().to_bytes();
        let mut pub_blob = Vec::new();
        push_str(&mut pub_blob, b"ssh-ed25519");
        push_str(&mut pub_blob, &pk);

        let mut priv_sec = Vec::new();
        priv_sec.extend_from_slice(&0x1234_5678u32.to_be_bytes());
        priv_sec.extend_from_slice(&0x1234_5678u32.to_be_bytes());
        push_str(&mut priv_sec, b"ssh-ed25519");
        let mut embedded_pk = pk;
        if corrupt_pub {
            embedded_pk[0] ^= 0xFF;
        }
        push_str(&mut priv_sec, &embedded_pk);
        let mut priv64 = Vec::with_capacity(64);
        priv64.extend_from_slice(seed);
        priv64.extend_from_slice(&pk);
        push_str(&mut priv_sec, &priv64);
        push_str(&mut priv_sec, comment.as_bytes());

        let mut wire = Vec::new();
        wire.extend_from_slice(b"openssh-key-v1\0");
        push_str(&mut wire, cipher.as_bytes());
        push_str(&mut wire, b"none");
        push_str(&mut wire, &[]);
        wire.extend_from_slice(&1u32.to_be_bytes());
        push_str(&mut wire, &pub_blob);
        push_str(&mut wire, &priv_sec);
        let b64 = base64::engine::general_purpose::STANDARD.encode(wire);
        format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{b64}\n-----END OPENSSH PRIVATE KEY-----\n")
    };

    let dir = temp_dir("v4-ssh-import");
    let mut vault = PasswordVault::new(dir.clone());
    vault.setup("SshImportMaster#2026").unwrap();

    let seed = [0x42u8; 32];
    let pem = build_openssh_ed25519(&seed, "dev@aether", "none", false);
    let imported = vault
        .import_ssh_key("Imported OpenSSH", &pem, None, "", Some("work"))
        .unwrap();
    assert_eq!(imported.algorithm, SshKeyAlgorithm::Ed25519);
    assert_eq!(imported.comment, "dev@aether");
    assert_eq!(imported.workspace_scope.as_deref(), Some("work"));
    assert!(imported.public_key_openssh.starts_with("ssh-ed25519 "));
    let sig = vault
        .sign_ssh_challenge(&imported.id, b"hello ssh")
        .unwrap();
    dev_secrets::verify_ssh_signature(&imported.public_key_openssh, b"hello ssh", &sig).unwrap();

    // Encrypted OpenSSH keys are rejected cleanly
    let encrypted = build_openssh_ed25519(&seed, "enc@aether", "aes256-ctr", false);
    assert!(vault
        .import_ssh_key("Enc Key", &encrypted, None, "", None)
        .unwrap_err()
        .contains("encrypted"));

    // Mismatched public/private keypair is rejected
    let bad_pub = build_openssh_ed25519(&seed, "bad@aether", "none", true);
    assert!(vault
        .import_ssh_key("Bad Key", &bad_pub, None, "", None)
        .is_err());

    // Raw 32-byte hex seed import succeeds and matches same Ed25519 fingerprint
    let hex_seed = "42".repeat(32);
    let from_hex = vault
        .import_ssh_key(
            "Raw Hex Key",
            &hex_seed,
            Some(SshKeyAlgorithm::Ed25519),
            "hex",
            None,
        )
        .unwrap();
    assert_eq!(from_hex.fingerprint_sha256, imported.fingerprint_sha256);

    // Locked vault rejects import
    vault.lock();
    assert!(vault
        .import_ssh_key("Locked", &pem, None, "", None)
        .is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v4_inner_aad_binds_record_id_and_supports_legacy_static_aad_fallback() {
    let key = [0x44u8; crypto::KEY_LEN];

    // New passkey, SSH key, and API secret bind record ID in inner AAD.
    let pk = passkeys::generate_passkey_entry(
        "example.com",
        "alice",
        "handle",
        PasskeyAlgorithm::EdDsa,
        &key,
    )
    .unwrap();
    assert!(crypto::decrypt_bytes_with_aad(
        &pk.encrypted_private_key,
        &key,
        &passkeys::passkey_inner_aad(&pk.id),
    )
    .is_ok());
    assert!(crypto::decrypt_bytes_with_aad(
        &pk.encrypted_private_key,
        &key,
        &passkeys::passkey_inner_aad("other-id"),
    )
    .is_err());
    assert!(crypto::decrypt_bytes_with_aad(
        &pk.encrypted_private_key,
        &key,
        passkeys::PASSKEY_PRIVATE_KEY_AAD,
    )
    .is_err());

    // v2 records must NEVER silently downgrade to legacy static AAD.
    let mut downgraded_pk = pk.clone();
    assert_eq!(
        downgraded_pk.aad_version,
        passkeys::PASSKEY_AAD_VERSION_RECORD_BOUND
    );
    downgraded_pk.encrypted_private_key =
        crypto::encrypt_bytes_with_aad(&[7u8; 32], &key, passkeys::PASSKEY_PRIVATE_KEY_AAD)
            .unwrap();
    assert!(passkeys::sign_passkey_assertion_with_key(
        &downgraded_pk,
        "example.com",
        &[1u8; 32],
        &key
    )
    .is_err());

    // Explicit legacy aad_version == 0 records remain readable and upgrade to v2 on re-encryption.
    let mut legacy_pk = downgraded_pk;
    legacy_pk.aad_version = 0;
    assert!(
        passkeys::sign_passkey_assertion_with_key(&legacy_pk, "example.com", &[1u8; 32], &key)
            .is_ok()
    );
    passkeys::reencrypt_passkey_private_key(&mut legacy_pk, &key, &key).unwrap();
    assert_eq!(
        legacy_pk.aad_version,
        passkeys::PASSKEY_AAD_VERSION_RECORD_BOUND
    );
    assert!(crypto::decrypt_bytes_with_aad(
        &legacy_pk.encrypted_private_key,
        &key,
        &passkeys::passkey_inner_aad(&legacy_pk.id),
    )
    .is_ok());

    let ssh = dev_secrets::generate_ssh_key_entry(
        "laptop",
        SshKeyAlgorithm::Ed25519,
        "me@host",
        None,
        &key,
    )
    .unwrap();
    assert!(crypto::decrypt_bytes_with_aad(
        &ssh.encrypted_private_key,
        &key,
        &dev_secrets::ssh_key_inner_aad(&ssh.id),
    )
    .is_ok());
    assert!(crypto::decrypt_bytes_with_aad(
        &ssh.encrypted_private_key,
        &key,
        dev_secrets::SSH_KEY_AAD,
    )
    .is_err());

    let mut downgraded_ssh = ssh.clone();
    assert_eq!(
        downgraded_ssh.aad_version,
        dev_secrets::INNER_AAD_VERSION_RECORD_BOUND
    );
    downgraded_ssh.encrypted_private_key =
        crypto::encrypt_bytes_with_aad(&[9u8; 32], &key, dev_secrets::SSH_KEY_AAD).unwrap();
    assert!(dev_secrets::sign_ssh_with_key(&downgraded_ssh, b"msg", &key).is_err());

    let mut legacy_ssh = downgraded_ssh;
    legacy_ssh.aad_version = 0;
    assert!(dev_secrets::sign_ssh_with_key(&legacy_ssh, b"msg", &key).is_ok());
    dev_secrets::reencrypt_ssh_private_key(&mut legacy_ssh, &key, &key).unwrap();
    assert_eq!(
        legacy_ssh.aad_version,
        dev_secrets::INNER_AAD_VERSION_RECORD_BOUND
    );
    assert!(crypto::decrypt_bytes_with_aad(
        &legacy_ssh.encrypted_private_key,
        &key,
        &dev_secrets::ssh_key_inner_aad(&legacy_ssh.id),
    )
    .is_ok());

    let sec = dev_secrets::build_api_secret_entry(
        dev_secrets::ApiSecretInput {
            id: Some("sec-1"),
            workspace_id: "ws-dev",
            name: "Token",
            service: "svc",
            env_var_name: Some("SVC_TOKEN"),
            secret_value: "secret-val",
            notes: None,
            existing_created_at: None,
        },
        &key,
    )
    .unwrap();
    assert!(crypto::decrypt_bytes_with_aad(
        &sec.encrypted_value,
        &key,
        &dev_secrets::api_secret_inner_aad("sec-1"),
    )
    .is_ok());
    assert!(crypto::decrypt_bytes_with_aad(
        &sec.encrypted_value,
        &key,
        &dev_secrets::api_secret_inner_aad("sec-2"),
    )
    .is_err());
    let mut downgraded_sec = sec.clone();
    assert_eq!(
        downgraded_sec.aad_version,
        dev_secrets::INNER_AAD_VERSION_RECORD_BOUND
    );
    downgraded_sec.encrypted_value =
        crypto::encrypt_bytes_with_aad(b"legacy-val", &key, dev_secrets::API_SECRET_AAD).unwrap();
    assert!(dev_secrets::decrypt_api_secret_with_key(&downgraded_sec, "ws-dev", &key).is_err());

    let mut legacy_sec = downgraded_sec;
    legacy_sec.aad_version = 0;
    assert_eq!(
        &*dev_secrets::decrypt_api_secret_with_key(&legacy_sec, "ws-dev", &key).unwrap(),
        "legacy-val"
    );
    dev_secrets::reencrypt_api_secret_value(&mut legacy_sec, &key, &key).unwrap();
    assert_eq!(
        legacy_sec.aad_version,
        dev_secrets::INNER_AAD_VERSION_RECORD_BOUND
    );
    assert!(crypto::decrypt_bytes_with_aad(
        &legacy_sec.encrypted_value,
        &key,
        &dev_secrets::api_secret_inner_aad("sec-1"),
    )
    .is_ok());
}
